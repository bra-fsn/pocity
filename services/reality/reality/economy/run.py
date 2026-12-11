"""Fetch bulk sources, build snapshots, write new versions, publish."""

from __future__ import annotations

import json
from collections import Counter
from datetime import UTC, datetime
from typing import Any

import httpx

from reality.db import Database
from reality.economy.build import build_snapshots
from reality.economy.eurostat import parse_hbs
from reality.economy.ilostat import (
    HOURLY_OCCUPATION_ID,
    MIN_WAGE_ID,
    MONTHLY_MEAN_ID,
    parse_annual_series,
    parse_hourly_occupation,
)
from reality.economy.imf import parse_weo_cpi
from reality.economy.model import Bundle
from reality.economy.worldbank import parse_countries, parse_indicator
from reality.http_client import FetchError, get_bytes, open_client
from reality.log import error, info, warning
from reality.publish import publish_all
from reality.s3store import RawStore, archive
from reality.settings import Settings
from reality.validate import next_version, validate_snapshot

WB_COUNTRIES = "https://api.worldbank.org/v2/country?format=json&per_page=500"
WB_INDICATOR = "https://api.worldbank.org/v2/country/all/indicator/{indicator}?format=json&per_page=20000"
ILO_URL = "https://rplumber.ilo.org/data/indicator/?id={indicator}&lang=en&type=code&format=.csv.gz"
EUROSTAT_HBS = (
    "https://ec.europa.eu/eurostat/api/dissemination/sdmx/2.1/data/hbs_str_t211"
    "?format=TSV&compressed=true"
)
WEO_URLS = (
    "https://www.imf.org/external/pubs/ft/weo/2026/02/weodata/WEOOct2026all.xls",
    "https://www.imf.org/external/pubs/ft/weo/2026/01/weodata/WEOApr2026all.xls",
    "https://www.imf.org/external/pubs/ft/weo/2025/02/weodata/WEOOct2025all.xls",
    "https://www.imf.org/-/media/Files/Publications/WEO/WEO-Database/2025/October/WEOOct2025all.xls",
)
INDICATORS = (
    "PA.NUS.PPP",
    "PA.NUS.PPPC.RF",
    "FP.CPI.TOTL.ZG",
    "NY.GDP.PCAP.PP.CD",
    "NE.CON.PRVT.PC.KD",
    "FR.INR.LEND",
    "PA.NUS.FCRF",
)


def run_economy(settings: Settings) -> int:
    store = RawStore(settings)
    try:
        with open_client() as client:
            bundle = _fetch_bundle(client, store, datetime.now(UTC).year)
    except (FetchError, OSError, ValueError) as exc:
        error("economy_fetch_failed", error=str(exc))
        return 1
    only = set(settings.countries) if settings.countries else None
    if only is not None:
        known = {country.iso2 for country in bundle.countries}
        missing = sorted(only - known)
        if missing:
            warning("reality_countries_unknown", countries=missing)
    try:
        built = build_snapshots(bundle, only=only, current_year=datetime.now(UTC).year)
    except KeyError as exc:
        error("economy_build_failed", error=f"missing {exc}")
        return 1
    valid: list[tuple[str, dict[str, Any]]] = []
    failed = 0
    for country, data in built:
        problems = validate_snapshot(data)
        if problems:
            failed += 1
            error("snapshot_invalid", country=country, errors=problems)
            continue
        valid.append((country, data))
    if not valid:
        error("economy_no_snapshots", failed=failed)
        return 1
    try:
        inserted, unchanged = _write(settings, valid)
    except Exception as exc:
        error("economy_write_failed", error=str(exc))
        return 1
    _log_sources(valid, inserted, unchanged, failed)
    if failed:
        return 1
    return 0


def _fetch_bundle(client: httpx.Client, store: RawStore, current_year: int) -> Bundle:
    countries_body = _paged_world_bank(client, WB_COUNTRIES)
    archive(store, "worldbank", "countries.json", countries_body)
    countries = parse_countries(countries_body)
    info("worldbank_countries", count=len(countries))
    bundle = Bundle(countries=countries)
    iso3: dict[str, str] = {}
    for country in countries:
        if country.iso3:
            iso3[country.iso3] = country.iso2
    for indicator in INDICATORS:
        body = _paged_world_bank(client, WB_INDICATOR.format(indicator=indicator))
        archive(store, "worldbank", f"{indicator}.json", body)
        series, extra_iso3 = parse_indicator(body)
        bundle.wb[indicator] = series
        iso3.update(extra_iso3)
        info("worldbank_indicator", indicator=indicator, countries=len(series))
        if not series and indicator == "PA.NUS.PPPC.RF":
            warning(
                "worldbank_indicator_missing",
                indicator=indicator,
                detail="archived by the World Bank; price level is PA.NUS.PPP/PA.NUS.FCRF",
            )
    bundle.iso3_to_iso2 = iso3
    hourly_body = get_bytes(client, ILO_URL.format(indicator=HOURLY_OCCUPATION_ID))
    archive(store, "ilostat", f"{HOURLY_OCCUPATION_ID}.csv.gz", hourly_body)
    bundle.hourly, bundle.hourly_scheme = parse_hourly_occupation(hourly_body, iso3)
    monthly_body = get_bytes(client, ILO_URL.format(indicator=MONTHLY_MEAN_ID))
    archive(store, "ilostat", f"{MONTHLY_MEAN_ID}.csv.gz", monthly_body)
    bundle.monthly = parse_annual_series(monthly_body, iso3)
    min_body = get_bytes(client, ILO_URL.format(indicator=MIN_WAGE_ID))
    archive(store, "ilostat", f"{MIN_WAGE_ID}.csv.gz", min_body)
    annual_min = parse_annual_series(min_body, iso3)
    bundle.min_wage_monthly = {
        iso: points[-1] for iso, points in annual_min.items() if points
    }
    info(
        "ilostat",
        hourly_countries=len(bundle.hourly),
        monthly_countries=len(bundle.monthly),
        min_wage_countries=len(bundle.min_wage_monthly),
    )
    weo = _fetch_weo(client, store)
    if weo is None:
        warning("imf_weo_unavailable", detail="using world bank FP.CPI.TOTL.ZG")
    else:
        bundle.imf_cpi = parse_weo_cpi(weo, iso3, current_year)
        info("imf_weo", countries=len(bundle.imf_cpi), year=current_year)
    hbs = get_bytes(client, EUROSTAT_HBS)
    archive(store, "eurostat", "hbs_str_t211.tsv.gz", hbs)
    bundle.coicop = parse_hbs(hbs)
    info("eurostat_hbs", countries=len(bundle.coicop))
    return bundle


def _fetch_weo(client: httpx.Client, store: RawStore) -> bytes | None:
    for url in WEO_URLS:
        try:
            body = get_bytes(client, url, attempts=1)
        except FetchError as exc:
            warning("imf_weo_fetch", status=exc.status, url=url)
            continue
        if body[:1] in {b"<", b"{"} or b"PCPIPCH" not in body[:8000] and b"PCPIPCH" not in body:
            warning("imf_weo_not_csv", url=url, size=len(body))
            continue
        archive(store, "imf", "weo.xls", body)
        return body
    return None


def _paged_world_bank(client: httpx.Client, url: str) -> bytes:
    first = get_bytes(client, url)
    document = json.loads(first)
    if not isinstance(document, list) or len(document) < 2:
        return first
    meta = document[0] if isinstance(document[0], dict) else {}
    try:
        pages = int(meta.get("pages") or 1)
    except (TypeError, ValueError):
        pages = 1
    rows = list(document[1] or [])
    for page in range(2, pages + 1):
        joiner = "&" if "?" in url else "?"
        extra = json.loads(get_bytes(client, f"{url}{joiner}page={page}"))
        if isinstance(extra, list) and len(extra) >= 2 and isinstance(extra[1], list):
            rows.extend(extra[1])
    if pages == 1:
        return first
    return json.dumps([meta, rows]).encode("utf-8")


def _write(
    settings: Settings, snapshots: list[tuple[str, dict[str, Any]]]
) -> tuple[int, int]:
    effective_at = datetime.now(UTC)
    to_insert: list[tuple[str, int, datetime, dict[str, Any]]] = []
    inserted_payloads: list[dict[str, Any]] = []
    unchanged = 0
    with Database(settings.database_url) as db:
        previous = db.latest_snapshots()
        for country, data in snapshots:
            version = next_version(previous.get(country), data)
            if version is None:
                unchanged += 1
                info("snapshot", country=country, action="unchanged", sources=data["sources"])
                continue
            to_insert.append((country, version, effective_at, data))
            inserted_payloads.append({"country": country, "version": version})
            info(
                "snapshot",
                country=country,
                action="insert",
                version=version,
                sources=data["sources"],
                fallbacks=data["fallbacks"],
            )
        try:
            db.insert_snapshots(to_insert)
        except Exception:
            db.rollback()
            raise
    if inserted_payloads:
        try:
            publish_all(settings.nats_url, "world.reality.updated", inserted_payloads)
        except Exception as exc:
            error("nats_publish_failed", subject="world.reality.updated", error=str(exc))
            raise
    return len(to_insert), unchanged


def _log_sources(
    snapshots: list[tuple[str, dict[str, Any]]],
    inserted: int,
    unchanged: int,
    failed: int,
) -> None:
    counts: dict[str, Counter[str]] = {}
    for _country, data in snapshots:
        for field, source in data["sources"].items():
            counts.setdefault(field, Counter())[str(source)] += 1
    info(
        "field_sources",
        counts={field: dict(counter) for field, counter in sorted(counts.items())},
    )
    info(
        "economy_done",
        countries=len(snapshots),
        inserted=inserted,
        unchanged=unchanged,
        failed=failed,
    )

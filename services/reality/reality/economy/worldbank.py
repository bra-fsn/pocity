"""World Bank bulk JSON: one call per indicator, all economies."""

from __future__ import annotations

import json
from typing import Any

from reality.economy.model import Country, Series

AGGREGATE_REGION = "NA"


def parse_countries(payload: bytes) -> list[Country]:
    document = json.loads(payload)
    rows = _rows(document)
    countries: list[Country] = []
    seen: set[str] = set()
    for row in rows:
        if not isinstance(row, dict):
            continue
        iso2 = str(row.get("iso2Code") or "").strip().upper()
        region = row.get("region") or {}
        region_id = str(region.get("id") or "").strip().upper() if isinstance(region, dict) else ""
        if region_id == AGGREGATE_REGION or len(iso2) != 2 or not iso2.isalpha():
            continue
        if iso2 in seen:
            continue
        seen.add(iso2)
        income = row.get("incomeLevel") or {}
        income_id = str(income.get("id") or "").strip().upper() if isinstance(income, dict) else ""
        iso3 = str(row.get("id") or "").strip().upper()
        countries.append(
            Country(
                iso2=iso2,
                iso3=iso3 if len(iso3) == 3 else "",
                name=str(row.get("name") or iso2),
                region=region_id,
                income=income_id,
            )
        )
    countries.sort(key=lambda country: country.iso2)
    return countries


def parse_indicator(payload: bytes) -> tuple[Series, dict[str, str]]:
    document = json.loads(payload)
    series: Series = {}
    iso3_to_iso2: dict[str, str] = {}
    for row in _rows(document):
        if not isinstance(row, dict):
            continue
        country = row.get("country") or {}
        iso2 = str(country.get("id") or "").strip().upper() if isinstance(country, dict) else ""
        if len(iso2) != 2 or not iso2.isalpha():
            continue
        iso3 = str(row.get("countryiso3code") or "").strip().upper()
        if len(iso3) == 3:
            iso3_to_iso2.setdefault(iso3, iso2)
        value = row.get("value")
        if value is None:
            continue
        try:
            year = int(str(row.get("date")))
            number = float(value)
        except (TypeError, ValueError):
            continue
        series.setdefault(iso2, []).append((year, number))
    for iso2, points in series.items():
        points.sort()
        series[iso2] = points
    return series, iso3_to_iso2


def latest(points: list[tuple[int, float]] | None) -> tuple[int, float] | None:
    if not points:
        return None
    return points[-1]


def value_in_year(points: list[tuple[int, float]] | None, year: int) -> float | None:
    if not points:
        return None
    for point_year, value in reversed(points):
        if point_year == year:
            return value
    return None


def _rows(document: Any) -> list[Any]:
    if isinstance(document, list) and len(document) >= 2 and isinstance(document[1], list):
        return list(document[1])
    if isinstance(document, dict) and isinstance(document.get("data"), list):
        return list(document["data"])
    return []

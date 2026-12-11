"""Eurostat HBS structure of consumption, dataset hbs_str_t211, unit PM (per mille)."""

from __future__ import annotations

import gzip
import io

import pandas as pd

from reality.validate import COICOP_CODES

GEO_TO_ISO2 = {"EL": "GR", "UK": "GB"}
EU27 = frozenset(
    {
        "AT",
        "BE",
        "BG",
        "HR",
        "CY",
        "CZ",
        "DK",
        "EE",
        "FI",
        "FR",
        "DE",
        "GR",
        "HU",
        "IE",
        "IT",
        "LV",
        "LT",
        "LU",
        "MT",
        "NL",
        "PL",
        "PT",
        "RO",
        "SK",
        "SI",
        "ES",
        "SE",
    }
)


def parse_hbs(payload: bytes) -> dict[str, tuple[int, dict[str, float]]]:
    raw = gzip.decompress(payload) if payload[:2] == b"\x1f\x8b" else payload
    frame = pd.read_csv(io.BytesIO(raw), sep="\t", dtype=str, engine="python")
    if frame.empty:
        return {}
    year_columns = [_year_of(column) for column in frame.columns[1:]]
    collected: dict[str, dict[str, list[tuple[int, float]]]] = {}
    for _, row in frame.iterrows():
        parts = str(row.iloc[0]).split(",")
        if len(parts) != 4:
            continue
        _freq, coicop, unit, geo = parts
        if unit != "PM" or not coicop.startswith("CP"):
            continue
        code = coicop[2:]
        if code not in COICOP_CODES:
            continue
        iso2 = GEO_TO_ISO2.get(geo, geo)
        if iso2 not in EU27:
            continue
        bucket = collected.setdefault(iso2, {}).setdefault(code, [])
        for index, year in enumerate(year_columns):
            if year is None:
                continue
            number = _per_mille(row.iloc[index + 1])
            if number is None:
                continue
            bucket.append((year, number / 1000.0))
    out: dict[str, tuple[int, dict[str, float]]] = {}
    for iso2, by_code in collected.items():
        years = sorted({year for points in by_code.values() for year, _ in points}, reverse=True)
        for year in years:
            shares: dict[str, float] = {}
            complete = True
            for code in COICOP_CODES:
                found = [value for point_year, value in by_code.get(code, []) if point_year == year]
                if not found:
                    complete = False
                    break
                shares[code] = found[-1]
            if not complete:
                continue
            total = sum(shares.values())
            if total <= 0:
                continue
            out[iso2] = (year, {code: value / total for code, value in shares.items()})
            break
    return out


def _year_of(column: object) -> int | None:
    text = str(column).strip()
    if len(text) >= 4 and text[:4].isdigit():
        return int(text[:4])
    return None


def _per_mille(value: object) -> float | None:
    text = str(value).strip()
    if text in {"", ":", ": "}:
        return None
    try:
        return float(text)
    except ValueError:
        return None

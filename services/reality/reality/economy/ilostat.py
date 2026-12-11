"""ILOSTAT bulk CSV. Legacy indicator ids were renamed; these are the successors."""

from __future__ import annotations

import io
from typing import Any

import pandas as pd

# Closest current series to the retired EAR_4HRL_SEX_OCU_CUR_NB_A.
HOURLY_OCCUPATION_ID = "EAR_EHRA_SEX_OCU_NB_A"
# Closest current mean-earnings series to the retired EAR_4MTH_SEX_ECO_CUR_NB_A.
MONTHLY_MEAN_ID = "EAR_EMTA_SEX_NB_A"
# Statutory nominal gross monthly minimum wage, local currency.
MIN_WAGE_ID = "EAR_INEE_NOC_NB_A"

ISO3_ALIASES = {
    "ROM": "ROU",
    "ZAR": "COD",
    "TMP": "TLS",
    "KOS": "XKX",
}

HOURS_PER_MONTH = 40.0 * 52.0 / 12.0


def parse_hourly_occupation(
    payload: bytes,
    iso3_to_iso2: dict[str, str],
) -> tuple[dict[str, dict[str, tuple[int, float]]], dict[str, str]]:
    frame = _read_csv(payload)
    by_country: dict[str, dict[str, tuple[int, float]]] = {}
    scheme_for: dict[str, str] = {}
    if frame is None:
        return by_country, scheme_for
    grouped: dict[tuple[str, str, str], tuple[int, float]] = {}
    for mapping in frame.to_dict("records"):
        if str(mapping.get("sex") or "") not in {"SEX_T", ""}:
            continue
        major, scheme = _major(str(mapping.get("classif1") or ""))
        if major is None or scheme is None:
            continue
        iso2 = _iso2(str(mapping.get("ref_area") or ""), iso3_to_iso2)
        year = _year(mapping.get("time"))
        value = _float(mapping.get("obs_value"))
        if iso2 is None or year is None or value is None or value <= 0:
            continue
        key = (iso2, scheme, major)
        current = grouped.get(key)
        if current is None or year >= current[0]:
            grouped[key] = (year, value)
    present_08 = {iso2 for (iso2, scheme, _) in grouped if scheme == "isco08"}
    for (iso2, scheme, major), point in grouped.items():
        if scheme == "isco88" and iso2 in present_08:
            continue
        if scheme == "isco88" and iso2 not in present_08:
            scheme_for[iso2] = "isco88"
        else:
            scheme_for.setdefault(iso2, "isco08")
        slot = by_country.setdefault(iso2, {})
        if major == "total":
            slot["total"] = point
        elif major in {str(index) for index in range(1, 10)}:
            slot[major] = point
    return by_country, scheme_for


def parse_annual_series(
    payload: bytes, iso3_to_iso2: dict[str, str]
) -> dict[str, list[tuple[int, float]]]:
    frame = _read_csv(payload)
    out: dict[str, list[tuple[int, float]]] = {}
    if frame is None:
        return out
    for mapping in frame.to_dict("records"):
        sex = mapping.get("sex")
        if sex is not None and str(sex) not in {"SEX_T", ""}:
            continue
        iso2 = _iso2(str(mapping.get("ref_area") or ""), iso3_to_iso2)
        year = _year(mapping.get("time"))
        value = _float(mapping.get("obs_value"))
        if iso2 is None or year is None or value is None or value <= 0:
            continue
        out.setdefault(iso2, []).append((year, value))
    for iso2, points in out.items():
        points.sort()
        out[iso2] = points
    return out


def yoy_growth(points: list[tuple[int, float]] | None) -> tuple[int, float] | None:
    if not points:
        return None
    clean = [(year, value) for year, value in points if value > 0]
    if len(clean) < 2:
        return None
    year_b, value_b = clean[-1]
    previous = [item for item in clean if item[0] < year_b]
    if not previous:
        return None
    exact = [item for item in previous if item[0] == year_b - 1]
    year_a, value_a = exact[-1] if exact else previous[-1]
    span = year_b - year_a
    if span <= 0 or span > 5 or value_a <= 0:
        return None
    growth = (value_b / value_a) ** (1.0 / span) - 1.0
    if not -0.3 <= growth <= 1.0:
        return None
    return year_b, growth


def _read_csv(payload: bytes) -> pd.DataFrame | None:
    if payload[:2] == b"\x1f\x8b":
        frame = pd.read_csv(io.BytesIO(payload), compression="gzip", dtype=str)
    else:
        frame = pd.read_csv(io.BytesIO(payload), dtype=str)
    if "ref_area" not in frame.columns or "obs_value" not in frame.columns:
        return None
    return frame


def _major(classif: str) -> tuple[str | None, str | None]:
    text = classif.strip().upper()
    for scheme, prefix in (("isco08", "OCU_ISCO08_"), ("isco88", "OCU_ISCO88_")):
        if not text.startswith(prefix):
            continue
        suffix = text[len(prefix) :]
        if suffix == "TOTAL":
            return "total", scheme
        if len(suffix) == 1 and suffix in "123456789":
            return suffix, scheme
    return None, None


def _iso2(ref_area: str, iso3_to_iso2: dict[str, str]) -> str | None:
    code = ref_area.strip().upper()
    code = ISO3_ALIASES.get(code, code)
    if len(code) == 2 and code.isalpha():
        return code
    return iso3_to_iso2.get(code)


def _year(value: Any) -> int | None:
    text = str(value or "").strip()
    if len(text) < 4 or not text[:4].isdigit():
        return None
    if len(text) > 4 and text[4] not in {".", ""}:
        return None
    return int(text[:4])


def _float(value: Any) -> float | None:
    if value is None:
        return None
    text = str(value).strip()
    if text == "" or text.lower() in {"nan", "none"}:
        return None
    try:
        return float(text)
    except ValueError:
        return None

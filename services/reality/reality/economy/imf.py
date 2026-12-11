"""IMF WEO bulk CSV. Inflation subject PCPIPCH is a percent change."""

from __future__ import annotations

import io
from typing import Any

import pandas as pd

WEO_SUBJECT = "PCPIPCH"


def parse_weo_cpi(
    payload: bytes | str,
    iso3_to_iso2: dict[str, str],
    current_year: int,
) -> dict[str, tuple[int, float]]:
    text = payload.decode("utf-8", errors="replace") if isinstance(payload, bytes) else payload
    frame = _read_weo(text)
    if frame is None or frame.empty:
        return {}
    columns = {str(column).strip(): column for column in frame.columns}
    iso_col = _find(columns, ("ISO", "ISO3", "Country Code"))
    subject_col = _find(columns, ("WEO Subject Code", "WEO Subject Code "))
    year_col = columns.get(str(current_year))
    if iso_col is None or subject_col is None or year_col is None:
        return {}
    out: dict[str, tuple[int, float]] = {}
    for _, row in frame.iterrows():
        subject = str(row[subject_col]).strip()
        if subject != WEO_SUBJECT:
            continue
        iso3 = str(row[iso_col]).strip().upper()
        iso2 = iso3_to_iso2.get(iso3)
        if iso2 is None and len(iso3) == 2:
            iso2 = iso3
        if iso2 is None:
            continue
        number = _percent(row[year_col])
        if number is None:
            continue
        out[iso2] = (current_year, number / 100.0)
    return out


def _read_weo(text: str) -> pd.DataFrame | None:
    lines = text.splitlines()
    header_at = None
    for index, line in enumerate(lines):
        if "ISO" in line and "WEO Subject Code" in line:
            header_at = index
            break
    if header_at is None:
        return None
    body = "\n".join(lines[header_at:])
    frame = pd.read_csv(io.StringIO(body), sep="\t", dtype=str, engine="python")
    frame.columns = [str(column).strip() for column in frame.columns]
    return frame


def _find(columns: dict[str, Any], names: tuple[str, ...]) -> Any:
    for name in names:
        if name in columns:
            return columns[name]
    folded = {key.casefold(): value for key, value in columns.items()}
    for name in names:
        if name.casefold() in folded:
            return folded[name.casefold()]
    return None


def _percent(value: Any) -> float | None:
    if value is None or (isinstance(value, float) and pd.isna(value)):
        return None
    text = str(value).strip().replace(",", "")
    if text == "" or text.lower() in {"n/a", "na", "--", "..."}:
        return None
    try:
        return float(text)
    except ValueError:
        return None

"""Static fallback tables shipped with the service."""

from __future__ import annotations

import io
from functools import cache
from pathlib import Path

import pandas as pd

from reality.validate import COICOP_CODES, HAZARD_KINDS, WAGE_MAJORS

_DATA = Path(__file__).resolve().parent.parent / "data"


def _text(name: str) -> str:
    return (_DATA / name).read_text(encoding="utf-8")


def _frame(name: str) -> pd.DataFrame:
    frame = pd.read_csv(io.StringIO(_text(name)), dtype=str)
    frame.columns = [str(column).strip() for column in frame.columns]
    return frame


@cache
def isco_ratios() -> dict[str, float]:
    ratios = {
        str(row["major"]).strip(): float(row["ratio"])
        for row in _frame("isco_ratios.csv").to_dict("records")
    }
    missing = [major for major in WAGE_MAJORS if major not in ratios]
    if missing:
        raise ValueError(f"isco_ratios missing {missing}")
    return ratios


@cache
def policy_rates() -> dict[str, float]:
    return {
        str(row["country"]).strip().upper(): float(row["rate"])
        for row in _frame("policy_rates.csv").to_dict("records")
    }


@cache
def coicop_defaults() -> dict[str, dict[str, float]]:
    out: dict[str, dict[str, float]] = {}
    for row in _frame("coicop_defaults.csv").to_dict("records"):
        group = str(row["group"]).strip().upper()
        shares = {code: float(row[code]) for code in COICOP_CODES}
        total = sum(shares.values())
        out[group] = {code: value / total for code, value in shares.items()}
    if "DEFAULT" not in out:
        raise ValueError("coicop_defaults missing DEFAULT")
    return out


@cache
def hazard_baseline() -> dict[str, dict[str, float]]:
    out: dict[str, dict[str, float]] = {}
    for row in _frame("hazard_baseline.csv").to_dict("records"):
        code = str(row["code"]).strip().upper()
        out[code] = {kind: float(row[kind]) for kind in HAZARD_KINDS}
    if "DEFAULT" not in out:
        raise ValueError("hazard_baseline missing DEFAULT")
    return out


def lookup_row(
    table: dict[str, dict[str, float]],
    country: str,
    region: str,
) -> tuple[dict[str, float], str]:
    if country in table:
        return table[country], country
    if region in table:
        return table[region], region
    return table["DEFAULT"], "DEFAULT"

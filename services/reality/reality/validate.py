"""Snapshot shape and sane bounds. A failed snapshot is not written."""

from __future__ import annotations

import math
from typing import Any

WAGE_MAJORS = tuple(str(index) for index in range(1, 10))
COICOP_CODES = tuple(f"{index:02d}" for index in range(1, 13))
HAZARD_KINDS = ("flood", "earthquake", "fire", "storm")
REQUIRED_FIELDS = (
    "data_year",
    "ppp_factor",
    "price_level_ratio",
    "cpi_rate",
    "wage_growth_rate",
    "gdp_pc_ppp",
    "consumption_pc_ppp_per_day",
    "policy_rate",
    "min_wage_ppp_per_hour",
    "wages_ppp_per_hour",
    "coicop_shares",
    "hazard_rates",
    "sources",
    "fallbacks",
)

_SCALAR_BOUNDS: dict[str, tuple[float, float]] = {
    "ppp_factor": (0.0, 10_000_000.0),
    "price_level_ratio": (0.02, 8.0),
    "cpi_rate": (-0.2, 5.0),
    "wage_growth_rate": (-0.5, 5.5),
    "gdp_pc_ppp": (100.0, 400_000.0),
    "consumption_pc_ppp_per_day": (0.1, 2_000.0),
    "policy_rate": (-0.05, 1.0),
    "min_wage_ppp_per_hour": (0.05, 200.0),
}


def validate_snapshot(data: dict[str, Any]) -> list[str]:
    errors: list[str] = []
    for field in REQUIRED_FIELDS:
        if field not in data:
            errors.append(f"missing {field}")
    if errors:
        return errors
    year = data["data_year"]
    if isinstance(year, bool) or not isinstance(year, int) or not 1990 <= year <= 2100:
        errors.append("data_year out of range")
    for field, (low, high) in _SCALAR_BOUNDS.items():
        value = data[field]
        if not _finite(value):
            errors.append(f"{field} not finite")
            continue
        number = float(value)
        if field == "ppp_factor":
            if not (low < number < high):
                errors.append(f"{field} out of bounds")
        elif not (low <= number <= high):
            errors.append(f"{field} out of bounds")
    wages = data["wages_ppp_per_hour"]
    if not isinstance(wages, dict):
        errors.append("wages_ppp_per_hour not an object")
    else:
        for major in WAGE_MAJORS:
            value = wages.get(major)
            if not _finite(value) or not 1.0 <= float(value) <= 500.0:
                errors.append(f"wages_ppp_per_hour.{major} out of bounds")
    shares = data["coicop_shares"]
    if not isinstance(shares, dict):
        errors.append("coicop_shares not an object")
    else:
        total = 0.0
        for code in COICOP_CODES:
            value = shares.get(code)
            if not _finite(value) or float(value) < 0:
                errors.append(f"coicop_shares.{code} invalid")
            else:
                total += float(value)
        if abs(total - 1.0) > 1e-4:
            errors.append("coicop_shares do not sum to 1")
    rates = data["hazard_rates"]
    if not isinstance(rates, dict):
        errors.append("hazard_rates not an object")
    else:
        for kind in HAZARD_KINDS:
            value = rates.get(kind)
            if not _finite(value) or not 0.0 <= float(value) <= 0.5:
                errors.append(f"hazard_rates.{kind} out of bounds")
    if not isinstance(data["sources"], dict) or not data["sources"]:
        errors.append("sources empty")
    if not isinstance(data["fallbacks"], list):
        errors.append("fallbacks not a list")
    return errors


def canon(value: Any) -> Any:
    """Stable comparison form so a second run sees unchanged jsonb."""
    if isinstance(value, bool) or value is None:
        return value
    if isinstance(value, int):
        return value
    if isinstance(value, float):
        if not math.isfinite(value):
            return None
        return round(value, 6)
    if isinstance(value, dict):
        return {str(key): canon(value[key]) for key in sorted(value)}
    if isinstance(value, list):
        return [canon(item) for item in value]
    return value


def same_data(left: dict[str, Any], right: dict[str, Any]) -> bool:
    return bool(canon(left) == canon(right))


def next_version(previous: tuple[int, dict[str, Any]] | None, data: dict[str, Any]) -> int | None:
    """Return the version to insert, or None when data is unchanged."""
    if previous is None:
        return 1
    version, old = previous
    if same_data(old, data):
        return None
    return version + 1


def _finite(value: Any) -> bool:
    if isinstance(value, bool) or not isinstance(value, int | float):
        return False
    return math.isfinite(float(value))

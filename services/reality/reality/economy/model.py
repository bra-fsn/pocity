"""Parsed bulk inputs for one economy build. Parsers fill these; build does not fetch."""

from __future__ import annotations

from dataclasses import dataclass, field


@dataclass(frozen=True)
class Country:
    iso2: str
    iso3: str
    name: str
    region: str
    income: str


Series = dict[str, list[tuple[int, float]]]
PointSeries = dict[str, tuple[int, float]]


@dataclass
class Bundle:
    countries: list[Country]
    wb: dict[str, Series] = field(default_factory=dict)
    imf_cpi: PointSeries = field(default_factory=dict)
    hourly: dict[str, dict[str, tuple[int, float]]] = field(default_factory=dict)
    hourly_scheme: dict[str, str] = field(default_factory=dict)
    monthly: Series = field(default_factory=dict)
    min_wage_monthly: PointSeries = field(default_factory=dict)
    coicop: dict[str, tuple[int, dict[str, float]]] = field(default_factory=dict)
    iso3_to_iso2: dict[str, str] = field(default_factory=dict)

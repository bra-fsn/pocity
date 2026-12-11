"""Turn a parsed bundle into contract-shaped reality snapshots."""

from __future__ import annotations

import statistics
from typing import Any

from reality.economy.ilostat import HOURLY_OCCUPATION_ID, HOURS_PER_MONTH, yoy_growth
from reality.economy.model import Bundle, Country
from reality.economy.tables import (
    coicop_defaults,
    hazard_baseline,
    isco_ratios,
    lookup_row,
    policy_rates,
)
from reality.economy.worldbank import latest, value_in_year
from reality.validate import COICOP_CODES, HAZARD_KINDS, WAGE_MAJORS

# Loose gates so a bad observation does not poison a regional median.
# Floor keeps a value that still prints above 0 at six decimals. A redenominated
# series such as Venezuela's (about 1e-11) would otherwise round to 0 and fail.
_PPP = (1e-6, 10_000_000.0)
_PLR = (0.02, 8.0)
_CPI_PCT = (-20.0, 500.0)
_GDP = (100.0, 400_000.0)
_CONS = (50.0, 500_000.0)
_LEND = (-1.0, 80.0)
_XR = (1e-6, 1e7)


def build_snapshots(
    bundle: Bundle,
    *,
    only: set[str] | None = None,
    current_year: int,
) -> list[tuple[str, dict[str, Any]]]:
    countries = [country for country in bundle.countries if only is None or country.iso2 in only]
    ppp = _obs(bundle, "PA.NUS.PPP", _PPP)
    plr, plr_derived = _price_levels(bundle)
    cpi, imf_cpi = _cpi_obs(bundle)
    gdp = _obs(bundle, "NY.GDP.PCAP.PP.CD", _GDP)
    lending = _obs(bundle, "FR.INR.LEND", _LEND)
    ppp_fill = _fill_median(ppp, bundle.countries, lambda iso, year: f"worldbank:PA.NUS.PPP:{year}")
    plr_fill = _fill_median(
        plr, bundle.countries, lambda iso, year: _plr_label(iso, year, plr_derived)
    )
    cpi_fill = _fill_median(cpi, bundle.countries, lambda iso, year: _cpi_label(iso, year, imf_cpi))
    gdp_fill = _fill_median(
        gdp, bundle.countries, lambda iso, year: f"worldbank:NY.GDP.PCAP.PP.CD:{year}"
    )
    wages, wage_meta = _wages(bundle, ppp, gdp_fill)
    policies = policy_rates()
    coicop_table = coicop_defaults()
    hazards = hazard_baseline()
    snapshots: list[tuple[str, dict[str, Any]]] = []
    for country in countries:
        data = _one(
            country,
            bundle,
            ppp_fill=ppp_fill,
            plr_fill=plr_fill,
            cpi_fill=cpi_fill,
            gdp_fill=gdp_fill,
            lending=lending,
            wages=wages,
            wage_meta=wage_meta,
            policies=policies,
            coicop_table=coicop_table,
            hazards=hazards,
            current_year=current_year,
        )
        snapshots.append((country.iso2, data))
    return snapshots


def _one(
    country: Country,
    bundle: Bundle,
    *,
    ppp_fill: dict[str, _Filled],
    plr_fill: dict[str, _Filled],
    cpi_fill: dict[str, _Filled],
    gdp_fill: dict[str, _Filled],
    lending: dict[str, tuple[int, float]],
    wages: dict[str, dict[str, float]],
    wage_meta: dict[str, tuple[str, bool]],
    policies: dict[str, float],
    coicop_table: dict[str, dict[str, float]],
    hazards: dict[str, dict[str, float]],
    current_year: int,
) -> dict[str, Any]:
    iso = country.iso2
    fallbacks: list[str] = []
    sources: dict[str, str] = {}

    def take(field: str, filled: _Filled | None) -> float:
        if filled is None:
            raise KeyError(field)
        sources[field] = filled.source
        if filled.fallback:
            fallbacks.append(field)
        return filled.value

    ppp_v = take("ppp_factor", ppp_fill.get(iso))
    plr_v = take("price_level_ratio", plr_fill.get(iso))
    cpi_v = take("cpi_rate", cpi_fill.get(iso))
    gdp_v = take("gdp_pc_ppp", gdp_fill.get(iso))

    cons_value, cons_source, cons_fb = _consumption(bundle, iso, plr_v, gdp_v)
    sources["consumption_pc_ppp_per_day"] = cons_source
    if cons_fb:
        fallbacks.append("consumption_pc_ppp_per_day")

    growth = yoy_growth(bundle.monthly.get(iso))
    if growth is None:
        wage_growth = cpi_v + 0.01
        sources["wage_growth_rate"] = "fallback:cpi_rate+0.01"
        fallbacks.append("wage_growth_rate")
    else:
        year, wage_growth = growth
        sources["wage_growth_rate"] = f"ilostat:EAR_EMTA_SEX_NB_A:yoy:{year}"

    lend = lending.get(iso)
    if lend is not None:
        year, percent = lend
        policy = percent / 100.0 - 0.03
        if -0.05 <= policy <= 1.0:
            sources["policy_rate"] = f"worldbank:FR.INR.LEND-3pp:{year}"
        else:
            lend = None
    if lend is None:
        if iso in policies:
            policy = policies[iso]
            sources["policy_rate"] = "table:policy_rates.csv"
        else:
            policy = policies.get("DEFAULT", 0.05)
            sources["policy_rate"] = "table:policy_rates.csv:DEFAULT"
            fallbacks.append("policy_rate")

    wage_map = {major: _round(wages[iso][major]) for major in WAGE_MAJORS}
    wage_source, wage_fb = wage_meta[iso]
    sources["wages_ppp_per_hour"] = wage_source
    if wage_fb:
        fallbacks.append("wages_ppp_per_hour")

    min_wage, min_source, min_fb = _min_wage(bundle, iso, ppp_fill.get(iso), wage_map)
    sources["min_wage_ppp_per_hour"] = min_source
    if min_fb:
        fallbacks.append("min_wage_ppp_per_hour")

    if iso in bundle.coicop:
        year, shares = bundle.coicop[iso]
        sources["coicop_shares"] = f"eurostat:hbs_str_t211:{year}"
    else:
        shares, key = _coicop_key(coicop_table, country)
        sources["coicop_shares"] = f"table:coicop_defaults.csv:{key}"
        if key == "DEFAULT":
            fallbacks.append("coicop_shares")
    shares = _normalize(shares)

    hazard_row, hazard_key = lookup_row(hazards, iso, country.region)
    sources["hazard_rates"] = f"table:hazard_baseline.csv:{hazard_key}"
    if hazard_key == "DEFAULT":
        fallbacks.append("hazard_rates")

    data_year = _data_year(ppp_fill.get(iso), gdp_fill.get(iso), cpi_fill.get(iso), current_year)
    return {
        "data_year": data_year,
        "ppp_factor": _round(ppp_v),
        "price_level_ratio": _round(plr_v),
        "cpi_rate": _round(cpi_v),
        "wage_growth_rate": _round(wage_growth),
        "gdp_pc_ppp": _round(gdp_v),
        "consumption_pc_ppp_per_day": _round(cons_value),
        "policy_rate": _round(policy),
        "min_wage_ppp_per_hour": _round(min_wage),
        "wages_ppp_per_hour": wage_map,
        "coicop_shares": shares,
        "hazard_rates": {kind: _round(hazard_row[kind]) for kind in HAZARD_KINDS},
        "sources": sources,
        "fallbacks": sorted(set(fallbacks)),
    }


class _Filled:
    def __init__(self, value: float, source: str, *, fallback: bool, year: int | None) -> None:
        self.value = value
        self.source = source
        self.fallback = fallback
        self.year = year


def _obs(
    bundle: Bundle, indicator: str, bounds: tuple[float, float]
) -> dict[str, tuple[int, float]]:
    low, high = bounds
    known = {country.iso2 for country in bundle.countries}
    found: dict[str, tuple[int, float]] = {}
    for iso, points in bundle.wb.get(indicator, {}).items():
        if iso not in known:
            continue
        point = _latest_between(points, low, high)
        if point is not None:
            found[iso] = point
    return found


def _price_levels(bundle: Bundle) -> tuple[dict[str, tuple[int, float]], set[str]]:
    """PA.NUS.PPPC.RF when the API still serves it, else PPP / official exchange rate.

    That ratio is the definition of the price-level indicator. World Bank currently
    returns "indicator was not found" for PA.NUS.PPPC.RF.
    """
    direct = _obs(bundle, "PA.NUS.PPPC.RF", _PLR)
    derived: set[str] = set()
    combined = dict(direct)
    ppp_series = bundle.wb.get("PA.NUS.PPP", {})
    xr_series = bundle.wb.get("PA.NUS.FCRF", {})
    known = {country.iso2 for country in bundle.countries}
    for iso in known & set(ppp_series) & set(xr_series):
        if iso in direct:
            continue
        point = _ratio_same_year(ppp_series[iso], xr_series[iso])
        if point is None:
            continue
        combined[iso] = point
        derived.add(iso)
    return combined, derived


def _ratio_same_year(
    ppp_points: list[tuple[int, float]],
    xr_points: list[tuple[int, float]],
) -> tuple[int, float] | None:
    xr_by_year = {year: value for year, value in xr_points}
    for year, ppp in reversed(ppp_points):
        xr = xr_by_year.get(year)
        if xr is None:
            continue
        ppp_ok = _PPP[0] < ppp < _PPP[1]
        xr_ok = _XR[0] < xr < _XR[1]
        if not (ppp_ok and xr_ok):
            continue
        ratio = ppp / xr
        if _PLR[0] < ratio < _PLR[1]:
            return year, ratio
    return None


def _plr_label(iso: str, year: int, derived: set[str]) -> str:
    if iso in derived:
        return f"worldbank:PA.NUS.PPP/PA.NUS.FCRF:{year}"
    return f"worldbank:PA.NUS.PPPC.RF:{year}"


def _latest_between(
    points: list[tuple[int, float]], low: float, high: float
) -> tuple[int, float] | None:
    for year, value in reversed(points):
        if low < value < high:
            return year, value
    return None


def _cpi_obs(bundle: Bundle) -> tuple[dict[str, tuple[int, float]], set[str]]:
    found: dict[str, tuple[int, float]] = {}
    imf_used: set[str] = set()
    known = {country.iso2 for country in bundle.countries}
    for iso, (year, rate) in bundle.imf_cpi.items():
        if iso not in known:
            continue
        if -0.2 <= rate <= 5.0:
            found[iso] = (year, rate)
            imf_used.add(iso)
    for iso, points in bundle.wb.get("FP.CPI.TOTL.ZG", {}).items():
        if iso not in known or iso in found:
            continue
        point = _latest_between(points, _CPI_PCT[0], _CPI_PCT[1])
        if point is None:
            continue
        year, percent = point
        found[iso] = (year, percent / 100.0)
    return found, imf_used


def _fill_median(
    observed: dict[str, tuple[int, float]],
    countries: list[Country],
    source_for: Any,
) -> dict[str, _Filled]:
    by_region: dict[str, list[float]] = {}
    by_income: dict[str, list[float]] = {}
    for country in countries:
        point = observed.get(country.iso2)
        if point is None:
            continue
        _year, value = point
        by_region.setdefault(country.region, []).append(value)
        by_income.setdefault(country.income, []).append(value)
    region_med = _median_map(by_region)
    income_med = _median_map(by_income)
    world = [value for _, value in observed.values()]
    world_med = float(statistics.median(world)) if world else None
    out: dict[str, _Filled] = {}
    for country in countries:
        point = observed.get(country.iso2)
        if point is not None:
            year, value = point
            out[country.iso2] = _Filled(
                value, source_for(country.iso2, year), fallback=False, year=year
            )
            continue
        if country.region in region_med:
            out[country.iso2] = _Filled(
                region_med[country.region],
                f"fallback:region:{country.region}",
                fallback=True,
                year=None,
            )
        elif country.income in income_med:
            out[country.iso2] = _Filled(
                income_med[country.income],
                f"fallback:income:{country.income}",
                fallback=True,
                year=None,
            )
        elif world_med is not None:
            out[country.iso2] = _Filled(world_med, "fallback:world", fallback=True, year=None)
    return out


def _cpi_label(iso: str, year: int, imf_cpi: set[str]) -> str:
    if iso in imf_cpi:
        return f"imf:WEO:PCPIPCH:{year}"
    return f"worldbank:FP.CPI.TOTL.ZG:{year}"


def _wages(
    bundle: Bundle,
    ppp_obs: dict[str, tuple[int, float]],
    gdp_fill: dict[str, _Filled],
) -> tuple[dict[str, dict[str, float]], dict[str, tuple[str, bool]]]:
    ratios = isco_ratios()
    observed: dict[str, dict[str, float]] = {}
    totals: dict[str, float] = {}
    years: dict[str, int] = {}
    for iso, majors in bundle.hourly.items():
        ppp = ppp_obs.get(iso)
        if ppp is None:
            continue
        _year, factor = ppp
        for major, (year, lcu) in majors.items():
            ppp_wage = lcu / factor
            if not 0.05 <= ppp_wage <= 2000:
                continue
            years[iso] = max(years.get(iso, year), year)
            if major == "total":
                totals[iso] = ppp_wage
            elif major in WAGE_MAJORS:
                observed.setdefault(iso, {})[major] = ppp_wage
    by_region: dict[str, dict[str, list[float]]] = {}
    by_income: dict[str, dict[str, list[float]]] = {}
    world: dict[str, list[float]] = {major: [] for major in WAGE_MAJORS}
    country_by_iso = {country.iso2: country for country in bundle.countries}
    for iso, majors in observed.items():
        country = country_by_iso.get(iso)
        if country is None:
            continue
        for major, value in majors.items():
            by_region.setdefault(country.region, {}).setdefault(major, []).append(value)
            by_income.setdefault(country.income, {}).setdefault(major, []).append(value)
            world[major].append(value)
    region_med = {region: _median_map(majors) for region, majors in by_region.items()}
    income_med = {income: _median_map(majors) for income, majors in by_income.items()}
    world_med = _median_map(world)

    result: dict[str, dict[str, float]] = {}
    meta: dict[str, tuple[str, bool]] = {}
    for country in bundle.countries:
        iso = country.iso2
        have = observed.get(iso, {})
        mean = totals.get(iso)
        if mean is None and have:
            mean = sum(have.values()) / len(have)
        wages: dict[str, float] = {}
        used_ratio = False
        if mean is not None and (have or iso in totals):
            for major in WAGE_MAJORS:
                if major in have:
                    wages[major] = have[major]
                else:
                    wages[major] = mean * ratios[major]
                    used_ratio = True
            scheme = bundle.hourly_scheme.get(iso, "isco08")
            year = years.get(iso, 0)
            source = f"ilostat:{HOURLY_OCCUPATION_ID}:{scheme}:{year}"
            if used_ratio:
                source += "+isco_ratios"
            fallback = used_ratio
        else:
            donor, label = _wage_donor(country, region_med, income_med, world_med)
            if donor is not None and label is not None:
                wages = {major: donor[major] for major in WAGE_MAJORS}
                source = label
            else:
                anchor = _gdp_anchor(gdp_fill.get(iso))
                wages = {major: anchor * ratios[major] for major in WAGE_MAJORS}
                source = "fallback:gdp_anchor+isco_ratios"
            fallback = True
        clamped = False
        for major in WAGE_MAJORS:
            raw = wages[major]
            bounded = min(500.0, max(1.0, raw))
            if bounded != raw:
                clamped = True
            wages[major] = bounded
        if clamped:
            fallback = True
            if "+clamp" not in source:
                source += "+clamp"
        result[iso] = wages
        meta[iso] = (source, fallback)
    return result, meta


def _gdp_anchor(filled: _Filled | None) -> float:
    if filled is None or filled.value <= 0:
        return 5.0
    return max(1.0, filled.value * 0.5 / 1800.0)


def _consumption(
    bundle: Bundle,
    iso: str,
    plr: float,
    gdp: float,
) -> tuple[float, str, bool]:
    cons = bundle.wb.get("NE.CON.PRVT.PC.KD", {}).get(iso)
    ppp_points = bundle.wb.get("PA.NUS.PPP", {}).get(iso)
    xr_points = bundle.wb.get("PA.NUS.FCRF", {}).get(iso)
    if cons and ppp_points and xr_points:
        years = sorted({year for year, _ in cons}, reverse=True)
        for year in years:
            consumed = value_in_year(cons, year)
            ppp = value_in_year(ppp_points, year)
            xr = value_in_year(xr_points, year)
            if consumed is None or ppp is None or xr is None:
                continue
            ppp_ok = _PPP[0] < ppp < _PPP[1]
            xr_ok = _XR[0] < xr < _XR[1]
            cons_ok = _CONS[0] < consumed < _CONS[1]
            if not (ppp_ok and xr_ok and cons_ok):
                continue
            daily = (consumed * xr / ppp) / 365.0
            if 0.1 <= daily <= 2000:
                return daily, f"worldbank:NE.CON.PRVT.PC.KD:{year}", False
    if cons and plr > 0:
        point = latest(cons)
        if point is not None and _CONS[0] < point[1] < _CONS[1]:
            daily = (point[1] / plr) / 365.0
            if 0.1 <= daily <= 2000:
                return daily, f"worldbank:NE.CON.PRVT.PC.KD/PLR:{point[0]}", False
    daily = 0.55 * gdp / 365.0
    if daily > 2000:
        daily = 2000.0
    elif daily < 0.1:
        daily = 0.1
    return daily, "fallback:0.55*gdp_pc_ppp/365", True


def _min_wage(
    bundle: Bundle,
    iso: str,
    ppp: _Filled | None,
    wages: dict[str, float],
) -> tuple[float, str, bool]:
    point = bundle.min_wage_monthly.get(iso)
    if point is not None and ppp is not None and not ppp.fallback and ppp.value > 0:
        year, monthly = point
        hourly = monthly / ppp.value / HOURS_PER_MONTH
        if 0.05 <= hourly <= 200:
            return hourly, f"ilostat:EAR_INEE_NOC_NB_A:{year}", False
    median_wage = float(statistics.median([wages[major] for major in WAGE_MAJORS]))
    hourly = max(0.05, min(200.0, 0.45 * median_wage))
    return hourly, "fallback:0.45*median_wage", True


def _median_map(groups: dict[str, list[float]]) -> dict[str, float]:
    return {
        key: float(statistics.median(values))
        for key, values in groups.items()
        if values
    }


def _wage_donor(
    country: Country,
    region_med: dict[str, dict[str, float]],
    income_med: dict[str, dict[str, float]],
    world_med: dict[str, float],
) -> tuple[dict[str, float] | None, str | None]:
    candidates: list[tuple[dict[str, float], str]] = []
    if country.region in region_med:
        candidates.append((region_med[country.region], f"fallback:region:{country.region}"))
    if country.income in income_med:
        candidates.append((income_med[country.income], f"fallback:income:{country.income}"))
    candidates.append((world_med, "fallback:world"))
    for donor, label in candidates:
        if all(major in donor for major in WAGE_MAJORS):
            return donor, label
    return None, None


def _coicop_key(
    table: dict[str, dict[str, float]], country: Country
) -> tuple[dict[str, float], str]:
    if country.region in table:
        return table[country.region], country.region
    if country.income in table:
        return table[country.income], country.income
    return table["DEFAULT"], "DEFAULT"


def _data_year(
    ppp: _Filled | None,
    gdp: _Filled | None,
    cpi: _Filled | None,
    current_year: int,
) -> int:
    for filled in (gdp, ppp, cpi):
        if filled is not None and filled.year is not None and not filled.fallback:
            return filled.year
    return current_year - 1


def _normalize(shares: dict[str, float]) -> dict[str, float]:
    total = sum(shares[code] for code in COICOP_CODES)
    scaled = {code: shares[code] / total for code in COICOP_CODES}
    rounded = {code: round(scaled[code], 6) for code in COICOP_CODES}
    drift = round(1.0 - sum(rounded.values()), 6)
    largest = max(COICOP_CODES, key=lambda code: rounded[code])
    rounded[largest] = round(rounded[largest] + drift, 6)
    return rounded


def _round(value: float) -> float:
    return round(float(value), 6)

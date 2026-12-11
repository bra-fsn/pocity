from reality.economy.build import build_snapshots
from reality.economy.ilostat import HOURS_PER_MONTH
from reality.economy.model import Bundle, Country
from reality.economy.tables import coicop_defaults, hazard_baseline, isco_ratios
from reality.validate import COICOP_CODES, WAGE_MAJORS, validate_snapshot


def _country(iso2: str, region: str, income: str) -> Country:
    return Country(iso2=iso2, iso3=iso2 + "X", name=iso2, region=region, income=income)


def _bundle() -> Bundle:
    countries = [
        _country("HU", "ECS", "HIC"),
        _country("AT", "ECS", "HIC"),
        _country("RO", "ECS", "HIC"),
        _country("ZZ", "ZZZ", "ZZZ"),
    ]
    bundle = Bundle(countries=countries)
    bundle.wb = {
        "PA.NUS.PPP": {
            "HU": [(2024, 200.0)],
            "AT": [(2024, 0.8)],
            "RO": [(2024, 100.0)],
            "ZZ": [(2024, 10.0)],
        },
        "PA.NUS.PPPC.RF": {iso: [(2024, 0.5)] for iso in ("HU", "AT", "RO", "ZZ")},
        "FP.CPI.TOTL.ZG": {
            "HU": [(2023, 9.9)],
            "RO": [(2024, 6.0)],
            "ZZ": [(2024, 5.0)],
        },
        "NY.GDP.PCAP.PP.CD": {
            "HU": [(2024, 40000.0)],
            "AT": [(2024, 36500.0)],
            "RO": [(2024, 30000.0)],
            "ZZ": [(2024, 20000.0)],
        },
        "NE.CON.PRVT.PC.KD": {"HU": [(2024, 10000.0)]},
        "PA.NUS.FCRF": {"HU": [(2024, 300.0)]},
        "FR.INR.LEND": {"HU": [(2024, 9.5)]},
    }
    bundle.imf_cpi = {"HU": (2026, 0.035)}
    bundle.hourly = {
        "HU": {major: (2022, ppp * 200.0) for major, ppp in _hu_wages().items()},
        "RO": {
            "total": (2023, 10.0 * 100.0),
            "1": (2023, 25.0 * 100.0),
            "9": (2023, 6.0 * 100.0),
        },
    }
    bundle.hourly["HU"]["total"] = (2022, 10.0 * 200.0)
    bundle.hourly_scheme = {"HU": "isco08", "RO": "isco08"}
    bundle.monthly = {"HU": [(2023, 100.0), (2024, 110.0)]}
    bundle.min_wage_monthly = {"HU": (2026, 7.0 * 200.0 * HOURS_PER_MONTH)}
    bundle.coicop = {
        "HU": (2020, {code: 1.0 / 12.0 for code in COICOP_CODES}),
    }
    return bundle


def _hu_wages() -> dict[str, float]:
    return {
        "1": 20.0,
        "2": 16.0,
        "3": 12.0,
        "4": 10.0,
        "5": 8.0,
        "6": 7.0,
        "7": 9.0,
        "8": 8.5,
        "9": 6.0,
    }


def _by_country() -> dict[str, dict[str, object]]:
    built = build_snapshots(_bundle(), current_year=2026)
    return {iso: data for iso, data in built}


def test_price_level_from_ppp_over_exchange_rate() -> None:
    bundle = _bundle()
    bundle.wb["PA.NUS.PPPC.RF"] = {}
    rows = {iso: data for iso, data in build_snapshots(bundle, current_year=2026)}
    hungary = rows["HU"]
    assert hungary["sources"]["price_level_ratio"] == "worldbank:PA.NUS.PPP/PA.NUS.FCRF:2024"
    assert abs(float(hungary["price_level_ratio"]) - (200.0 / 300.0)) < 1e-6
    assert "price_level_ratio" not in hungary["fallbacks"]
    austria = rows["AT"]
    assert "price_level_ratio" in austria["fallbacks"]
    assert austria["sources"]["price_level_ratio"] == "fallback:region:ECS"
    assert validate_snapshot(hungary) == []


def test_redenominated_ppp_uses_region_median() -> None:
    bundle = _bundle()
    bundle.wb["PA.NUS.PPP"]["HU"] = [(2011, 2.68e-11)]
    rows = {iso: data for iso, data in build_snapshots(bundle, current_year=2026)}
    hungary = rows["HU"]
    assert "ppp_factor" in hungary["fallbacks"]
    assert hungary["sources"]["ppp_factor"] == "fallback:region:ECS"
    assert hungary["ppp_factor"] == 50.4
    assert validate_snapshot(hungary) == []


def test_static_tables_are_normalised() -> None:
    ratios = isco_ratios()
    assert abs(sum(ratios[major] for major in WAGE_MAJORS) / 9.0 - 1.0) < 1e-9
    for shares in coicop_defaults().values():
        assert abs(sum(shares.values()) - 1.0) < 1e-9
    assert hazard_baseline()["HU"]["flood"] == 0.004


def test_observed_hungary_and_fallbacks() -> None:
    rows = _by_country()
    hungary = rows["HU"]
    assert hungary["data_year"] == 2024
    assert hungary["ppp_factor"] == 200.0
    assert hungary["cpi_rate"] == 0.035
    assert hungary["sources"]["cpi_rate"] == "imf:WEO:PCPIPCH:2026"
    assert hungary["gdp_pc_ppp"] == 40000.0
    expected_consumption = 10000.0 * 300.0 / 200.0 / 365.0
    assert abs(float(hungary["consumption_pc_ppp_per_day"]) - expected_consumption) < 1e-6
    assert hungary["policy_rate"] == 0.065
    assert hungary["sources"]["policy_rate"] == "worldbank:FR.INR.LEND-3pp:2024"
    assert hungary["wage_growth_rate"] == 0.1
    assert abs(float(hungary["min_wage_ppp_per_hour"]) - 7.0) < 1e-6
    assert hungary["sources"]["min_wage_ppp_per_hour"].startswith("ilostat:EAR_INEE_NOC_NB_A:")
    wages = hungary["wages_ppp_per_hour"]
    assert wages["1"] == 20.0
    assert wages["9"] == 6.0
    assert "wages_ppp_per_hour" not in hungary["fallbacks"]
    assert hungary["sources"]["coicop_shares"] == "eurostat:hbs_str_t211:2020"
    assert hungary["sources"]["hazard_rates"] == "table:hazard_baseline.csv:HU"
    assert validate_snapshot(hungary) == []

    austria = rows["AT"]
    assert "cpi_rate" in austria["fallbacks"]
    assert austria["sources"]["cpi_rate"] == "fallback:region:ECS"
    # HU (IMF 0.035) and RO (World Bank 0.06) are the ECS observations.
    assert austria["cpi_rate"] == 0.0475
    assert "consumption_pc_ppp_per_day" in austria["fallbacks"]
    assert austria["sources"]["consumption_pc_ppp_per_day"] == "fallback:0.55*gdp_pc_ppp/365"
    assert abs(float(austria["consumption_pc_ppp_per_day"]) - (0.55 * 36500.0 / 365.0)) < 1e-6
    assert austria["sources"]["coicop_shares"] == "table:coicop_defaults.csv:ECS"
    assert austria["coicop_shares"]["01"] == 0.18
    assert austria["sources"]["policy_rate"] == "table:policy_rates.csv"
    assert validate_snapshot(austria) == []

    romania = rows["RO"]
    assert romania["wages_ppp_per_hour"]["1"] == 25.0
    assert romania["wages_ppp_per_hour"]["9"] == 6.0
    assert abs(float(romania["wages_ppp_per_hour"]["2"]) - 16.2) < 1e-6
    assert "wages_ppp_per_hour" in romania["fallbacks"]
    assert romania["sources"]["wages_ppp_per_hour"].endswith("+isco_ratios")
    assert validate_snapshot(romania) == []

    missing = rows["ZZ"]
    assert "wages_ppp_per_hour" in missing["fallbacks"]
    assert missing["sources"]["wages_ppp_per_hour"].startswith("fallback:")
    assert "policy_rate" in missing["fallbacks"]
    assert "coicop_shares" in missing["fallbacks"]
    assert "hazard_rates" in missing["fallbacks"]
    assert abs(sum(float(value) for value in missing["coicop_shares"].values()) - 1.0) < 1e-6
    assert validate_snapshot(missing) == []

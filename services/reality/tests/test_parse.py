from reality.economy.eurostat import parse_hbs
from reality.economy.ilostat import parse_annual_series, parse_hourly_occupation, yoy_growth
from reality.economy.imf import parse_weo_cpi
from reality.economy.worldbank import latest, parse_countries, parse_indicator
from tests.conftest import read_bytes

ISO3 = {"HUN": "HU", "ROU": "RO"}


def test_world_bank_countries_skip_aggregates() -> None:
    countries = parse_countries(read_bytes("worldbank_countries.json"))
    assert [country.iso2 for country in countries] == ["HU", "NG"]
    hungary = countries[0]
    assert hungary.region == "ECS"
    assert hungary.income == "HIC"
    assert hungary.iso3 == "HUN"


def test_world_bank_indicator_latest_non_null() -> None:
    series, iso3 = parse_indicator(read_bytes("worldbank_indicator.json"))
    assert iso3["HUN"] == "HU"
    assert "WLD" not in series
    assert latest(series["HU"]) == (2023, 180.5)


def test_ilostat_hourly_keeps_total_sex_and_isco08() -> None:
    hourly, scheme = parse_hourly_occupation(read_bytes("ilo_hourly.csv"), ISO3)
    assert scheme["HU"] == "isco08"
    assert hourly["HU"]["1"] == (2022, 2000.0)
    assert hourly["HU"]["total"] == (2022, 1500.0)
    assert "2" not in hourly["HU"]
    assert hourly["RO"]["5"] == (2020, 80.0)


def test_ilostat_wage_growth_is_year_over_year() -> None:
    monthly = parse_annual_series(read_bytes("ilo_monthly.csv"), ISO3)
    year, growth = yoy_growth(monthly["HU"]) or (None, None)
    assert year == 2024
    assert growth is not None
    assert abs(growth - 0.1) < 1e-9


def test_imf_weo_current_year_inflation() -> None:
    rates = parse_weo_cpi(read_bytes("weo.tsv"), ISO3, 2026)
    assert rates["HU"] == (2026, 0.042)


def test_eurostat_hbs_per_mille_eu_only() -> None:
    shares = parse_hbs(read_bytes("hbs.tsv"))
    assert set(shares) == {"HU", "GR"}
    year, hungary = shares["HU"]
    assert year == 2020
    assert abs(sum(hungary.values()) - 1.0) < 1e-9
    assert abs(hungary["01"] - 1.0 / 12.0) < 1e-9

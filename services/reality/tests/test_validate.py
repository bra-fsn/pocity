from reality.economy.build import build_snapshots
from reality.validate import next_version, validate_snapshot
from tests.test_fallbacks import _bundle


def _hungary() -> dict[str, object]:
    built = dict(build_snapshots(_bundle(), current_year=2026))
    return built["HU"]


def test_rejects_wage_below_one_and_missing_field() -> None:
    good = _hungary()
    assert validate_snapshot(good) == []
    low = dict(good)
    low["wages_ppp_per_hour"] = dict(good["wages_ppp_per_hour"])
    low["wages_ppp_per_hour"]["1"] = 0.4
    assert any("wages_ppp_per_hour.1" in error for error in validate_snapshot(low))
    missing = dict(good)
    del missing["gdp_pc_ppp"]
    assert "missing gdp_pc_ppp" in validate_snapshot(missing)


def test_rejects_non_finite_and_bad_share_sum() -> None:
    good = _hungary()
    broken = dict(good)
    broken["cpi_rate"] = float("nan")
    assert any("cpi_rate" in error for error in validate_snapshot(broken))
    shares = dict(good)
    shares["coicop_shares"] = dict(good["coicop_shares"])
    shares["coicop_shares"]["01"] = 0.9
    assert any("coicop_shares" in error for error in validate_snapshot(shares))


def test_no_new_version_when_data_is_unchanged() -> None:
    data = _hungary()
    reordered = {key: data[key] for key in reversed(list(data))}
    assert next_version((4, reordered), data) is None
    changed = dict(data)
    changed["policy_rate"] = 0.07
    assert next_version((4, data), changed) == 5
    assert next_version(None, data) == 1

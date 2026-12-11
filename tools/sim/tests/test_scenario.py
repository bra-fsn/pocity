from sim.pacing import choice_budget, mutation_capacity, wall_seconds
from sim.scenario import load_scenario


def test_budapest_counts() -> None:
    scenario = load_scenario("budapest-200")
    counts = scenario.counts()
    assert sum(counts.values()) == 200
    assert counts == {
        "drifter": 40,
        "renter": 60,
        "landlord": 24,
        "shopkeeper": 32,
        "flipper": 16,
        "politician": 12,
        "absent": 16,
    }


def test_fixture_counts() -> None:
    scenario = load_scenario("budapest-fixture")
    counts = scenario.counts()
    assert sum(counts.values()) == 14
    assert set(counts.values()) == {2}


def test_acceptance_window_fits_the_rate_limit() -> None:
    scenario = load_scenario("budapest-200")
    window = wall_seconds(scenario.days, scenario.tick_acceleration)
    assert window == 1440
    capacity = mutation_capacity(
        scenario.days,
        scenario.tick_acceleration,
        scenario.rates.mutate_per_s,
        scenario.rates.mutate_burst,
    )
    budget = choice_budget(
        scenario.bots,
        scenario.days,
        scenario.tick_acceleration,
        scenario.rates.mutate_per_s,
        scenario.rates.mutate_burst,
    )
    assert budget > 0
    assert budget < capacity
    assert window < 30 * 60

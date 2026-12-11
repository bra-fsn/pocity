from sim.checks import evaluate, gini
from sim.records import BotSeries, Daily
from sim.tuning import suggestions


def test_gini_equal_and_concentrated() -> None:
    assert gini([1, 1, 1, 1]) == 0
    assert abs(gini([0, 0, 0, 100]) - 0.75) < 1e-9


def _bot(archetype: str, balance: list[int], housing: list[str], profit: int = 0) -> BotSeries:
    wealth = list(balance)
    return BotSeries(
        bot_id=archetype,
        archetype=archetype,
        profession="clerk",
        balance=balance,
        wealth=wealth,
        housing=housing,
        profit=[profit] * len(balance),
        business_ids=[""] * len(balance),
    )


def test_supply_fail_and_renter_pass() -> None:
    dates = [f"2026-03-{day:02d}" for day in range(2, 32)]
    supply = [100_000] + [100_000 + index * 10_000 for index in range(1, 30)]
    renters = _bot(
        "renter", [100_000] + [100_000 + index * 5_000 for index in range(1, 30)], ["renter"] * 30
    )
    keepers = _bot("shopkeeper", [100_000] * 30, ["renter"] * 30, profit=0)
    daily = Daily(
        dates=dates,
        supply_centi=supply,
        supply_source="metrics",
        bots=[renters, keepers],
        npc_share={"cafe": [1.0] * 30},
    )
    checks = {
        item.id: item
        for item in evaluate(daily, max_supply_drift=0.03, max_npc_drop=0.05, fire_sale_days=90)
    }
    assert checks["supply_drift"].status == "FAIL"
    assert checks["renter_net"].status == "PASS"
    assert checks["shopkeeper_profit"].status == "FAIL"
    hints = suggestions(list(checks.values()))
    assert any("professions.seniority.junior.mult" in line for line in hints)


def test_dominance_and_bankruptcy() -> None:
    dates = ["2026-03-02"]
    rich = _bot("landlord", [1_000_000], ["owner"])
    poor = _bot("drifter", [1_000], ["homeless"])
    daily = Daily(
        dates=dates,
        supply_centi=[1],
        supply_source="metrics",
        bots=[rich, poor],
        notices=[
            {
                "action": "notice",
                "game_time": "2026-01-01T00:00:00Z",
                "detail": {"kind": "bankrupt", "plot_id": "w1"},
            }
        ],
    )
    from datetime import UTC, datetime

    checks = {
        item.id: item
        for item in evaluate(
            daily,
            max_supply_drift=0.03,
            max_npc_drop=0.05,
            fire_sale_days=90,
            run_end=datetime(2026, 6, 1, tzinfo=UTC),
        )
    }
    assert checks["archetype_wealth"].status == "FAIL"
    assert checks["bankruptcy_resolution"].status == "FAIL"
    assert checks["bankruptcy_resolution"].value == 1

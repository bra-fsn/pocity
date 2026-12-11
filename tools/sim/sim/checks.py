"""Viability checks. Pure functions of the daily frame, so a rerun matches."""

from __future__ import annotations

from dataclasses import dataclass, field
from datetime import datetime, timedelta

from sim.records import Daily
from sim.timeutil import parse_time


@dataclass
class Check:
    id: str
    title: str
    status: str
    value: float
    limit: float | None
    detail: str
    direction: str = ""
    extra: dict[str, float] = field(default_factory=dict)


def _median(values: list[float]) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    mid = len(ordered) // 2
    if len(ordered) % 2:
        return float(ordered[mid])
    return (ordered[mid - 1] + ordered[mid]) / 2


def gini(values: list[float]) -> float:
    xs = sorted(value for value in values if value >= 0)
    count = len(xs)
    total = sum(xs)
    if count == 0 or total == 0:
        return 0.0
    weighted = sum((index + 1) * value for index, value in enumerate(xs))
    return (2 * weighted) / (count * total) - (count + 1) / count


def evaluate(
    daily: Daily,
    *,
    max_supply_drift: float,
    max_npc_drop: float,
    fire_sale_days: int,
    run_end: datetime | None = None,
) -> list[Check]:
    return [
        _supply(daily, max_supply_drift),
        _renters(daily),
        _shopkeepers(daily),
        _dominance(daily),
        _bankruptcy(daily, fire_sale_days, run_end),
        _npc(daily, max_npc_drop),
    ]


def _supply(daily: Daily, limit: float) -> Check:
    title = "Supply drift stays inside sim_bounds"
    if len(daily.supply_centi) < 2:
        return Check("supply_drift", title, "WARN", 0.0, limit, "fewer than 2 days")
    worst = 0.0
    worst_signed = 0.0
    for prev, cur in zip(daily.supply_centi, daily.supply_centi[1:], strict=False):
        if prev <= 0:
            continue
        signed = (cur - prev) / prev
        worst = max(worst, abs(signed))
        if abs(signed) >= abs(worst_signed):
            worst_signed = signed
    detail = f"max |daily change| {worst:.4f}; source {daily.supply_source}"
    direction = "inflate" if worst_signed > 0 else "deflate"
    if worst > limit:
        return Check("supply_drift", title, "FAIL", worst, limit, detail, direction)
    if daily.supply_source != "metrics":
        return Check(
            "supply_drift",
            title,
            "WARN",
            worst,
            limit,
            detail + "; coin supply was not on /metrics, wallets were summed",
            direction,
        )
    return Check("supply_drift", title, "PASS", worst, limit, detail, direction)


def _renters(daily: Daily) -> Check:
    title = "Median renter is net-positive after 14 days"
    if len(daily.dates) < 15:
        return Check(
            "renter_net",
            title,
            "WARN",
            0.0,
            0.0,
            f"run has {len(daily.dates)} days, need 15 observations",
        )
    deltas: list[float] = []
    for bot in daily.bots:
        if bot.archetype != "renter":
            continue
        if bot.housing[14] != "renter":
            continue
        deltas.append((bot.balance[14] - bot.balance[0]) / 100)
    if not deltas:
        return Check("renter_net", title, "WARN", 0.0, 0.0, "no renter still renting on day 14")
    med = _median(deltas)
    status = "PASS" if med > 0 else "FAIL"
    return Check("renter_net", title, status, med, 0.0, f"median balance change {med:.1f} coins")


def _shopkeepers(daily: Daily) -> Check:
    title = "At least half of shopkeepers are profitable at day 30"
    shop = [bot for bot in daily.bots if bot.archetype == "shopkeeper"]
    if not shop:
        return Check("shopkeeper_profit", title, "WARN", 0.0, 0.5, "no shopkeepers")
    if len(daily.dates) < 30:
        index = len(daily.dates) - 1
        fraction = _profit_fraction(shop, index)
        return Check(
            "shopkeeper_profit",
            title,
            "WARN",
            fraction,
            0.5,
            f"run ended on day index {index}, before day 30; fraction so far {fraction:.2f}",
        )
    fraction = _profit_fraction(shop, 29)
    status = "PASS" if fraction >= 0.5 else "FAIL"
    return Check(
        "shopkeeper_profit",
        title,
        status,
        fraction,
        0.5,
        f"{fraction:.0%} of shopkeepers have cumulative profit above zero",
    )


def _profit_fraction(shop: list, index: int) -> float:
    if not shop:
        return 0.0
    good = sum(1 for bot in shop if bot.profit[index] > 0)
    return good / len(shop)


def _dominance(daily: Daily) -> Check:
    title = "No archetype's median wealth is more than 5× the poorest"
    if not daily.dates:
        return Check("archetype_wealth", title, "WARN", 0.0, 5.0, "no snapshots")
    index = len(daily.dates) - 1
    groups: dict[str, list[float]] = {}
    for bot in daily.bots:
        if bot.archetype == "absent":
            continue
        groups.setdefault(bot.archetype, []).append(bot.wealth[index] / 100)
    medians = {name: _median(values) for name, values in groups.items() if values}
    if len(medians) < 2:
        return Check(
            "archetype_wealth", title, "WARN", 0.0, 5.0, "need two archetypes besides absent"
        )
    bottom = min(medians, key=lambda name: (medians[name], name))
    top = max(medians, key=lambda name: (medians[name], name))
    low = medians[bottom]
    high = medians[top]
    ratio = high / low if low > 0 else float("inf")
    detail = f"{top} median {high:.0f} coins, {bottom} median {low:.0f} coins"
    if ratio > 5:
        return Check("archetype_wealth", title, "FAIL", ratio, 5.0, detail, top)
    return Check("archetype_wealth", title, "PASS", ratio, 5.0, detail, top)


def _bankruptcy(daily: Daily, fire_sale_days: int, run_end: datetime | None) -> Check:
    title = "Bankruptcies reach an auction or a demolition inside the timeline"
    cases: dict[str, datetime] = {}
    resolved: set[str] = set()
    resolve_kinds = {"auction_won", "fire_sale_sold", "demolished"}
    for notice in daily.notices:
        detail = notice.get("detail") or {}
        if not isinstance(detail, dict):
            continue
        kind = str(detail.get("kind") or "")
        plot_id = str(detail.get("plot_id") or "")
        if not plot_id or not notice.get("game_time"):
            continue
        moment = parse_time(str(notice["game_time"]))
        if kind == "bankrupt":
            cases.setdefault(plot_id, moment)
        elif kind in resolve_kinds:
            resolved.add(plot_id)
    end = run_end
    if end is None and daily.dates:
        end = parse_time(daily.dates[-1] + "T00:00:00Z") + timedelta(days=1)
    overdue = 0
    in_progress = 0
    done = 0
    window = timedelta(days=fire_sale_days)
    for plot_id, started in cases.items():
        if plot_id in resolved:
            done += 1
            continue
        if end is not None and end - started > window:
            overdue += 1
        else:
            in_progress += 1
    detail = f"resolved {done}, in progress {in_progress}, overdue {overdue}"
    status = "FAIL" if overdue else "PASS"
    return Check("bankruptcy_resolution", title, status, float(overdue), 0.0, detail)


def _npc(daily: Daily, limit: float) -> Check:
    title = "NPC share drop stays inside sim_bounds"
    if not daily.npc_share:
        return Check("npc_share_drop", title, "WARN", 0.0, limit, "no per-category NPC share")
    worst = 0.0
    worst_cat = ""
    for category, series in daily.npc_share.items():
        for prev, cur in zip(series, series[1:], strict=False):
            drop = prev - cur
            if drop > worst:
                worst = drop
                worst_cat = category
    if worst_cat:
        detail = f"max drop {worst:.4f} in {worst_cat}"
    else:
        detail = f"max drop {worst:.4f}; share was flat across {len(daily.dates)} days"
    if daily.npc_share_estimated:
        detail += "; estimated from player openings (CityMetrics has no per-category share)"
    if worst > limit:
        return Check("npc_share_drop", title, "FAIL", worst, limit, detail)
    if daily.npc_share_estimated:
        return Check("npc_share_drop", title, "WARN", worst, limit, detail)
    return Check("npc_share_drop", title, "PASS", worst, limit, detail)

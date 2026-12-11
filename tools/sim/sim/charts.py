"""Matplotlib charts embedded in the viability report."""

from __future__ import annotations

import os
from pathlib import Path

from sim.checks import gini
from sim.records import BotSeries, Daily

os.environ.setdefault("MPLCONFIGDIR", "/tmp/terrastead-t23/mpl")
Path(os.environ["MPLCONFIGDIR"]).mkdir(parents=True, exist_ok=True)

import matplotlib  # noqa: E402

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402

CHARTS: tuple[str, ...] = (
    "supply_per_player",
    "gini",
    "housing_mobility",
    "business_survival",
    "npc_share",
    "time_to_first_home",
    "bankruptcy_funnel",
)


def render_all(daily: Daily, directory: Path) -> list[Path]:
    directory.mkdir(parents=True, exist_ok=True)
    writers = {
        "supply_per_player": _supply,
        "gini": _gini,
        "housing_mobility": _housing,
        "business_survival": _survival,
        "npc_share": _npc,
        "time_to_first_home": _home,
        "bankruptcy_funnel": _funnel,
    }
    paths: list[Path] = []
    for name in CHARTS:
        path = directory / f"{name}.png"
        writers[name](daily, path)
        paths.append(path)
    return paths


def _finish(fig: plt.Figure, path: Path) -> None:
    fig.tight_layout()
    fig.savefig(path)
    plt.close(fig)


def _axes(title: str, xlabel: str, ylabel: str) -> tuple[plt.Figure, plt.Axes]:
    fig, ax = plt.subplots(figsize=(8.2, 4.2), dpi=110)
    ax.set_title(title)
    ax.set_xlabel(xlabel)
    ax.set_ylabel(ylabel)
    ax.grid(True, alpha=0.3)
    return fig, ax


def _xs(daily: Daily) -> list[int]:
    return list(range(len(daily.dates)))


def _supply(daily: Daily, path: Path) -> None:
    fig, ax = _axes("Coin supply per player", "Day", "Coins")
    xs = _xs(daily)
    if xs and daily.bots:
        per = []
        for index in xs:
            players = max(1, len(daily.bots))
            per.append(daily.supply_centi[index] / 100 / players)
        ax.plot(xs, per, color="#1f4e79", linewidth=1.8)
    else:
        ax.text(0.5, 0.5, "no supply series", ha="center", transform=ax.transAxes)
    _finish(fig, path)


def _gini(daily: Daily, path: Path) -> None:
    fig, ax = _axes("Wealth Gini", "Day", "Gini")
    xs = _xs(daily)
    if xs and daily.bots:
        series = []
        for index in xs:
            series.append(gini([bot.wealth[index] for bot in daily.bots]))
        ax.plot(xs, series, color="#9a3412", linewidth=1.8)
        ax.set_ylim(0, 1)
    else:
        ax.text(0.5, 0.5, "no wealth series", ha="center", transform=ax.transAxes)
    _finish(fig, path)


def _housing(daily: Daily, path: Path) -> None:
    fig, axes = plt.subplots(1, 2, figsize=(9.4, 4.2), dpi=110)
    xs = _xs(daily)
    kinds = ("homeless", "renter", "owner")
    colors = {"homeless": "#78716c", "renter": "#0369a1", "owner": "#15803d"}
    stacks = {kind: [] for kind in kinds}
    for index in xs:
        counts = {kind: 0 for kind in kinds}
        for bot in daily.bots:
            housing = bot.housing[index] if bot.housing[index] in counts else "homeless"
            counts[housing] += 1
        for kind in kinds:
            stacks[kind].append(counts[kind])
    if xs:
        axes[0].stackplot(
            xs, [stacks[kind] for kind in kinds], labels=kinds, colors=[colors[k] for k in kinds]
        )
        axes[0].legend(loc="upper left", fontsize=8)
    axes[0].set_title("Housing mix")
    axes[0].set_xlabel("Day")
    axes[0].set_ylabel("Bots")
    transitions: dict[str, int] = {}
    for bot in daily.bots:
        for prev, nxt in zip(bot.housing, bot.housing[1:], strict=False):
            if prev != nxt:
                transitions[f"{prev}→{nxt}"] = transitions.get(f"{prev}→{nxt}", 0) + 1
    if transitions:
        labels = sorted(transitions)
        axes[1].barh(labels, [transitions[label] for label in labels], color="#0f766e")
    else:
        axes[1].text(0.5, 0.5, "no moves", ha="center", transform=axes[1].transAxes)
    axes[1].set_title("Housing moves")
    axes[1].set_xlabel("Bots")
    _finish(fig, path)


def _survival(daily: Daily, path: Path) -> None:
    fig, ax = _axes("Business survival", "Days since opening", "Still open")
    lives = _lifetimes(daily)
    if not lives:
        ax.text(0.5, 0.5, "no businesses opened", ha="center", transform=ax.transAxes)
        _finish(fig, path)
        return
    horizon = max(life for life, _dead in lives)
    ages = list(range(horizon + 1))
    alive = []
    for age in ages:
        # Still open at `life` days counts as alive through that age.
        # A closure on day `life` counts as alive strictly before that age.
        count = sum(
            1 for life, dead in lives if (not dead and life >= age) or (dead and life > age)
        )
        alive.append(count / len(lives))
    ax.step(ages, alive, where="post", color="#6d28d9", linewidth=1.8)
    ax.set_ylim(0, 1.05)
    _finish(fig, path)


def _lifetimes(daily: Daily) -> list[tuple[int, bool]]:
    """(days observed, closed?). Closed businesses contribute a death age."""
    if not daily.dates:
        return []
    opened_on: dict[str, int] = {}
    for event in daily.opened:
        detail = event.get("detail") or {}
        business_id = str(detail.get("business_id") or "")
        if not business_id:
            continue
        opened_on[business_id] = _event_day(daily, str(event.get("game_time") or ""))
    closed_on: dict[str, int] = {}
    for event in daily.closed:
        detail = event.get("detail") or {}
        business_id = str(detail.get("business_id") or "")
        if business_id:
            closed_on[business_id] = _event_day(daily, str(event.get("game_time") or ""))
    last = len(daily.dates) - 1
    lives: list[tuple[int, bool]] = []
    seen: set[str] = set()
    for business_id, start in opened_on.items():
        seen.add(business_id)
        if business_id in closed_on:
            lives.append((max(0, closed_on[business_id] - start), True))
        else:
            lives.append((max(0, last - start), False))
    if lives:
        return lives
    # Fall back to business ids carried on the daily rows.
    for bot in daily.bots:
        ids = bot.business_ids
        if not any(ids):
            continue
        start = next((index for index, value in enumerate(ids) if value), last)
        end = last
        for index in range(start, len(ids)):
            if not ids[index]:
                end = index
                break
        lives.append((max(0, end - start), end != last or not ids[last]))
    return lives


def _event_day(daily: Daily, game_time: str) -> int:
    if not game_time or not daily.dates:
        return 0
    day = game_time[:10]
    if day in daily.dates:
        return daily.dates.index(day)
    return 0


def _npc(daily: Daily, path: Path) -> None:
    fig, ax = _axes("NPC share by category", "Day", "NPC share")
    xs = _xs(daily)
    if not daily.npc_share:
        ax.text(0.5, 0.5, "no category series", ha="center", transform=ax.transAxes)
    else:
        for category, series in sorted(daily.npc_share.items()):
            ax.plot(xs, series, linewidth=1.2, label=category)
        ax.set_ylim(0, 1.05)
        ax.legend(loc="center left", bbox_to_anchor=(1.01, 0.5), fontsize=7)
    _finish(fig, path)


def _home(daily: Daily, path: Path) -> None:
    fig, ax = _axes("Time to first home", "Archetype", "Median days")
    archetypes = sorted({bot.archetype for bot in daily.bots})
    labels: list[str] = []
    heights: list[float] = []
    censored_total = 0
    for archetype in archetypes:
        samples: list[int] = []
        for bot in daily.bots:
            if bot.archetype != archetype:
                continue
            day = _first_home(bot)
            if day is None:
                censored_total += 1
            else:
                samples.append(day)
        labels.append(archetype)
        if samples:
            samples.sort()
            heights.append(float(samples[len(samples) // 2]))
        else:
            heights.append(0.0)
    if labels:
        ax.bar(labels, heights, color="#b45309")
        ax.tick_params(axis="x", rotation=30)
        ax.set_xlabel(f"Still homeless at the end: {censored_total}")
    else:
        ax.text(0.5, 0.5, "no bots", ha="center", transform=ax.transAxes)
    _finish(fig, path)


def _first_home(bot: BotSeries) -> int | None:
    for index, housing in enumerate(bot.housing):
        if housing != "homeless":
            return index
    return None


def _funnel(daily: Daily, path: Path) -> None:
    fig, ax = _axes("Bankruptcy funnel", "Plots", "")
    stages = ("tax_arrears", "bankrupt", "auction_won", "fire_sale_sold", "demolished")
    counts = {stage: set() for stage in stages}
    for notice in daily.notices:
        detail = notice.get("detail") or {}
        if not isinstance(detail, dict):
            continue
        kind = str(detail.get("kind") or "")
        plot_id = str(detail.get("plot_id") or "")
        if kind in counts and plot_id:
            counts[kind].add(plot_id)
    labels = ["arrears", "bankrupt", "auction settled", "fire sale", "demolished"]
    values = [len(counts[stage]) for stage in stages]
    ax.barh(labels[::-1], values[::-1], color="#9f1239")
    if sum(values) == 0:
        ax.text(0.5, 0.08, "none observed", ha="center", transform=ax.transAxes)
    _finish(fig, path)

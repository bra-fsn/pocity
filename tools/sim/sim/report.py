"""Write report.md from a finished run directory."""

from __future__ import annotations

import base64
import json
from pathlib import Path

from sim.charts import CHARTS, render_all
from sim.checks import Check, evaluate
from sim.records import frame_from, load_events, load_rows
from sim.timeutil import parse_time
from sim.tuning import suggestions

TITLES = {
    "supply_per_player": "Coin supply per player",
    "gini": "Wealth distribution (Gini)",
    "housing_mobility": "Housing mobility",
    "business_survival": "Business survival",
    "npc_share": "NPC share by category",
    "time_to_first_home": "Time to first home",
    "bankruptcy_funnel": "Bankruptcy funnel",
}


def write_report(out_dir: Path) -> list[Check]:
    run = json.loads((out_dir / "run.json").read_text(encoding="utf-8"))
    rows = load_rows(out_dir / "snapshots.csv")
    events = load_events(out_dir / "events.jsonl")
    daily = frame_from(rows, events, str(run["tz"]))
    end_raw = run.get("end")
    end = parse_time(end_raw) if isinstance(end_raw, str) and end_raw else None
    checks = evaluate(
        daily,
        max_supply_drift=float(run["bounds"]["max_supply_drift_per_day"]),
        max_npc_drop=float(run["bounds"]["max_npc_share_drop_per_day"]),
        fire_sale_days=int(run.get("fire_sale_days", 90)),
        run_end=end,
    )
    chart_dir = out_dir / "charts"
    render_all(daily, chart_dir)
    lines = _markdown(run, checks, chart_dir)
    (out_dir / "report.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    (out_dir / "checks.json").write_text(
        json.dumps([check.__dict__ for check in checks], indent=2) + "\n",
        encoding="utf-8",
    )
    return checks


def _markdown(run: dict, checks: list[Check], chart_dir: Path) -> list[str]:
    lines = [
        "# Viability report",
        "",
        f"- Scenario: `{run.get('scenario')}`",
        f"- Mode: `{run.get('mode')}`",
        f"- City: {run.get('city_name')} ({run.get('city_id')})",
        f"- Seed: {run.get('seed')}",
        f"- Days: {run.get('days')}",
        f"- Tick acceleration: {run.get('tick_acceleration')}",
        f"- Config version: {run.get('config_version')}",
        f"- Bots: {run.get('bots')}",
        "",
        "Checks are a pure function of `snapshots.csv`, `events.jsonl` and the",
        "bounds recorded in `run.json`. `python -m sim --report-only --out <run>`",
        "reprints them.",
        "",
        "## Charts",
        "",
    ]
    for name in CHARTS:
        path = chart_dir / f"{name}.png"
        lines.append(f"### {TITLES[name]}")
        lines.append("")
        lines.append(f"File: `charts/{name}.png`")
        lines.append("")
        if path.is_file():
            encoded = base64.b64encode(path.read_bytes()).decode("ascii")
            lines.append(f'<img alt="{TITLES[name]}" src="data:image/png;base64,{encoded}" />')
        lines.append("")
    lines.extend(
        [
            "## Health checks",
            "",
            "| Check | Status | Value | Limit | Detail |",
            "|---|---|---:|---:|---|",
        ]
    )
    for check in checks:
        limit = "" if check.limit is None else f"{check.limit:.4g}"
        detail = check.detail.replace("|", "/")
        lines.append(f"| {check.id} | {check.status} | {check.value:.4g} | {limit} | {detail} |")
    lines.append("")
    lines.extend(["## Tuning suggestions", ""])
    hints = suggestions(checks)
    if not hints:
        lines.append("No tuning suggestions. Every check passed.")
    else:
        lines.extend(hints)
    lines.append("")
    pacing = run.get("pacing") or {}
    lines.extend(
        [
            "## Pacing",
            "",
            f"- Mutations sent: {pacing.get('mutate', 0)}",
            f"- Reads sent: {pacing.get('read', 0)}",
            f"- Choice mutations budgeted: {pacing.get('choice_budget', 0)}",
            f"- Choice mutations used: {pacing.get('choices_used', 0)}",
            f"- Estimated wall time at the mutate rate: {pacing.get('estimated_wall_s', 0):.0f} s",
            f"- Accelerated window: {pacing.get('window_s', 0):.0f} s",
            "",
            "Daily choices are spread through the rate-limit budget. Onboarding,",
            "housing, business and civic actions are not dropped to make the",
            "window. At 1800× a game hour is two real seconds, so the client",
            "cannot give every bot two choices on every local day without",
            "breaking `features.rate_limits`.",
            "",
            "## Definitions",
            "",
            "- Coin supply drift is the largest absolute day-to-day change after",
            "  the first positive observation, divided by the previous day's supply.",
            "  The one-time starter grant is inside day 0; the first wage day is",
            "  included. The preferred source is `terra_coin_supply_centi` on",
            "  `/metrics`. A wallet sum is marked WARN when it is inside the bound.",
            "- A renter is net-positive when the median wallet change from day 0",
            "  to day 14, among bots still renting, is above zero. Values are coins.",
            "- A shopkeeper is profitable when cumulative business profit at day",
            "  index 29 is above zero. Shorter runs are WARN.",
            "- Wealth is wallet + escrow + deposit + equity − mortgage. Absent",
            "  bots are excluded. The ratio is the highest archetype median over",
            "  the lowest.",
            "- A bankruptcy is overdue when `economy.auction.fire_sale_days` pass",
            "  after the `bankrupt` notice without `auction_won`, `fire_sale_sold`",
            "  or `demolished`. Cases still inside that window are in progress.",
            "- NPC share is the fixture or snapshot series when CityMetrics carries",
            "  `npc_share_by_category`. Otherwise it is estimated as",
            "  `baseline / (baseline + player businesses)` with baseline 200, and",
            "  the check is WARN unless the estimate itself breaks the bound.",
            "- The politician treats treasury as `treasury_centi` when the city",
            "  payload has it, and otherwise as 30 days of `taxes_collected`.",
            "",
        ]
    )
    if run.get("mode") == "fixture":
        lines.extend(
            [
                "Fixture notes: prices are scaled so a bot can transact inside a",
                "month, wages are flat, and candidates are seated when voting",
                "closes so a proposal can be attempted inside 30 days. The live",
                "run uses API quotes and the real election calendar.",
                "",
            ]
        )
    return lines

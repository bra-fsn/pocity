"""Run a scenario and write events, snapshots and the viability report."""

from __future__ import annotations

import argparse
import asyncio
import contextlib
import json
import os
import sys
import traceback
from datetime import UTC, datetime, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

from sim import log
from sim.api import TerraClient, parse_supply
from sim.clock import AccelMismatch, LiveClock, check_acceleration
from sim.fixture import Fixture
from sim.pacing import choice_budget, mutation_capacity, wall_seconds
from sim.policies import (
    Ctx,
    apply_me,
    apply_public_config,
    build_bots,
    ingest_notices,
    parse_names,
    perform,
    plan_events,
)
from sim.records import EventLog, SnapshotWriter, pack_share
from sim.report import write_report
from sim.scenario import ROOT, Scenario, load_scenario
from sim.timeutil import iso_z
from sim.vocab import CATEGORIES, NPC_BASELINE_PER_CATEGORY

FIXTURE_DATE = (2026, 3, 2)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="sim", description="Terrastead bot simulator")
    parser.add_argument("--scenario", help="scenario name or path, for example budapest-200")
    parser.add_argument("--days", type=int, help="override the scenario length")
    parser.add_argument("--seed", type=int, help="override the scenario seed")
    parser.add_argument(
        "--out", type=Path, help="run directory (default SIM_OUT/<scenario>-<time>)"
    )
    parser.add_argument("--fixture", action="store_true", help="play against the in-process API")
    parser.add_argument(
        "--report-only", action="store_true", help="rebuild report.md from a finished run"
    )
    parser.add_argument("--api-base", default=os.environ.get("API_BASE"))
    parser.add_argument("--mailpit-url", default=os.environ.get("MAILPIT_URL"))
    parser.add_argument("--world-base", default=os.environ.get("WORLD_BASE"))
    parser.add_argument("--metrics-url", default=os.environ.get("METRICS_URL"))
    args = parser.parse_args(argv)
    try:
        return asyncio.run(_amain(args))
    except AccelMismatch as exc:
        log.error(str(exc))
        print(str(exc), file=sys.stderr)
        return 2
    except FileNotFoundError as exc:
        print(f"scenario not found: {exc}", file=sys.stderr)
        return 2
    except ValueError as exc:
        print(f"invalid scenario: {exc}", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        return 1


async def _amain(args: argparse.Namespace) -> int:
    if args.report_only:
        out = _run_dir(args, None)
        if not (out / "run.json").is_file():
            print(f"no run.json in {out}", file=sys.stderr)
            return 2
        checks = write_report(out)
        _print_checks(checks)
        return 0
    if not args.scenario:
        print(
            "pass --scenario. make sim reads SIM_ARGS, not args:\n"
            "  make sim SIM_ARGS='--scenario budapest-200 --days 30'",
            file=sys.stderr,
        )
        return 2
    scenario = load_scenario(args.scenario)
    if args.days is not None:
        scenario.days = args.days
    if args.seed is not None:
        scenario.seed = args.seed
    if scenario.days < 1 or scenario.bots < 1:
        print("days and bots must be positive", file=sys.stderr)
        return 2
    out = _run_dir(args, scenario)
    out.mkdir(parents=True, exist_ok=True)
    fixture: Fixture | None = None
    client: TerraClient | None = None
    try:
        tz = ZoneInfo(scenario.tz)
        if args.fixture:
            start_local = datetime(*FIXTURE_DATE, 0, 0, tzinfo=tz)
            fixture = Fixture(scenario, start_local)
            client = TerraClient(
                fixture.api_base,
                fixture.mail_base,
                fixture.world_base,
                fixture.metrics_url,
                mutate_per_s=scenario.rates.mutate_per_s,
                mutate_burst=scenario.rates.mutate_burst,
                read_per_s=scenario.rates.read_per_s,
                paced=False,
            )
            health = await client.health()
            check_acceleration(scenario.tick_acceleration, health.acceleration)
            clock: LiveClock | None = None
        else:
            client = TerraClient(
                _api_base(args),
                _mail_base(args),
                _world_base(args),
                _metrics_url(args),
                mutate_per_s=scenario.rates.mutate_per_s,
                mutate_burst=scenario.rates.mutate_burst,
                read_per_s=scenario.rates.read_per_s,
                paced=True,
            )
            health = await client.health()
            check_acceleration(scenario.tick_acceleration, health.acceleration)
            clock = LiveClock(_parse_epoch(health.epoch_raw), health.acceleration)
            start_local = clock.game_now().astimezone(tz)
        config = await client.get("/config/public")
        apply_public_config(scenario, config)
        names_body = await client.get("/names", locale=scenario.locale)
        bots = build_bots(scenario, parse_names(names_body))
        by_id = {bot.bot_id: bot for bot in bots}
        events = plan_events(bots, start_local, scenario.days, tz)
        end_day = start_local.astimezone(tz).date() + timedelta(days=scenario.days)
        end_local = datetime(end_day.year, end_day.month, end_day.day, tzinfo=tz)
        end = end_local.astimezone(UTC)
        event_log = EventLog(out / "events.jsonl")
        snaps = SnapshotWriter(out / "snapshots.csv")
        ctx = Ctx(
            client=client,
            scenario=scenario,
            events=event_log,
            start_date=start_local.astimezone(tz).date(),
            tz=tz,
            opened={},
        )
        deadline = (
            asyncio.get_event_loop().time()
            + wall_seconds(scenario.days, scenario.tick_acceleration)
            + 180
        )
        hour_index = 0
        try:
            for when, _prio, _seq, action, bot_id in events:
                if when >= end and action != "snapshot":
                    continue
                if fixture is not None:
                    fixture.advance_to(when)
                elif clock is not None:
                    await clock.sleep_until_game(when)
                    if asyncio.get_event_loop().time() > deadline and action.startswith("choice"):
                        continue
                    if asyncio.get_event_loop().time() > deadline + 30:
                        log.warning("wall budget exhausted")
                        break
                if action == "snapshot":
                    await _snapshot(ctx, fixture, when, bots, snaps, hour_index)
                    hour_index += 1
                else:
                    await perform(by_id[bot_id], action, ctx, when)
            if fixture is not None:
                fixture.advance_to(end)
            await _snapshot(ctx, fixture, end - timedelta(minutes=1), bots, snaps, hour_index)
        finally:
            event_log.close()
            snaps.close()
        pacing = {
            "mutate": client.counters.mutate,
            "read": client.counters.read,
            "choice_budget": choice_budget(
                scenario.bots,
                scenario.days,
                scenario.tick_acceleration,
                scenario.rates.mutate_per_s,
                scenario.rates.mutate_burst,
            ),
            "choices_used": ctx.choices_used,
            "estimated_wall_s": client.counters.mutate / max(scenario.rates.mutate_per_s, 0.001),
            "window_s": wall_seconds(scenario.days, scenario.tick_acceleration),
            "capacity": mutation_capacity(
                scenario.days,
                scenario.tick_acceleration,
                scenario.rates.mutate_per_s,
                scenario.rates.mutate_burst,
            ),
        }
        run = {
            "scenario": scenario.name,
            "mode": "fixture" if fixture else "live",
            "city_id": scenario.city_id,
            "city_name": scenario.city_name,
            "tz": scenario.tz,
            "seed": scenario.seed,
            "days": scenario.days,
            "bots": scenario.bots,
            "tick_acceleration": scenario.tick_acceleration,
            "config_version": health.config_version,
            "bounds": {
                "max_supply_drift_per_day": scenario.bounds.max_supply_drift_per_day,
                "max_npc_share_drop_per_day": scenario.bounds.max_npc_share_drop_per_day,
            },
            "fire_sale_days": scenario.fire_sale_days,
            "grace_days": scenario.grace_days,
            "start": iso_z(start_local.astimezone(UTC)),
            "end": iso_z(end),
            "pacing": pacing,
        }
        (out / "run.json").write_text(json.dumps(run, indent=2) + "\n", encoding="utf-8")
        checks = write_report(out)
        _print_checks(checks)
        print(f"report {out / 'report.md'}")
        log.info(
            "run finished",
            scenario=scenario.name,
            mode=run["mode"],
            mutate=pacing["mutate"],
            estimated_wall_s=round(pacing["estimated_wall_s"]),
        )
        return 0
    except AccelMismatch:
        raise
    except Exception:
        traceback.print_exc()
        return 1
    finally:
        if client is not None:
            await client.aclose()
        if fixture is not None:
            fixture.close()


async def _snapshot(
    ctx: Ctx,
    fixture: Fixture | None,
    when: datetime,
    bots: list,
    snaps: SnapshotWriter,
    hour_index: int,
) -> None:
    metrics: dict = {}
    supply: int | None = None
    source = "wallets"
    estimated = True
    if fixture is not None:
        observed = fixture.observation()
        metrics = observed["metrics"]
        supply = int(observed["supply"])
        source = "metrics"
        estimated = False
    else:
        try:
            parsed = parse_supply(await ctx.client.metrics_text())
            if parsed is not None:
                supply = parsed
                source = "metrics"
        except Exception as exc:
            log.warning("metrics unavailable", error=str(exc))
        try:
            snap = await ctx.client.world_json(f"/world/snap/city/{ctx.scenario.city_id}.json")
            if isinstance(snap, dict) and isinstance(snap.get("metrics"), dict):
                metrics = snap["metrics"]
        except Exception as exc:
            log.warning("snapshot unavailable", error=str(exc))
    share_raw = metrics.get("npc_share_by_category") if isinstance(metrics, dict) else None
    if isinstance(share_raw, dict) and share_raw:
        share = {str(key): float(value) for key, value in share_raw.items()}
        estimated = False
    else:
        share = {
            category: NPC_BASELINE_PER_CATEGORY
            / (NPC_BASELINE_PER_CATEGORY + ctx.opened.get(category, 0))
            for category in CATEGORIES
        }
        estimated = True
    if supply is None:
        supply = sum(bot.balance for bot in bots)
        source = "wallets"
    for bot in bots:
        if fixture is not None and bot.account_id:
            exported = fixture.export_account(bot.account_id)
            if exported:
                apply_me(bot, exported)
                ingest_notices(bot, exported.get("notices"), ctx, when)
        elif bot.cookie and (hour_index + bot.index) % 6 == 0:
            with contextlib.suppress(Exception):
                apply_me(bot, await ctx.client.get("/me", bot.cookie))
        snaps.write(_row(when, bot, metrics, supply, source, share, estimated))


def _row(when, bot, metrics: dict, supply: int, source: str, share: dict, estimated: bool) -> dict:
    return {
        "hour": iso_z(when),
        "account_id": bot.account_id or "",
        "bot_id": bot.bot_id,
        "archetype": bot.archetype,
        "balance": bot.balance,
        "escrow": bot.escrow,
        "deposit": bot.deposit,
        "equity": bot.equity,
        "mortgage": bot.mortgage_debt,
        "housing": bot.housing,
        "home_plot_id": bot.home_plot_id or "",
        "holdings": "|".join(str(item.get("plot_id")) for item in bot.holdings),
        "business_ids": "|".join(
            str(item.get("business_id")) for item in bot.businesses if item.get("business_id")
        ),
        "profession": bot.profession,
        "profit": bot.profit,
        "supply_centi": supply,
        "supply_source": source,
        "members": metrics.get("members", ""),
        "avatars_present": metrics.get("avatars_present", ""),
        "price_index": metrics.get("price_index", ""),
        "wage_index": metrics.get("wage_index", ""),
        "business_count": metrics.get("business_count", ""),
        "business_profit_total": metrics.get("business_profit_total", ""),
        "listings": metrics.get("listings", ""),
        "auctions_open": metrics.get("auctions_open", ""),
        "vacancy_rate": metrics.get("vacancy_rate", ""),
        "bankrupt_plots": metrics.get("bankrupt_plots", ""),
        "taxes_collected": metrics.get("taxes_collected", ""),
        "rent_paid": metrics.get("rent_paid", ""),
        "wages_paid": metrics.get("wages_paid", ""),
        "npc_share": pack_share(share, estimated=estimated),
    }


def _run_dir(args: argparse.Namespace, scenario: Scenario | None) -> Path:
    if args.out is not None:
        return args.out
    base = Path(os.environ.get("SIM_OUT", str(ROOT / "out")))
    if args.report_only:
        return base
    name = scenario.name if scenario else "run"
    stamp = datetime.now(UTC).strftime("%Y%m%dT%H%M%SZ")
    return base / f"{name}-{stamp}"


def _api_base(args: argparse.Namespace) -> str:
    if args.api_base:
        return args.api_base
    port = os.environ.get("PORT", "8091")
    return f"http://127.0.0.1:{port}/api/v1"


def _mail_base(args: argparse.Namespace) -> str:
    return args.mailpit_url or "http://127.0.0.1:8025"


def _world_base(args: argparse.Namespace) -> str:
    if args.world_base:
        return args.world_base
    port = os.environ.get("PORT", "8091")
    return f"http://127.0.0.1:{port}"


def _metrics_url(args: argparse.Namespace) -> str:
    return args.metrics_url or "http://127.0.0.1:9100/metrics"


def _parse_epoch(raw: str) -> datetime:
    from sim.timeutil import parse_time

    if not raw:
        return datetime(2026, 1, 1, tzinfo=UTC)
    return parse_time(raw)


def _print_checks(checks) -> None:
    for check in checks:
        limit = "" if check.limit is None else f" limit {check.limit:.4g}"
        print(f"{check.status:4} {check.id:24} {check.value:.4g}{limit}  {check.detail}")

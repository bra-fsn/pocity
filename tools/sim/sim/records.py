"""Snapshots, events and the daily frame the report is computed from."""

from __future__ import annotations

import csv
import json
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path
from typing import Any
from zoneinfo import ZoneInfo

from sim.timeutil import parse_time

COLUMNS: tuple[str, ...] = (
    "hour",
    "account_id",
    "bot_id",
    "archetype",
    "balance",
    "escrow",
    "deposit",
    "equity",
    "mortgage",
    "housing",
    "home_plot_id",
    "holdings",
    "business_ids",
    "profession",
    "profit",
    "supply_centi",
    "supply_source",
    "members",
    "avatars_present",
    "price_index",
    "wage_index",
    "business_count",
    "business_profit_total",
    "listings",
    "auctions_open",
    "vacancy_rate",
    "bankrupt_plots",
    "taxes_collected",
    "rent_paid",
    "wages_paid",
    "npc_share",
)


def pack_share(shares: dict[str, float], *, estimated: bool) -> str:
    head = "src=est" if estimated else "src=obs"
    body = "|".join(f"{name}={value:.6f}" for name, value in sorted(shares.items()))
    return head if not body else f"{head}|{body}"


def unpack_share(text: str) -> tuple[bool, dict[str, float]]:
    estimated = False
    out: dict[str, float] = {}
    if not text:
        return estimated, out
    for part in text.split("|"):
        if "=" not in part:
            continue
        name, raw = part.split("=", 1)
        if name == "src":
            estimated = raw == "est"
            continue
        try:
            out[name] = float(raw)
        except ValueError:
            continue
    return estimated, out


class SnapshotWriter:
    def __init__(self, path: Path) -> None:
        self.path = path
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self._fh = path.open("w", encoding="utf-8", newline="")
        self._writer = csv.DictWriter(self._fh, fieldnames=COLUMNS)
        self._writer.writeheader()
        self.rows = 0

    def write(self, row: dict[str, Any]) -> None:
        self._writer.writerow({key: row.get(key, "") for key in COLUMNS})
        self.rows += 1

    def close(self) -> None:
        self._fh.close()


class EventLog:
    def __init__(self, path: Path) -> None:
        self.path = path
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self._fh = path.open("w", encoding="utf-8")
        self.count = 0

    def write(self, event: dict[str, Any]) -> None:
        self._fh.write(json.dumps(event, default=str, sort_keys=True) + "\n")
        self._fh.flush()
        self.count += 1

    def close(self) -> None:
        self._fh.flush()
        self._fh.close()


def load_events(path: Path) -> list[dict[str, Any]]:
    if not path.is_file():
        return []
    events: list[dict[str, Any]] = []
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        item = json.loads(line)
        if isinstance(item, dict):
            events.append(item)
    return events


def load_rows(path: Path) -> list[dict[str, str]]:
    if not path.is_file():
        return []
    with path.open(encoding="utf-8", newline="") as handle:
        return list(csv.DictReader(handle))


@dataclass
class BotSeries:
    bot_id: str
    archetype: str
    profession: str
    balance: list[int]
    wealth: list[int]
    housing: list[str]
    profit: list[int]
    business_ids: list[str]


@dataclass
class Daily:
    dates: list[str]
    supply_centi: list[int]
    supply_source: str
    bots: list[BotSeries] = field(default_factory=list)
    npc_share: dict[str, list[float]] = field(default_factory=dict)
    npc_share_estimated: bool = False
    bankrupt_plots: list[int] = field(default_factory=list)
    notices: list[dict[str, Any]] = field(default_factory=list)
    opened: list[dict[str, Any]] = field(default_factory=list)
    closed: list[dict[str, Any]] = field(default_factory=list)


def _as_int(text: str | None) -> int:
    if text is None or text == "":
        return 0
    try:
        return int(float(text))
    except ValueError:
        return 0


def frame_from(rows: list[dict[str, str]], events: list[dict[str, Any]], tz_name: str) -> Daily:
    tz = ZoneInfo(tz_name)
    by_bot: dict[str, list[dict[str, str]]] = {}
    for row in rows:
        by_bot.setdefault(row.get("bot_id", ""), []).append(row)

    def local_date(row: dict[str, str]) -> str:
        moment = parse_time(row["hour"])
        return moment.astimezone(tz).date().isoformat()

    dates_set: set[str] = set()
    per_bot_day: dict[str, dict[str, dict[str, str]]] = {}
    for bot_id, bot_rows in by_bot.items():
        if not bot_id:
            continue
        chosen: dict[str, dict[str, str]] = {}
        for row in bot_rows:
            if not row.get("hour"):
                continue
            day = local_date(row)
            dates_set.add(day)
            previous = chosen.get(day)
            if previous is None or row["hour"] >= previous["hour"]:
                chosen[day] = row
        per_bot_day[bot_id] = chosen

    dates = sorted(dates_set)
    supply: list[int] = []
    bankrupt: list[int] = []
    source = "wallets"
    share_by_day: dict[str, dict[str, float]] = {}
    estimated = False
    for day in dates:
        sample: dict[str, str] | None = None
        hour = ""
        for chosen in per_bot_day.values():
            row = chosen.get(day)
            if row and row["hour"] >= hour:
                sample = row
                hour = row["hour"]
        if sample is None:
            supply.append(0)
            bankrupt.append(0)
            share_by_day[day] = {}
            continue
        supply.append(_as_int(sample.get("supply_centi")))
        bankrupt.append(_as_int(sample.get("bankrupt_plots")))
        if sample.get("supply_source"):
            source = sample["supply_source"]
        day_estimated, shares = unpack_share(sample.get("npc_share", ""))
        if day_estimated:
            estimated = True
        share_by_day[day] = shares

    categories = sorted({key for shares in share_by_day.values() for key in shares})
    npc_share = {
        category: [share_by_day[day].get(category, 0.0) for day in dates] for category in categories
    }
    bots: list[BotSeries] = []
    for bot_id in sorted(per_bot_day):
        chosen = per_bot_day[bot_id]
        first = next((chosen[day] for day in dates if day in chosen), None)
        if first is None:
            continue
        balance: list[int] = []
        wealth: list[int] = []
        housing: list[str] = []
        profit: list[int] = []
        business_ids: list[str] = []
        last = first
        for day in dates:
            row = chosen.get(day, last)
            last = row
            bal = _as_int(row.get("balance"))
            balance.append(bal)
            wealth.append(
                bal
                + _as_int(row.get("escrow"))
                + _as_int(row.get("deposit"))
                + _as_int(row.get("equity"))
                - _as_int(row.get("mortgage"))
            )
            housing.append(row.get("housing") or "homeless")
            profit.append(_as_int(row.get("profit")))
            business_ids.append(row.get("business_ids") or "")
        bots.append(
            BotSeries(
                bot_id=bot_id,
                archetype=first.get("archetype") or "",
                profession=first.get("profession") or "",
                balance=balance,
                wealth=wealth,
                housing=housing,
                profit=profit,
                business_ids=business_ids,
            )
        )
    if source != "metrics" and not any(supply):
        supply = [sum(bot.balance[index] for bot in bots) for index in range(len(dates))]
        source = "wallets"
    notices = [event for event in events if event.get("action") == "notice"]
    opened = [
        event for event in events if event.get("action") == "open_business" and event.get("ok")
    ]
    closed = [
        event for event in events if event.get("action") == "close_business" and event.get("ok")
    ]
    return Daily(
        dates=dates,
        supply_centi=supply,
        supply_source=source,
        bots=bots,
        npc_share=npc_share,
        npc_share_estimated=estimated or source == "estimated",
        bankrupt_plots=bankrupt,
        notices=notices,
        opened=opened,
        closed=closed,
    )


def wealth_of(bot: BotSeries, index: int) -> int:
    if index < 0 or index >= len(bot.wealth):
        return 0
    return bot.wealth[index]


def day_index(dates: list[str], target: datetime, tz_name: str) -> int:
    tz = ZoneInfo(tz_name)
    key = target.astimezone(tz).date().isoformat()
    try:
        return dates.index(key)
    except ValueError:
        return -1

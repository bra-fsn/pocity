"""Long-running loop: hazards every 10 minutes, economy daily at 03:00 UTC."""

from __future__ import annotations

import asyncio
import contextlib
import json
import signal
from datetime import UTC, datetime, timedelta
from typing import Any

import nats

from reality.economy.run import run_economy
from reality.hazards.run import run_hazards
from reality.log import error, info
from reality.s3store import RawStore
from reality.settings import ECONOMY_HOUR_UTC, HAZARD_INTERVAL_S, Settings


def economy_slot(now: datetime) -> datetime:
    """UTC date of the most recent 03:00 run that should already have happened."""
    today = now.replace(hour=ECONOMY_HOUR_UTC, minute=0, second=0, microsecond=0)
    if now >= today:
        return today
    return today - timedelta(days=1)


def economy_due(now: datetime, archived_slot: datetime | None) -> bool:
    return archived_slot is None or archived_slot < economy_slot(now)


BACKOFF_BASE_S = 60.0
BACKOFF_CAP_S = 3600.0


def backoff_delay(failures: int) -> float:
    """Seconds to wait after `failures` consecutive failures: 60 s doubling, capped at 1 h."""
    if failures <= 0:
        return 0.0
    return min(BACKOFF_BASE_S * 2.0 ** (failures - 1), BACKOFF_CAP_S)


class EconomyBackoff:
    """Holds scheduled economy retries back while runs keep failing.

    A run that fails before the raw file is archived leaves the slot due, so
    without this the loop would retry every few seconds. Admin refreshes
    bypass it.
    """

    def __init__(self) -> None:
        self.failures = 0
        self._not_before = 0.0

    def ready(self, now: float) -> bool:
        return now >= self._not_before

    def record(self, ok: bool, now: float) -> None:
        if ok:
            self.failures = 0
            self._not_before = 0.0
        else:
            self.failures += 1
            self._not_before = now + backoff_delay(self.failures)


async def serve(settings: Settings, *, economy: bool, hazards: bool) -> int:
    stop = asyncio.Event()
    loop = asyncio.get_running_loop()
    for sig in (signal.SIGINT, signal.SIGTERM):
        with contextlib.suppress(NotImplementedError):
            loop.add_signal_handler(sig, stop.set)
    refresh = asyncio.Event()
    nc = await _connect(settings.nats_url, stop)
    if nc is None:
        return 1
    if economy:

        async def on_refresh(msg: Any) -> None:
            _on_refresh(msg, refresh)

        await nc.subscribe("admin.reality.refresh", cb=on_refresh)
    info("loop_start", economy=economy, hazards=hazards)
    next_hazard = 0.0
    backoff = EconomyBackoff()
    try:
        while not stop.is_set():
            if hazards and asyncio.get_running_loop().time() >= next_hazard:
                await asyncio.to_thread(_safe_hazards, settings)
                next_hazard = asyncio.get_running_loop().time() + HAZARD_INTERVAL_S
            if economy and backoff.ready(loop.time()) and _should_run_economy(settings):
                ok = await asyncio.to_thread(_safe_economy, settings)
                backoff.record(ok, loop.time())
                if not ok:
                    info(
                        "economy_retry_backoff",
                        failures=backoff.failures,
                        wait_s=backoff_delay(backoff.failures),
                    )
            if economy and refresh.is_set():
                refresh.clear()
                info("admin_refresh_run")
                backoff.record(await asyncio.to_thread(_safe_economy, settings), loop.time())
            await _wait(stop, refresh if economy else None, timeout_s=5.0)
    finally:
        await nc.drain()
    info("loop_stop")
    return 0


def _should_run_economy(settings: Settings) -> bool:
    slot = economy_slot(datetime.now(UTC))
    key = f"reality/raw/worldbank/{slot.date().isoformat()}/countries.json"
    try:
        return not RawStore(settings).exists(key)
    except Exception as exc:
        error("economy_schedule_failed", error=str(exc))
        return False


def _safe_economy(settings: Settings) -> bool:
    try:
        code = run_economy(settings)
    except Exception as exc:
        error("economy_failed", error=str(exc))
        return False
    if code != 0:
        error("economy_failed", code=code)
        return False
    return True


def _safe_hazards(settings: Settings) -> None:
    try:
        code = run_hazards(settings)
    except Exception as exc:
        error("hazards_failed", error=str(exc))
        return
    if code != 0:
        error("hazards_failed", code=code)


async def _connect(url: str, stop: asyncio.Event) -> nats.NATS | None:
    while not stop.is_set():
        try:
            return await nats.connect(url, name="terrastead-reality", connect_timeout=10)
        except Exception as exc:
            error("nats_connect_failed", error=str(exc))
            try:
                await asyncio.wait_for(stop.wait(), timeout=5)
            except TimeoutError:
                continue
    return None


def _on_refresh(msg: Any, refresh: asyncio.Event) -> None:
    requested_by = None
    try:
        body = json.loads(msg.data.decode("utf-8"))
        if isinstance(body, dict):
            requested_by = body.get("requested_by")
    except (UnicodeError, json.JSONDecodeError):
        requested_by = None
    info("admin_reality_refresh", requested_by=requested_by)
    refresh.set()


async def _wait(stop: asyncio.Event, refresh: asyncio.Event | None, *, timeout_s: float) -> None:
    tasks = {asyncio.create_task(stop.wait())}
    if refresh is not None:
        tasks.add(asyncio.create_task(refresh.wait()))
    try:
        await asyncio.wait(tasks, timeout=timeout_s, return_when=asyncio.FIRST_COMPLETED)
    finally:
        for task in tasks:
            task.cancel()

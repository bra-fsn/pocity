"""Game clock.

Live mode maps wall time through the server epoch and acceleration.
Fixture mode advances a shared virtual clock and does not sleep.
"""

from __future__ import annotations

import asyncio
from collections.abc import Awaitable, Callable
from datetime import datetime, timedelta


class AccelMismatch(Exception):
    def __init__(self, expected: float, actual: float) -> None:
        self.expected = expected
        self.actual = actual
        super().__init__(f"tick acceleration is {actual:g}, scenario requires {expected:g}")


def check_acceleration(expected: float, actual: float) -> None:
    if abs(expected - actual) > 1e-6:
        raise AccelMismatch(expected, actual)


class LiveClock:
    """game_now = epoch + (wall_now - epoch) * acceleration."""

    def __init__(
        self,
        epoch: datetime,
        acceleration: float,
        *,
        now: Callable[[], datetime] | None = None,
        sleep: Callable[[float], Awaitable[None]] | None = None,
    ) -> None:
        if acceleration <= 0:
            raise ValueError("acceleration must be positive")
        self.epoch = epoch
        self.acceleration = acceleration
        self._now = now or _wall_now
        self._sleep = sleep or asyncio.sleep

    def game_now(self) -> datetime:
        wall = self._now()
        return self.epoch + (wall - self.epoch) * self.acceleration

    def wall_for(self, game_time: datetime) -> datetime:
        return self.epoch + (game_time - self.epoch) / self.acceleration

    async def sleep_until_game(self, game_time: datetime) -> None:
        delay = (self.wall_for(game_time) - self._now()).total_seconds()
        if delay > 0:
            await self._sleep(delay)


class VirtualClock:
    """Steps to the requested game time and asks the fixture to tick."""

    def __init__(self, start: datetime, acceleration: float) -> None:
        self.acceleration = acceleration
        self.game = start

    def advance_to(self, moment: datetime) -> None:
        if moment > self.game:
            self.game = moment


def _wall_now() -> datetime:
    from datetime import UTC

    return datetime.now(UTC)


def shifted(moment: datetime, minutes: int) -> datetime:
    return moment + timedelta(minutes=minutes)

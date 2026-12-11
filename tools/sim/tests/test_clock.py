import asyncio
from datetime import UTC, datetime, timedelta

from sim.clock import AccelMismatch, LiveClock, check_acceleration


def test_match() -> None:
    check_acceleration(1800, 1800.0)


def test_mismatch() -> None:
    try:
        check_acceleration(1800, 1)
    except AccelMismatch as exc:
        assert exc.expected == 1800
        assert exc.actual == 1
    else:
        raise AssertionError("expected a mismatch")


def test_live_clock_scales_from_epoch() -> None:
    epoch = datetime(2026, 1, 1, tzinfo=UTC)
    wall = epoch + timedelta(seconds=10)
    clock = LiveClock(epoch, 1800, now=lambda: wall, sleep=_no_sleep)
    assert clock.game_now() == epoch + timedelta(seconds=18_000)


def test_sleep_until_uses_wall_delay() -> None:
    epoch = datetime(2026, 1, 1, tzinfo=UTC)
    wall = epoch + timedelta(seconds=10)
    slept: list[float] = []

    async def fake_sleep(seconds: float) -> None:
        slept.append(seconds)

    clock = LiveClock(epoch, 1800, now=lambda: wall, sleep=fake_sleep)
    target = epoch + timedelta(seconds=36_000)

    asyncio.run(clock.sleep_until_game(target))
    assert slept and abs(slept[0] - 10) < 1e-6


async def _no_sleep(_seconds: float) -> None:
    return None

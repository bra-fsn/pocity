from datetime import UTC, datetime

from reality.schedule import EconomyBackoff, backoff_delay, economy_due, economy_slot
from reality.settings import HAZARD_INTERVAL_S


def test_economy_slot_is_0300_utc() -> None:
    assert economy_slot(datetime(2026, 12, 10, 2, 59, tzinfo=UTC)) == datetime(
        2026, 12, 9, 3, tzinfo=UTC
    )
    assert economy_slot(datetime(2026, 12, 10, 3, 0, tzinfo=UTC)) == datetime(
        2026, 12, 10, 3, tzinfo=UTC
    )
    assert economy_slot(datetime(2026, 12, 10, 22, 0, tzinfo=UTC)) == datetime(
        2026, 12, 10, 3, tzinfo=UTC
    )


def test_economy_due_once_per_slot() -> None:
    now = datetime(2026, 12, 10, 22, tzinfo=UTC)
    assert economy_due(now, None)
    assert not economy_due(now, economy_slot(now))
    assert economy_due(now, datetime(2026, 12, 9, 3, tzinfo=UTC))
    assert HAZARD_INTERVAL_S == 600


def test_backoff_delay_doubles_and_caps() -> None:
    assert backoff_delay(0) == 0.0
    assert backoff_delay(1) == 60.0
    assert backoff_delay(2) == 120.0
    assert backoff_delay(6) == 1920.0
    assert backoff_delay(7) == 3600.0
    assert backoff_delay(50) == 3600.0


def test_economy_backoff_holds_retries_until_success() -> None:
    b = EconomyBackoff()
    assert b.ready(0.0)
    b.record(False, 100.0)
    assert not b.ready(150.0)
    assert b.ready(160.0)
    b.record(False, 160.0)
    assert not b.ready(250.0)
    assert b.ready(280.0)
    b.record(True, 280.0)
    assert b.failures == 0
    assert b.ready(281.0)

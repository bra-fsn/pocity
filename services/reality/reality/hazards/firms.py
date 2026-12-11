"""NASA FIRMS active-fire CSV. Skipped when FIRMS_MAP_KEY is empty."""

from __future__ import annotations

import io
from datetime import UTC, datetime

import pandas as pd

from reality.hazards.model import HazardEvent
from reality.settings import DEFAULT_RADIUS_KM

_logged_skip = False


def firms_skipped_message() -> str:
    return "FIRMS_MAP_KEY unset; skipping NASA FIRMS"


def note_firms_skipped() -> str | None:
    global _logged_skip
    if _logged_skip:
        return None
    _logged_skip = True
    return firms_skipped_message()


def reset_firms_log() -> None:
    global _logged_skip
    _logged_skip = False


def fire_severity(frp: float | None) -> float:
    if frp is None or frp <= 0:
        return 0.3
    return round(max(0.2, min(1.0, frp / 100.0)), 4)


def parse_firms(payload: bytes) -> list[HazardEvent]:
    frame = pd.read_csv(io.BytesIO(payload), dtype=str)
    events: list[HazardEvent] = []
    for row in frame.to_dict("records"):
        event = _one(row)
        if event is not None:
            events.append(event)
    return events


def _one(row: dict[str, object]) -> HazardEvent | None:
    try:
        lat = float(str(row.get("latitude")))
        lon = float(str(row.get("longitude")))
    except (TypeError, ValueError):
        return None
    frp_raw = row.get("frp")
    try:
        frp = float(str(frp_raw)) if frp_raw not in {None, ""} else None
    except ValueError:
        frp = None
    acquired = _when(str(row.get("acq_date") or ""), str(row.get("acq_time") or ""))
    satellite = str(row.get("satellite") or "sat")
    event_id = f"firms:{satellite}:{acquired.date().isoformat()}:{lat:.3f}:{lon:.3f}"
    return HazardEvent(
        event_id=event_id,
        kind="fire",
        severity=fire_severity(frp),
        starts_at=acquired,
        lon=lon,
        lat=lat,
        radius_km=DEFAULT_RADIUS_KM["fire"],
        source={
            "provider": "firms",
            "url": "https://firms.modaps.eosdis.nasa.gov/",
            "satellite": satellite,
            "frp": frp,
            "confidence": row.get("confidence"),
        },
    )


def _when(day: str, clock: str) -> datetime:
    clock = clock.strip().zfill(4)
    text = f"{day.strip()}T{clock[:2]}:{clock[2:4]}:00+00:00"
    try:
        return datetime.fromisoformat(text)
    except ValueError:
        return datetime.now(UTC)

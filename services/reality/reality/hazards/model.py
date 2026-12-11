"""One parsed hazard before it is clipped or written."""

from __future__ import annotations

from dataclasses import dataclass, field
from datetime import datetime
from typing import Any


@dataclass
class HazardEvent:
    event_id: str
    kind: str
    severity: float
    starts_at: datetime
    source: dict[str, Any]
    lon: float | None = None
    lat: float | None = None
    geometry: dict[str, Any] | None = None
    radius_km: float = 0.0
    extra: dict[str, Any] = field(default_factory=dict)


def dedupe(events: list[HazardEvent]) -> list[HazardEvent]:
    """First occurrence wins. USGS week and day feeds share ids."""
    chosen: dict[str, HazardEvent] = {}
    for event in events:
        chosen.setdefault(event.event_id, event)
    return list(chosen.values())

"""USGS GeoJSON earthquake feeds. Magnitude below 5 is dropped."""

from __future__ import annotations

import json
from datetime import UTC, datetime
from typing import Any

from reality.hazards.model import HazardEvent

MIN_MAGNITUDE = 5.0


def quake_severity(magnitude: float) -> float:
    return max(0.0, min(1.0, (magnitude - MIN_MAGNITUDE) / 3.0))


def parse_usgs(payload: bytes, *, radius_km: float) -> list[HazardEvent]:
    document = json.loads(payload)
    features = document.get("features") if isinstance(document, dict) else None
    if not isinstance(features, list):
        return []
    events: list[HazardEvent] = []
    for feature in features:
        if not isinstance(feature, dict):
            continue
        event = _one(feature, radius_km)
        if event is not None:
            events.append(event)
    return events


def _one(feature: dict[str, Any], radius_km: float) -> HazardEvent | None:
    props = feature.get("properties") or {}
    if not isinstance(props, dict):
        return None
    kind = str(props.get("type") or "earthquake")
    if kind != "earthquake":
        return None
    try:
        magnitude = float(props["mag"])
    except (TypeError, ValueError, KeyError):
        return None
    if magnitude < MIN_MAGNITUDE:
        return None
    geometry = feature.get("geometry") or {}
    coords = geometry.get("coordinates") if isinstance(geometry, dict) else None
    if not isinstance(coords, list) or len(coords) < 2:
        return None
    try:
        lon = float(coords[0])
        lat = float(coords[1])
    except (TypeError, ValueError):
        return None
    feature_id = str(feature.get("id") or props.get("code") or "")
    if not feature_id:
        return None
    when = props.get("time")
    try:
        starts = datetime.fromtimestamp(float(when) / 1000.0, UTC)
    except (TypeError, ValueError, OSError):
        starts = datetime.now(UTC)
    return HazardEvent(
        event_id=f"usgs:{feature_id}",
        kind="earthquake",
        severity=round(quake_severity(magnitude), 4),
        starts_at=starts,
        lon=lon,
        lat=lat,
        radius_km=radius_km,
        source={
            "provider": "usgs",
            "id": feature_id,
            "url": props.get("url"),
            "mag": magnitude,
            "place": props.get("place"),
            "title": props.get("title"),
        },
    )

"""GDACS event list. Earthquakes are left to USGS."""

from __future__ import annotations

import json
from datetime import UTC, datetime
from typing import Any

from reality.hazards.model import HazardEvent
from reality.settings import DEFAULT_RADIUS_KM

SEVERITY = {"green": 0.2, "orange": 0.6, "red": 1.0}
KIND = {
    "TC": "storm",
    "FL": "flood",
    "VO": "volcano",
    "DR": "drought",
    "WF": "fire",
}


def alert_severity(level: str) -> float | None:
    return SEVERITY.get(level.strip().lower())


def parse_gdacs(payload: bytes) -> list[HazardEvent]:
    document = json.loads(payload)
    features = document.get("features") if isinstance(document, dict) else None
    if not isinstance(features, list):
        return []
    events: list[HazardEvent] = []
    for feature in features:
        if not isinstance(feature, dict):
            continue
        event = _one(feature)
        if event is not None:
            events.append(event)
    return dedupe_latest(events)


def dedupe_latest(events: list[HazardEvent]) -> list[HazardEvent]:
    chosen: dict[str, HazardEvent] = {}
    for event in events:
        current = chosen.get(event.event_id)
        if current is None or event.starts_at >= current.starts_at:
            chosen[event.event_id] = event
    return list(chosen.values())


def _one(feature: dict[str, Any]) -> HazardEvent | None:
    props = feature.get("properties") or {}
    if not isinstance(props, dict):
        return None
    if str(props.get("iscurrent") or "true").lower() == "false":
        return None
    event_type = str(props.get("eventtype") or "").upper()
    kind = KIND.get(event_type)
    if kind is None:
        return None
    severity = alert_severity(str(props.get("alertlevel") or ""))
    if severity is None:
        return None
    event_id = props.get("eventid")
    if event_id is None:
        return None
    lon, lat, geometry = _geometry(feature)
    urls = props.get("url") if isinstance(props.get("url"), dict) else {}
    geometry_url = urls.get("geometry") if isinstance(urls, dict) else None
    report = urls.get("report") if isinstance(urls, dict) else None
    starts = _time(props.get("fromdate")) or datetime.now(UTC)
    return HazardEvent(
        event_id=f"gdacs:{event_type}:{event_id}",
        kind=kind,
        severity=severity,
        starts_at=starts,
        lon=lon,
        lat=lat,
        geometry=geometry,
        radius_km=DEFAULT_RADIUS_KM[kind],
        source={
            "provider": "gdacs",
            "id": str(event_id),
            "eventtype": event_type,
            "url": report,
            "geometry_url": geometry_url,
            "alertlevel": props.get("alertlevel"),
            "name": props.get("name") or props.get("eventname"),
            "episodeid": props.get("episodeid"),
        },
    )


def _geometry(
    feature: dict[str, Any],
) -> tuple[float | None, float | None, dict[str, Any] | None]:
    geometry = feature.get("geometry")
    if not isinstance(geometry, dict):
        return None, None, None
    kind = geometry.get("type")
    if kind == "Point":
        coords = geometry.get("coordinates")
        if isinstance(coords, list) and len(coords) >= 2:
            try:
                return float(coords[0]), float(coords[1]), None
            except (TypeError, ValueError):
                return None, None, None
        return None, None, None
    if kind in {"Polygon", "MultiPolygon"}:
        return None, None, geometry
    return None, None, None


def _time(value: object) -> datetime | None:
    if not value:
        return None
    text = str(value).strip()
    if text.endswith("Z"):
        text = text[:-1] + "+00:00"
    try:
        parsed = datetime.fromisoformat(text)
    except ValueError:
        return None
    if parsed.tzinfo is None:
        return parsed.replace(tzinfo=UTC)
    return parsed.astimezone(UTC)

"""Poll hazard feeds, clip to the registry bbox, upsert, and publish new ids."""

from __future__ import annotations

import json
from datetime import UTC, datetime

import httpx

from reality.db import Database
from reality.geo import BBox, bounds, footprint, geojson_dumps
from reality.hazards.firms import firms_skipped_message, note_firms_skipped, parse_firms
from reality.hazards.gdacs import parse_gdacs
from reality.hazards.model import HazardEvent, dedupe
from reality.hazards.select import keep_event
from reality.hazards.usgs import parse_usgs
from reality.http_client import FetchError, get_bytes, open_client
from reality.log import error, info, warning
from reality.publish import publish_all
from reality.s3store import RawStore, archive
from reality.settings import Settings

USGS_FEEDS = (
    (
        "significant_week.geojson",
        "https://earthquake.usgs.gov/earthquakes/feed/v1.0/summary/significant_week.geojson",
    ),
    (
        "4.5_day.geojson",
        "https://earthquake.usgs.gov/earthquakes/feed/v1.0/summary/4.5_day.geojson",
    ),
)
GDACS_URL = (
    "https://www.gdacs.org/gdacsapi/api/events/geteventlist/SEARCH"
    "?eventlist=TC,FL,VO,DR,WF&alertlevel=green;orange;red"
)
FIRMS_URL = "https://firms.modaps.eosdis.nasa.gov/api/area/csv/{key}/VIIRS_SNPP_NRT/world/1"
GEOMETRY_TIMEOUT_S = 8.0
GEOMETRY_FAILURES = 3


def run_hazards(settings: Settings) -> int:
    store = RawStore(settings)
    try:
        with open_client() as client:
            events = _fetch(client, store, settings)
    except (FetchError, OSError, ValueError) as exc:
        error("hazards_fetch_failed", error=_public_error(exc, settings.firms_map_key))
        return 1
    prepared: list[tuple[HazardEvent, object]] = []
    for event in events:
        geom = footprint(event.lon, event.lat, event.radius_km, event.geometry)
        if geom is None or geom.is_empty:
            continue
        prepared.append((event, geom))
    try:
        new_payloads, kept = _write(settings, prepared)
    except Exception as exc:
        error("hazards_write_failed", error=str(exc))
        return 1
    if new_payloads:
        try:
            publish_all(settings.nats_url, "world.hazard.new", new_payloads)
        except Exception as exc:
            error("nats_publish_failed", subject="world.hazard.new", error=str(exc))
            return 1
    info("hazards_done", kept=kept, published=len(new_payloads))
    return 0


def _fetch(client: httpx.Client, store: RawStore, settings: Settings) -> list[HazardEvent]:
    quakes: list[HazardEvent] = []
    for name, url in USGS_FEEDS:
        body = get_bytes(client, url)
        archive(store, "usgs", name, body)
        parsed = parse_usgs(body, radius_km=settings.quake_radius_km)
        info("usgs", feed=name, kept=len(parsed))
        quakes.extend(parsed)
    events = dedupe(quakes)
    gdacs_body = get_bytes(client, GDACS_URL)
    archive(store, "gdacs", "events.json", gdacs_body)
    gdacs = parse_gdacs(gdacs_body)
    _attach_geometry(client, store, gdacs)
    info("gdacs", events=len(gdacs))
    events.extend(gdacs)
    if not settings.firms_map_key:
        message = note_firms_skipped()
        if message:
            info("firms_skipped", detail=firms_skipped_message())
    else:
        body = get_bytes(client, FIRMS_URL.format(key=settings.firms_map_key))
        archive(store, "firms", "VIIRS_SNPP_NRT.csv", body)
        fires = parse_firms(body)
        info("firms", events=len(fires))
        events.extend(fires)
    return events


def _attach_geometry(client: httpx.Client, store: RawStore, events: list[HazardEvent]) -> None:
    failures = 0
    for event in events:
        url = event.source.get("geometry_url")
        if not isinstance(url, str) or not url or event.geometry is not None:
            continue
        if failures >= GEOMETRY_FAILURES:
            warning("gdacs_geometry_skipped", reason="repeated failures")
            return
        try:
            body = get_bytes(client, url, attempts=1, timeout=GEOMETRY_TIMEOUT_S)
        except FetchError:
            failures += 1
            continue
        try:
            document = json.loads(body)
        except json.JSONDecodeError:
            failures += 1
            continue
        if not isinstance(document, dict):
            failures += 1
            continue
        safe_name = event.event_id.replace(":", "_") + ".json"
        archive(store, "gdacs", f"geom/{safe_name}", body)
        event.geometry = document
        failures = 0


def _write(
    settings: Settings, prepared: list[tuple[HazardEvent, object]]
) -> tuple[list[dict[str, object]], int]:
    with Database(settings.database_url) as db:
        bbox = _bbox(settings, db)
        kept = [
            (event, geom)
            for event, geom in prepared
            if keep_event(event, geom, bbox)  # type: ignore[arg-type]
        ]
        existing = db.existing_event_ids([event.event_id for event, _geom in kept])
        rows = []
        payloads: list[dict[str, object]] = []
        for event, geom in kept:
            rows.append(
                (
                    event.event_id,
                    event.kind,
                    float(event.severity),
                    geojson_dumps(geom),  # type: ignore[arg-type]
                    _aware(event.starts_at),
                    event.source,
                )
            )
            if event.event_id not in existing:
                payloads.append(
                    {
                        "event_id": event.event_id,
                        "kind": event.kind,
                        "severity": float(event.severity),
                        "bbox": bounds(geom),  # type: ignore[arg-type]
                    }
                )
        try:
            db.upsert_hazards(rows)
        except Exception:
            db.rollback()
            raise
    return payloads, len(kept)


def _bbox(settings: Settings, db: Database) -> BBox | None:
    found = db.import_bbox()
    if found is not None:
        info("bbox", source="registry.import_meta", bbox=list(found))
        return found
    if settings.registry_bbox is not None:
        info("bbox", source="REGISTRY_BBOX", bbox=list(settings.registry_bbox))
        return settings.registry_bbox
    info("bbox_unset", detail="no registry bbox; keeping every fetched event")
    return None


def _aware(moment: datetime) -> datetime:
    if moment.tzinfo is None:
        return moment.replace(tzinfo=UTC)
    return moment


def _public_error(exc: Exception, secret: str) -> str:
    text = str(exc)
    if secret:
        text = text.replace(secret, "***")
    return text

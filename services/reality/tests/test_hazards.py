from datetime import UTC, datetime

from reality.geo import bounds, buffer_point
from reality.hazards.firms import fire_severity, parse_firms, reset_firms_log
from reality.hazards.gdacs import alert_severity, parse_gdacs
from reality.hazards.model import HazardEvent, dedupe
from reality.hazards.select import keep_event
from reality.hazards.usgs import parse_usgs, quake_severity
from tests.conftest import read_bytes


def test_quake_severity_clamps() -> None:
    assert quake_severity(5.0) == 0.0
    assert abs(quake_severity(6.4) - (1.4 / 3.0)) < 1e-9
    assert quake_severity(9.5) == 1.0


def test_usgs_filters_and_dedupes() -> None:
    week = parse_usgs(read_bytes("usgs_week.geojson"), radius_km=60)
    day = parse_usgs(read_bytes("usgs_day.geojson"), radius_km=60)
    assert [event.event_id for event in week] == ["usgs:us6000big1"]
    assert abs(week[0].severity - round(1.4 / 3.0, 4)) < 1e-9
    merged = dedupe(week + day)
    ids = {event.event_id for event in merged}
    assert ids == {"usgs:us6000big1", "usgs:us6000far", "usgs:us6000five"}
    assert len(merged) == 3
    far = next(event for event in merged if event.event_id == "usgs:us6000far")
    assert far.severity == 1.0


def test_gdacs_alert_levels_and_kinds() -> None:
    assert alert_severity("Green") == 0.2
    assert alert_severity("Orange") == 0.6
    assert alert_severity("Red") == 1.0
    events = {event.event_id: event for event in parse_gdacs(read_bytes("gdacs.json"))}
    assert set(events) == {"gdacs:FL:10", "gdacs:TC:20", "gdacs:WF:30", "gdacs:DR:60"}
    assert events["gdacs:FL:10"].kind == "flood"
    assert events["gdacs:FL:10"].severity == 0.2
    assert events["gdacs:TC:20"].kind == "storm"
    assert events["gdacs:TC:20"].severity == 0.6
    assert events["gdacs:WF:30"].kind == "fire"
    assert events["gdacs:WF:30"].severity == 1.0
    assert events["gdacs:WF:30"].geometry is not None
    assert events["gdacs:DR:60"].kind == "drought"
    assert events["gdacs:FL:10"].source["url"].endswith("eventtype=FL")


def test_firms_severity() -> None:
    reset_firms_log()
    assert fire_severity(None) == 0.3
    assert fire_severity(250) == 1.0
    events = parse_firms(read_bytes("firms.csv"))
    assert len(events) == 2
    assert events[0].severity == 0.45
    assert events[0].kind == "fire"
    assert events[1].severity == 1.0


def test_buffer_across_antimeridian_keeps_both_sides() -> None:
    geom = buffer_point(-179.6413, -21.8333, 60)
    assert geom.geom_type == "MultiPolygon"
    assert geom.area > 0
    box = bounds(geom)
    assert box[0] > box[2]
    assert box[0] > 170
    assert box[2] < -170
    inland = buffer_point(19.0, 47.5, 60)
    assert inland.geom_type == "Polygon"
    inland_box = bounds(inland)
    assert inland_box[0] < inland_box[2]


def test_bbox_keeps_local_or_severe_events() -> None:
    local = _quake("local", 19.0, 47.5, 0.2)
    far_weak = _quake("far-weak", -118.0, 34.0, 0.3)
    far_severe = _quake("far-severe", -118.0, 34.0, 0.8)
    hungary = (16.0, 45.0, 23.0, 49.0)
    assert keep_event(local, buffer_point(19.0, 47.5, 60), hungary)
    assert not keep_event(far_weak, buffer_point(-118.0, 34.0, 60), hungary)
    assert keep_event(far_severe, buffer_point(-118.0, 34.0, 60), hungary)
    assert keep_event(far_weak, buffer_point(-118.0, 34.0, 60), None)


def _quake(name: str, lon: float, lat: float, severity: float) -> HazardEvent:
    return HazardEvent(
        event_id=name,
        kind="earthquake",
        severity=severity,
        starts_at=datetime(2026, 12, 10, tzinfo=UTC),
        lon=lon,
        lat=lat,
        radius_km=60,
        source={"provider": "usgs", "id": name},
    )

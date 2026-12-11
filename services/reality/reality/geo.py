"""Footprints and bbox tests. Distances are geodesic approximations, not degrees."""

from __future__ import annotations

import math

from shapely.geometry import MultiPolygon, Point, Polygon, mapping, shape
from shapely.geometry.base import BaseGeometry
from shapely.validation import make_valid

BBox = tuple[float, float, float, float]


def buffer_point(lon: float, lat: float, radius_km: float, *, steps: int = 48) -> BaseGeometry:
    if radius_km <= 0:
        return Point(lon, lat)
    lat = max(-89.9, min(89.9, lat))
    coords: list[tuple[float, float]] = []
    cos_lat = math.cos(math.radians(lat))
    if abs(cos_lat) < 1e-6:
        cos_lat = 1e-6
    for index in range(steps):
        bearing = 2 * math.pi * index / steps
        dlat = (radius_km / 110.574) * math.cos(bearing)
        dlon = (radius_km / (111.320 * cos_lat)) * math.sin(bearing)
        coords.append((lon + dlon, lat + dlat))
    coords.append(coords[0])
    return _ring_to_geometry(coords, fallback=Point(lon, lat))


def geometry_from_geojson(payload: dict[str, object]) -> BaseGeometry | None:
    kind = payload.get("type")
    if kind == "FeatureCollection":
        features = payload.get("features")
        if not isinstance(features, list) or not features:
            return None
        first = features[0]
        if not isinstance(first, dict):
            return None
        return geometry_from_geojson(first)
    if kind == "Feature":
        geom = payload.get("geometry")
        if not isinstance(geom, dict):
            return None
        return geometry_from_geojson(geom)
    if kind in {"Point", "Polygon", "MultiPolygon", "LineString", "MultiLineString"}:
        geom = shape(payload)
        if geom.is_empty:
            return None
        if not geom.is_valid:
            geom = make_valid(geom)
        return geom
    return None


def footprint(
    lon: float | None,
    lat: float | None,
    radius_km: float,
    geometry: dict[str, object] | None,
) -> BaseGeometry | None:
    if geometry is not None:
        parsed = geometry_from_geojson(geometry)
        if parsed is not None and not parsed.is_empty:
            if parsed.geom_type == "Point" and radius_km > 0:
                point = parsed.centroid
                return buffer_point(point.x, point.y, radius_km)
            return parsed
    if lon is None or lat is None:
        return None
    return buffer_point(lon, lat, radius_km)


def bounds(geom: BaseGeometry) -> list[float]:
    wrapped = _wrapped_bounds(geom)
    if wrapped is not None:
        return wrapped
    minx, miny, maxx, maxy = geom.bounds
    return [round(minx, 4), round(miny, 4), round(maxx, 4), round(maxy, 4)]


def intersects_bbox(geom: BaseGeometry, bbox: BBox) -> bool:
    west, south, east, north = bbox
    if west <= east:
        return _intersects_rect(geom, west, south, east, north)
    return _intersects_rect(geom, west, south, 180.0, north) or _intersects_rect(
        geom, -180.0, south, east, north
    )


def geojson_dumps(geom: BaseGeometry) -> str:
    import json

    return json.dumps(mapping(geom))


def _intersects_rect(
    geom: BaseGeometry, west: float, south: float, east: float, north: float
) -> bool:
    rect = Polygon(
        [(west, south), (east, south), (east, north), (west, north), (west, south)]
    )
    return geom.intersects(rect)


def _ring_to_geometry(
    coords: list[tuple[float, float]], fallback: BaseGeometry
) -> BaseGeometry:
    lons = [lon for lon, _ in coords]
    if min(lons) >= -180.0 and max(lons) <= 180.0:
        return _polygon(coords) or fallback
    if max(lons) > 180.0:
        cut, shift = 180.0, -360.0
    elif min(lons) < -180.0:
        cut, shift = -180.0, 360.0
    else:
        return _polygon([( _wrap_lon(lon), lat) for lon, lat in coords]) or fallback
    parts = _split_ring(coords, cut, shift)
    polygons = [poly for poly in (_polygon(part) for part in parts) if poly is not None]
    if not polygons:
        return fallback
    if len(polygons) == 1:
        return polygons[0]
    return MultiPolygon(polygons)


def _split_ring(
    coords: list[tuple[float, float]], cut: float, shift: float
) -> list[list[tuple[float, float]]]:
    primary: list[tuple[float, float]] = []
    overflow: list[tuple[float, float]] = []

    def overflows(lon: float) -> bool:
        return lon > cut if cut > 0 else lon < cut

    def add(bucket: list[tuple[float, float]], lon: float, lat: float) -> None:
        point = (lon, lat)
        if not bucket or bucket[-1] != point:
            bucket.append(point)

    for (lon1, lat1), (lon2, lat2) in zip(coords, coords[1:], strict=False):
        left = overflows(lon1)
        right = overflows(lon2)
        if left == right:
            bucket = overflow if left else primary
            add(bucket, lon1 + (shift if left else 0.0), lat1)
            continue
        frac = 0.0 if lon2 == lon1 else (cut - lon1) / (lon2 - lon1)
        lat_cut = lat1 + frac * (lat2 - lat1)
        if not left:
            add(primary, lon1, lat1)
            add(primary, cut, lat_cut)
            add(overflow, cut + shift, lat_cut)
        else:
            add(overflow, lon1 + shift, lat1)
            add(overflow, cut + shift, lat_cut)
            add(primary, cut, lat_cut)
    return [primary, overflow]


def _polygon(coords: list[tuple[float, float]]) -> Polygon | None:
    if len(coords) < 3:
        return None
    ring = coords if coords[0] == coords[-1] else [*coords, coords[0]]
    if len(ring) < 4:
        return None
    polygon = Polygon(ring)
    if polygon.is_empty:
        return None
    if not polygon.is_valid:
        polygon = make_valid(polygon)
    if polygon.is_empty or polygon.geom_type != "Polygon":
        return None
    return polygon


def _wrapped_bounds(geom: BaseGeometry) -> list[float] | None:
    if geom.geom_type != "MultiPolygon" or len(geom.geoms) != 2:
        return None
    first, second = geom.geoms
    if first.bounds[0] > 90 and second.bounds[2] < -90:
        eastern, western = first, second
    elif second.bounds[0] > 90 and first.bounds[2] < -90:
        eastern, western = second, first
    else:
        return None
    south = min(first.bounds[1], second.bounds[1])
    north = max(first.bounds[3], second.bounds[3])
    return [
        round(eastern.bounds[0], 4),
        round(south, 4),
        round(western.bounds[2], 4),
        round(north, 4),
    ]


def _wrap_lon(lon: float) -> float:
    return ((lon + 180.0) % 360.0) - 180.0

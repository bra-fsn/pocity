"""Keep events on the imported extract, plus severe events anywhere."""

from __future__ import annotations

from shapely.geometry.base import BaseGeometry

from reality.geo import BBox, intersects_bbox
from reality.hazards.model import HazardEvent

SEVERE = 0.6


def keep_event(event: HazardEvent, geom: BaseGeometry, bbox: BBox | None) -> bool:
    if event.severity >= SEVERE:
        return True
    if bbox is None:
        return True
    return intersects_bbox(geom, bbox)

"""Civic kinds.

Fixed OSM tag table. Business categories are not listed here; they come from
config/businesses.yaml (`categories.*.osm`). This table is the registry's
source for CivicKind. It uses the domain values, so kindergarten and college
stay distinct (the map client's OpenMapTiles rules collapse those).

A tag maps to at most one civic kind. `building=*` civic tags are applied to
the building itself (see kind.py); the rows below are POI tags.

| civic_kind       | osm key | osm values                                      |
|------------------|---------|-------------------------------------------------|
| school           | amenity | school                                          |
| school           | office  | educational_institution                         |
| kindergarten     | amenity | kindergarten                                    |
| university       | amenity | university                                      |
| college          | amenity | college                                         |
| hospital         | amenity | hospital                                        |
| clinic           | amenity | clinic, doctors, dentist                        |
| bank             | amenity | bank                                            |
| police           | amenity | police                                          |
| fire_station     | amenity | fire_station                                    |
| townhall         | amenity | townhall                                        |
| townhall         | office  | government                                      |
| place_of_worship | amenity | place_of_worship                                |
| library          | amenity | library                                         |
| museum           | tourism | museum                                          |
| post_office      | amenity | post_office                                     |

veterinary is intentionally absent: the map client ignores it.
"""

from __future__ import annotations

# (osm_key, osm_value, civic_kind). Order is documentation only.
CIVIC_TAGS: tuple[tuple[str, str, str], ...] = (
    ("amenity", "school", "school"),
    ("office", "educational_institution", "school"),
    ("amenity", "kindergarten", "kindergarten"),
    ("amenity", "university", "university"),
    ("amenity", "college", "college"),
    ("amenity", "hospital", "hospital"),
    ("amenity", "clinic", "clinic"),
    ("amenity", "doctors", "clinic"),
    ("amenity", "dentist", "clinic"),
    ("amenity", "bank", "bank"),
    ("amenity", "police", "police"),
    ("amenity", "fire_station", "fire_station"),
    ("amenity", "townhall", "townhall"),
    ("office", "government", "townhall"),
    ("amenity", "place_of_worship", "place_of_worship"),
    ("amenity", "library", "library"),
    ("tourism", "museum", "museum"),
    ("amenity", "post_office", "post_office"),
)

# Strong public buildings first. bank and clinic are still civic kinds;
# a matched civic kind makes the whole building civic (see kind.py).
CIVIC_PRIORITY: tuple[str, ...] = (
    "hospital",
    "university",
    "school",
    "college",
    "kindergarten",
    "townhall",
    "police",
    "fire_station",
    "library",
    "museum",
    "place_of_worship",
    "clinic",
    "bank",
    "post_office",
)


def civic_rank(kind: str) -> tuple[int, str]:
    try:
        return (CIVIC_PRIORITY.index(kind), kind)
    except ValueError:
        return (len(CIVIC_PRIORITY), kind)

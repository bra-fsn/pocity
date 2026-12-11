"""Plot kind, primary business category, and building-tag civic kinds.

Primary business category, highest rank first: hotel, groceries, restaurant,
cafe, bar, then every other category alphabetically. The first five are
fixed; the rest stay alphabetical so a new category in businesses.yaml sorts
with them instead of needing a code change.

Kind, first match wins:
  civic        a civic kind is set (from a matched POI, else the building tag)
  commercial   business POIs and the building tag or landuse is commercial/retail
  mixed        business POIs in a residential context
  residential  apartments, house, residential, detached, terrace, or residential landuse
  industrial   building=industrial or landuse=industrial
  other        everything else, including a shop in an untagged building=yes

Commercial building tags: commercial, retail, supermarket, kiosk.
Commercial landuse: commercial, retail.
Residential building tags are the five named above. Residential landuse is
`residential`. A shop in a house or on residential landuse is mixed, not
commercial.
"""

from __future__ import annotations

from collections.abc import Iterable

from registry_import.civic import civic_rank

RESIDENTIAL_TAGS = frozenset(
    {"apartments", "house", "residential", "detached", "terrace"}
)
COMMERCIAL_TAGS = frozenset({"commercial", "retail", "supermarket", "kiosk"})
COMMERCIAL_LANDUSE = frozenset({"commercial", "retail"})

# building=* value -> CivicKind, when no matched civic POI says otherwise.
BUILDING_CIVIC: dict[str, str] = {
    "school": "school",
    "university": "university",
    "college": "college",
    "kindergarten": "kindergarten",
    "hospital": "hospital",
    "clinic": "clinic",
    "church": "place_of_worship",
    "chapel": "place_of_worship",
    "cathedral": "place_of_worship",
    "mosque": "place_of_worship",
    "synagogue": "place_of_worship",
    "temple": "place_of_worship",
    "shrine": "place_of_worship",
    "religious": "place_of_worship",
    "library": "library",
    "museum": "museum",
    "police": "police",
    "fire_station": "fire_station",
    "townhall": "townhall",
    "government": "townhall",
    "civic": "townhall",
    "public": "townhall",
    "bank": "bank",
    "post_office": "post_office",
}

# Fixed head of the business-category order. Everything else is alphabetical.
CATEGORY_HEAD: tuple[str, ...] = ("hotel", "groceries", "restaurant", "cafe", "bar")


def category_rank(category: str) -> tuple[int, str]:
    try:
        return (CATEGORY_HEAD.index(category), "")
    except ValueError:
        return (len(CATEGORY_HEAD), category)


def primary_category(categories: Iterable[str | None]) -> str | None:
    best: str | None = None
    best_rank: tuple[int, str] | None = None
    for category in categories:
        if not category:
            continue
        rank = category_rank(category)
        if best_rank is None or rank < best_rank:
            best = category
            best_rank = rank
    return best


def building_civic(building_tag: str | None) -> str | None:
    if not building_tag:
        return None
    return BUILDING_CIVIC.get(building_tag)


def _residential(building_tag: str | None, landuse: str | None) -> bool:
    return building_tag in RESIDENTIAL_TAGS or landuse == "residential"


def _commercial(building_tag: str | None, landuse: str | None) -> bool:
    return building_tag in COMMERCIAL_TAGS or landuse in COMMERCIAL_LANDUSE


def _industrial(building_tag: str | None, landuse: str | None) -> bool:
    return building_tag == "industrial" or landuse == "industrial"


def classify_plot(
    building_tag: str | None,
    landuse: str | None,
    categories: Iterable[str | None],
    civic_kinds: Iterable[str | None],
) -> tuple[str, str | None, str | None]:
    """Return (kind, category, civic_kind)."""
    category = primary_category(categories)
    civic: str | None = None
    civic_best: tuple[int, str] | None = None
    for kind in civic_kinds:
        if not kind:
            continue
        rank = civic_rank(kind)
        if civic_best is None or rank < civic_best:
            civic = kind
            civic_best = rank
    if civic is None:
        civic = building_civic(building_tag)

    if civic:
        plot_kind = "civic"
    elif category and _commercial(building_tag, landuse):
        plot_kind = "commercial"
    elif category and _residential(building_tag, landuse):
        plot_kind = "mixed"
    elif _residential(building_tag, landuse):
        plot_kind = "residential"
    elif _industrial(building_tag, landuse):
        plot_kind = "industrial"
    else:
        plot_kind = "other"
    return plot_kind, category, civic

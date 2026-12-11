"""Fixed enumerations from the domain contract."""

from __future__ import annotations

CATEGORIES: tuple[str, ...] = (
    "groceries",
    "cafe",
    "restaurant",
    "bar",
    "clothing",
    "home",
    "pharmacy",
    "vehicles",
    "electronics",
    "leisure",
    "hobby",
    "personal_care",
    "hotel",
)

HOBBIES: tuple[str, ...] = (
    "sport",
    "reading",
    "cinema",
    "music",
    "food",
    "nature",
    "shopping",
    "nightlife",
    "culture",
)

PRICE_LEVELS: tuple[str, ...] = ("budget", "standard", "premium")

# Used only when CityMetrics has no per-category NPC share. A contract gap:
# business_count is a single integer. 200 keeps a handful of openings inside
# the daily share-drop bound; the report labels the series as estimated.
NPC_BASELINE_PER_CATEGORY = 200

FALLBACK_ADJECTIVES: tuple[str, ...] = (
    "sunny",
    "brave",
    "quiet",
    "gentle",
    "bright",
    "calm",
    "golden",
    "silver",
)
FALLBACK_NOUNS: tuple[str, ...] = (
    "bear",
    "river",
    "maple",
    "fox",
    "otter",
    "robin",
    "swan",
    "oak",
)

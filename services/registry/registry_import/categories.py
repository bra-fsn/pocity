"""Business-category tags from config/businesses.yaml.

The osm map is read at runtime. This module does not keep a copy of it.
"""

from __future__ import annotations

import os
from pathlib import Path

import yaml

from registry_import.kind import category_rank
from registry_import.log import log


def businesses_path() -> Path:
    return Path(os.environ.get("BUSINESSES_PATH", "/config/businesses.yaml"))


def load_category_rows(path: Path | None = None) -> list[tuple[str, str, str]]:
    """Return (osm_key, osm_value, category) rows.

    If the same tag is listed for two categories, the better category rank
    wins and a warning is logged.
    """
    source = path or businesses_path()
    document = yaml.safe_load(source.read_text(encoding="utf-8"))
    categories = document.get("categories") or {}
    chosen: dict[tuple[str, str], str] = {}
    for name, body in categories.items():
        if not isinstance(body, dict):
            continue
        osm = body.get("osm") or {}
        if not isinstance(osm, dict):
            continue
        for key, values in osm.items():
            if not isinstance(values, list):
                continue
            for value in values:
                pair = (str(key), str(value))
                current = chosen.get(pair)
                if current is None or category_rank(str(name)) < category_rank(current):
                    if current is not None:
                        log(
                            "category_tag_conflict",
                            osm_key=pair[0],
                            osm_value=pair[1],
                            kept=name if category_rank(str(name)) < category_rank(current) else current,
                            dropped=current if category_rank(str(name)) < category_rank(current) else name,
                        )
                    chosen[pair] = str(name)
    return [(key, value, category) for (key, value), category in sorted(chosen.items())]


def poi_key_names(path: Path | None = None) -> list[str]:
    """OSM keys to keep on POIs: the spec keys, civic keys, and the yaml keys."""
    from registry_import.civic import CIVIC_TAGS

    keys = {
        "amenity",
        "shop",
        "tourism",
        "leisure",
        "office",
        "craft",
        "healthcare",
    }
    for key, _value, _kind in CIVIC_TAGS:
        keys.add(key)
    source = path or businesses_path()
    if source.is_file():
        for key, _value, _category in load_category_rows(source):
            keys.add(key)
    return sorted(keys)

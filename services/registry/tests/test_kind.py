"""Kind and category rules, kept in step with post.sql."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

from registry_import.civic import CIVIC_PRIORITY
from registry_import.kind import (
    BUILDING_CIVIC,
    CATEGORY_HEAD,
    COMMERCIAL_TAGS,
    RESIDENTIAL_TAGS,
    classify_plot,
    primary_category,
)

SQL = Path(__file__).resolve().parents[1] / "post.sql"


def _sql_string_set(pattern: str) -> set[str]:
    text = SQL.read_text(encoding="utf-8")
    match = re.search(pattern, text)
    if match is None:
        raise AssertionError(f"pattern not in post.sql: {pattern}")
    return set(re.findall(r"'([^']+)'", match.group(0)))


class KindTests(unittest.TestCase):
    def test_priority_order(self) -> None:
        self.assertEqual(primary_category(["bar", "cafe", "hotel"]), "hotel")
        self.assertEqual(primary_category(["pharmacy", "cafe"]), "cafe")
        self.assertEqual(primary_category(["pharmacy", "clothing"]), "clothing")
        self.assertIsNone(primary_category([None, ""]))

    def test_plot_kinds(self) -> None:
        cases = [
            (("retail", "commercial", ["cafe"], []), ("commercial", "cafe", None)),
            (("house", "residential", ["cafe"], []), ("mixed", "cafe", None)),
            (("yes", None, ["groceries"], []), ("other", "groceries", None)),
            (("retail", None, ["groceries", "cafe"], []), ("commercial", "groceries", None)),
            (("hotel", None, ["hotel"], []), ("other", "hotel", None)),
            (("office", None, [], ["townhall"]), ("civic", None, "townhall")),
            (("school", None, [], []), ("civic", None, "school")),
            (("church", None, [], []), ("civic", None, "place_of_worship")),
            (("apartments", None, [], []), ("residential", None, None)),
            (("industrial", None, [], []), ("industrial", None, None)),
            (("yes", None, [], []), ("other", None, None)),
            (("retail", None, ["cafe"], ["school"]), ("civic", "cafe", "school")),
            (("house", None, ["bar"], ["hospital", "school"]), ("civic", "bar", "hospital")),
        ]
        for args, expected in cases:
            with self.subTest(args=args):
                self.assertEqual(classify_plot(*args), expected)

    def test_sql_lists_match(self) -> None:
        commercial = _sql_string_set(
            r"b\.building_tag IN \('commercial', 'retail', 'supermarket', 'kiosk'\)"
        )
        self.assertEqual(commercial, set(COMMERCIAL_TAGS))
        residential = _sql_string_set(
            r"b\.building_tag IN \('apartments', 'house', 'residential', 'detached', 'terrace'\)"
        )
        self.assertEqual(residential, set(RESIDENTIAL_TAGS))
        text = SQL.read_text(encoding="utf-8")
        civic = dict(re.findall(r"WHEN '([^']+)' THEN '([^']+)'", text.split("pg_temp.building_civic", 1)[1].split("END", 1)[0]))
        self.assertEqual(civic, BUILDING_CIVIC)
        head = re.findall(
            r"WHEN '(hotel|groceries|restaurant|cafe|bar)' THEN (\d+)",
            text,
        )
        order = [name for name, _rank in sorted(set(head), key=lambda item: int(item[1]))]
        self.assertEqual(tuple(order), CATEGORY_HEAD)
        civic_order = re.findall(
            r"WHEN '(hospital|university|school|college|kindergarten|townhall|police|fire_station|library|museum|place_of_worship|clinic|bank|post_office)' THEN (\d+)",
            text,
        )
        ranked = [name for name, _rank in sorted(set(civic_order), key=lambda item: int(item[1]))]
        self.assertEqual(tuple(ranked), CIVIC_PRIORITY)


if __name__ == "__main__":
    unittest.main()

"""Category rows come from businesses.yaml, not a copied table."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from registry_import.categories import load_category_rows, poi_key_names

ROOT = Path(__file__).resolve().parents[3]
BUSINESSES = ROOT / "config" / "businesses.yaml"


class CategoryTests(unittest.TestCase):
    def test_live_yaml(self) -> None:
        rows = {(key, value): category for key, value, category in load_category_rows(BUSINESSES)}
        self.assertEqual(rows[("amenity", "cafe")], "cafe")
        self.assertEqual(rows[("shop", "supermarket")], "groceries")
        self.assertEqual(rows[("tourism", "hotel")], "hotel")
        self.assertEqual(rows[("amenity", "pharmacy")], "pharmacy")
        self.assertNotIn(("amenity", "school"), rows)
        keys = poi_key_names(BUSINESSES)
        for key in ("amenity", "shop", "tourism", "leisure", "office", "craft", "healthcare"):
            self.assertIn(key, keys)

    def test_conflict_keeps_better_rank(self) -> None:
        document = """
categories:
  cafe:
    osm:
      amenity: ["cafe"]
  hotel:
    osm:
      amenity: ["cafe"]
"""
        with tempfile.NamedTemporaryFile("w", suffix=".yaml", delete=False) as handle:
            handle.write(document)
            path = Path(handle.name)
        try:
            rows = {(key, value): category for key, value, category in load_category_rows(path)}
        finally:
            path.unlink()
        self.assertEqual(rows[("amenity", "cafe")], "hotel")


if __name__ == "__main__":
    unittest.main()

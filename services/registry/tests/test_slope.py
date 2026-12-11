"""Terrarium decode and the slope formula."""

from __future__ import annotations

import math
import os
import tempfile
import unittest
from pathlib import Path

import numpy as np
from PIL import Image

from registry_import.slope import (
    decode_png,
    decode_terrarium,
    is_buildable,
    max_slope_deg,
    sample_many,
    slope_degrees,
    tile_of,
)


def _encode(elevation: float) -> tuple[int, int, int]:
    raw = elevation + 32768.0
    red = int(raw // 256)
    green = int(raw - red * 256)
    blue = int(round((raw - red * 256 - green) * 256))
    return red, green, min(blue, 255)


class SlopeTests(unittest.TestCase):
    def test_decode_known_elevation(self) -> None:
        rgb = np.zeros((4, 4, 3), dtype=np.uint8)
        rgb[1, 2] = _encode(123.5)
        elev = decode_terrarium(rgb)
        self.assertAlmostEqual(float(elev[1, 2]), 123.5, places=2)

    def test_decode_png_roundtrip(self) -> None:
        image = Image.new("RGB", (256, 256), _encode(42))
        with tempfile.NamedTemporaryFile(suffix=".png") as handle:
            image.save(handle, format="PNG")
            handle.flush()
            elev = decode_png(Path(handle.name).read_bytes())
        self.assertEqual(elev.shape, (256, 256))
        self.assertAlmostEqual(float(elev[10, 20]), 42.0, places=2)

    def test_formula(self) -> None:
        self.assertAlmostEqual(slope_degrees(0, 10, 10), 45.0, places=5)
        self.assertAlmostEqual(slope_degrees(0, 10, 3), math.degrees(math.atan(2)), places=5)
        self.assertTrue(is_buildable(8, 8, False))
        self.assertFalse(is_buildable(8.01, 8, False))
        self.assertFalse(is_buildable(1, 8, True))

    def test_bilinear_pixel_center(self) -> None:
        grid = np.arange(256 * 256, dtype=np.float32).reshape(256, 256)
        tiles = {(0, 0): grid}
        gx = np.asarray([10.5], dtype=np.float64)
        gy = np.asarray([20.5], dtype=np.float64)
        sampled = sample_many(tiles, gx, gy)
        self.assertAlmostEqual(float(sampled[0]), float(grid[20, 10]), places=3)

    def test_bilinear_midpoint(self) -> None:
        grid = np.zeros((256, 256), dtype=np.float32)
        grid[:, 10] = 0
        grid[:, 11] = 10
        tiles = {(0, 0): grid}
        # Global 11.0 is the edge between pixel columns 10 and 11.
        gx = np.asarray([11.0], dtype=np.float64)
        gy = np.asarray([5.5], dtype=np.float64)
        sampled = sample_many(tiles, gx, gy)
        self.assertAlmostEqual(float(sampled[0]), 5.0, places=3)

    def test_tile_of_budapest(self) -> None:
        tx, ty = tile_of(19.04, 47.50)
        self.assertGreater(tx, 0)
        self.assertGreater(ty, 0)
        self.assertLess(tx, 16384)
        self.assertLess(ty, 16384)

    def test_rules_default_and_file(self) -> None:
        previous = os.environ.get("RULES_PATH")
        os.environ["RULES_PATH"] = "/tmp/terrastead-t05-missing-rules.yaml"
        try:
            self.assertEqual(max_slope_deg(), 8.0)
            with tempfile.NamedTemporaryFile("w", suffix=".yaml", delete=False) as handle:
                handle.write("max_build_slope_deg: 6.5\n")
                path = handle.name
            os.environ["RULES_PATH"] = path
            self.assertEqual(max_slope_deg(), 6.5)
        finally:
            if previous is None:
                os.environ.pop("RULES_PATH", None)
            else:
                os.environ["RULES_PATH"] = previous


if __name__ == "__main__":
    unittest.main()

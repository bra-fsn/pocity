"""Unit tests for header parsing, skip rules, and the MVT layer walk."""

from __future__ import annotations

import gzip
import struct
import unittest

import mvt
import pmtiles_meta


def _varint(number: int) -> bytes:
    out = bytearray()
    while True:
        piece = number & 0x7F
        number >>= 7
        if number:
            out.append(piece | 0x80)
        else:
            out.append(piece)
            return bytes(out)


def _bytes_field(field: int, payload: bytes) -> bytes:
    return _varint((field << 3) | 2) + _varint(len(payload)) + payload


def _header(
    minzoom: int = 0,
    maxzoom: int = 14,
    bounds: tuple[int, int, int, int] = (74_000_000, 437_000_000, 75_000_000, 438_000_000),
) -> bytes:
    blob = bytearray(pmtiles_meta.HEADER_LEN)
    blob[:7] = pmtiles_meta.PMTILES_MAGIC
    blob[7] = 3
    blob[100] = minzoom
    blob[101] = maxzoom
    struct.pack_into("<iiii", blob, 102, *bounds)
    return bytes(blob)


class HeaderTests(unittest.TestCase):
    def test_bounds_and_zooms(self) -> None:
        header = pmtiles_meta.read_header(_header())
        self.assertEqual(header["minzoom"], 0)
        self.assertEqual(header["maxzoom"], 14)
        self.assertEqual(header["bbox"], [7.4, 43.7, 7.5, 43.8])

    def test_negative_bounds(self) -> None:
        header = pmtiles_meta.read_header(
            _header(bounds=(-1_800_000_000, -900_000_000, 1_800_000_000, 900_000_000))
        )
        self.assertEqual(header["bbox"], [-180.0, -90.0, 180.0, 90.0])

    def test_rejects_other_magic(self) -> None:
        with self.assertRaises(pmtiles_meta.PmtilesError):
            pmtiles_meta.read_header(b"not-a-tile")


class SkipTests(unittest.TestCase):
    def test_skip_when_md5_version_and_object_match(self) -> None:
        manifest = {"extract_md5": "abc", "planetiler": "0.10.2"}
        self.assertTrue(pmtiles_meta.should_skip(manifest, "abc", "0.10.2", True))

    def test_rebuild_when_extract_checksum_or_jar_changes(self) -> None:
        manifest = {"extract_md5": "abc", "planetiler": "0.10.2"}
        self.assertFalse(pmtiles_meta.should_skip(manifest, "def", "0.10.2", True))
        self.assertFalse(pmtiles_meta.should_skip(manifest, "abc", "0.11.2", True))
        self.assertFalse(pmtiles_meta.should_skip(manifest, "abc", "0.10.2", False))
        self.assertFalse(pmtiles_meta.should_skip(None, "abc", "0.10.2", True))

    def test_sidecar_reupload(self) -> None:
        sidecar = {"extract_md5": "abc", "planetiler": "0.10.2", "bytes": 10}
        self.assertTrue(pmtiles_meta.sidecar_matches(sidecar, "abc", "0.10.2", 10))
        self.assertFalse(pmtiles_meta.sidecar_matches(sidecar, "abc", "0.10.2", 11))


class PartTests(unittest.TestCase):
    def test_planet_sized_archive_stays_within_s3_limits(self) -> None:
        total = 120 * 1024**3
        sizes = pmtiles_meta.part_sizes(total)
        self.assertLessEqual(len(sizes), pmtiles_meta.MAX_PARTS)
        self.assertEqual(sum(sizes), total)
        self.assertTrue(all(size >= pmtiles_meta.MIN_PART_BYTES for size in sizes[:-1]))

    def test_small_archive_is_one_part(self) -> None:
        self.assertEqual(pmtiles_meta.part_sizes(1024), [1024])

    def test_rejects_too_many_parts(self) -> None:
        with self.assertRaises(pmtiles_meta.PmtilesError):
            pmtiles_meta.part_sizes(pmtiles_meta.MAX_PARTS * pmtiles_meta.PART_BYTES + 1)


class MvtTests(unittest.TestCase):
    def test_layer_name_keys_and_feature_count(self) -> None:
        feature = _bytes_field(1, b"feature")
        layer = b"".join(
            [
                _bytes_field(1, b"building"),
                _bytes_field(2, feature),
                _bytes_field(2, feature),
                _bytes_field(3, b"render_height"),
                _bytes_field(3, b"name:en"),
            ]
        )
        tile = _bytes_field(3, layer)
        summary = mvt.layer_summary(gzip.compress(tile))
        self.assertEqual(summary[0]["name"], "building")
        self.assertEqual(summary[0]["features"], 2)
        self.assertEqual(summary[0]["keys"], ["render_height", "name:en"])

    def test_empty_tile(self) -> None:
        self.assertEqual(mvt.layer_summary(b""), [])


if __name__ == "__main__":
    unittest.main()

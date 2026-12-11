"""PMTiles v3 header fields and the basemap skip decision.

The header layout is the PMTiles v3 spec: magic, then little-endian fields,
with zoom at bytes 100–101 and the bounds as int32 E7 degrees at byte 102.
"""

from __future__ import annotations

import struct
from pathlib import Path
from typing import Any

PMTILES_MAGIC = b"PMTiles"
HEADER_LEN = 127
PART_BYTES = 64 * 1024 * 1024
MIN_PART_BYTES = 5 * 1024 * 1024
MAX_PARTS = 10_000


class PmtilesError(ValueError):
    """The archive header is not a PMTiles v3 file we can publish."""


def read_header_file(path: Path) -> dict[str, Any]:
    """Read the 127-byte header without loading the archive."""
    with path.open("rb") as handle:
        blob = handle.read(HEADER_LEN)
    return read_header(blob)


def read_header(blob: bytes) -> dict[str, Any]:
    """Return minzoom, maxzoom, and bbox [west, south, east, north] in degrees."""
    if len(blob) < HEADER_LEN or blob[:7] != PMTILES_MAGIC:
        raise PmtilesError("archive does not start with PMTiles")
    version = blob[7]
    if version != 3:
        raise PmtilesError(f"unsupported pmtiles version {version}")
    min_lon, min_lat, max_lon, max_lat = struct.unpack_from("<iiii", blob, 102)
    return {
        "minzoom": blob[100],
        "maxzoom": blob[101],
        "bbox": [_e7(min_lon), _e7(min_lat), _e7(max_lon), _e7(max_lat)],
    }


def should_skip(
    manifest: dict[str, Any] | None,
    extract_md5: str,
    planetiler: str,
    basemap_exists: bool,
) -> bool:
    """True when S3 already has this extract built with this Planetiler jar."""
    if manifest is None or not basemap_exists:
        return False
    return (
        manifest.get("extract_md5") == extract_md5
        and manifest.get("planetiler") == planetiler
    )


def sidecar_matches(
    sidecar: dict[str, Any] | None,
    extract_md5: str,
    planetiler: str,
    size: int,
) -> bool:
    """True when a finished local archive can be uploaded without rebuilding."""
    if not sidecar or size <= 0:
        return False
    return (
        sidecar.get("extract_md5") == extract_md5
        and sidecar.get("planetiler") == planetiler
        and sidecar.get("bytes") == size
    )


def part_sizes(total: int, part_bytes: int = PART_BYTES) -> list[int]:
    """Byte length of each multipart part, last part shorter.

    S3 allows at most 10_000 parts, and every part except the last must be
    at least 5 MiB. A single smaller part is the whole object.
    """
    if total < 0:
        raise PmtilesError("negative object size")
    if part_bytes < MIN_PART_BYTES:
        raise PmtilesError("part size is below the 5 MiB S3 minimum")
    if total == 0:
        return [0]
    count = (total + part_bytes - 1) // part_bytes
    if count > MAX_PARTS:
        raise PmtilesError(f"object needs {count} parts, above the {MAX_PARTS} limit")
    sizes = [part_bytes] * (count - 1)
    last = total - part_bytes * (count - 1)
    sizes.append(last)
    return sizes


def _e7(value: int) -> float:
    return value / 10_000_000

"""List layers in one Mapbox Vector Tile.

Enough to check a PMTiles extract: layer names, feature counts, and the
layer's key dictionary. Not a geometry decoder.
"""

from __future__ import annotations

import gzip
import json
import sys
from typing import Any


class MvtError(ValueError):
    """The bytes are not a vector tile we can walk."""


def layer_summary(tile: bytes) -> list[dict[str, Any]]:
    """Return `{name, features, keys}` for each layer, in file order."""
    raw = _gunzip(tile)
    if not raw:
        return []
    layers: list[dict[str, Any]] = []
    for field, payload in _length_fields(_fields(raw)):
        if field != 3:
            continue
        name = ""
        features = 0
        keys: list[str] = []
        for sub, value in _fields(payload):
            if sub == 1 and isinstance(value, bytes):
                name = value.decode("utf-8", "replace")
            elif sub == 2 and isinstance(value, bytes):
                features += 1
            elif sub == 3 and isinstance(value, bytes):
                keys.append(value.decode("utf-8", "replace"))
        layers.append({"name": name, "features": features, "keys": keys})
    return layers


def _gunzip(tile: bytes) -> bytes:
    if len(tile) >= 2 and tile[:2] == b"\x1f\x8b":
        try:
            return gzip.decompress(tile)
        except OSError as exc:
            raise MvtError("gzip member is truncated") from exc
    return tile


def _fields(data: bytes) -> list[tuple[int, int | bytes]]:
    out: list[tuple[int, int | bytes]] = []
    index = 0
    size = len(data)
    while index < size:
        key, index = _varint(data, index)
        field = key >> 3
        wire = key & 7
        if field == 0:
            raise MvtError("protobuf field number is 0")
        if wire == 0:
            value, index = _varint(data, index)
            out.append((field, value))
        elif wire == 2:
            length, index = _varint(data, index)
            end = index + length
            if length < 0 or end > size:
                raise MvtError("protobuf length overruns the buffer")
            out.append((field, data[index:end]))
            index = end
        elif wire == 5:
            index = _skip(index, 4, size)
        elif wire == 1:
            index = _skip(index, 8, size)
        else:
            raise MvtError(f"unsupported protobuf wire type {wire}")
    return out


def _length_fields(fields: list[tuple[int, int | bytes]]) -> list[tuple[int, bytes]]:
    selected: list[tuple[int, bytes]] = []
    for field, value in fields:
        if isinstance(value, bytes):
            selected.append((field, value))
    return selected


def _varint(data: bytes, index: int) -> tuple[int, int]:
    number = 0
    shift = 0
    size = len(data)
    while index < size and shift < 64:
        byte = data[index]
        index += 1
        number |= (byte & 0x7F) << shift
        if byte < 128:
            return number, index
        shift += 7
    raise MvtError("truncated protobuf varint")


def _skip(index: int, width: int, size: int) -> int:
    end = index + width
    if end > size:
        raise MvtError("protobuf fixed field overruns the buffer")
    return end


def main() -> None:
    summary = layer_summary(sys.stdin.buffer.read())
    json.dump(summary, sys.stdout, indent=2)
    sys.stdout.write("\n")


if __name__ == "__main__":
    try:
        main()
    except MvtError as exc:
        print(json.dumps({"level": "error", "msg": str(exc)}), file=sys.stderr)
        sys.exit(1)

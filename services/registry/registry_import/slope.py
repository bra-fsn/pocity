"""Sample Terrarium elevation and write slope, base elevation, and buildable."""

from __future__ import annotations

import io
import math
import os
import time
import urllib.error
import urllib.request
from collections import OrderedDict
from pathlib import Path

import numpy as np
import psycopg
import yaml
from PIL import Image

from registry_import.db import connect
from registry_import.log import log
from registry_import.phases import phase

Z = 14
TILE_PIXELS = 256
UA = "terrastead-registry/1"
DEFAULT_TEMPLATE = "https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png"

READ_SQL = """
SELECT
    plot_id,
    GREATEST(ST_Length(ST_BoundingDiagonal(geom)::geography), 0) AS diameter_m,
    in_water,
    ST_X(centroid) AS clon,
    ST_Y(centroid) AS clat,
    (
        SELECT array_agg(ARRAY[ST_X(dumped.geom), ST_Y(dumped.geom)])
        FROM ST_DumpPoints(geom) AS dumped
    ) AS pts
FROM registry.buildings
ORDER BY
    floor(
        (
            1.0 - ln(
                tan(radians(LEAST(GREATEST(ST_Y(centroid), -85.0), 85.0)))
                + 1.0 / cos(radians(LEAST(GREATEST(ST_Y(centroid), -85.0), 85.0)))
            ) / pi()
        ) / 2.0 * 16384
    )::int,
    floor((ST_X(centroid) + 180.0) / 360.0 * 16384)::int,
    plot_id
"""


def max_slope_deg() -> float:
    path = Path(os.environ.get("RULES_PATH", "/config/rules.yaml"))
    if not path.is_file():
        return 8.0
    document = yaml.safe_load(path.read_text(encoding="utf-8"))
    return float(document["max_build_slope_deg"])


def decode_terrarium(rgb: np.ndarray) -> np.ndarray:
    """Elevation in metres. rgb is uint8 with shape (H, W, 3)."""
    values = rgb.astype(np.float32, copy=False)
    return values[..., 0] * 256.0 + values[..., 1] + values[..., 2] / 256.0 - 32768.0


def decode_png(data: bytes) -> np.ndarray:
    image = Image.open(io.BytesIO(data)).convert("RGB")
    array = np.asarray(image)
    if array.shape[0] < TILE_PIXELS or array.shape[1] < TILE_PIXELS:
        raise ValueError(f"terrarium tile is {array.shape}")
    return decode_terrarium(array)


def slope_degrees(elev_min: float, elev_max: float, diameter_m: float) -> float:
    span = elev_max - elev_min
    if span < 0:
        span = 0.0
    denom = diameter_m if diameter_m > 5.0 else 5.0
    return math.degrees(math.atan(span / denom))


def is_buildable(slope: float, limit: float, in_water: bool) -> bool:
    return slope <= limit and not in_water


def global_pixels(lon: np.ndarray, lat: np.ndarray, z: int = Z) -> tuple[np.ndarray, np.ndarray]:
    scale = float(2**z * TILE_PIXELS)
    lat_c = np.clip(lat.astype(np.float64), -85.05112878, 85.05112878)
    lat_r = np.radians(lat_c)
    x = (lon.astype(np.float64) + 180.0) / 360.0 * scale
    y = (1.0 - np.log(np.tan(lat_r) + 1.0 / np.cos(lat_r)) / np.pi) / 2.0 * scale
    return x, y


def tile_of(lon: float, lat: float, z: int = Z) -> tuple[int, int]:
    gx, gy = global_pixels(np.asarray([lon]), np.asarray([lat]), z)
    n = 2**z
    tx = int(np.floor(gx[0] / TILE_PIXELS))
    ty = int(np.floor(gy[0] / TILE_PIXELS))
    return min(max(tx, 0), n - 1), min(max(ty, 0), n - 1)


def tiles_for_pixels(gx: np.ndarray, gy: np.ndarray) -> set[tuple[int, int]]:
    x0 = np.floor(gx - 0.5).astype(np.int64)
    y0 = np.floor(gy - 0.5).astype(np.int64)
    xs = np.concatenate((x0, x0 + 1))
    ys = np.concatenate((y0, y0 + 1))
    tx = np.floor_divide(xs, TILE_PIXELS)
    ty = np.floor_divide(ys, TILE_PIXELS)
    packed = np.unique(tx * np.int64(1_000_003) + ty)
    keys: set[tuple[int, int]] = set()
    for value in packed.tolist():
        keys.add((int(value // 1_000_003), int(value % 1_000_003)))
    return keys


def sample_many(
    tiles: dict[tuple[int, int], np.ndarray | None],
    gx: np.ndarray,
    gy: np.ndarray,
) -> np.ndarray:
    """Bilinear sample. Pixel centers sit on integer+0.5 in global pixel space."""
    x = gx - 0.5
    y = gy - 0.5
    x0 = np.floor(x).astype(np.int64)
    y0 = np.floor(y).astype(np.int64)
    dx = (x - x0).astype(np.float32)
    dy = (y - y0).astype(np.float32)

    def gather(ix: np.ndarray, iy: np.ndarray) -> np.ndarray:
        tx = np.floor_divide(ix, TILE_PIXELS)
        ty = np.floor_divide(iy, TILE_PIXELS)
        lx = np.remainder(ix, TILE_PIXELS)
        ly = np.remainder(iy, TILE_PIXELS)
        out = np.full(ix.shape, np.nan, dtype=np.float32)
        packed = tx * np.int64(1_000_003) + ty
        for value in np.unique(packed).tolist():
            key = (int(value // 1_000_003), int(value % 1_000_003))
            grid = tiles.get(key)
            if grid is None:
                continue
            mask = packed == value
            out[mask] = grid[ly[mask], lx[mask]]
        return out

    p00 = gather(x0, y0)
    p10 = gather(x0 + 1, y0)
    p01 = gather(x0, y0 + 1)
    p11 = gather(x0 + 1, y0 + 1)
    return (
        (1.0 - dx) * (1.0 - dy) * p00
        + dx * (1.0 - dy) * p10
        + (1.0 - dx) * dy * p01
        + dx * dy * p11
    )


class TileStore:
    def __init__(self) -> None:
        root = Path(os.environ.get("TILECACHE", "/tilecache"))
        self.root = root / "terrarium" / str(Z)
        template = os.environ.get("TERRARIUM_URL", DEFAULT_TEMPLATE)
        self.template = template
        self.memory: OrderedDict[tuple[int, int], np.ndarray | None] = OrderedDict()
        self.capacity = int(os.environ.get("SLOPE_TILE_CACHE", "48"))
        self.fetched = 0
        self.hits = 0
        self.missing = 0
        workers = int(os.environ.get("SLOPE_FETCH_PARALLEL", "8"))
        self.workers = min(8, max(1, workers))

    def path(self, tx: int, ty: int) -> Path:
        return self.root / str(tx) / f"{ty}.png"

    def _remember(self, key: tuple[int, int], grid: np.ndarray | None) -> None:
        self.memory[key] = grid
        self.memory.move_to_end(key)
        while len(self.memory) > self.capacity:
            self.memory.popitem(last=False)

    def get(self, key: tuple[int, int]) -> np.ndarray | None:
        if key in self.memory:
            self.memory.move_to_end(key)
            self.hits += 1
            return self.memory[key]
        path = self.path(*key)
        if path.is_file() and path.stat().st_size > 0:
            try:
                grid = decode_png(path.read_bytes())
            except (OSError, ValueError) as exc:
                log("tile_decode_failed", tile=list(key), error=str(exc))
                grid = None
            self._remember(key, grid)
            self.hits += 1
            return grid
        return None

    def ensure(self, keys: set[tuple[int, int]]) -> dict[tuple[int, int], np.ndarray | None]:
        from concurrent.futures import ThreadPoolExecutor

        loaded: dict[tuple[int, int], np.ndarray | None] = {}
        needed: list[tuple[int, int]] = []
        for key in keys:
            if key in self.memory or self.path(*key).is_file():
                loaded[key] = self.get(key)
            else:
                needed.append(key)
        if not needed:
            return loaded
        with ThreadPoolExecutor(max_workers=self.workers) as pool:
            for key, grid in pool.map(self._fetch, needed):
                if grid is None:
                    self.missing += 1
                else:
                    self.fetched += 1
                self._remember(key, grid)
                loaded[key] = grid
        return loaded

    def _fetch(self, key: tuple[int, int]) -> tuple[tuple[int, int], np.ndarray | None]:
        tx, ty = key
        url = self.template.format(z=Z, x=tx, y=ty)
        data = http_get(url)
        if data is None:
            return key, None
        path = self.path(tx, ty)
        path.parent.mkdir(parents=True, exist_ok=True)
        partial = path.with_suffix(".partial")
        partial.write_bytes(data)
        partial.replace(path)
        try:
            return key, decode_png(data)
        except (OSError, ValueError) as exc:
            log("tile_decode_failed", tile=[tx, ty], error=str(exc))
            return key, None


def http_get(url: str) -> bytes | None:
    request = urllib.request.Request(url, headers={"User-Agent": UA})
    delay = 1.0
    last: Exception | None = None
    for _attempt in range(4):
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                return response.read()
        except urllib.error.HTTPError as exc:
            if exc.code == 404:
                return None
            last = exc
        except urllib.error.URLError as exc:
            last = exc
        time.sleep(delay)
        delay *= 2
    log("tile_fetch_failed", url=url, error=str(last))
    return None


def _as_float(value: object) -> float | None:
    if value is None:
        return None
    number = float(value)
    if not math.isfinite(number):
        return None
    return number


def score_batch(
    rows: list[tuple],
    store: TileStore,
    limit: float,
) -> list[tuple[str, float | None, float | None, bool | None]]:
    plot_ids: list[str] = []
    diameters: list[float] = []
    water: list[bool] = []
    coords: list[tuple[float, float]] = []
    owners: list[int] = []
    for index, row in enumerate(rows):
        plot_id, diameter, in_water, clon, clat, pts = row
        plot_ids.append(plot_id)
        diameters.append(float(diameter or 0))
        water.append(bool(in_water))
        owners.append(index)
        coords.append((float(clon), float(clat)))
        if pts:
            for point in pts:
                owners.append(index)
                coords.append((float(point[0]), float(point[1])))
    lon = np.asarray([item[0] for item in coords], dtype=np.float64)
    lat = np.asarray([item[1] for item in coords], dtype=np.float64)
    gx, gy = global_pixels(lon, lat)
    tiles = store.ensure(tiles_for_pixels(gx, gy))
    elev = sample_many(tiles, gx, gy)
    bid = np.asarray(owners, dtype=np.int64)
    valid = np.isfinite(elev)
    mins = np.full(len(rows), np.inf, dtype=np.float64)
    maxs = np.full(len(rows), -np.inf, dtype=np.float64)
    if valid.any():
        np.minimum.at(mins, bid[valid], elev[valid])
        np.maximum.at(maxs, bid[valid], elev[valid])
    updates: list[tuple[str, float | None, float | None, bool | None]] = []
    for index, plot_id in enumerate(plot_ids):
        if not math.isfinite(mins[index]):
            updates.append((plot_id, None, None, None))
            continue
        base = float(mins[index])
        slope = slope_degrees(base, float(maxs[index]), diameters[index])
        updates.append((plot_id, base, slope, is_buildable(slope, limit, water[index])))
    return updates


def write_updates(updates: list[tuple[str, float | None, float | None, bool | None]]) -> None:
    if not updates:
        return
    with connect() as conn:
        with conn.cursor() as cur:
            cur.execute(
                """
                CREATE TEMP TABLE slope_stage (
                    plot_id text PRIMARY KEY,
                    base_m real,
                    slope_deg real,
                    buildable boolean
                ) ON COMMIT DROP
                """
            )
            with cur.copy(
                "COPY slope_stage (plot_id, base_m, slope_deg, buildable) FROM STDIN"
            ) as copy:
                for plot_id, base, slope, buildable in updates:
                    copy.write_row((plot_id, _as_float(base), _as_float(slope), buildable))
            cur.execute(
                """
                UPDATE registry.buildings AS b
                SET base_m = s.base_m,
                    slope_deg = s.slope_deg,
                    buildable = s.buildable
                FROM slope_stage AS s
                WHERE b.plot_id = s.plot_id
                """
            )


def run_slope() -> None:
    limit = max_slope_deg()
    batch = int(os.environ.get("SLOPE_BATCH", "2000"))
    store = TileStore()
    log("slope_start", max_slope_deg=limit, batch=batch)
    read = psycopg.connect(os.environ["DATABASE_URL"], application_name="registry-slope-read")
    seen = 0
    try:
        with read.cursor(name="slope_buildings") as cur:
            cur.itersize = batch
            cur.execute(READ_SQL)
            group: list[tuple] = []
            group_tile: tuple[int, int] | None = None
            for row in cur:
                tile = tile_of(float(row[3]), float(row[4]))
                if group and (tile != group_tile or len(group) >= batch):
                    write_updates(score_batch(group, store, limit))
                    seen += len(group)
                    group = []
                    if seen % 50000 < batch:
                        log(
                            "slope_progress",
                            buildings=seen,
                            tiles_fetched=store.fetched,
                            tile_hits=store.hits,
                        )
                group.append(row)
                group_tile = tile
            if group:
                write_updates(score_batch(group, store, limit))
                seen += len(group)
    finally:
        read.rollback()
        read.close()
    log(
        "slope_done",
        buildings=seen,
        tiles_fetched=store.fetched,
        tiles_missing=store.missing,
        max_slope_deg=limit,
    )


def main() -> None:
    with phase("slope"):
        run_slope()


if __name__ == "__main__":
    main()

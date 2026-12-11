#!/usr/bin/env python3
"""GFS 0.25 deg -> weather frames (a.png, b.png per valid hour). See docs/explanation/weather.md.

Fetches only the needed messages with HTTP byte ranges (driven by the .idx
files), decodes them with ecCodes, packs two RGBA PNGs per hour and writes
latest.json last.

Output goes to object storage when WX_OUTPUT=s3 (the compose default), or to
a local directory when WX_OUTPUT=dir. The manifest is written only after
every frame is in place. In loop mode the process also subscribes to NATS
admin.weather.run and starts a bake when a message arrives.

MIRROR: the encodings below are the same as web/js/weather/codec.js.
Change both together.
"""

from __future__ import annotations

import argparse
import asyncio
import concurrent.futures as cf
import datetime as dt
import json
import math
import os
import random
import re
import shutil
import sys
import threading
import time
import traceback
import urllib.error
import urllib.request
from typing import Protocol

import numpy as np
from PIL import Image

BASE = "https://noaa-gfs-bdp-pds.s3.amazonaws.com"
UA = "terrastead-weather-bake/1 (local weather frames)"
CONCURRENCY = 4
RETRIES = 4
KEEP_CYCLES = 2
MANIFEST_NAME = "latest.json"
MANIFEST_KEY = "wx/latest.json"
FRAME_CACHE = "public, max-age=31536000, immutable"
MANIFEST_CACHE = "max-age=300"
FRAME_TYPE = "image/png"
MANIFEST_TYPE = "application/json"
CYCLE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}Z$")

# ---- encodings (mirror of web/js/weather/codec.js) ----
GRID = {"w": 1440, "h": 721, "lon0": -180, "lat0": 90, "res": 0.25}
PRECIP_REF = 0.1  # mm/h
PRECIP_MAX = 50.0  # mm/h
LOG_MAX = math.log1p(PRECIP_MAX / PRECIP_REF)
VIS_REF = 50.0  # m, knee of the visibility log scale
VIS_MAX = 25000.0  # m -> 255
VIS_LOG_MAX = math.log1p(VIS_MAX / VIS_REF)
CAPE_FULL = 1500.0  # J/kg
THUNDER_PRECIP_FULL = 1.0  # mm/h
TYPE_NONE, TYPE_RAIN, TYPE_SNOW, TYPE_FREEZING = 0, 1, 2, 3

# (idx variable, idx level) -> key. Levels must match exactly: "TMP:2 mb" would
# otherwise collide with "TMP:2 m above ground".
WANTED = {
    ("TCDC", "entire atmosphere"): "tcdc",
    ("PRATE", "surface"): "prate",
    ("CRAIN", "surface"): "crain",
    ("CSNOW", "surface"): "csnow",
    ("CFRZR", "surface"): "cfrzr",
    ("CICEP", "surface"): "cicep",
    ("TMP", "2 m above ground"): "tmp",
    ("UGRD", "10 m above ground"): "ugrd",
    ("VGRD", "10 m above ground"): "vgrd",
    ("VIS", "surface"): "vis",
    ("CAPE", "surface"): "cape",
}

stats = {"bytes": 0, "requests": 0}
_stats_lock = threading.Lock()


def log(msg: str, *, level: str = "info", **fields: object) -> None:
    rec: dict[str, object] = {
        "ts": dt.datetime.now(dt.UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "level": level,
        "msg": msg,
    }
    rec.update(fields)
    print(json.dumps(rec, default=str), flush=True)


def _add_stat(nbytes: int) -> None:
    with _stats_lock:
        stats["requests"] += 1
        stats["bytes"] += nbytes


def _reset_stats() -> None:
    with _stats_lock:
        stats["bytes"] = 0
        stats["requests"] = 0


def _stat_snapshot() -> tuple[int, int]:
    with _stats_lock:
        return int(stats["bytes"]), int(stats["requests"])


def http(
    url: str, rng: tuple[int, int | None] | None = None, method: str = "GET"
) -> tuple[int, bytes]:
    last: Exception | None = None
    for attempt in range(RETRIES):
        server_delay = 0.0
        try:
            req = urllib.request.Request(url, method=method, headers={"User-Agent": UA})
            if rng:
                end = "" if rng[1] is None else str(rng[1])
                req.add_header("Range", f"bytes={rng[0]}-{end}")
            with urllib.request.urlopen(req, timeout=60) as resp:
                data = resp.read() if method == "GET" else b""
                _add_stat(len(data))
                return int(resp.status), data
        except urllib.error.HTTPError as exc:
            if exc.code in (403, 404):
                return exc.code, b""
            last = exc
            if exc.code == 429:
                try:
                    server_delay = min(120.0, max(0.0, float(exc.headers.get("Retry-After", ""))))
                except (TypeError, ValueError):
                    pass
        except Exception as exc:  # noqa: BLE001 - network flakiness, retried
            last = exc
        base = max(1.5 * (attempt + 1), server_delay)
        time.sleep(base + random.uniform(0.0, 0.25 * base))
    raise RuntimeError(f"{url}: {last}")


def key_for(cycle: dt.datetime, step: int) -> str:
    return (
        f"{BASE}/gfs.{cycle:%Y%m%d}/{cycle:%H}/atmos/"
        f"gfs.t{cycle:%H}z.pgrb2.0p25.f{step:03d}"
    )


def cycle_name(cycle: dt.datetime) -> str:
    return cycle.strftime("%Y-%m-%dT%HZ")


def valid_name(cycle: dt.datetime, step: int) -> str:
    return (cycle + dt.timedelta(hours=step)).strftime("%Y-%m-%dT%HZ")


def slot_cycle(when: dt.datetime | None = None) -> dt.datetime:
    now = (when or dt.datetime.now(dt.UTC)).replace(
        minute=0, second=0, microsecond=0
    )
    return now.replace(hour=now.hour - now.hour % 6)


def find_cycle(steps: int) -> dt.datetime | None:
    current = slot_cycle()
    for _ in range(8):
        status, _ = http(key_for(current, steps - 1) + ".idx", method="HEAD")
        if status == 200:
            return current
        current -= dt.timedelta(hours=6)
    return None


def parse_idx(text: str) -> list[tuple[int, str, str, str]]:
    """Return [(offset, name, level, timespec)] in file order."""
    out: list[tuple[int, str, str, str]] = []
    for line in text.splitlines():
        parts = line.split(":")
        if len(parts) < 6:
            continue
        out.append((int(parts[1]), parts[3], parts[4], parts[5]))
    return out


def plan_fetches(
    rows: list[tuple[int, str, str, str]],
) -> list[list[tuple[int, int | None, str]]]:
    """Group wanted instantaneous messages into contiguous byte ranges."""
    picks: list[tuple[int, int | None, str]] = []
    for i, (off, name, level, spec) in enumerate(rows):
        key = WANTED.get((name, level))
        # instantaneous only: "anl" at f000, "N hour fcst" after; never ave/acc
        if key and ("ave" not in spec and "acc" not in spec):
            end = rows[i + 1][0] - 1 if i + 1 < len(rows) else None
            picks.append((off, end, key))
    got = {key for _, _, key in picks}
    missing = set(WANTED.values()) - got
    if missing:
        raise RuntimeError(f"missing {sorted(missing)}")
    groups: list[list[tuple[int, int | None, str]]] = []
    for pick in sorted(picks):
        if (
            groups
            and groups[-1][-1][1] is not None
            and groups[-1][-1][1] + 1 == pick[0]
        ):
            groups[-1].append(pick)
        else:
            groups.append([pick])
    return groups


def fetch_step(cycle: dt.datetime, step: int) -> dict[str, bytes]:
    """Return {key: bytes of one GRIB2 message}."""
    url = key_for(cycle, step)
    status, idx = http(url + ".idx")
    if status != 200:
        raise RuntimeError(f"idx {status} for f{step:03d}")
    try:
        groups = plan_fetches(parse_idx(idx.decode()))
    except RuntimeError as exc:
        raise RuntimeError(f"f{step:03d}: {exc}") from exc
    msgs: dict[str, bytes] = {}
    for group in groups:
        start, end = group[0][0], group[-1][1]
        status, data = http(url, rng=(start, end))
        if status not in (200, 206):
            raise RuntimeError(f"range {status} for f{step:03d}")
        for off, stop, key in group:
            msgs[key] = data[
                off - start : (stop - start + 1) if stop is not None else None
            ]
    return msgs


def decode(msg: bytes) -> np.ndarray:
    """One GRIB2 message -> float32 (721, 1440), lat 90..-90, lon -180..179.75."""
    import eccodes

    handle = eccodes.codes_new_from_message(msg)
    try:
        ni = eccodes.codes_get(handle, "Ni")
        nj = eccodes.codes_get(handle, "Nj")
        values = eccodes.codes_get_values(handle).astype(np.float32).reshape(nj, ni)
        if eccodes.codes_get(
            handle, "jScansPositively"
        ):  # south -> north: flip to 90..-90
            values = values[::-1]
        lon0 = eccodes.codes_get(handle, "longitudeOfFirstGridPointInDegrees")
        missing = eccodes.codes_get(handle, "missingValue")
        values = np.where(values == missing, np.nan, values)
    finally:
        eccodes.codes_release(handle)
    if (ni, nj) != (GRID["w"], GRID["h"]):
        raise RuntimeError(f"unexpected grid {ni}x{nj}")
    # GFS longitudes run 0..359.75 (first point lon0). Column 0 must be -180 =
    # 180 E, which sits ni/2 columns after lon 0: roll left by that.
    first = round(lon0 / GRID["res"]) % ni
    return np.roll(values, -((ni // 2 - first) % ni), axis=1)


def u8(x: np.ndarray) -> np.ndarray:
    return np.clip(np.rint(np.nan_to_num(x, nan=0.0)), 0, 255).astype(np.uint8)


def pack(fields: dict[str, np.ndarray]) -> tuple[np.ndarray, np.ndarray]:
    cloud = fields["tcdc"]
    prate = np.nan_to_num(fields["prate"], nan=0.0) * 3600.0  # kg/m2/s -> mm/h
    temp = fields["tmp"] - 273.15  # K -> C
    vis = fields["vis"]
    frame_a = np.zeros((GRID["h"], GRID["w"], 4), np.uint8)
    frame_a[..., 0] = u8(cloud / 100.0 * 255)
    encoded = np.log1p(prate / PRECIP_REF) / LOG_MAX * 255
    frame_a[..., 1] = np.where(prate < 0.02, 0, u8(encoded))
    frame_a[..., 2] = u8((temp + 50.0) / 100.0 * 255)
    frame_a[..., 3] = u8(
        np.log1p(np.clip(np.nan_to_num(vis, nan=VIS_MAX), 0, VIS_MAX) / VIS_REF)
        / VIS_LOG_MAX
        * 255
    )

    kind = np.zeros(prate.shape, np.uint8)
    rain = np.nan_to_num(fields["crain"]) > 0.5
    snow = np.nan_to_num(fields["csnow"]) > 0.5
    freezing = (np.nan_to_num(fields["cfrzr"]) > 0.5) | (
        np.nan_to_num(fields["cicep"]) > 0.5
    )
    kind[rain] = TYPE_RAIN
    kind[snow] = TYPE_SNOW
    kind[freezing] = TYPE_FREEZING
    wet = prate >= 0.02
    unflagged = wet & (
        kind == 0
    )  # categorical flags can lag the rate: fall back on temperature
    kind[unflagged & (temp < 0.5)] = TYPE_SNOW
    kind[unflagged & (temp >= 0.5)] = TYPE_RAIN
    kind[~wet] = TYPE_NONE
    thunder = np.clip(np.nan_to_num(fields["cape"]) / CAPE_FULL, 0, 1) * np.clip(
        prate / THUNDER_PRECIP_FULL, 0, 1
    )
    frame_b = np.zeros_like(frame_a)
    frame_b[..., 0] = u8((fields["ugrd"] + 40.0) / 80.0 * 255)
    frame_b[..., 1] = u8((fields["vgrd"] + 40.0) / 80.0 * 255)
    frame_b[..., 2] = kind
    frame_b[..., 3] = u8(thunder * 255)
    return frame_a, frame_b


def png_bytes(arr: np.ndarray) -> bytes:
    import io

    buf = io.BytesIO()
    Image.fromarray(arr, "RGBA").save(
        buf, format="PNG", optimize=False, compress_level=6
    )
    return buf.getvalue()


def synthetic_fields(step: int) -> dict[str, np.ndarray]:
    """Lat-dependent stand-in for one GFS hour. No network.

    Mid-latitudes (about 35–55 N, including Budapest) are rain. North of 60 N
    is snow. The equator stays dry and warm. `step` nudges temperature so
    neighbouring hours are not byte-identical.
    """
    height, width = GRID["h"], GRID["w"]
    lat = np.linspace(90.0, -90.0, height, dtype=np.float32)[:, None]
    shape = (height, width)
    temp_c = (30.0 - 0.5 * np.abs(lat) + np.float32(step) * 0.25).astype(np.float32)
    rain = (lat >= 35.0) & (lat <= 55.0)
    snow_band = lat > 60.0
    wet = rain | snow_band
    prate = np.where(wet, np.float32(4.0 / 3600.0), np.float32(0.0))
    zeros = np.zeros(shape, np.float32)
    return {
        "tcdc": np.where(wet, np.float32(90.0), np.float32(10.0)),
        "prate": np.broadcast_to(prate, shape).astype(np.float32),
        "crain": np.broadcast_to(
            np.where(rain, np.float32(1.0), np.float32(0.0)), shape
        ).astype(np.float32),
        "csnow": np.broadcast_to(
            np.where(snow_band, np.float32(1.0), np.float32(0.0)), shape
        ).astype(np.float32),
        "cfrzr": zeros,
        "cicep": zeros,
        "tmp": np.broadcast_to(temp_c + np.float32(273.15), shape).astype(np.float32),
        "ugrd": np.full(shape, np.float32(3.0)),
        "vgrd": np.full(shape, np.float32(1.0)),
        "vis": np.where(wet, np.float32(8000.0), np.float32(20000.0)),
        "cape": np.where(wet, np.float32(100.0), np.float32(0.0)),
    }


def parse_requested_by(data: bytes) -> str | None:
    try:
        body = json.loads(data.decode())
    except (UnicodeError, ValueError):
        return None
    if not isinstance(body, dict):
        return None
    who = body.get("requested_by")
    return who if isinstance(who, str) else None


def _manifest_steps(manifest: dict[str, object] | None) -> list[object]:
    if not manifest:
        return []
    steps = manifest.get("steps")
    if not isinstance(steps, list):
        return []
    return steps


class Output(Protocol):
    uploads: int

    def begin(self, cycle: str, valids: list[str]) -> None: ...

    def put_frame(self, cycle: str, valid: str, name: str, png: bytes) -> None: ...

    def put_manifest(self, manifest: dict[str, object]) -> None: ...

    def read_manifest(self) -> dict[str, object] | None: ...

    def prune(self, keep: int) -> list[str]: ...


class Source(Protocol):
    def resolve(self, steps: int) -> dt.datetime | None: ...

    def produce(self, cycle: dt.datetime, step: int) -> tuple[str, bytes, bytes]: ...


class _UploadCount:
    def __init__(self) -> None:
        self.uploads = 0
        self._lock = threading.Lock()

    def note(self) -> None:
        with self._lock:
            self.uploads += 1


def _atomic_write(path: str, payload: bytes) -> None:
    temporary = path + ".tmp"
    with open(temporary, "wb") as handle:
        handle.write(payload)
    os.replace(temporary, path)


def _as_manifest(data: object) -> dict[str, object] | None:
    if not isinstance(data, dict):
        return None
    return {str(key): value for key, value in data.items()}


class DirOutput:
    """Local directory. Frames land in `<cycle>.tmp` and move into place only when the manifest is written."""

    def __init__(self, root: str) -> None:
        self.root = root
        self._count = _UploadCount()
        os.makedirs(root, exist_ok=True)

    @property
    def uploads(self) -> int:
        return self._count.uploads

    def _note(self) -> None:
        self._count.note()

    def _staging(self, cycle: str) -> str:
        return os.path.join(self.root, cycle + ".tmp")

    def begin(self, cycle: str, valids: list[str]) -> None:
        staging = self._staging(cycle)
        shutil.rmtree(staging, ignore_errors=True)
        for valid in valids:
            os.makedirs(os.path.join(staging, valid), exist_ok=True)

    def put_frame(self, cycle: str, valid: str, name: str, png: bytes) -> None:
        folder = os.path.join(self._staging(cycle), valid)
        os.makedirs(folder, exist_ok=True)
        path = os.path.join(folder, name + ".png")
        _atomic_write(path, png)
        self._note()
        log(
            "upload",
            key=f"{cycle}/{valid}/{name}.png",
            bytes=len(png),
            cache_control=FRAME_CACHE,
        )

    def put_manifest(self, manifest: dict[str, object]) -> None:
        cycle = manifest.get("cycle")
        if not isinstance(cycle, str) or not CYCLE_RE.fullmatch(cycle):
            raise RuntimeError("manifest cycle missing")
        staging = self._staging(cycle)
        if os.path.isdir(staging):
            final = os.path.join(self.root, cycle)
            shutil.rmtree(final, ignore_errors=True)
            os.rename(staging, final)
        path = os.path.join(self.root, MANIFEST_NAME)
        _atomic_write(path, json.dumps(manifest).encode())
        self._note()
        log(
            "upload",
            key=MANIFEST_NAME,
            bytes=os.path.getsize(path),
            cache_control=MANIFEST_CACHE,
        )

    def read_manifest(self) -> dict[str, object] | None:
        path = os.path.join(self.root, MANIFEST_NAME)
        try:
            with open(path, encoding="utf-8") as handle:
                return _as_manifest(json.load(handle))
        except (OSError, ValueError):
            return None

    def prune(self, keep: int) -> list[str]:
        names: list[str] = []
        for entry in os.listdir(self.root):
            path = os.path.join(self.root, entry)
            if entry.endswith(".tmp") and os.path.isdir(path):
                shutil.rmtree(path, ignore_errors=True)
                continue
            if os.path.isdir(path) and CYCLE_RE.fullmatch(entry):
                names.append(entry)
        names.sort()
        stale = names[: max(0, len(names) - keep)]
        for name in stale:
            shutil.rmtree(os.path.join(self.root, name), ignore_errors=True)
        if stale:
            log("pruned cycles", deleted=stale, kept=names[-keep:] if keep else [])
        return stale


def _env_bool(name: str, default: bool) -> bool:
    raw = os.environ.get(name)
    if raw is None or raw.strip() == "":
        return default
    return raw.strip().lower() in {"1", "true", "yes", "on"}


def _s3_client():
    import boto3
    from botocore.config import Config

    endpoint = os.environ.get("S3_ENDPOINT", "").strip().rstrip("/")
    if not endpoint:
        raise RuntimeError("S3_ENDPOINT is required when WX_OUTPUT=s3")
    access = os.environ.get("S3_ACCESS_KEY_ID", "").strip()
    secret = os.environ.get("S3_SECRET_ACCESS_KEY", "").strip()
    if not access or not secret:
        raise RuntimeError(
            "S3_ACCESS_KEY_ID and S3_SECRET_ACCESS_KEY are required when WX_OUTPUT=s3"
        )
    addressing = "path" if _env_bool("S3_FORCE_PATH_STYLE", True) else "virtual"
    config = Config(
        signature_version="s3v4",
        s3={"addressing_style": addressing},
        request_checksum_calculation="when_required",
        response_checksum_validation="when_required",
        retries={"max_attempts": 5, "mode": "standard"},
    )
    return boto3.client(
        "s3",
        endpoint_url=endpoint,
        region_name=os.environ.get("S3_REGION", "eu-central-1").strip()
        or "eu-central-1",
        aws_access_key_id=access,
        aws_secret_access_key=secret,
        config=config,
    )


def _missing_key(exc: Exception) -> bool:
    response = getattr(exc, "response", None)
    if not isinstance(response, dict):
        return False
    error = response.get("Error", {})
    code = str(error.get("Code", "")) if isinstance(error, dict) else ""
    status = response.get("ResponseMetadata", {})
    http_status = status.get("HTTPStatusCode") if isinstance(status, dict) else None
    return http_status == 404 or code in {"404", "NoSuchKey", "NotFound"}


class S3Output:
    """Public world bucket. Frame keys are written before wx/latest.json."""

    def __init__(self, client: object, bucket: str) -> None:
        self.client = client
        self.bucket = bucket
        self._count = _UploadCount()

    @classmethod
    def from_env(cls) -> S3Output:
        bucket = (
            os.environ.get("S3_BUCKET_WORLD", "terra-world").strip() or "terra-world"
        )
        return cls(_s3_client(), bucket)

    @property
    def uploads(self) -> int:
        return self._count.uploads

    def _note(self) -> None:
        self._count.note()

    def begin(self, cycle: str, valids: list[str]) -> None:
        """Frames upload straight to their final keys. Nothing to stage."""

    def put_frame(self, cycle: str, valid: str, name: str, png: bytes) -> None:
        key = f"wx/{cycle}/{valid}/{name}.png"
        self.client.put_object(  # type: ignore[attr-defined]
            Bucket=self.bucket,
            Key=key,
            Body=png,
            ContentType=FRAME_TYPE,
            CacheControl=FRAME_CACHE,
        )
        self._note()
        log(
            "upload",
            key=key,
            bytes=len(png),
            content_type=FRAME_TYPE,
            cache_control=FRAME_CACHE,
        )

    def put_manifest(self, manifest: dict[str, object]) -> None:
        body = json.dumps(manifest).encode()
        self.client.put_object(  # type: ignore[attr-defined]
            Bucket=self.bucket,
            Key=MANIFEST_KEY,
            Body=body,
            ContentType=MANIFEST_TYPE,
            CacheControl=MANIFEST_CACHE,
        )
        self._note()
        log(
            "upload",
            key=MANIFEST_KEY,
            bytes=len(body),
            content_type=MANIFEST_TYPE,
            cache_control=MANIFEST_CACHE,
        )

    def read_manifest(self) -> dict[str, object] | None:
        from botocore.exceptions import ClientError

        try:
            obj = self.client.get_object(Bucket=self.bucket, Key=MANIFEST_KEY)  # type: ignore[attr-defined]
        except ClientError as exc:
            if _missing_key(exc):
                return None
            raise
        try:
            return _as_manifest(json.loads(obj["Body"].read()))
        except (ValueError, KeyError):
            log("manifest unreadable", level="warning", key=MANIFEST_KEY)
            return None

    def prune(self, keep: int) -> list[str]:
        names: list[str] = []
        token: str | None = None
        while True:
            kwargs: dict[str, str] = {
                "Bucket": self.bucket,
                "Prefix": "wx/",
                "Delimiter": "/",
            }
            if token:
                kwargs["ContinuationToken"] = token
            resp = self.client.list_objects_v2(**kwargs)  # type: ignore[attr-defined]
            for item in resp.get("CommonPrefixes", []):
                prefix = str(item.get("Prefix", ""))
                name = prefix[len("wx/") :].strip("/")
                if CYCLE_RE.fullmatch(name):
                    names.append(name)
            if not resp.get("IsTruncated"):
                break
            nxt = resp.get("NextContinuationToken")
            if not nxt:
                break
            token = str(nxt)
        names = sorted(set(names))
        stale = names[: max(0, len(names) - keep)]
        for name in stale:
            self._delete_prefix(f"wx/{name}/")
        if stale:
            log("pruned cycles", deleted=stale, kept=names[-keep:] if keep else [])
        return stale

    def _delete_prefix(self, prefix: str) -> None:
        token: str | None = None
        keys: list[str] = []
        while True:
            kwargs: dict[str, str] = {"Bucket": self.bucket, "Prefix": prefix}
            if token:
                kwargs["ContinuationToken"] = token
            resp = self.client.list_objects_v2(**kwargs)  # type: ignore[attr-defined]
            keys.extend(str(item["Key"]) for item in resp.get("Contents", []))
            if not resp.get("IsTruncated"):
                break
            nxt = resp.get("NextContinuationToken")
            if not nxt:
                break
            token = str(nxt)
        for key in keys:
            self.client.delete_object(Bucket=self.bucket, Key=key)  # type: ignore[attr-defined]


class GfsSource:
    def resolve(self, steps: int) -> dt.datetime | None:
        return find_cycle(steps)

    def produce(self, cycle: dt.datetime, step: int) -> tuple[str, bytes, bytes]:
        started = time.time()
        messages = fetch_step(cycle, step)
        fields = {key: decode(message) for key, message in messages.items()}
        frame_a, frame_b = pack(fields)
        valid = valid_name(cycle, step)
        png_a, png_b = png_bytes(frame_a), png_bytes(frame_b)
        log(
            "packed",
            step=f"f{step:03d}",
            valid=valid,
            a_bytes=len(png_a),
            b_bytes=len(png_b),
            seconds=round(time.time() - started, 1),
        )
        return valid, png_a, png_b


class SyntheticSource:
    """Offline frames with the real grid and the real packing. For tests and --fixture synthetic."""

    def resolve(self, steps: int) -> dt.datetime | None:
        del steps
        return slot_cycle()

    def produce(self, cycle: dt.datetime, step: int) -> tuple[str, bytes, bytes]:
        frame_a, frame_b = pack(synthetic_fields(step))
        valid = valid_name(cycle, step)
        return valid, png_bytes(frame_a), png_bytes(frame_b)


def _already(
    manifest: dict[str, object] | None, cycle: str, steps: int, force: bool
) -> bool:
    if force or manifest is None:
        return False
    if manifest.get("cycle") != cycle:
        return False
    return len(_manifest_steps(manifest)) >= steps


def run(output: Output, source: Source, steps: int, *, force: bool = False) -> bool:
    if steps < 1:
        raise RuntimeError("steps must be >= 1")
    cycle = source.resolve(steps)
    if cycle is None:
        log("no complete GFS cycle found; keeping the old manifest")
        return False
    cname = cycle_name(cycle)
    current = output.read_manifest()
    if _already(current, cname, steps, force):
        log("cycle already baked", cycle=cname, uploads=0)
        output.prune(KEEP_CYCLES)
        return False
    log(
        "baking cycle", cycle=cname, steps=steps, first="f000", last=f"f{steps - 1:03d}"
    )
    started = time.time()
    _reset_stats()
    valids = [valid_name(cycle, step) for step in range(steps)]
    output.begin(cname, valids)

    def one(step: int) -> str:
        valid, png_a, png_b = source.produce(cycle, step)
        if valid != valids[step]:
            raise RuntimeError(f"step {step} valid {valid} != {valids[step]}")
        output.put_frame(cname, valids[step], "a", png_a)
        output.put_frame(cname, valids[step], "b", png_b)
        return valid

    # Manifest is written only after every frame upload has returned.
    with cf.ThreadPoolExecutor(CONCURRENCY) as pool:
        produced = list(pool.map(one, range(steps)))
    if produced != valids:
        raise RuntimeError("frame order did not match the cycle steps")
    manifest: dict[str, object] = {
        "cycle": cname,
        "steps": valids,
        "grid": dict(GRID),
        "generated": dt.datetime.now(dt.UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }
    output.put_manifest(manifest)
    output.prune(KEEP_CYCLES)
    downloaded, requests = _stat_snapshot()
    log(
        "done",
        cycle=cname,
        uploads=output.uploads,
        downloaded_bytes=downloaded,
        requests=requests,
        seconds=round(time.time() - started, 1),
    )
    return True


class AdminSignal:
    def __init__(self) -> None:
        self.wake = threading.Event()
        self.stop = threading.Event()
        self._lock = threading.Lock()
        self._who: str | None = None

    def trigger(self, who: str | None) -> None:
        with self._lock:
            self._who = who
        self.wake.set()

    def take(self) -> str | None:
        with self._lock:
            who = self._who
            self._who = None
            return who


async def _sleep_stop(stop: threading.Event, seconds: float) -> None:
    deadline = time.monotonic() + seconds
    while not stop.is_set() and time.monotonic() < deadline:
        await asyncio.sleep(0.25)


async def watch_admin(url: str, admin: AdminSignal) -> None:
    import nats

    while not admin.stop.is_set():
        nc = None
        try:
            nc = await nats.connect(
                url,
                name="terra-weather",
                allow_reconnect=True,
                max_reconnect_attempts=-1,
                connect_timeout=5,
                reconnect_time_wait=2,
                drain_timeout=1,
            )

            async def on_admin(msg: object) -> None:
                data = getattr(msg, "data", b"")
                raw = data if isinstance(data, bytes) else bytes(data)
                who = parse_requested_by(raw)
                log("admin.weather.run", requested_by=who)
                admin.trigger(who)

            await nc.subscribe("admin.weather.run", cb=on_admin)
            log("subscribed", subject="admin.weather.run")
            while not admin.stop.is_set():
                await asyncio.sleep(0.5)
        except Exception as exc:  # noqa: BLE001 - keep the loop alive if NATS is down
            log("nats subscribe failed", level="error", error=repr(exc))
            await _sleep_stop(admin.stop, 5)
        finally:
            if nc is not None:
                try:
                    await nc.drain()
                except Exception as drain_exc:  # noqa: BLE001
                    log("nats drain failed", level="warning", error=repr(drain_exc))
                    try:
                        await nc.close()
                    except Exception as close_exc:  # noqa: BLE001
                        log("nats close failed", level="warning", error=repr(close_exc))


def start_admin_watch(url: str, admin: AdminSignal) -> threading.Thread:
    def runner() -> None:
        try:
            asyncio.run(watch_admin(url, admin))
        except Exception as exc:  # noqa: BLE001
            log("nats watcher stopped", level="error", error=repr(exc))

    thread = threading.Thread(target=runner, name="admin-weather", daemon=True)
    thread.start()
    return thread


def make_output(kind: str, root: str) -> Output:
    if kind == "s3":
        return S3Output.from_env()
    if kind == "dir":
        return DirOutput(root)
    raise RuntimeError(f"WX_OUTPUT must be s3 or dir, got {kind}")


def make_source(fixture: str | None) -> Source:
    if fixture == "synthetic":
        return SyntheticSource()
    if fixture:
        raise RuntimeError(f"unknown fixture {fixture}")
    return GfsSource()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", default=os.environ.get("WX_OUT", "/wx"))
    parser.add_argument("--once", action="store_true")
    parser.add_argument(
        "--steps", type=int, default=25, help="forecast hours f000..f(N-1)"
    )
    parser.add_argument("--force", action="store_true")
    parser.add_argument("--interval", type=int, default=1800)
    parser.add_argument(
        "--output",
        choices=("s3", "dir"),
        default=(os.environ.get("WX_OUTPUT", "dir").strip().lower() or "dir"),
        help="s3 uses S3_* (compose default); dir writes --out",
    )
    parser.add_argument(
        "--fixture",
        choices=("synthetic",),
        default=None,
        help="bake synthetic frames instead of downloading GFS",
    )
    args = parser.parse_args(argv)
    if args.steps < 1:
        log("steps must be >= 1", level="error")
        return 1
    if args.output not in {"s3", "dir"}:
        log("WX_OUTPUT must be s3 or dir", level="error", output=args.output)
        return 1
    try:
        output = make_output(args.output, args.out)
        source = make_source(args.fixture)
    except Exception as exc:  # noqa: BLE001 - config errors are fatal
        log("config error", level="error", error=repr(exc))
        return 1

    admin = AdminSignal()
    watcher: threading.Thread | None = None
    if not args.once:
        nats_url = os.environ.get("NATS_URL", "").strip()
        if nats_url:
            watcher = start_admin_watch(nats_url, admin)
        else:
            log("nats disabled", reason="NATS_URL unset")

    code = 0
    try:
        while True:
            try:
                run(output, source, args.steps, force=args.force)
            except Exception as exc:  # noqa: BLE001 - old manifest stays live
                log(
                    "bake failed",
                    level="error",
                    error=repr(exc),
                    trace=traceback.format_exc(),
                )
                if args.once:
                    code = 1
                    break
            if args.once:
                break
            if admin.wake.wait(args.interval):
                who = admin.take()
                admin.wake.clear()
                log("admin.weather.run waking bake", requested_by=who)
    except KeyboardInterrupt:
        log("stopping")
        code = 0
    finally:
        admin.stop.set()
        if watcher is not None:
            watcher.join(timeout=3)
    return code


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""GFS 0.25 deg -> weather frames (a.png, b.png per valid hour). See docs/weather.md.

Fetches only the needed messages with HTTP byte ranges (driven by the .idx
files), decodes them with ecCodes, packs two RGBA PNGs per hour and writes
latest.json last, atomically.

MIRROR: the encodings below are the same as web/js/weather/codec.js.
Change both together.
"""
import argparse
import concurrent.futures as cf
import datetime as dt
import json
import math
import os
import shutil
import sys
import time
import urllib.error
import urllib.request

import numpy as np
from PIL import Image

BASE = "https://noaa-gfs-bdp-pds.s3.amazonaws.com"
UA = "terrastead-weather-bake/1 (local weather frames)"
CONCURRENCY = 4
RETRIES = 4
KEEP_CYCLES = 2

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


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def http(url, rng=None, method="GET"):
    last = None
    for attempt in range(RETRIES):
        try:
            req = urllib.request.Request(url, method=method, headers={"User-Agent": UA})
            if rng:
                req.add_header("Range", f"bytes={rng[0]}-{rng[1] if rng[1] is not None else ''}")
            with urllib.request.urlopen(req, timeout=60) as r:
                data = r.read() if method == "GET" else b""
                stats["requests"] += 1
                stats["bytes"] += len(data)
                return r.status, data
        except urllib.error.HTTPError as e:
            if e.code in (403, 404):
                return e.code, b""
            last = e
        except Exception as e:  # noqa: BLE001 - network flakiness, retried
            last = e
        time.sleep(1.5 * (attempt + 1))
    raise RuntimeError(f"{url}: {last}")


def key_for(cycle, step):
    d = f"{BASE}/gfs.{cycle:%Y%m%d}/{cycle:%H}/atmos/gfs.t{cycle:%H}z.pgrb2.0p25.f{step:03d}"
    return d


def find_cycle(steps):
    now = dt.datetime.now(dt.timezone.utc).replace(minute=0, second=0, microsecond=0)
    c = now.replace(hour=now.hour - now.hour % 6)
    for _ in range(8):
        status, _ = http(key_for(c, steps - 1) + ".idx", method="HEAD")
        if status == 200:
            return c
        c -= dt.timedelta(hours=6)
    return None


def parse_idx(text):
    """Return [(offset, name, level, timespec)] in file order."""
    out = []
    for line in text.splitlines():
        p = line.split(":")
        if len(p) < 6:
            continue
        out.append((int(p[1]), p[3], p[4], p[5]))
    return out


def fetch_step(cycle, step):
    """Return {key: bytes of one GRIB2 message}."""
    url = key_for(cycle, step)
    status, idx = http(url + ".idx")
    if status != 200:
        raise RuntimeError(f"idx {status} for f{step:03d}")
    rows = parse_idx(idx.decode())
    picks = []  # (offset, end or None, key)
    for i, (off, name, level, spec) in enumerate(rows):
        key = WANTED.get((name, level))
        # instantaneous only: "anl" at f000, "N hour fcst" after; never ave/acc
        if key and ("ave" not in spec and "acc" not in spec):
            end = rows[i + 1][0] - 1 if i + 1 < len(rows) else None
            picks.append((off, end, key))
    got = {k for _, _, k in picks}
    missing = set(WANTED.values()) - got
    if missing:
        raise RuntimeError(f"f{step:03d}: missing {sorted(missing)}")
    # coalesce adjacent ranges into one request
    groups = []
    for p in sorted(picks):
        if groups and groups[-1][-1][1] is not None and groups[-1][-1][1] + 1 == p[0]:
            groups[-1].append(p)
        else:
            groups.append([p])
    msgs = {}
    for g in groups:
        start, end = g[0][0], g[-1][1]
        status, data = http(url, rng=(start, end))
        if status not in (200, 206):
            raise RuntimeError(f"range {status} for f{step:03d}")
        for off, e, key in g:
            msgs[key] = data[off - start : (e - start + 1) if e is not None else None]
    return msgs


def decode(msg):
    """One GRIB2 message -> float32 (721, 1440), lat 90..-90, lon -180..179.75."""
    import eccodes

    h = eccodes.codes_new_from_message(msg)
    try:
        ni = eccodes.codes_get(h, "Ni")
        nj = eccodes.codes_get(h, "Nj")
        v = eccodes.codes_get_values(h).astype(np.float32).reshape(nj, ni)
        if eccodes.codes_get(h, "jScansPositively"):  # south -> north: flip to 90..-90
            v = v[::-1]
        lon0 = eccodes.codes_get(h, "longitudeOfFirstGridPointInDegrees")
        miss = eccodes.codes_get(h, "missingValue")
        v = np.where(v == miss, np.nan, v)
    finally:
        eccodes.codes_release(h)
    if (ni, nj) != (GRID["w"], GRID["h"]):
        raise RuntimeError(f"unexpected grid {ni}x{nj}")
    # GFS longitudes run 0..359.75 (first point lon0). Column 0 must be -180 =
    # 180 E, which sits ni/2 columns after lon 0: roll left by that.
    first = int(round(lon0 / GRID["res"])) % ni
    return np.roll(v, -((ni // 2 - first) % ni), axis=1)


def u8(x):
    return np.clip(np.rint(np.nan_to_num(x, nan=0.0)), 0, 255).astype(np.uint8)


def pack(f):
    cloud = f["tcdc"]
    prate = np.nan_to_num(f["prate"], nan=0.0) * 3600.0  # kg/m2/s -> mm/h
    temp = f["tmp"] - 273.15  # K -> C
    vis = f["vis"]
    a = np.zeros((GRID["h"], GRID["w"], 4), np.uint8)
    a[..., 0] = u8(cloud / 100.0 * 255)
    enc = np.log1p(prate / PRECIP_REF) / LOG_MAX * 255
    a[..., 1] = np.where(prate < 0.02, 0, u8(enc))
    a[..., 2] = u8((temp + 50.0) / 100.0 * 255)
    a[..., 3] = u8(np.log1p(np.clip(np.nan_to_num(vis, nan=VIS_MAX), 0, VIS_MAX) / VIS_REF) / VIS_LOG_MAX * 255)

    typ = np.zeros(prate.shape, np.uint8)
    rain = np.nan_to_num(f["crain"]) > 0.5
    snow = np.nan_to_num(f["csnow"]) > 0.5
    frz = (np.nan_to_num(f["cfrzr"]) > 0.5) | (np.nan_to_num(f["cicep"]) > 0.5)
    typ[rain] = TYPE_RAIN
    typ[snow] = TYPE_SNOW
    typ[frz] = TYPE_FREEZING
    wet = prate >= 0.02
    unflagged = wet & (typ == 0)  # categorical flags can lag the rate: fall back on temperature
    typ[unflagged & (temp < 0.5)] = TYPE_SNOW
    typ[unflagged & (temp >= 0.5)] = TYPE_RAIN
    typ[~wet] = TYPE_NONE
    thunder = (np.clip(np.nan_to_num(f["cape"]) / CAPE_FULL, 0, 1)
               * np.clip(prate / THUNDER_PRECIP_FULL, 0, 1))
    b = np.zeros_like(a)
    b[..., 0] = u8((f["ugrd"] + 40.0) / 80.0 * 255)
    b[..., 1] = u8((f["vgrd"] + 40.0) / 80.0 * 255)
    b[..., 2] = typ
    b[..., 3] = u8(thunder * 255)
    return a, b


def bake_step(cycle, step, outdir):
    t0 = time.time()
    msgs = fetch_step(cycle, step)
    fields = {k: decode(m) for k, m in msgs.items()}
    a, b = pack(fields)
    valid = cycle + dt.timedelta(hours=step)
    vdir = os.path.join(outdir, valid.strftime("%Y-%m-%dT%HZ"))
    os.makedirs(vdir, exist_ok=True)
    sizes = []
    for name, arr in (("a", a), ("b", b)):
        path = os.path.join(vdir, name + ".png")
        Image.fromarray(arr, "RGBA").save(path + ".tmp", format="PNG", optimize=False, compress_level=6)
        os.replace(path + ".tmp", path)
        sizes.append(os.path.getsize(path))
    log(f"f{step:03d} {valid:%Y-%m-%dT%HZ} a={sizes[0]/1e6:.2f}MB b={sizes[1]/1e6:.2f}MB {time.time()-t0:.1f}s")
    return valid.strftime("%Y-%m-%dT%HZ"), sizes


def run(out, steps, force=False):
    cycle = find_cycle(steps)
    if not cycle:
        log("no complete GFS cycle found; keeping the old manifest")
        return False
    cname = cycle.strftime("%Y-%m-%dT%HZ")
    manifest_path = os.path.join(out, "latest.json")
    try:
        with open(manifest_path) as fh:
            cur = json.load(fh)
        if cur.get("cycle") == cname and len(cur.get("steps", [])) >= steps and not force:
            log(f"cycle {cname} already baked")
            return False
    except (OSError, ValueError):
        pass
    log(f"baking cycle {cname}, f000-f{steps-1:03d}")
    t0 = time.time()
    stats.update(bytes=0, requests=0)
    tmp = os.path.join(out, cname + ".tmp")
    shutil.rmtree(tmp, ignore_errors=True)
    os.makedirs(tmp)
    with cf.ThreadPoolExecutor(CONCURRENCY) as ex:
        results = list(ex.map(lambda s: bake_step(cycle, s, tmp), range(steps)))
    final = os.path.join(out, cname)
    shutil.rmtree(final, ignore_errors=True)
    os.rename(tmp, final)
    manifest = {
        "cycle": cname,
        "steps": [r[0] for r in results],
        "grid": GRID,
        "generated": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }
    with open(manifest_path + ".tmp", "w") as fh:
        json.dump(manifest, fh)
    os.replace(manifest_path + ".tmp", manifest_path)  # last, atomic
    cycles = sorted(d for d in os.listdir(out) if os.path.isdir(os.path.join(out, d)) and not d.endswith(".tmp"))
    for old in cycles[:-KEEP_CYCLES]:
        shutil.rmtree(os.path.join(out, old), ignore_errors=True)
    total = sum(sum(r[1]) for r in results)
    log(f"done: downloaded {stats['bytes']/1e6:.1f} MB in {stats['requests']} requests, "
        f"wrote {total/1e6:.1f} MB, {time.time()-t0:.1f}s")
    return True


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=os.environ.get("WX_OUT", "/wx"))
    ap.add_argument("--once", action="store_true")
    ap.add_argument("--steps", type=int, default=25, help="forecast hours f000..f(N-1)")
    ap.add_argument("--force", action="store_true")
    ap.add_argument("--interval", type=int, default=1800)
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)
    while True:
        try:
            run(args.out, args.steps, args.force)
        except Exception as e:  # noqa: BLE001 - keep looping; old manifest stays live
            log("bake failed:", repr(e))
            if args.once:
                return 1
        if args.once:
            return 0
        time.sleep(args.interval)


if __name__ == "__main__":
    sys.exit(main())

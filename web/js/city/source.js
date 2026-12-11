// Vector and terrain bytes for the city worker and the main thread.
//
// Inside the extract (tiles/manifest.json bbox) vector tiles come from
// /world/<manifest.basemap.key> (HTTP range requests; a versioned, immutable key) and terrain comes from
// the global read-through cache /world/terrain/{z}/{x}/{y}.png.
// If the archive is missing, or a tile sits outside the bbox, the legacy
// /vt/ and /tiles/ proxies are used so the rest of the planet still draws.
// The switch is logged once, from the main thread.
//
// Both functions return decompressed bytes: MVT protobuf, or a PNG.
// Missing vector tiles resolve to null (an empty tile). Terrain throws,
// and the callers retry.

// The bundle lives in web/js/vendor/pmtiles.js. nginx aliases /js/vendor/ to the
// image directory (three.js), so the browser loads this bind-mounted symlink.
import { PMTiles } from "./pmtiles.js";
import { latFromMercatorY } from "../coords.js";

const MANIFEST_URL = "/world/tiles/manifest.json";
// Legacy fixed key, used only for manifests written before basemap.key existed.
const LEGACY_BASEMAP_KEY = "tiles/basemap.pmtiles";
const VECTOR_CAP = 128;
const TERRAIN_CAP = 64;

const vectorCache = new Map();
const terrainCache = new Map();

let archiveP = null;
let logged = false;

function logOnce(message) {
  if (logged) return;
  logged = true;
  if (typeof window === "undefined") return;
  console.info(message);
}

export function tileIntersectsBbox(z, x, y, bbox) {
  if (!bbox || bbox.length !== 4) return false;
  const n = 2 ** z;
  const west = (x / n) * 360 - 180;
  const east = ((x + 1) / n) * 360 - 180;
  const north = latFromMercatorY(y / n);
  const south = latFromMercatorY((y + 1) / n);
  const [bw, bs, be, bn] = bbox;
  if (!(south < bn && north > bs)) return false;
  if (bw <= be) return east > bw && west < be;
  return west < be || east > bw;
}

// "archive" uses PMTiles + /world/terrain. "legacy" uses /vt and /tiles.
export function tileSourceKind(z, x, y, manifest) {
  if (!manifest || manifest.missing || !Array.isArray(manifest.bbox)) return "legacy";
  return tileIntersectsBbox(z, x, y, manifest.bbox) ? "archive" : "legacy";
}

async function gunzipIfNeeded(buf) {
  if (buf.length < 2 || buf[0] !== 0x1f || buf[1] !== 0x8b) return buf;
  if (typeof DecompressionStream !== "function") return buf;
  const stream = new Blob([buf]).stream().pipeThrough(new DecompressionStream("gzip"));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

// The archive key comes from the manifest so a rebuild never overwrites
// bytes the edge or the browser may have cached. Only plain tiles/ keys are
// accepted.
export function basemapKey(manifest) {
  const key = manifest && manifest.basemap && manifest.basemap.key;
  if (typeof key === "string" && /^tiles\/[A-Za-z0-9._-]+\.pmtiles$/.test(key)) return key;
  return LEGACY_BASEMAP_KEY;
}

async function loadArchive() {
  let manifest = null;
  try {
    const res = await fetch(MANIFEST_URL);
    if (!res.ok) {
      logOnce(`world source: manifest ${res.status}, using /vt and /tiles`);
      return { missing: true, bbox: null, pm: null };
    }
    manifest = await res.json();
  } catch (err) {
    logOnce(`world source: manifest failed (${err && err.message ? err.message : err}), using /vt and /tiles`);
    return { missing: true, bbox: null, pm: null };
  }
  if (!manifest || !Array.isArray(manifest.bbox)) {
    logOnce("world source: manifest has no bbox, using /vt and /tiles");
    return { missing: true, bbox: null, pm: null };
  }
  try {
    const key = basemapKey(manifest);
    const pm = new PMTiles(`/world/${key}`);
    await pm.getHeader();
    return { missing: false, bbox: manifest.bbox, pm };
  } catch (err) {
    logOnce(`world source: basemap archive unavailable (${err && err.message ? err.message : err}), using /vt and /tiles`);
    return { missing: true, bbox: manifest.bbox, pm: null };
  }
}

function archive() {
  if (!archiveP) archiveP = loadArchive();
  return archiveP;
}

function cached(map, cap, key, load) {
  const hit = map.get(key);
  if (hit) {
    map.delete(key);
    map.set(key, hit);
    return hit;
  }
  const p = load().then(
    (v) => v,
    (err) => {
      map.delete(key);
      throw err;
    },
  );
  map.set(key, p);
  while (map.size > cap) {
    const oldest = map.keys().next().value;
    map.delete(oldest);
  }
  return p;
}

async function fetchLegacyVector(z, x, y) {
  const res = await fetch(`/vt/${z}/${x}/${y}.pbf`);
  if (res.status === 404 || res.status === 204) return null;
  if (!res.ok) throw new Error(`/vt/${z}/${x}/${y}.pbf -> ${res.status}`);
  return gunzipIfNeeded(new Uint8Array(await res.arrayBuffer()));
}

async function fetchLegacyTerrain(z, x, y) {
  const res = await fetch(`/tiles/${z}/${x}/${y}.png`);
  if (!res.ok) throw new Error(`/tiles/${z}/${x}/${y}.png -> ${res.status}`);
  return new Uint8Array(await res.arrayBuffer());
}

async function cropTerrarium(bytes, z, x, y) {
  const shift = z - 14;
  const bitmap = await createImageBitmap(new Blob([bytes]));
  const cols = 1 << shift;
  const cw = bitmap.width / cols;
  const ch = bitmap.height / cols;
  const mask = cols - 1;
  const cx = x & mask;
  const cy = y & mask;
  const canvas =
    typeof OffscreenCanvas === "function"
      ? new OffscreenCanvas(bitmap.width, bitmap.height)
      : Object.assign(document.createElement("canvas"), { width: bitmap.width, height: bitmap.height });
  const ctx = canvas.getContext("2d");
  ctx.imageSmoothingEnabled = false;
  ctx.drawImage(bitmap, cx * cw, cy * ch, cw, ch, 0, 0, bitmap.width, bitmap.height);
  if (bitmap.close) bitmap.close();
  const blob = canvas.convertToBlob
    ? await canvas.convertToBlob({ type: "image/png" })
    : await new Promise((resolve) => canvas.toBlob(resolve, "image/png"));
  return new Uint8Array(await blob.arrayBuffer());
}

async function fetchWorldTerrain(z, x, y) {
  let zz = z;
  let xx = x;
  let yy = y;
  if (z > 14) {
    const shift = z - 14;
    zz = 14;
    xx = x >> shift;
    yy = y >> shift;
  }
  const res = await fetch(`/world/terrain/${zz}/${xx}/${yy}.png`);
  if (!res.ok) throw new Error(`/world/terrain/${zz}/${xx}/${yy}.png -> ${res.status}`);
  const bytes = new Uint8Array(await res.arrayBuffer());
  if (z > 14) return cropTerrarium(bytes, z, x, y);
  return bytes;
}

export function getVectorTile(z, x, y) {
  const n = 2 ** z;
  const xx = ((x % n) + n) % n;
  return cached(vectorCache, VECTOR_CAP, `v:${z}/${xx}/${y}`, async () => {
    const src = await archive();
    if (tileSourceKind(z, xx, y, src) === "legacy") {
      if (!src.missing) logOnce("world source: outside the local extract, using /vt and /tiles");
      return fetchLegacyVector(z, xx, y);
    }
    const tile = await src.pm.getZxy(z, xx, y);
    if (!tile || !tile.data) return null;
    const buf = tile.data instanceof Uint8Array ? tile.data : new Uint8Array(tile.data);
    return gunzipIfNeeded(buf);
  });
}

export function getTerrainTile(z, x, y) {
  const n = 2 ** z;
  const xx = ((x % n) + n) % n;
  return cached(terrainCache, TERRAIN_CAP, `t:${z}/${xx}/${y}`, async () => {
    const src = await archive();
    if (tileSourceKind(z, xx, y, src) === "legacy") {
      if (!src.missing) logOnce("world source: outside the local extract, using /vt and /tiles");
      return fetchLegacyTerrain(z, xx, y);
    }
    return fetchWorldTerrain(z, xx, y);
  });
}

export function sourceStatus() {
  return archiveP
    ? archiveP.then((src) => ({ missing: src.missing, bbox: src.bbox, logged }))
    : Promise.resolve(null);
}

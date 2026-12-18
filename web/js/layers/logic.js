// Pure map-layer decisions: tiles, money, names, routes, crowd, picking.
// No THREE and no DOM, so the acceptance checks can run under Node.

import {
  dataZoomFor,
  latFromMercatorY,
  latToTileY,
  lonToTileX,
  orthoSizeFor,
  tileXToLon,
  wrapLon,
} from "../coords.js";
import { metersPerUnit } from "../city/rules.js";

export const TILE_Z = 14;
export const RENT_ZOOM = 15.5;
export const CROWD_ZOOM = 15.5;
export const SNAP_TTL_MS = 60_000;
export const RENT_DEBOUNCE_MS = 400;
export const ROAD_SNAP_M = 50;
export const WALK_MPS = 1.4;
export const MAX_PEDS = 400;
export const MAX_CARS = 150;
// Densest street (rush hour, busy city): one walker per 20 m of road, one vehicle per 60 m.
export const PED_PER_M = 0.05;
export const CAR_PER_M = 0.017;

export const COLOR = {
  mine: 0x2f9e5f,
  other: 0x2f79c8,
  landmark: 0xe0a425,
  broken: 0x4e4942,
  weedA: 0x3c8f42,
  weedB: 0x6aaa4a,
  sign: 0xf4d35e,
};

const NAME_RE = /[<>&"'`\\/]/;

export function tileOf(lon, lat) {
  const x = Math.floor(lonToTileX(lon, TILE_Z));
  const y = Math.floor(latToTileY(lat, TILE_Z));
  return { x, y, key: `${TILE_Z}/${x}/${y}` };
}

export function tileNW(x, y) {
  const n = 2 ** TILE_Z;
  return { lon: tileXToLon(x, TILE_Z), lat: latFromMercatorY(y / n) };
}

export function hash32(str, extra = 0) {
  let h = (2166136261 ^ (extra >>> 0)) >>> 0;
  const s = String(str);
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

export function mulberry32(seed) {
  let a = seed >>> 0;
  return function rand() {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function asMs(time) {
  if (time instanceof Date) return time.getTime();
  if (typeof time === "number" && Number.isFinite(time)) {
    if (time > 0 && time < 1e11) return time * 1000;
    return time;
  }
  return Date.now();
}

const zoneFormat = new Map();

export function localParts(utcMs, timeZone) {
  const tz = timeZone || "UTC";
  try {
    let fmt = zoneFormat.get(tz);
    if (!fmt) {
      fmt = new Intl.DateTimeFormat("en-GB", {
        timeZone: tz,
        hour: "2-digit",
        minute: "2-digit",
        hourCycle: "h23",
      });
      zoneFormat.set(tz, fmt);
    }
    const parts = fmt.formatToParts(new Date(utcMs));
    const bag = {};
    for (const p of parts) if (p.type !== "literal") bag[p.type] = p.value;
    const hour = Number(bag.hour);
    const minute = Number(bag.minute);
    return {
      hour: Number.isFinite(hour) ? hour % 24 : 0,
      minute: Number.isFinite(minute) ? minute : 0,
    };
  } catch {
    const d = new Date(utcMs);
    return { hour: d.getUTCHours(), minute: d.getUTCMinutes() };
  }
}

export function minuteOfDay(hour, minute) {
  return ((hour * 60 + minute) % 1440 + 1440) % 1440;
}

/**
 * Local minute-of-day cached for 30 s. The cache is keyed on the time zone: the city's
 * zone arrives after the first frames, and a minute cached for UTC kept disagreeing with
 * the one the crowd was built for, so it rebuilt (and re-rendered) every frame for as
 * long as the clock stood still (?time=).
 */
export function createMinuteCache(ttlMs = 30000) {
  let tz = null;
  let minute = -1;
  let until = 0;
  return {
    get(ms, timeZone) {
      const z = timeZone || "UTC";
      if (minute < 0 || z !== tz || ms >= until || ms < until - 2 * ttlMs) {
        const parts = localParts(ms, z);
        minute = minuteOfDay(parts.hour, parts.minute);
        tz = z;
        until = ms + ttlMs;
      }
      return minute;
    },
  };
}

/** Whole coins, rounded down. Amounts on the wire are centi-coins. */
export function coinsDown(centi) {
  const n = Number(centi);
  if (!Number.isFinite(n)) return 0;
  return Math.floor(n / 100);
}

export function formatCoins(centi, locale) {
  let loc = "en";
  try {
    loc = locale || (typeof Intl !== "undefined" ? undefined : "en");
  } catch { /* keep en */ }
  return new Intl.NumberFormat(loc || "en", { maximumFractionDigits: 0 }).format(coinsDown(centi));
}

export function countdown(endsAt, nowMs) {
  const ms = Date.parse(endsAt) - nowMs;
  if (!Number.isFinite(ms)) return "";
  if (ms <= 0) return "0:00";
  const s = Math.floor(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = s % 60;
  const pad = (n) => (n < 10 ? "0" + n : String(n));
  if (h > 0) return h + ":" + pad(m) + ":" + pad(ss);
  return m + ":" + pad(ss);
}

/** Fraction of the final hour still left, for the countdown ring. */
export function ringFraction(endsAt, nowMs) {
  const ms = Date.parse(endsAt) - nowMs;
  if (!Number.isFinite(ms) || ms <= 0) return 0;
  return Math.min(1, ms / 3600000);
}

export function pointInRing(ring, lon, lat) {
  if (!ring || ring.length < 3) return false;
  let inside = false;
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    const yi = ring[i][1];
    const yj = ring[j][1];
    const xi = ring[i][0];
    const xj = ring[j][0];
    if ((yi > lat) !== (yj > lat) && lon < ((xj - xi) * (lat - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}

export function ringCentroid(ring) {
  if (!ring || !ring.length) return null;
  let lon = 0;
  let lat = 0;
  for (const p of ring) {
    lon += p[0];
    lat += p[1];
  }
  return { lon: lon / ring.length, lat: lat / ring.length };
}

/**
 * Chunk-group space. `toWorld` is treated as group-local (what we parent to
 * the chunk group): x east, y metres, z south. The affine fit also accepts
 * tile fractions and metre offsets.
 */
// Instance scale for a weed tuft. Chunk-local x/z are tile units while y is
// metres, and `k` is metres per tile unit, so the horizontal scale has to be
// `s / k`; a plain `s` made every tuft about a kilometre wide.
export function weedScale(s, k) {
  const kk = k > 1e-6 ? k : 1;
  return { x: s / kk, y: s, z: s / kk };
}

export function calibrate(info) {
  const n = 2 ** TILE_Z;
  const lon0 = tileXToLon(info.x, TILE_Z);
  const lat0 = latFromMercatorY(info.y / n);
  const lon1 = tileXToLon(info.x + 1, TILE_Z);
  const lat1 = latFromMercatorY((info.y + 1) / n);
  const to = (lon, lat, h) => {
    if (typeof info.toWorld === "function") {
      const v = info.toWorld(lon, lat, h || 0);
      return { x: v.x, y: v.y, z: v.z };
    }
    return {
      x: lonToTileX(lon, TILE_Z) - info.x,
      y: h || 0,
      z: latToTileY(lat, TILE_Z) - info.y,
    };
  };
  const p00 = to(lon0, lat0, 0);
  const p10 = to(lon1, lat0, 0);
  const p01 = to(lon0, lat1, 0);
  const ex = { x: p10.x - p00.x, z: p10.z - p00.z };
  const ez = { x: p01.x - p00.x, z: p01.z - p00.z };
  const det = ex.x * ez.z - ex.z * ez.x;
  const edge = Math.hypot(ex.x, ex.z) || 1;
  const k = metersPerUnit(info.y) / edge;
  return {
    to,
    k,
    unproject(x, z) {
      if (!Number.isFinite(det) || Math.abs(det) < 1e-14) {
        return {
          lon: tileXToLon(info.x + x, TILE_Z),
          lat: latFromMercatorY((info.y + z) / n),
        };
      }
      const dx = x - p00.x;
      const dz = z - p00.z;
      const u = (dx * ez.z - dz * ez.x) / det;
      const v = (ex.x * dz - ex.z * dx) / det;
      return {
        lon: lon0 + (lon1 - lon0) * u,
        lat: latFromMercatorY((info.y + v) / n),
      };
    },
  };
}

export function inflateFlat(pts, dist) {
  const n = pts.length;
  if (n < 3 || !(dist > 0)) return pts.map((p) => ({ x: p.x, z: p.z, y: p.y || 0 }));
  let area = 0;
  for (let i = 0, j = n - 1; i < n; j = i++) area += pts[j].x * pts[i].z - pts[i].x * pts[j].z;
  const sign = area >= 0 ? 1 : -1;
  const out = new Array(n);
  for (let i = 0; i < n; i++) {
    const prev = pts[(i + n - 1) % n];
    const cur = pts[i];
    const next = pts[(i + 1) % n];
    let ax = cur.x - prev.x;
    let az = cur.z - prev.z;
    let bx = next.x - cur.x;
    let bz = next.z - cur.z;
    const la = Math.hypot(ax, az) || 1;
    const lb = Math.hypot(bx, bz) || 1;
    ax /= la;
    az /= la;
    bx /= lb;
    bz /= lb;
    // Outward for a CCW ring in x/z (y up, z south) is to the right of travel
    // when area is positive in the x/z shoelace used above. `sign` flips it.
    let nx = (az + bz) * 0.5;
    let nz = -(ax + bx) * 0.5;
    const nl = Math.hypot(nx, nz) || 1;
    nx = (nx / nl) * sign;
    nz = (nz / nl) * sign;
    out[i] = { x: cur.x + nx * dist, z: cur.z + nz * dist, y: cur.y || 0 };
  }
  return out;
}

export function holdingsById(me) {
  const m = new Map();
  const list = me?.holdings;
  if (!list) return m;
  for (let i = 0; i < list.length; i++) {
    const h = list[i];
    if (h && h.plot_id) m.set(h.plot_id, h.status || "owned");
  }
  return m;
}

export function myAccountId(me) {
  return me?.account?.account_id || me?.account_id || "";
}

/** null → not drawn by the ownership layer (bankrupt belongs to `broken`). */
export function ownershipColor(plot, holdingStatus, accountId) {
  if (!plot) return null;
  const mine = holdingStatus === "owned" || (!!accountId && plot.oid === accountId && holdingStatus !== "bankrupt");
  if (plot.s === "bankrupt" && !mine) return null;
  if (holdingStatus === "bankrupt" && !mine) return null;
  if (mine && plot.s !== "landmark") return COLOR.mine;
  if (plot.s === "landmark") return COLOR.landmark;
  if (plot.s === "owned" || plot.s === "bankrupt") return plot.s === "bankrupt" ? null : COLOR.other;
  if (mine) return COLOR.mine;
  return null;
}

export function isBroken(plot, holdingStatus) {
  if (holdingStatus === "owned") return false;
  return plot?.s === "bankrupt" || holdingStatus === "bankrupt";
}

/**
 * A label is shown only when every word is a published name-builder display
 * string for its pattern slot. Free text, markup and unknown words are dropped.
 */
export function compileNameChecker(payloads) {
  const classes = new Map();
  const patterns = [];
  const list = Array.isArray(payloads) ? payloads : [payloads];
  for (const payload of list) absorbNames(payload, classes, patterns);
  const pattern = patterns[0] || ["adj", "noun"];
  return function isDisplayName(name) {
    if (typeof name !== "string") return false;
    const trimmed = name.trim();
    if (!trimmed || trimmed.length > 48 || NAME_RE.test(trimmed)) return false;
    const parts = trimmed.split(" ").filter(Boolean);
    if (parts.length !== pattern.length) return false;
    for (let i = 0; i < parts.length; i++) {
      const set = classes.get(pattern[i]);
      if (!set || !set.has(parts[i])) return false;
    }
    return true;
  };
}

function absorbNames(payload, classes, patterns) {
  if (!payload || typeof payload !== "object") return;
  const pattern = payload.display?.pattern || payload.pattern;
  if (Array.isArray(pattern) && pattern.length && !patterns.length) patterns.push(pattern.slice());
  const words = payload.words || payload;
  walkNameNode(words, null, classes);
}

function walkNameNode(node, cls, classes) {
  if (!node || typeof node !== "object" || Array.isArray(node)) return;
  for (const [k, v] of Object.entries(node)) {
    if (k === "version" || k === "display" || k === "business" || k === "pattern") continue;
    if (typeof v === "string") {
      if (cls === "adj" || cls === "noun" || cls === "category") addWord(classes, cls, v);
      continue;
    }
    if (v && typeof v === "object") {
      const next = k === "adj" || k === "noun" || k === "category" ? k : cls;
      walkNameNode(v, next, classes);
    }
  }
}

function addWord(classes, slot, word) {
  if (!word || NAME_RE.test(word)) return;
  let set = classes.get(slot);
  if (!set) classes.set(slot, (set = new Set()));
  set.add(word);
}

export function hasPanel(openPanels, id) {
  if (!openPanels) return false;
  if (typeof openPanels.has === "function") return openPanels.has(id);
  if (Array.isArray(openPanels)) return openPanels.includes(id);
  return false;
}

export function rentalsShown(openPanels, toggleOn) {
  return hasPanel(openPanels, "rentals") || !!toggleOn;
}

export function rentalMode(zoom) {
  return zoom < RENT_ZOOM ? "clusters" : "pins";
}

export function clusterItems(items, zoom) {
  const cell = (360 / 2 ** Math.max(1, zoom)) * 1.6;
  const buckets = new Map();
  const list = items || [];
  for (let i = 0; i < list.length; i++) {
    const it = list[i];
    if (!Number.isFinite(it?.lon) || !Number.isFinite(it?.lat)) continue;
    const gx = Math.floor(it.lon / cell);
    const gy = Math.floor(it.lat / cell);
    const key = gx + ":" + gy;
    let b = buckets.get(key);
    if (!b) {
      b = { lon: 0, lat: 0, n: 0, min: Infinity, max: -Infinity };
      buckets.set(key, b);
    }
    b.lon += it.lon;
    b.lat += it.lat;
    b.n++;
    const rent = Number(it.rent_per_day);
    if (Number.isFinite(rent)) {
      if (rent < b.min) b.min = rent;
      if (rent > b.max) b.max = rent;
    }
  }
  const out = [];
  for (const b of buckets.values()) {
    out.push({
      lon: b.lon / b.n,
      lat: b.lat / b.n,
      count: b.n,
      min_rent: Number.isFinite(b.min) ? b.min : 0,
      max_rent: Number.isFinite(b.max) ? b.max : 0,
    });
  }
  return out;
}

export function rentalMarks(zoom, response) {
  const mode = rentalMode(zoom);
  const res = response || {};
  if (mode === "clusters") {
    if (Array.isArray(res.clusters) && res.clusters.length) {
      return {
        mode,
        marks: res.clusters.map((c) => ({
          lon: c.lon,
          lat: c.lat,
          count: c.count || 0,
          min_rent: c.min_rent ?? 0,
          max_rent: c.max_rent ?? 0,
          plot_id: c.plot_id || "",
        })),
      };
    }
    return { mode, marks: clusterItems(res.items, zoom) };
  }
  const items = Array.isArray(res.items) ? res.items : [];
  return {
    mode,
    marks: items.filter((it) => it && Number.isFinite(it.lon) && Number.isFinite(it.lat)),
  };
}

export function hourFactor(hour, minute = 0) {
  const h = hour + minute / 60;
  if (h >= 7 && h < 9.5) return 1;
  if (h >= 16 && h < 18.5) return 0.92;
  if (h >= 9.5 && h < 16) return 0.62;
  if (h >= 18.5 && h < 22) return 0.48;
  if (h >= 5 && h < 7) return 0.4;
  return 0.16;
}

export function weatherCrowd(w) {
  if (!w) return { raining: false, wet: false };
  const precip = Number(w.precip) || 0;
  const type = Number(w.type) || 0;
  const wet = precip >= 0.2 || type === 1 || type === 2 || type === 3;
  const raining = type === 1 || type === 3 || (precip >= 0.4 && type !== 2);
  return { raining, wet };
}

export function wxOverride(search) {
  let raw = search;
  if (raw == null) {
    try {
      raw = typeof location !== "undefined" ? location.search : "";
    } catch {
      raw = "";
    }
  }
  const k = new URLSearchParams(raw || "").get("wx");
  if (k === "rain" || k === "storm") return { precip: 4, type: 1, cloud: 1 };
  if (k === "snow") return { precip: 3, type: 2, cloud: 1 };
  if (k === "clear") return { precip: 0, type: 0, cloud: 0.05 };
  return null;
}

export function crowdBudget(opts) {
  const zoom = opts.zoom ?? 16;
  if (zoom < CROWD_ZOOM) return { pedestrians: 0, cars: 0, umbrellas: false, pedDensity: 0, carDensity: 0 };
  const presence = Math.min(1, Math.max(0, Number(opts.avatarsPresent) || 0) / 800);
  const biz = Math.min(1, Math.max(0, Number(opts.businessCount) || 0) / 300);
  const life = 0.35 + 0.4 * presence + 0.25 * biz;
  const time = hourFactor(opts.hour ?? 12, opts.minute ?? 0);
  let peds = Math.round(MAX_PEDS * life * time);
  let cars = Math.round(MAX_CARS * (0.45 + 0.55 * life) * Math.max(0.35, time));
  const raining = !!opts.raining;
  const wet = raining || !!opts.wet;
  if (wet) {
    peds = Math.round(peds * 0.38);
    cars = Math.round(cars * 0.8);
  }
  if (peds < 0) peds = 0;
  if (cars < 0) cars = 0;
  if (peds > MAX_PEDS) peds = MAX_PEDS;
  if (cars > MAX_CARS) cars = MAX_CARS;
  return {
    pedestrians: peds,
    cars,
    umbrellas: raining && peds > 0,
    // Agents per metre of usable road around the view; the totals above cap them.
    pedDensity: (peds / MAX_PEDS) * PED_PER_M,
    carDensity: (cars / MAX_CARS) * CAR_PER_M,
  };
}

export function zoomFade(zoom) {
  if (zoom < CROWD_ZOOM) return 0;
  if (zoom >= 16.1) return 1;
  const t = (zoom - CROWD_ZOOM) / 0.6;
  return t * t * (3 - 2 * t);
}

export function assignCounts(nChunks, total, slots) {
  const out = new Array(Math.max(0, nChunks)).fill(0);
  if (!nChunks || total <= 0) return out;
  const use = Math.min(nChunks, slots);
  let left = total;
  const base = Math.floor(total / use);
  let rem = total - base * use;
  for (let i = 0; i < use; i++) {
    let n = base;
    if (rem > 0) {
      n++;
      rem--;
    }
    if (n > left) n = left;
    out[i] = n;
    left -= n;
  }
  return out;
}

// Who may use which line. Tile classes (OpenMapTiles): path (subclass footway, pedestrian, steps,
// cycleway, platform ...), track, service, minor, tertiary .. motorway, rail, pier, ferry, transit.
const NEVER_CLS = new Set(["motorway", "trunk", "rail", "pier", "ferry", "transit", "aerialway", "bus_guideway", "busway", "raceway", "bridge", "subway", "tram", "light_rail", "funicular", "narrow_gauge", ""]);
const SIDE_CLS = new Set(["primary", "secondary", "tertiary", "minor", "service"]);
const DRIVE_CLS = new Set(["motorway", "trunk", "primary", "secondary", "tertiary", "minor", "service"]);
const FOOT_SUB_NO = new Set(["cycleway", "platform", "bridleway"]);

/**
 * What a line is for. ped: "centre" (walk on the line), "side" (walk on the sidewalk), null (never);
 * car: motor vehicles and bikes; bike: bicycles only (cycleways); rail: a railway for trains.
 */
export function roadRule(cls, sub, ramp) {
  let c = String(cls || "").toLowerCase();
  const s = String(sub || "").toLowerCase();
  if (c.endsWith("_construction") || c.endsWith("_proposed")) return { ped: null, car: false, bike: false, rail: false };
  if (c === "rail") return { ped: null, car: false, bike: false, rail: s === "" || s === "rail" || s === "light_rail" || s === "narrow_gauge" };
  if (NEVER_CLS.has(c) && !DRIVE_CLS.has(c)) return { ped: null, car: false, bike: false, rail: false };
  const car = DRIVE_CLS.has(c);
  if (c === "path" || c === "track" || c === "pedestrian" || c === "footway" || c === "steps") {
    if (s === "cycleway") return { ped: null, car: false, bike: true, rail: false };
    if (FOOT_SUB_NO.has(s)) return { ped: null, car: false, bike: false, rail: false };
    return { ped: "centre", car: false, bike: false, rail: false };
  }
  if (c === "living_street") return { ped: "side", car: true, bike: false, rail: false };
  if (SIDE_CLS.has(c)) return { ped: ramp ? null : "side", car, bike: false, rail: false };
  return { ped: null, car, bike: false, rail: false };
}

/** A line the kind of agent may use: kind "ped" or "car" (cars, vans, bikes; cycleways are bikes only). */
export function roadUsable(cls, kind, sub, ramp) {
  const r = roadRule(cls, sub, ramp);
  if (kind === "car") return r.car || r.bike;
  return r.ped !== null;
}

export function createRoadBook() {
  const chunks = new Map();
  return {
    set(key, lines) {
      chunks.set(key, lines || []);
    },
    remove(key) {
      chunks.delete(key);
    },
    /** @returns {{cls:string, pts:{lon:number,lat:number}[]}[]} */
    near(lon, lat, radiusM) {
      const pad = radiusM / 111320;
      const out = [];
      for (const lines of chunks.values()) {
        for (let i = 0; i < lines.length; i++) {
          const line = lines[i];
          if (lon > line.maxLon + pad || lon < line.minLon - pad || lat > line.maxLat + pad || lat < line.minLat - pad) continue;
          out.push(line);
        }
      }
      return out;
    },
    linesIn(key) {
      return chunks.get(key) || [];
    },
  };
}

export function ingestRoads(book, key, info) {
  const cal = calibrate(info);
  const lines = [];
  const segs = [];
  const rails = [];
  const roads = info.roads || [];
  for (let r = 0; r < roads.length; r++) {
    const road = roads[r];
    if (!road || !road.pts) continue;
    const line = polylineFromPts(road.pts, (x, z) => cal.unproject(x, z), road.cls);
    if (line) lines.push(line);
    const hw = Number.isFinite(road.hw) ? road.hw : roadHalfWidth(road.cls);
    const meta = { sub: road.sub || "", br: !!road.bridge, hw, ramp: !!road.ramp };
    if (roadRule(road.cls, road.sub).rail) {
      rails.push({ pts: road.pts, br: !!road.bridge });
      continue;
    }
    const part = runsFromTriplets(road.pts, road.cls, cal.k, 120, 1.5, meta);
    for (let i = 0; i < part.length; i++) segs.push(part[i]);
  }
  book.set(key, lines);
  return { cal, lines, segs, rails };
}

export function polylineFromPts(pts, unproject, cls) {
  const out = [];
  if (!pts || !pts.length) return null;
  let minLon = Infinity;
  let maxLon = -Infinity;
  let minLat = Infinity;
  let maxLat = -Infinity;
  for (let i = 0; i + 2 < pts.length; i += 3) {
    const ll = unproject(pts[i], pts[i + 2]);
    if (!ll || !Number.isFinite(ll.lon) || !Number.isFinite(ll.lat)) continue;
    const prev = out[out.length - 1];
    if (prev && Math.abs(prev.lon - ll.lon) < 1e-10 && Math.abs(prev.lat - ll.lat) < 1e-10) continue;
    out.push({ lon: ll.lon, lat: ll.lat });
    if (ll.lon < minLon) minLon = ll.lon;
    if (ll.lon > maxLon) maxLon = ll.lon;
    if (ll.lat < minLat) minLat = ll.lat;
    if (ll.lat > maxLat) maxLat = ll.lat;
  }
  if (out.length < 2) return null;
  return { cls: cls || "", pts: out, minLon, maxLon, minLat, maxLat };
}

export function metersBetween(aLon, aLat, bLon, bLat) {
  const p = Math.PI / 180;
  const dLat = (bLat - aLat) * p;
  const dLon = (bLon - aLon) * p;
  const s = Math.sin(dLat / 2) ** 2 + Math.cos(aLat * p) * Math.cos(bLat * p) * Math.sin(dLon / 2) ** 2;
  return 2 * 6371000 * Math.asin(Math.min(1, Math.sqrt(s)));
}

export function toLocalMeters(lon, lat, lon0, lat0) {
  const p = Math.PI / 180;
  return {
    x: (lon - lon0) * p * Math.cos(lat0 * p) * 6371000,
    y: (lat - lat0) * p * 6371000,
  };
}

export function fromLocalMeters(x, y, lon0, lat0) {
  const p = Math.PI / 180;
  const lat = lat0 + (y / 6371000) / p;
  const lon = lon0 + x / (6371000 * Math.cos(lat0 * p) * p);
  return { lon, lat };
}

function projectPoint(p, a, b) {
  const abx = b.x - a.x;
  const aby = b.y - a.y;
  const l2 = abx * abx + aby * aby;
  let t = 0;
  if (l2 > 1e-8) t = ((p.x - a.x) * abx + (p.y - a.y) * aby) / l2;
  if (t < 0) t = 0;
  else if (t > 1) t = 1;
  return { x: a.x + abx * t, y: a.y + aby * t };
}

function dist(a, b) {
  return Math.hypot(a.x - b.x, a.y - b.y);
}

/**
 * Walk along roads when both ends are within snapM of the network.
 * Otherwise a straight segment. Points are {x,y} in metres.
 */
export function planRoute(start, goal, lines, snapM = ROAD_SNAP_M) {
  if (!lines || !lines.length) return { kind: "straight", points: [start, goal] };
  const nodes = [];
  const adj = [];
  const link = (ia, ib) => {
    if (ia === ib) return;
    const d = dist(nodes[ia], nodes[ib]);
    if (d < 0.05) return;
    adj[ia].push(ib, d);
    adj[ib].push(ia, d);
  };
  for (let li = 0; li < lines.length; li++) {
    const line = lines[li];
    if (!line || line.length < 2) continue;
    let prevI = -1;
    let prev = null;
    let carry = 0;
    for (let i = 0; i < line.length; i++) {
      const p = line[i];
      if (prev) {
        const step = dist(prev, p);
        carry += step;
        if (carry < 18 && i !== line.length - 1) {
          prev = p;
          continue;
        }
        carry = 0;
      }
      const idx = nodes.length;
      nodes.push({ x: p.x, y: p.y });
      adj.push([]);
      if (prevI >= 0) link(prevI, idx);
      prevI = idx;
      prev = p;
    }
  }
  if (!nodes.length) return { kind: "straight", points: [start, goal] };
  // Junctions: connect nearby endpoints / samples.
  const cell = 14;
  const grid = new Map();
  for (let i = 0; i < nodes.length; i++) {
    const ix = Math.floor(nodes[i].x / cell);
    const iy = Math.floor(nodes[i].y / cell);
    const k = ix + "," + iy;
    const arr = grid.get(k);
    if (arr) arr.push(i);
    else grid.set(k, [i]);
  }
  for (let i = 0; i < nodes.length; i++) {
    const ix = Math.floor(nodes[i].x / cell);
    const iy = Math.floor(nodes[i].y / cell);
    for (let dx = -1; dx <= 1; dx++) {
      for (let dy = -1; dy <= 1; dy++) {
        const arr = grid.get(ix + dx + "," + (iy + dy));
        if (!arr) continue;
        for (let j = 0; j < arr.length; j++) {
          const o = arr[j];
          if (o <= i) continue;
          if (dist(nodes[i], nodes[o]) <= 14) link(i, o);
        }
      }
    }
  }
  let bestS = -1;
  let bestSD = Infinity;
  let bestG = -1;
  let bestGD = Infinity;
  for (let i = 0; i < nodes.length; i++) {
    const ds = dist(nodes[i], start);
    if (ds < bestSD) {
      bestSD = ds;
      bestS = i;
    }
    const dg = dist(nodes[i], goal);
    if (dg < bestGD) {
      bestGD = dg;
      bestG = i;
    }
  }
  // Also consider the true closest point on each raw segment, not only samples.
  for (let li = 0; li < lines.length; li++) {
    const line = lines[li];
    for (let i = 0; i < line.length - 1; i++) {
      const ps = projectPoint(start, line[i], line[i + 1]);
      const ds = dist(ps, start);
      if (ds < bestSD) bestSD = ds;
      const pg = projectPoint(goal, line[i], line[i + 1]);
      const dg = dist(pg, goal);
      if (dg < bestGD) bestGD = dg;
    }
  }
  if (bestS < 0 || bestSD > snapM || bestGD > snapM) return { kind: "straight", points: [start, goal] };
  if (bestS === bestG) return { kind: "road", points: [start, nodes[bestS], goal] };
  const n = nodes.length;
  const distA = new Float64Array(n);
  const prev = new Int32Array(n);
  for (let i = 0; i < n; i++) {
    distA[i] = Infinity;
    prev[i] = -1;
  }
  distA[bestS] = 0;
  const used = new Uint8Array(n);
  for (let iter = 0; iter < n; iter++) {
    let u = -1;
    let best = Infinity;
    for (let i = 0; i < n; i++) {
      if (!used[i] && distA[i] < best) {
        best = distA[i];
        u = i;
      }
    }
    if (u < 0 || u === bestG) break;
    used[u] = 1;
    const edges = adj[u];
    for (let e = 0; e < edges.length; e += 2) {
      const v = edges[e];
      const w = edges[e + 1];
      const nd = distA[u] + w;
      if (nd < distA[v]) {
        distA[v] = nd;
        prev[v] = u;
      }
    }
  }
  if (!Number.isFinite(distA[bestG])) return { kind: "straight", points: [start, goal] };
  const chain = [];
  for (let u = bestG; u >= 0; u = prev[u]) {
    chain.push(nodes[u]);
    if (u === bestS) break;
    if (chain.length > n) break;
  }
  chain.reverse();
  const points = [start];
  for (let i = 0; i < chain.length; i++) points.push(chain[i]);
  points.push(goal);
  return { kind: "road", points };
}

export function routeLonLat(start, goal, roadLines, snapM = ROAD_SNAP_M) {
  const lines = [];
  for (let i = 0; i < roadLines.length; i++) {
    const src = roadLines[i].pts || roadLines[i];
    if (!src || src.length < 2) continue;
    const line = new Array(src.length);
    for (let j = 0; j < src.length; j++) {
      const p = src[j];
      line[j] = toLocalMeters(p.lon, p.lat, start.lon, start.lat);
    }
    lines.push(line);
  }
  const g = toLocalMeters(goal.lon, goal.lat, start.lon, start.lat);
  const planned = planRoute({ x: 0, y: 0 }, g, lines, snapM);
  const points = new Array(planned.points.length);
  for (let i = 0; i < planned.points.length; i++) {
    const p = planned.points[i];
    points[i] = fromLocalMeters(p.x, p.y, start.lon, start.lat);
  }
  return { kind: planned.kind, points };
}

/** Pack a lon/lat polyline into parallel typed arrays with cumulative metres. */
export function packPath(points) {
  const n = points.length;
  const lon = new Float64Array(n);
  const lat = new Float64Array(n);
  const cum = new Float64Array(n);
  for (let i = 0; i < n; i++) {
    lon[i] = points[i].lon;
    lat[i] = points[i].lat;
    if (i) cum[i] = cum[i - 1] + metersBetween(lon[i - 1], lat[i - 1], lon[i], lat[i]);
  }
  return { lon, lat, cum, n, total: n ? cum[n - 1] : 0 };
}

export function walkStep(distanceRemaining, secondsUntil, dt, minMps = WALK_MPS) {
  if (!(dt > 0) || !(distanceRemaining > 0)) return 0;
  let speed = minMps;
  if (secondsUntil > 0.25) speed = Math.max(minMps, distanceRemaining / secondsUntil);
  if (speed > 80) speed = 80;
  const step = speed * dt;
  return step < distanceRemaining ? step : distanceRemaining;
}

/** Advance along a packed path. Mutates `cursor` {dist, i}. No allocation. */
export function advanceCursor(path, cursor, step) {
  if (!path || path.n < 2) return;
  cursor.dist += step;
  if (cursor.dist > path.total) cursor.dist = path.total;
  let i = cursor.i || 0;
  if (i < 0) i = 0;
  while (i < path.n - 2 && path.cum[i + 1] < cursor.dist) i++;
  cursor.i = i;
}

export function cursorLonLat(path, cursor, out) {
  const i = cursor.i || 0;
  if (!path || path.n === 0) return out;
  if (path.n === 1 || i >= path.n - 1) {
    out.lon = path.lon[path.n - 1];
    out.lat = path.lat[path.n - 1];
    return out;
  }
  const span = path.cum[i + 1] - path.cum[i] || 1;
  const u = (cursor.dist - path.cum[i]) / span;
  const t = u < 0 ? 0 : u > 1 ? 1 : u;
  out.lon = path.lon[i] + (path.lon[i + 1] - path.lon[i]) * t;
  out.lat = path.lat[i] + (path.lat[i + 1] - path.lat[i]) * t;
  return out;
}

const DEG = Math.PI / 180;

function unitVec(lon, lat) {
  const lo = lon * DEG;
  const la = lat * DEG;
  return [Math.cos(la) * Math.cos(lo), Math.cos(la) * Math.sin(lo), Math.sin(la)];
}

/**
 * The point a fraction u (0..1) along the great circle from [lon0, lat0] to [lon1, lat1]
 * (spherical interpolation, like the server). Writes into `out`.
 */
export function greatCirclePoint(lon0, lat0, lon1, lat1, u, out) {
  const a = unitVec(lon0, lat0);
  const b = unitVec(lon1, lat1);
  const dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  const cx = a[1] * b[2] - a[2] * b[1];
  const cy = a[2] * b[0] - a[0] * b[2];
  const cz = a[0] * b[1] - a[1] * b[0];
  const sinO = Math.sqrt(cx * cx + cy * cy + cz * cz);
  if (sinO < 1e-12) {
    out.lon = lon0 + (lon1 - lon0) * u;
    out.lat = lat0 + (lat1 - lat0) * u;
    return out;
  }
  const omega = Math.atan2(sinO, dot);
  const wa = Math.sin((1 - u) * omega) / sinO;
  const wb = Math.sin(u * omega) / sinO;
  const x = wa * a[0] + wb * b[0];
  const y = wa * a[1] + wb * b[1];
  const z = wa * a[2] + wb * b[2];
  out.lat = Math.atan2(z, Math.hypot(x, y)) / DEG;
  out.lon = Math.atan2(y, x) / DEG;
  return out;
}

/**
 * Where a server trip is at `nowMs` (game time, see gameNowMs), on the great circle between
 * `travel.from` and `travel.to` ([lon, lat]) as the server computes it. Writes into `out` and
 * returns the progress 0..1, or -1 when the trip is missing or malformed.
 */
export function travelProgress(travel, nowMs, out) {
  if (!travel || !Array.isArray(travel.from) || !Array.isArray(travel.to)) return -1;
  const depart = Date.parse(travel.depart);
  const arrive = Date.parse(travel.arrive);
  const [lon0, lat0] = travel.from;
  const [lon1, lat1] = travel.to;
  if (![depart, arrive, lon0, lat0, lon1, lat1].every(Number.isFinite)) return -1;
  const span = arrive - depart;
  const u = span > 0 ? Math.min(1, Math.max(0, (nowMs - depart) / span)) : 1;
  if (u <= 0) {
    out.lon = lon0;
    out.lat = lat0;
  } else if (u >= 1) {
    out.lon = lon1;
    out.lat = lat1;
  } else {
    greatCirclePoint(lon0, lat0, lon1, lat1, u, out);
  }
  return u;
}

/**
 * Ties the server's game clock to the client's: server_now / clock_rate come with the avatar
 * (game seconds per real second, above 1 only in an accelerated run). `receivedMs` is when it
 * arrived. Without them the game clock is taken to be the real one.
 */
export function clockAnchor(avatar, receivedMs) {
  const server = Date.parse(avatar && avatar.server_now);
  if (!Number.isFinite(server)) return null;
  const rate = Number(avatar.clock_rate);
  return { server, real: receivedMs, rate: Number.isFinite(rate) && rate >= 1 ? rate : 1 };
}

/** Game time (ms) at real time `realMs`. */
export function gameNowMs(anchor, realMs) {
  if (!anchor) return realMs;
  return anchor.server + (realMs - anchor.real) * anchor.rate;
}

/** Real milliseconds until game time `gameMs` (negative when it has passed). */
export function realMsUntil(anchor, gameMs, realMs) {
  return (gameMs - gameNowMs(anchor, realMs)) / (anchor ? anchor.rate : 1);
}

const anchors = new WeakMap();
/** The clock anchor of an avatar object, fixed the first time it is asked for (on receipt). */
export function anchorOf(avatar, realMs = Date.now()) {
  if (!avatar || typeof avatar !== "object") return null;
  if (!anchors.has(avatar)) anchors.set(avatar, clockAnchor(avatar, realMs));
  return anchors.get(avatar);
}

/**
 * Redraw rate for the avatar on a trip: one frame per pixel moved on screen, between 2 and
 * `maxFps`. `metersPerSecond` is the real-time ground speed, `metersPerPixel` the map scale.
 */
export function tripFps(metersPerSecond, metersPerPixel, maxFps = 30) {
  if (!(metersPerSecond > 0) || !(metersPerPixel > 0)) return 2;
  return Math.min(maxFps, Math.max(2, metersPerSecond / metersPerPixel));
}

export function activityTarget(avatar, places) {
  if (!avatar) return null;
  const a = avatar.activity;
  if (a && Number.isFinite(a.lon) && Number.isFinite(a.lat)) {
    return { lon: a.lon, lat: a.lat, kind: a.kind || "", until: a.until || "", placeId: a.place_id || "" };
  }
  if (a?.place_id && places) {
    for (let i = 0; i < places.length; i++) {
      const p = places[i];
      if (p && p.place_id === a.place_id && Number.isFinite(p.lon) && Number.isFinite(p.lat)) {
        return { lon: p.lon, lat: p.lat, kind: a.kind || "", until: a.until || "", placeId: a.place_id };
      }
    }
  }
  if (Number.isFinite(avatar.lon) && Number.isFinite(avatar.lat)) {
    return { lon: avatar.lon, lat: avatar.lat, kind: a?.kind || "", until: a?.until || "", placeId: "" };
  }
  return null;
}

export function asleep(activity) {
  return activity?.kind === "sleep";
}

const MOODS = new Set(["happy", "content", "hungry", "tired", "bored", "grumpy"]);
export function moodOf(avatar) {
  const m = avatar?.mood;
  return MOODS.has(m) ? m : "content";
}

/**
 * Orthographic pick matching main.js: camera on the cube diagonal, +x east, +z south.
 * `nx`/`ny` are NDC (ny +1 at the top). Returns null when the ray misses the ground.
 */
export function pointerToLonLat(opts) {
  const zoom = opts.zoom;
  const aspect = opts.aspect > 0 ? opts.aspect : 1;
  // opts.pitch: camera elevation above the horizon (radians); default isometric.
  const pitch = Number.isFinite(opts.pitch) ? opts.pitch : Math.asin(1 / Math.sqrt(3));
  const sinP = Math.cos(pitch);
  const cosP = Math.sin(pitch);
  const az = opts.azimuth || 0;
  const eyeX = sinP * Math.sin(az);
  const eyeY = cosP;
  const eyeZ = sinP * Math.cos(az);
  // camera z (backward) = eye direction; right = normalize(cross(up, z))
  let rx = eyeZ;
  let ry = 0;
  let rz = -eyeX;
  const rl = Math.hypot(rx, ry, rz) || 1;
  rx /= rl;
  ry /= rl;
  rz /= rl;
  const ux = eyeY * rz - eyeZ * ry;
  const uy = eyeZ * rx - eyeX * rz;
  const uz = eyeX * ry - eyeY * rx;
  const h = orthoSizeFor(zoom) / 2;
  const ox = opts.nx * h * aspect;
  const oy = opts.ny * h;
  const distC = 120;
  const oxr = eyeX * distC + rx * ox + ux * oy;
  const oyr = eyeY * distC + ry * ox + uy * oy;
  const ozr = eyeZ * distC + rz * ox + uz * oy;
  const dy = -eyeY;
  if (Math.abs(dy) < 1e-8) return null;
  const t = -oyr / dy;
  const hx = oxr + t * -eyeX;
  const hz = ozr + t * -eyeZ;
  const dz = dataZoomFor(zoom);
  const n = 2 ** dz;
  const cy = latToTileY(opts.lat, dz);
  return {
    lon: wrapLon(opts.lon + (hx / n) * 360),
    lat: latFromMercatorY(Math.min(0.999999, Math.max(1e-6, (cy + hz) / n))),
  };
}

export function viewBBox(frame) {
  const aspect = frame.aspect > 0 ? frame.aspect : 1.6;
  const corners = [-1, -1, 1, -1, 1, 1, -1, 1];
  let w = Infinity;
  let s = Infinity;
  let e = -Infinity;
  let n = -Infinity;
  for (let i = 0; i < corners.length; i += 2) {
    const p = pointerToLonLat({
      nx: corners[i],
      ny: corners[i + 1],
      zoom: frame.zoom,
      lon: frame.lon,
      lat: frame.lat,
      azimuth: frame.azimuth || 0,
      pitch: frame.pitch,
      aspect,
    });
    if (!p) continue;
    if (p.lon < w) w = p.lon;
    if (p.lon > e) e = p.lon;
    if (p.lat < s) s = p.lat;
    if (p.lat > n) n = p.lat;
  }
  if (!Number.isFinite(w)) return [frame.lon - 0.01, frame.lat - 0.01, frame.lon + 0.01, frame.lat + 0.01];
  return [w, s, e, n];
}

export function pickNearest(lon, lat, marks, tolM) {
  let best = null;
  let bestD = tolM;
  for (let i = 0; i < marks.length; i++) {
    const m = marks[i];
    if (!Number.isFinite(m.lon) || !Number.isFinite(m.lat)) continue;
    const d = metersBetween(lon, lat, m.lon, m.lat);
    if (d <= bestD) {
      bestD = d;
      best = m;
    }
  }
  return best;
}

export function metersPerPixel(zoom, lat, canvasHeight) {
  const h = canvasHeight > 0 ? canvasHeight : 800;
  const mpt = (40075016.686 * Math.cos((lat * Math.PI) / 180)) / 2 ** dataZoomFor(zoom);
  return (orthoSizeFor(zoom) / h) * mpt;
}

export function bboxChanged(a, b, frac = 0.25) {
  if (!a || !b) return true;
  const aw = Math.max(1e-6, a[2] - a[0]);
  const ah = Math.max(1e-6, a[3] - a[1]);
  const dx = Math.abs((a[0] + a[2]) / 2 - (b[0] + b[2]) / 2);
  const dy = Math.abs((a[1] + a[3]) / 2 - (b[1] + b[3]) / 2);
  return dx > aw * frac || dy > ah * frac;
}

export function cityEventTile(ev, plotTile) {
  const d = ev?.data && typeof ev.data === "object" ? ev.data : {};
  const lon = num(ev?.lon) ?? num(d.lon) ?? num(d.c?.[0]);
  const lat = num(ev?.lat) ?? num(d.lat) ?? num(d.c?.[1]);
  if (lon != null && lat != null) return tileOf(lon, lat).key;
  const x = num(ev?.x) ?? num(d.x);
  const y = num(ev?.y) ?? num(d.y);
  if (x != null && y != null && ev?.z !== 0) return `${TILE_Z}/${x}/${y}`;
  const plotId = ev?.plot_id || d.plot_id || ev?.data?.plot_id;
  if (plotId && plotTile) return plotTile(plotId) || null;
  return null;
}

function num(v) {
  return typeof v === "number" && Number.isFinite(v) ? v : null;
}

export function segmentsFromTriplets(pts, cls) {
  const segs = [];
  if (!pts || pts.length < 6) return segs;
  let px = 0;
  let py = 0;
  let pz = 0;
  let has = false;
  for (let i = 0; i + 2 < pts.length; i += 3) {
    const x = pts[i];
    const y = pts[i + 1];
    const z = pts[i + 2];
    if (has) {
      const len = Math.hypot(x - px, z - pz);
      if (len > 1e-6) segs.push({ x0: px, z0: pz, x1: x, z1: z, y: (py + y) * 0.5, len, cls: cls || "" });
    }
    px = x;
    py = y;
    pz = z;
    has = true;
  }
  return segs;
}

// ---------- crowd: vehicles, sizes, lanes ----------

/** Seconds the shader clock wraps at. Speeds are multiples of 1/CLOCK_WRAP_S so the wrap is seamless. */
export const CLOCK_WRAP_S = 4096;
/** Width of a crowd cell in metres. Agents are seeded per cell so panning never re-rolls them. */
export const CELL_M = 150;

/**
 * The shader clock. Unix seconds (1.8e9) do not fit a float32 (the step is 128 s), so the
 * crowd stood still and jumped. Wrapped seconds keep full precision.
 */
export function crowdClock(ms) {
  const s = Number(ms) / 1000;
  if (!Number.isFinite(s)) return 0;
  return ((s % CLOCK_WRAP_S) + CLOCK_WRAP_S) % CLOCK_WRAP_S;
}

function smooth01(t) {
  const x = Math.min(1, Math.max(0, t));
  return x * x * (3 - 2 * x);
}

/**
 * Crowd members are drawn larger than life so they read from the iso camera, as in
 * city builders: biggest at z16, easing to a modest boost at close range.
 */
export const CROWD_SCALE = {
  ped: { near: 2.6, far: 6.5 },
  car: { near: 2.2, far: 4.2 },
};
export function crowdExaggeration(zoom, kind) {
  const s = CROWD_SCALE[kind === "car" ? "car" : "ped"];
  const t = smooth01(((Number(zoom) || 0) - 16) / 1.5);
  return s.far + (s.near - s.far) * t;
}

/** Vehicle mix: the share of each kind among everything on the road. */
export const VEHICLES = {
  bike: { share: 0.10, mps: 4.5, shape: [0.22, 0.8, 0.42], lane: 0.8 },
  moto: { share: 0.08, mps: 11, shape: [0.32, 0.85, 0.5], lane: 0.6 },
  van: { share: 0.07, mps: 7.5, shape: [1.05, 1.45, 1.15], lane: 0.5 },
  car: { share: 0.75, mps: 8.5, shape: [1, 1, 1], lane: 0.5 },
};
const VEHICLE_ORDER = ["bike", "moto", "van", "car"];

/** u in [0,1) -> vehicle kind. */
export function pickVehicle(u) {
  let acc = 0;
  for (let i = 0; i < VEHICLE_ORDER.length; i++) {
    acc += VEHICLES[VEHICLE_ORDER[i]].share;
    if (u < acc) return VEHICLE_ORDER[i];
  }
  return "car";
}

// Half widths mirror build.js (ROAD_SPEC); sidewalks are drawn from hw to hw + 1.5 for ranks 2..5.
const HALF_WIDTH = {
  motorway: 9, trunk: 7.5, primary: 6, secondary: 5, tertiary: 4.5, minor: 3.5, service: 2.25,
  busway: 3, raceway: 4, path: 1.25, track: 1.25, pier: 1.4, rail: 1.2,
};
export function roadHalfWidth(cls) {
  return HALF_WIDTH[String(cls || "").toLowerCase()] ?? 3;
}

/**
 * Metres from the centre line for a pedestrian, unsigned. Centre-walk lines (footway, path,
 * pedestrian, steps): 0 (the caller adds a small jitter). Roads with sidewalks: half the carriageway
 * plus 1 m. On a bridge the deck is all there is, so stay 0.7 m inside its edge.
 */
export function sidewalkOffset(cls, hw, bridge, sub) {
  const rule = roadRule(cls, sub).ped;
  if (rule !== "side") return 0;
  const h = hw > 0 ? hw : roadHalfWidth(cls);
  return bridge ? Math.max(0.4, h - 0.7) : h + 1;
}

/** Metres from the centre line for a vehicle's lane (to the right of travel). */
export function laneOffset(cls, vehicle, hw) {
  const lane = (VEHICLES[vehicle] || VEHICLES.car).lane;
  return Math.max(0.6, (hw > 0 ? hw : roadHalfWidth(cls)) * lane);
}

/**
 * Merge a road's consecutive short segments into straight runs, so an agent can walk
 * tens of metres instead of the 5-9 m between two vertices. pts are x,y,z triplets in
 * chunk units (x/z tiles, y metres); `k` is metres per x/z unit.
 */
export function runsFromTriplets(pts, cls, k, maxRunM = 120, maxDevM = 1.5, meta = null) {
  const runs = [];
  if (!pts || pts.length < 6) return runs;
  const kk = k > 0 ? k : 1;
  const maxLen = maxRunM / kk;
  const maxDev = maxDevM / kk;
  let start = null;
  let mids = [];
  let prev = null;
  const flush = () => {
    if (!start || !prev) return;
    const len = Math.hypot(prev.x - start.x, prev.z - start.z);
    if (len > 1e-6) runs.push({ x0: start.x, z0: start.z, x1: prev.x, z1: prev.z, y0: start.y, y1: prev.y, y: (start.y + prev.y) * 0.5, len, cls: cls || "", sub: meta?.sub || "", br: !!meta?.br, hw: meta?.hw > 0 ? meta.hw : roadHalfWidth(cls), ramp: !!meta?.ramp });
  };
  for (let i = 0; i + 2 < pts.length; i += 3) {
    const p = { x: pts[i], y: pts[i + 1], z: pts[i + 2] };
    if (!start) {
      start = p;
      prev = p;
      continue;
    }
    if (Math.hypot(p.x - prev.x, p.z - prev.z) < 1e-7) continue;
    const dx = p.x - start.x;
    const dz = p.z - start.z;
    const len = Math.hypot(dx, dz);
    let ok = len <= maxLen && len > 1e-7;
    if (ok) {
      const test = mids.concat(prev === start ? [] : [prev]);
      for (let m = 0; m < test.length && ok; m++) {
        const q = test[m];
        const dev = Math.abs((q.x - start.x) * dz - (q.z - start.z) * dx) / len;
        const t = ((q.x - start.x) * dx + (q.z - start.z) * dz) / (len * len);
        const yOn = start.y + (p.y - start.y) * t;
        if (dev > maxDev || t < 0 || Math.abs(q.y - yOn) > 0.3) ok = false;
      }
    }
    if (ok) {
      if (prev !== start) mids.push(prev);
      prev = p;
    } else {
      flush();
      start = prev;
      mids = [];
      prev = p;
    }
  }
  flush();
  return runs;
}

/** Cell grid for one chunk: cells of about CELL_M metres. */
export function cellGrid(k) {
  const n = Math.max(1, Math.ceil((k > 0 ? k : 1) / CELL_M));
  return { n, size: 1 / n };
}

/** Bucket runs into cells by their midpoint. Returns Map(cellId -> {cx, cz, runs, lenM}). */
export function bucketRuns(runs, k) {
  const { n } = cellGrid(k);
  const kk = k > 0 ? k : 1;
  const out = new Map();
  for (let i = 0; i < runs.length; i++) {
    const r = runs[i];
    const cx = Math.min(n - 1, Math.max(0, Math.floor(((r.x0 + r.x1) * 0.5) * n)));
    const cz = Math.min(n - 1, Math.max(0, Math.floor(((r.z0 + r.z1) * 0.5) * n)));
    const id = cz * n + cx;
    let cell = out.get(id);
    if (!cell) {
      cell = { id, cx, cz, runs: [], lenM: 0 };
      out.set(id, cell);
    }
    cell.runs.push(r);
    cell.lenM += r.len * kk;
  }
  return out;
}

/**
 * Cells within `radiusM` of the view centre (u, v in chunk fractions, 0..1 inside the chunk).
 * Null when the chunk is out of range.
 */
export function viewCellRange(u, v, radiusM, k) {
  const { n } = cellGrid(k);
  const r = radiusM / (k > 0 ? k : 1);
  const cx0 = Math.max(0, Math.floor((u - r) * n));
  const cx1 = Math.min(n - 1, Math.floor((u + r) * n));
  const cz0 = Math.max(0, Math.floor((v - r) * n));
  const cz1 = Math.min(n - 1, Math.floor((v + r) * n));
  if (cx1 < cx0 || cz1 < cz0 || u + r < 0 || v + r < 0 || u - r > 1 || v - r > 1) return null;
  return { cx0, cx1, cz0, cz1 };
}

/** Metres of ground the crowd covers around the view centre: the screen plus a margin. */
export function crowdRadiusM(zoom, lat, pxW = 1200, pxH = 800) {
  const mpp = (156543.03 * Math.cos(((Number(lat) || 0) * Math.PI) / 180)) / 2 ** (Number(zoom) || 16);
  return Math.max(120, mpp * Math.max(pxW, pxH) * 0.6 + CELL_M * 0.5);
}

/** Whole number of agents for an expected count, rounded the same way for every viewer (no clock in the seed: the journeys of the agents that stay must not change). */
export function cellAgentCount(expected, cellKey, kind) {
  if (!(expected > 0)) return 0;
  const rng = mulberry32(hash32(cellKey + "|n|" + kind));
  return Math.floor(expected + rng());
}

// ---------- crowd: road graph, itineraries, parking ----------

/** Road graph of a chunk from merged runs. Nodes sit on a 1 m grid (k = metres per unit). */
export function buildRoadGraph(runs, k) {
  const kk = k > 0 ? k : 1;
  const byKey = new Map();
  const nodes = [];
  const nodeOf = (x, y, z) => {
    const key = Math.round(x * kk) + "," + Math.round(z * kk);
    let n = byKey.get(key);
    if (!n) {
      n = { id: nodes.length, x, y, z, edges: [] };
      byKey.set(key, n);
      nodes.push(n);
    }
    return n;
  };
  for (let i = 0; i < runs.length; i++) {
    const r = runs[i];
    const a = nodeOf(r.x0, r.y0 ?? r.y, r.z0);
    const b = nodeOf(r.x1, r.y1 ?? r.y, r.z1);
    if (a === b) continue;
    a.edges.push({ to: b, cls: r.cls, m: r });
    b.edges.push({ to: a, cls: r.cls, m: r });
  }
  return { nodes, nodeOf, byKey, k: kk };
}

/**
 * Random walk over the graph from one end of `run`, preferring to carry straight on and
 * turning at junctions now and then. It ends after about `targetM` metres or at a dead end.
 * `canUse(run)` (optional) keeps the walk off lines the agent may not use.
 * @returns {{pts:{x:number,y:number,z:number}[], segs:object[], cls:string, lenM:number}}
 *   segs[i] is the run that segment pts[i] -> pts[i+1] lies on.
 */
export function routeFrom(graph, run, rng, targetM, canUse) {
  const k = graph.k;
  const flip = rng() < 0.5;
  let cur = graph.nodeOf(flip ? run.x1 : run.x0, flip ? (run.y1 ?? run.y) : (run.y0 ?? run.y), flip ? run.z1 : run.z0);
  let next = graph.nodeOf(flip ? run.x0 : run.x1, flip ? (run.y0 ?? run.y) : (run.y1 ?? run.y), flip ? run.z0 : run.z1);
  const pts = [{ x: cur.x, y: cur.y, z: cur.z, deg: cur.edges.length }];
  const segs = [run];
  let lenM = 0;
  let prev = cur;
  let node = next;
  pts.push({ x: node.x, y: node.y, z: node.z, deg: node.edges.length });
  lenM += Math.hypot(node.x - cur.x, node.z - cur.z) * k;
  for (let hop = 0; hop < 80 && lenM < targetM; hop++) {
    const dx = node.x - prev.x;
    const dz = node.z - prev.z;
    const dl = Math.hypot(dx, dz) || 1;
    const cand = [];
    let total = 0;
    for (let i = 0; i < node.edges.length; i++) {
      const e = node.edges[i];
      if (e.to === prev) continue;
      if (canUse && e.m && !canUse(e.m)) continue;
      const ex = e.to.x - node.x;
      const ez = e.to.z - node.z;
      const el = Math.hypot(ex, ez) || 1;
      const c = (dx * ex + dz * ez) / (dl * el);
      const w = c > 0.7 ? 4 : c > -0.3 ? 1.5 : 0.4;
      cand.push({ e, w });
      total += w;
    }
    if (!cand.length) break; // dead end: stop here
    let r = rng() * total;
    let pick = cand[0];
    for (let i = 0; i < cand.length; i++) {
      pick = cand[i];
      if (r <= pick.w) break;
      r -= pick.w;
    }
    prev = node;
    node = pick.e.to;
    lenM += Math.hypot(node.x - prev.x, node.z - prev.z) * k;
    pts.push({ x: node.x, y: node.y, z: node.z, deg: node.edges.length });
    segs.push(pick.e.m || run);
  }
  return { pts, segs, cls: run.cls, lenM };
}

/** Right-hand normal of x/z travel (x east, z south): (-dz, dx). */
function rightNormal(ax, az, bx, bz) {
  const dx = bx - ax;
  const dz = bz - az;
  const l = Math.hypot(dx, dz) || 1;
  return { x: -dz / l, z: dx / l };
}

/** Shift a polyline sideways by offM metres to the right of travel (negative = left). */
export function offsetPath(pts, offM, k) {
  const u = offM / (k > 0 ? k : 1);
  const n = pts.length;
  const out = new Array(n);
  for (let i = 0; i < n; i++) {
    const a = i > 0 ? rightNormal(pts[i - 1].x, pts[i - 1].z, pts[i].x, pts[i].z) : null;
    const b = i < n - 1 ? rightNormal(pts[i].x, pts[i].z, pts[i + 1].x, pts[i + 1].z) : null;
    let nx = (a ? a.x : 0) + (b ? b.x : 0);
    let nz = (a ? a.z : 0) + (b ? b.z : 0);
    const l = Math.hypot(nx, nz) || 1;
    nx /= l;
    nz /= l;
    const ref = a || b || { x: nx, z: nz };
    const miter = Math.min(1.6, 1 / Math.max(0.6, nx * ref.x + nz * ref.z));
    out[i] = { x: pts[i].x + nx * u * miter, y: pts[i].y, z: pts[i].z + nz * u * miter };
  }
  return out;
}

/**
 * Like offsetPath, with one offset (metres, right of travel) per segment: offs[i] applies to the
 * segment pts[i] -> pts[i+1]. Where two segments differ the path steps sideways at the vertex.
 * Output points carry `br`: whether the segment that starts there is a bridge (segs[i].br).
 */
export function offsetRoute(pts, offs, k, segs) {
  const kk = k > 0 ? k : 1;
  const n = pts.length;
  const out = [];
  const nrm = [];
  for (let i = 0; i < n - 1; i++) nrm.push(rightNormal(pts[i].x, pts[i].z, pts[i + 1].x, pts[i + 1].z));
  const br = (i) => !!(segs && segs[i] && segs[i].br);
  for (let i = 0; i < n; i++) {
    const a = i > 0 ? i - 1 : -1;
    const b = i < n - 1 ? i : -1;
    if (a >= 0 && b >= 0 && Math.abs(offs[a] - offs[b]) > 1e-6) {
      out.push({ x: pts[i].x + (nrm[a].x * offs[a]) / kk, y: pts[i].y, z: pts[i].z + (nrm[a].z * offs[a]) / kk, br: br(a) });
      out.push({ x: pts[i].x + (nrm[b].x * offs[b]) / kk, y: pts[i].y, z: pts[i].z + (nrm[b].z * offs[b]) / kk, br: br(b) });
      continue;
    }
    const o = a >= 0 ? offs[a] : offs[b];
    const na = a >= 0 ? nrm[a] : null;
    const nb = b >= 0 ? nrm[b] : null;
    let nx = (na ? na.x : 0) + (nb ? nb.x : 0);
    let nz = (na ? na.z : 0) + (nb ? nb.z : 0);
    const l = Math.hypot(nx, nz) || 1;
    nx /= l;
    nz /= l;
    const ref = na || nb || { x: nx, z: nz };
    const miter = Math.min(1.6, 1 / Math.max(0.6, nx * ref.x + nz * ref.z));
    out.push({ x: pts[i].x + (nx * o * miter) / kk, y: pts[i].y, z: pts[i].z + (nz * o * miter) / kk, br: b >= 0 ? br(b) : br(a) });
  }
  return out;
}

/** True when a path (offsetRoute points) touches water off a bridge. waterAt(x, z) in tile units. */
export function pathOverWater(path, waterAt, k, stepM = 3) {
  if (!waterAt) return false;
  const kk = k > 0 ? k : 1;
  for (let i = 0; i + 1 < path.length; i++) {
    if (path[i].br) continue;
    const a = path[i];
    const b = path[i + 1];
    const steps = Math.max(1, Math.ceil((Math.hypot(b.x - a.x, b.z - a.z) * kk) / stepM));
    for (let s = 0; s <= steps; s++) {
      const t = s / steps;
      if (waterAt(a.x + (b.x - a.x) * t, a.z + (b.z - a.z) * t)) return true;
    }
  }
  return false;
}

/**
 * Drop runs that lie over water off a bridge (a quay or a path along a shore the water polygon
 * touches). Bridge runs are kept: the deck is what crosses the water.
 */
export function dryRuns(runs, waterAt, k) {
  if (!waterAt) return runs;
  const kk = k > 0 ? k : 1;
  const out = [];
  for (let i = 0; i < runs.length; i++) {
    const r = runs[i];
    if (r.br) {
      out.push(r);
      continue;
    }
    const steps = Math.max(1, Math.ceil((r.len * kk) / 4));
    let wet = false;
    for (let s = 0; s <= steps && !wet; s++) {
      const t = s / steps;
      wet = waterAt(r.x0 + (r.x1 - r.x0) * t, r.z0 + (r.z1 - r.z0) * t);
    }
    if (!wet) out.push(r);
  }
  return out;
}

function pathWithLengths(pts, k) {
  const cum = new Float64Array(pts.length);
  for (let i = 1; i < pts.length; i++) cum[i] = cum[i - 1] + Math.hypot(pts[i].x - pts[i - 1].x, pts[i].z - pts[i - 1].z) * k;
  return { pts, cum, len: cum[pts.length - 1] };
}

function endHeading(path, atEnd) {
  const p = path.pts;
  const i = atEnd ? p.length - 1 : 0;
  const a = atEnd ? p[i - 1] : p[i];
  const b = atEnd ? p[i] : p[i + 1];
  const l = Math.hypot(b.x - a.x, b.z - a.z) || 1;
  return Math.atan2((b.z - a.z) / l, (b.x - a.x) / l);
}

/**
 * A looped itinerary: drive/walk route A, pull off to a spot beside the road, wait,
 * leave on the return route B (the other lane), park or step inside again, wait, repeat.
 * Everything is a pure function of the clock (see itineraryAt), so every viewer agrees.
 * `door` pedestrians vanish into a building during the wait.
 */
export function makeItinerary(o) {
  const k = o.k > 0 ? o.k : 1;
  const A = pathWithLengths(o.a, k);
  const B = pathWithLengths(o.b, k);
  const hA0 = endHeading(A, false);
  const hA1 = endHeading(A, true);
  const hB0 = endHeading(B, false);
  const hB1 = endHeading(B, true);
  const spotA = { ...o.spotA, h: hA1 };
  const spotB = { ...o.spotB, h: hB1 };
  const speed = Math.max(0.2, o.speed);
  const pull = o.pull ?? 3;
  const dA = A.len / speed;
  const dB = B.len / speed;
  const durs = [dA, pull, o.wait1, pull, dB, pull, o.wait2, pull];
  const period = durs.reduce((s, d) => s + d, 0);
  return { kind: o.kind, k, A, B, spotA, spotB, hA0, hA1, hB0, hB1, speed, pull, durs, period, phase: o.phase * period, door: !!o.door };
}

function lerpAngle(a, b, t) {
  let d = b - a;
  while (d > Math.PI) d -= 2 * Math.PI;
  while (d < -Math.PI) d += 2 * Math.PI;
  return a + d * t;
}

function along(path, m, out) {
  const p = path.pts;
  const cum = path.cum;
  if (m <= 0) m = 0;
  if (m >= path.len) m = path.len;
  let lo = 1;
  let hi = p.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (cum[mid] < m) lo = mid + 1;
    else hi = mid;
  }
  const i = lo;
  const seg = cum[i] - cum[i - 1];
  const t = seg > 1e-9 ? (m - cum[i - 1]) / seg : 0;
  const a = p[i - 1];
  const b = p[i];
  out.x = a.x + (b.x - a.x) * t;
  out.y = a.y + (b.y - a.y) * t;
  out.z = a.z + (b.z - a.z) * t;
  out.h = Math.atan2(b.z - a.z, b.x - a.x);
  out.slope = seg > 1e-9 ? (b.y - a.y) / seg : 0;
}

const smooth = (t) => t * t * (3 - 2 * t);

/**
 * State of an itinerary at `tSec` (seconds, any epoch):
 * out = {x, y, z, h (heading, atan2(z, x)), slope (dy per metre), vis (0..1), moving (0/1), state}.
 * States: 0 drive A, 1 pull in, 2 wait, 3 pull out, 4 drive B, 5 pull in, 6 wait, 7 pull out.
 */
export function itineraryAt(it, tSec, out) {
  let t = (tSec + it.phase) % it.period;
  if (t < 0) t += it.period;
  let s = 0;
  while (s < 7 && t >= it.durs[s]) {
    t -= it.durs[s];
    s++;
  }
  out.state = s;
  out.vis = 1;
  out.moving = 1;
  out.slope = 0;
  const u = it.durs[s] > 0 ? Math.min(1, t / it.durs[s]) : 1;
  const sp = it.speed;
  const lastA = it.A.pts[it.A.pts.length - 1];
  const firstB = it.B.pts[0];
  const lastB = it.B.pts[it.B.pts.length - 1];
  const firstA = it.A.pts[0];
  const pullFrom = (p, h0, q, h1) => {
    const e = smooth(u);
    out.x = p.x + (q.x - p.x) * e;
    out.y = p.y + (q.y - p.y) * e;
    out.z = p.z + (q.z - p.z) * e;
    out.h = lerpAngle(h0, h1, e);
  };
  switch (s) {
    case 0: along(it.A, t * sp, out); break;
    case 4: along(it.B, t * sp, out); break;
    case 1: pullFrom(lastA, it.hA1, it.spotA, it.spotA.h); break;
    case 3: pullFrom(it.spotA, it.spotA.h, firstB, it.hB0); break;
    case 5: pullFrom(lastB, it.hB1, it.spotB, it.spotB.h); break;
    case 7: pullFrom(it.spotB, it.spotB.h, firstA, it.hA0); break;
    case 2:
    case 6: {
      const sp2 = s === 2 ? it.spotA : it.spotB;
      out.x = sp2.x;
      out.y = sp2.y;
      out.z = sp2.z;
      out.h = sp2.h;
      out.moving = 0;
      break;
    }
    default: break;
  }
  if (it.door) {
    if (s === 2 || s === 6) out.vis = 0;
    else if (s === 1 || s === 5) out.vis = u < 0.5 ? 1 : 1 - (u - 0.5) * 2;
    else if (s === 3 || s === 7) out.vis = u > 0.5 ? 1 : u * 2;
  }
  return out;
}

/**
 * roadAt(x, z, y): true when (x, z) lies inside the carriageway of one of `runs` at about height y
 * (tile units, metres). Used to keep waiting spots out of the street a path or road ends on.
 */
export function makeCarriageTest(runs, k, margin = 0.3) {
  const kk = k > 0 ? k : 1;
  const { n } = cellGrid(kk);
  const grid = new Map();
  const cell = (c) => Math.min(n - 1, Math.max(0, Math.floor(c * n)));
  for (let i = 0; i < runs.length; i++) {
    const r = runs[i];
    const id = cell((r.z0 + r.z1) * 0.5) * n + cell((r.x0 + r.x1) * 0.5);
    let list = grid.get(id);
    if (!list) grid.set(id, (list = []));
    list.push(r);
  }
  return (x, z, y) => {
    const cx = cell(x);
    const cz = cell(z);
    for (let dz = -1; dz <= 1; dz++) {
      for (let dx = -1; dx <= 1; dx++) {
        const list = grid.get((cz + dz) * n + cx + dx);
        if (!list) continue;
        for (let i = 0; i < list.length; i++) {
          const r = list[i];
          const ex = r.x1 - r.x0;
          const ez = r.z1 - r.z0;
          const l2 = ex * ex + ez * ez;
          let t = l2 > 0 ? ((x - r.x0) * ex + (z - r.z0) * ez) / l2 : 0;
          t = t < 0 ? 0 : t > 1 ? 1 : t;
          const d = Math.hypot(x - (r.x0 + ex * t), z - (r.z0 + ez * t)) * kk;
          const hw = r.hw > 0 ? r.hw : roadHalfWidth(r.cls);
          if (d >= hw - margin) continue;
          const ry = (r.y0 ?? r.y) + ((r.y1 ?? r.y) - (r.y0 ?? r.y)) * t;
          if (y === undefined || Math.abs(ry - y) < 2.5) return true;
        }
      }
    }
    return false;
  };
}

/** Lowest drop (metres) a parking or door spot may stand beside the road before it counts as off an embankment. */
export const MAX_SPOT_DROP_M = 1.2;

/**
 * Itinerary for agent `index` of a cell. Pure in (graph, runs, cellKey, index, kind):
 * the same inputs give the same journey on every client. `env` is a function groundAt(x, z)
 * (metres, optional: lets off-road spots follow the terrain beside the road) or
 * { groundAt, waterAt }, waterAt(x, z) true over water (tile units).
 * Walkers keep to the sidewalk (centre of footways), never on a bridge girder or over water and
 * never go through a door on a bridge; vehicles never park over water, off an embankment or on a
 * bridge. A few tries per agent; null when the cell has no valid journey for this index.
 */
export function itineraryFor(graph, runs, cellKey, index, kind, env) {
  const groundAt = typeof env === "function" ? env : env?.groundAt || null;
  const waterAt = typeof env === "function" ? null : env?.waterAt || null;
  const roadAt = typeof env === "function" ? null : env?.roadAt || null;
  const rng = mulberry32(hash32(cellKey + "|" + index + "|" + kind));
  const k = graph.k;
  const car = kind === "car";
  let total = 0;
  const cum = new Array(runs.length);
  for (let i = 0; i < runs.length; i++) {
    total += runs[i].len;
    cum[i] = total;
  }
  if (!runs.length) return null;
  const spotValid = (e, sx, sz) => {
    if (waterAt && waterAt(sx, sz)) return false;
    if (roadAt && roadAt(sx, sz, e.y)) return false;
    if (groundAt) {
      const g0 = groundAt(e.x, e.z);
      const g1 = groundAt(sx, sz);
      if (Number.isFinite(g0) && Number.isFinite(g1) && g1 < g0 - MAX_SPOT_DROP_M) return false;
    }
    return true;
  };
  for (let attempt = 0; attempt < 4; attempt++) {
    const target = rng() * total;
    let lo = 0;
    let hi = runs.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (cum[mid] < target) lo = mid + 1;
      else hi = mid;
    }
    const run = runs[lo];
    let veh = car ? pickVehicle(rng()) : "";
    if (car && roadRule(run.cls, run.sub).bike) veh = "bike";
    const routeM = car ? 250 + rng() * 550 : 100 + rng() * 250;
    const canUse = car ? (m) => veh === "bike" || !roadRule(m.cls, m.sub).bike : null;
    const route = routeFrom(graph, run, rng, routeM, canUse);
    let pts = route.pts;
    let segs = route.segs;
    // Nobody waits or parks in a junction (that is the carriageway of the crossing street):
    // pull both ends of the route back to the last node that is not one.
    let first = 0;
    let last = pts.length - 1;
    while (last - first >= 2 && pts[last].deg >= 3) last--;
    while (last - first >= 2 && pts[first].deg >= 3) first++;
    if (first > 0 || last < pts.length - 1) {
      pts = pts.slice(first, last + 1);
      segs = segs.slice(first, last);
    }
    if (pts.length < 2) {
      pts = [pts[0], { ...pts[0], x: pts[0].x + 1e-6 }];
      segs = [run];
    }
    const rev = pts.slice().reverse();
    const revSegs = segs.slice().reverse();
    const hw0 = run.hw > 0 ? run.hw : roadHalfWidth(run.cls);
    const lastA = segs[segs.length - 1];
    const lastB = revSegs[revSegs.length - 1];
    // Signed offsets (metres, + = right of travel) per segment.
    const mag = (m) => (car ? laneOffset(m.cls, veh, m.hw) : sidewalkOffset(m.cls, m.hw, m.br, m.sub));
    const jitter = car ? 0 : (rng() * 2 - 1) * 0.5;
    const sideA = car ? 1 : rng() < 0.5 ? 1 : -1;
    const sideB = car ? 1 : sideA * (rng() < 0.5 ? 1 : -1);
    const doorRoll = rng() < 0.7;
    const offsFor = (list, side) => list.map((m) => (car || roadRule(m.cls, m.sub).ped === "side" ? side * mag(m) : jitter));
    let offsA = offsFor(segs, sideA);
    let offsB = offsFor(revSegs, sideB);
    let a = offsetRoute(pts, offsA, k, segs);
    let b = offsetRoute(rev, offsB, k, revSegs);
    if (pathOverWater(a, waterAt, k) || pathOverWater(b, waterAt, k)) {
      if (car) continue; // the lane is fixed: another journey
      // Walkers: try the other side of the road before giving up.
      offsA = offsFor(segs, -sideA);
      offsB = offsFor(revSegs, -sideB);
      a = offsetRoute(pts, offsA, k, segs);
      b = offsetRoute(rev, offsB, k, revSegs);
      if (pathOverWater(a, waterAt, k) || pathOverWater(b, waterAt, k)) continue;
    }
    // Endpoints on a bridge: nobody parks or goes through a door on the deck.
    if (car && (lastA.br || lastB.br)) continue;
    const baseA = offsA[offsA.length - 1];
    const baseB = offsB[offsB.length - 1];
    const door = !car && doorRoll && hw0 > 1.5 && !lastA.br && !lastB.br
      && roadRule(lastA.cls, lastA.sub).ped === "side" && roadRule(lastB.cls, lastB.sub).ped === "side";
    const mkSpot = (path, base, m, wantDoor) => {
      const n = path.length;
      const nrm = rightNormal(path[n - 2].x, path[n - 2].z, path[n - 1].x, path[n - 1].z);
      const e = path[n - 1];
      const cands = car
        ? [(m.hw > 0 ? m.hw : roadHalfWidth(m.cls)) + 0.9, -((m.hw > 0 ? m.hw : roadHalfWidth(m.cls)) + 0.9)] // kerb on the right, else the other side
        : [(base < 0 ? -1 : 1) * (Math.abs(base) + (wantDoor ? 3.5 : 0))];
      for (const target of cands) {
        const d = target - base;
        const sx = e.x + (nrm.x * d) / k;
        const sz = e.z + (nrm.z * d) / k;
        if (!spotValid(e, sx, sz)) continue;
        let y = e.y;
        if (groundAt) {
          const g0 = groundAt(e.x, e.z);
          const g1 = groundAt(sx, sz);
          if (Number.isFinite(g0) && Number.isFinite(g1)) y = e.y + Math.max(0, g1 - g0);
        }
        return { x: sx, y, z: sz };
      }
      return null;
    };
    let useDoor = door;
    let spotA = mkSpot(a, baseA, lastA, useDoor);
    let spotB = mkSpot(b, baseB, lastB, useDoor);
    if ((!spotA || !spotB) && useDoor) {
      useDoor = false; // no room for a door here: wait on the sidewalk
      spotA = mkSpot(a, baseA, lastA, false);
      spotB = mkSpot(b, baseB, lastB, false);
    }
    if (!spotA || !spotB) continue;
    const mps = (car ? VEHICLES[veh].mps : 1.2) * (0.85 + rng() * 0.3);
    const it = makeItinerary({
      kind, k, a, b, spotA, spotB, speed: mps,
      wait1: car ? 20 + rng() * 130 : 10 + rng() * 60,
      wait2: car ? 20 + rng() * 130 : 10 + rng() * 60,
      door: useDoor, phase: rng(),
    });
    it.vehicle = veh;
    it.hue = rng();
    it.lane = 0;
    it.cls = run.cls;
    return it;
  }
  return null;
}

/** True when a store update touched nothing but `view` (the map publishes it constantly). */
export function onlyViewChanged(cur, prev) {
  if (!cur || !prev) return false;
  for (const k of Object.keys(cur)) {
    if (k === "view") continue;
    if (cur[k] !== prev[k] && !(cur[k] instanceof Set && sameSet(cur[k], prev[k]))) return false;
  }
  return true;
}

function sameSet(a, b) {
  if (!(b instanceof Set) || a.size !== b.size) return false;
  for (const v of a) if (!b.has(v)) return false;
  return true;
}

// ---------- animation throttle (shared by every layer that wants frames) ----------

/** Target frame rates per animation kind, and whether the loop is decorative. */
export const ANIM = {
  sign: { fps: 8, decorative: true }, // bankruptcy sign bob
  pulse: { fps: 8, decorative: true }, // outbid auction pin pulse
  crowd: { fps: 15, decorative: false },
  walk: { fps: 30, decorative: false }, // the player's avatar, user-driven and short-lived
  trip: { fps: 30, decorative: false }, // the avatar on a long trip: env.tripFps (see tripFps) caps it
};
export const CROWD_REDUCED_FPS = 2;
export const IDLE_PAUSE_MS = 20_000;

/**
 * Frame rate one animation kind wants, 0 = none.
 * env: { reduced, frozen, idle }
 *   frozen: the world clock does not move, so every loop (walking included, it advances by clock time) is a still image
 *   idle:   no input for a while; decorative loops sleep
 *   reduced: prefers-reduced-motion
 */
export function animFps(kind, env = {}) {
  const a = ANIM[kind];
  if (!a) return 0;
  if (env.frozen) return 0; // time does not advance, so neither does a walk
  if (kind === "walk") return a.fps;
  if (kind === "trip") return env.reduced ? CROWD_REDUCED_FPS : Math.min(a.fps, env.tripFps > 0 ? env.tripFps : CROWD_REDUCED_FPS);
  if (a.decorative) return env.reduced || env.idle ? 0 : a.fps;
  if (kind === "crowd" && env.reduced) return CROWD_REDUCED_FPS;
  return a.fps;
}

/** The highest rate any of `kinds` wants. */
export function wantedFps(kinds, env) {
  let best = 0;
  for (let i = 0; i < kinds.length; i++) {
    const f = animFps(kinds[i], env);
    if (f > best) best = f;
  }
  return best;
}

/** Timestamp gate: due(now, fps) is true at most `fps` times a second. */
export function createFrameGate(slackMs = 2) {
  let last = -Infinity;
  return {
    due(now, fps) {
      if (!(fps > 0)) return false;
      if (now - last < 1000 / fps - slackMs) return false;
      last = now;
      return true;
    },
    reset() { last = -Infinity; },
  };
}

/** Tracks the last input; idle(now) is true after `idleMs` without touch(). */
export function createIdleTracker(idleMs = IDLE_PAUSE_MS) {
  let last = -Infinity;
  return {
    touch(now) { last = now; },
    idle(now) { return now - last >= idleMs; },
  };
}

/** True when the view (lon, lat, zoom, azimuth) differs from the previous frame. */
export function viewMoved(a, b) {
  if (!a || !b) return true;
  return a.lon !== b.lon || a.lat !== b.lat || a.zoom !== b.zoom || (a.azimuth || 0) !== (b.azimuth || 0);
}

let reducedMq = null;
export function prefersReducedMotion() {
  try {
    if (!reducedMq && typeof matchMedia === "function") reducedMq = matchMedia("(prefers-reduced-motion: reduce)");
    return !!reducedMq?.matches;
  } catch {
    return false;
  }
}

// ---------- trains: procedural passenger multiple units on rail lines ----------

/** Zoom from which trains show (they are big): fade in over 0.6 zoom levels. */
export const TRAIN_ZOOM = 14.5;
export const TRAIN = {
  carLenM: 21, // one car of a multiple unit
  gapM: 0.8, // articulation / coupling gap between cars
  minCars: 3,
  maxCars: 6,
  cruiseMin: 20, // m/s on open track
  cruiseMax: 30,
  accel: 0.9, // m/s^2 leaving and approaching a stop
  dwellMin: 30, // s at a station
  dwellMax: 60,
  endDwellMin: 15, // s at the end of the line before reversing
  endDwellMax: 25,
  stationSnapM: 90, // a station POI this close to a line serves it
  perKm: 0.5, // trains per km of track at rush hour; scaled by the hour curve
};

export function zoomFadeTrain(zoom) {
  if (!(zoom > TRAIN_ZOOM)) return 0;
  if (zoom >= TRAIN_ZOOM + 0.6) return 1;
  return smooth01((zoom - TRAIN_ZOOM) / 0.6);
}

/** Trains are long: a milder boost than cars (1.5 .. 2 times). */
export function trainExaggeration(zoom) {
  const t = smooth01(((Number(zoom) || 0) - 15) / 2.5);
  return 2 + (1.5 - 2) * t;
}

/** Trains per km of track at this hour (rush hour is busiest, the small hours nearly empty). */
export function trainDensity(hour, minute = 0) {
  return TRAIN.perKm * hourFactor(hour, minute);
}

/**
 * Join the rail lines of a chunk into chains that run from junction to junction (or line end).
 * rails: [{pts: x,y,z triplets (x/z tile units, y metres), br}]. k = metres per tile unit.
 * @returns {{x:number[], y:number[], z:number[], cum:number[], len:number}[]} cum in metres.
 */
export function chainRails(rails, k) {
  const kk = k > 0 ? k : 1;
  const nodes = new Map();
  const nodeOf = (x, y, z) => {
    const key = Math.round(x * kk) + "," + Math.round(z * kk);
    let n = nodes.get(key);
    if (!n) {
      n = { x, y, z, adj: [] };
      nodes.set(key, n);
    }
    return n;
  };
  let eid = 0;
  for (const line of rails || []) {
    const p = line.pts;
    if (!p) continue;
    let prev = null;
    for (let i = 0; i + 2 < p.length; i += 3) {
      const n = nodeOf(p[i], p[i + 1], p[i + 2]);
      if (prev && prev !== n) {
        const id = eid++;
        prev.adj.push({ to: n, id, used: false });
        n.adj.push({ to: prev, id, used: false });
      }
      prev = n;
    }
  }
  const used = new Set();
  const chains = [];
  // Follow a line through plain nodes and, at a switch, straight on when an edge leaves within
  // about 25 degrees of the way in (the branch gets a chain of its own).
  const walk = (start, first) => {
    const list = [start];
    let edge = first;
    let from = start;
    for (let guard = 0; guard < 100000; guard++) {
      used.add(edge.id);
      const next = edge.to;
      list.push(next);
      if (next === start) break;
      let other = null;
      if (next.adj.length === 2) {
        other = next.adj[0].id === edge.id ? next.adj[1] : next.adj[0];
      } else {
        const ix = next.x - from.x;
        const iz = next.z - from.z;
        const il = Math.hypot(ix, iz) || 1;
        let best = 0.9;
        for (const e of next.adj) {
          if (e.id === edge.id) continue;
          const ox = e.to.x - next.x;
          const oz = e.to.z - next.z;
          const c = (ix * ox + iz * oz) / (il * (Math.hypot(ox, oz) || 1));
          if (c > best) {
            best = c;
            other = e;
          }
        }
      }
      if (!other || used.has(other.id)) break;
      from = next;
      edge = other;
    }
    return list;
  };
  const emit = (list) => {
    if (list.length < 2) return;
    const x = [];
    const y = [];
    const z = [];
    const cum = [0];
    for (let i = 0; i < list.length; i++) {
      x.push(list[i].x);
      y.push(list[i].y);
      z.push(list[i].z);
      if (i > 0) cum.push(cum[i - 1] + Math.hypot(x[i] - x[i - 1], z[i] - z[i - 1]) * kk);
    }
    chains.push({ x, y, z, cum, len: cum[cum.length - 1] });
  };
  for (const n of nodes.values()) {
    if (n.adj.length === 2) continue;
    for (const e of n.adj) if (!used.has(e.id)) emit(walk(n, e));
  }
  for (const n of nodes.values()) for (const e of n.adj) if (!used.has(e.id)) emit(walk(n, e)); // loops
  return chains;
}

/** Position, heading (atan2(z, x) of the forward direction), slope (dy per metre) at s metres along a chain. */
export function chainAt(chain, s, out) {
  const c = chain.cum;
  const n = c.length;
  if (s <= 0) s = 0;
  if (s >= chain.len) s = chain.len;
  let lo = 1;
  let hi = n - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (c[mid] < s) lo = mid + 1;
    else hi = mid;
  }
  const i = lo;
  const seg = c[i] - c[i - 1];
  const t = seg > 1e-9 ? (s - c[i - 1]) / seg : 0;
  out.x = chain.x[i - 1] + (chain.x[i] - chain.x[i - 1]) * t;
  out.y = chain.y[i - 1] + (chain.y[i] - chain.y[i - 1]) * t;
  out.z = chain.z[i - 1] + (chain.z[i] - chain.z[i - 1]) * t;
  out.h = Math.atan2(chain.z[i] - chain.z[i - 1], chain.x[i] - chain.x[i - 1]);
  out.slope = seg > 1e-9 ? (chain.y[i] - chain.y[i - 1]) / seg : 0;
  return out;
}

/** Metres along the chain of the point nearest to (x, z) (tile units), and how far off it is. */
export function chainProject(chain, x, z, k) {
  const kk = k > 0 ? k : 1;
  let best = { s: 0, d: Infinity };
  for (let i = 1; i < chain.x.length; i++) {
    const ax = chain.x[i - 1];
    const az = chain.z[i - 1];
    const dx = chain.x[i] - ax;
    const dz = chain.z[i] - az;
    const l2 = dx * dx + dz * dz;
    let t = l2 > 0 ? ((x - ax) * dx + (z - az) * dz) / l2 : 0;
    t = Math.max(0, Math.min(1, t));
    const d = Math.hypot(x - (ax + dx * t), z - (az + dz * t)) * kk;
    if (d < best.d) best = { s: chain.cum[i - 1] + (chain.cum[i] - chain.cum[i - 1]) * t, d };
  }
  return best;
}

/** Station stops (metres along the chain, sorted, at least 150 m apart) for `stations` = [x, z, ...] tile units. */
export function stationStops(chain, stations, k) {
  const out = [];
  for (let i = 0; i + 1 < (stations ? stations.length : 0); i += 2) {
    const p = chainProject(chain, stations[i], stations[i + 1], k);
    if (p.d <= TRAIN.stationSnapM) out.push(p.s);
  }
  out.sort((a, b) => a - b);
  const merged = [];
  for (const s of out) if (!merged.length || s - merged[merged.length - 1] > 150) merged.push(s);
  return merged;
}

/** Seconds and peak speed of a stop-to-stop leg of d metres (trapezoid, or triangle on short legs). */
function legProfile(d, vmax, a) {
  if (d >= (vmax * vmax) / a) return { dur: d / vmax + vmax / a, vpeak: vmax };
  const vp = Math.sqrt(d * a);
  return { dur: (2 * vp) / a, vpeak: vp };
}

/** Distance covered u seconds into a leg of profile (d, dur, vpeak). */
function legDistance(d, prof, a, u) {
  if (u <= 0) return 0;
  if (u >= prof.dur) return d;
  const tAcc = prof.vpeak / a;
  if (u < tAcc) return 0.5 * a * u * u;
  if (u > prof.dur - tAcc) {
    const r = prof.dur - u;
    return d - 0.5 * a * r * r;
  }
  return 0.5 * a * tAcc * tAcc + prof.vpeak * (u - tAcc);
}

/**
 * A train on one chain: an out-and-back timetable as a pure function of the clock (every viewer
 * sees it at the same place). The train centre runs between the two ends (kept clear by half a
 * train at the zoom-in exaggeration), stopping at every station for 30-60 s and for a short
 * while at each end before it reverses. Cars hang on the centre, a cab car at each end.
 */
export function makeTrain(chain, stops, k, key, index, maxExag = 2) {
  const rng = mulberry32(hash32(key + "|train|" + index));
  const n = TRAIN.minCars + Math.floor(rng() * (TRAIN.maxCars - TRAIN.minCars + 1));
  const pitch = TRAIN.carLenM + TRAIN.gapM;
  const lenTrain = n * TRAIN.carLenM + (n - 1) * TRAIN.gapM;
  const lo = (lenTrain * maxExag) / 2 + 5;
  const hi = chain.len - lo;
  if (hi - lo < 120) return null;
  const vmax = TRAIN.cruiseMin + rng() * (TRAIN.cruiseMax - TRAIN.cruiseMin);
  const inner = (stops || []).filter((s) => s > lo + 40 && s < hi - 40);
  const pos = [lo, ...inner, hi];
  const isStation = [false, ...inner.map(() => true), false];
  const dwellAt = pos.map((_, i) => (isStation[i]
    ? TRAIN.dwellMin + rng() * (TRAIN.dwellMax - TRAIN.dwellMin)
    : TRAIN.endDwellMin + rng() * (TRAIN.endDwellMax - TRAIN.endDwellMin)));
  const events = [];
  const a = TRAIN.accel;
  const push = (from, to, dwell, station) => {
    const d = Math.abs(to - from);
    const prof = legProfile(d, vmax, a);
    events.push({ type: "leg", from, to, d, prof, dur: prof.dur });
    events.push({ type: "dwell", at: to, dur: dwell, station });
  };
  for (let i = 0; i + 1 < pos.length; i++) push(pos[i], pos[i + 1], dwellAt[i + 1], isStation[i + 1]);
  for (let i = pos.length - 1; i > 0; i--) push(pos[i], pos[i - 1], dwellAt[i - 1], isStation[i - 1]);
  const period = events.reduce((sum, e) => sum + e.dur, 0);
  return { chain, k: k > 0 ? k : 1, n, pitch, lenTrain, vmax, events, period, phase: rng(), hue: rng(), a };
}

/** State of a train at tSec: {s (centre, metres along the chain), dir (+1/-1), dwell (bool), station (bool), v}. */
export function trainStateAt(train, tSec, out) {
  let t = (tSec + train.phase * train.period) % train.period;
  if (t < 0) t += train.period;
  const ev = train.events;
  let i = 0;
  while (i < ev.length - 1 && t >= ev[i].dur) {
    t -= ev[i].dur;
    i++;
  }
  const e = ev[i];
  if (e.type === "dwell") {
    // the direction it will leave in
    const nx = ev[(i + 1) % ev.length];
    out.s = e.at;
    out.dir = nx.to >= nx.from ? 1 : -1;
    out.dwell = true;
    out.station = e.station;
    out.v = 0;
    return out;
  }
  const dir = e.to >= e.from ? 1 : -1;
  const dd = legDistance(e.d, e.prof, train.a, t);
  out.s = e.from + dir * dd;
  out.dir = dir;
  out.dwell = false;
  out.station = false;
  const tAcc = e.prof.vpeak / train.a;
  out.v = t < tAcc ? train.a * t : t > e.dur - tAcc ? train.a * (e.dur - t) : e.prof.vpeak;
  return out;
}

/**
 * Poses of the cars of a train whose centre is s metres along the chain, travelling in `dir`.
 * Car 0 leads. Each car sits at a constant arc distance `pitchM` from its neighbours and takes
 * the tangent of the line where it stands, so curves look right. The rear car faces backwards
 * (its cab is at the other end of the unit): heading + PI, slope negated.
 * @returns {{x:number,y:number,z:number,h:number,slope:number,s:number,cab:boolean}[]}
 */
export function trainCarPoses(chain, n, s, dir, pitchM, out = []) {
  const tmp = { x: 0, y: 0, z: 0, h: 0, slope: 0 };
  for (let j = 0; j < n; j++) {
    const sj = Math.max(0, Math.min(chain.len, s + dir * ((n - 1) / 2 - j) * pitchM));
    chainAt(chain, sj, tmp);
    const p = out[j] || (out[j] = {});
    const fwd = dir >= 0 ? 1 : -1;
    let h = fwd > 0 ? tmp.h : tmp.h + Math.PI;
    let slope = fwd > 0 ? tmp.slope : -tmp.slope;
    if (j === n - 1 && n > 1) {
      h += Math.PI;
      slope = -slope;
    }
    p.x = tmp.x;
    p.y = tmp.y;
    p.z = tmp.z;
    p.h = h;
    p.slope = slope;
    p.s = sj;
    p.cab = j === 0 || j === n - 1;
  }
  out.length = n;
  return out;
}

/** The trains a chain carries at this hour: the same ones stay when the density changes. */
export function trainsForChain(chain, stops, k, key, hour, minute = 0, maxExag = 2) {
  const rng = mulberry32(hash32(key + "|trains"));
  const expected = (chain.len / 1000) * trainDensity(hour, minute);
  const n = Math.floor(expected + rng());
  const out = [];
  for (let i = 0; i < n && i < 4; i++) {
    const t = makeTrain(chain, stops, k, key, i, maxExag);
    if (t) out.push(t);
  }
  return out;
}

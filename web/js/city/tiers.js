// Coarse level-of-detail tiers: pure CPU meshing of z6/z8/z10/z12 vector tiles.
// Runs in the worker and under Node, no DOM, no three.js.
//
//   buildTier(tier, x, y, tile, heights, opts) -> {
//     layers:  { ground, water }        (triangle lists, like build.js)
//     ribbons: { roads, boundary }      (indexed screen-space ribbons, see below)
//     labels:  [{ text, cls, cap, imp, x, y, z }]
//     stats
//   }
//
// Tile-local space is the same as build.js: x, z in [0, 1] across the tile,
// y in metres. Lines are not meshed with a fixed width: every segment is a
// quad whose four vertices carry both endpoints, and the vertex shader widens
// it in screen space (metres, clamped to a minimum pixel width), so roads and
// borders never vanish when zoomed out.

import earcut from "./earcut.js";
import { labelName } from "./label.js";
import { EQUATOR_M } from "./rules.js";

export const TIERS = [
  // z: tile zoom. lo/hi: view-zoom range in which the tier is the one being
  // requested (neighbouring tiers stay loaded underneath as the fallback).
  { id: 6, z: 6, lo: 5.4, hi: 7.7, ground: false },
  { id: 8, z: 8, lo: 7.2, hi: 9.8, ground: false },
  { id: 10, z: 10, lo: 9.1, hi: 11.8, ground: true },
  { id: 12, z: 12, lo: 11.0, hi: 14.0, ground: true },
];
export const tierById = (id) => TIERS.find((t) => t.id === id);

export const LAYERS_FOR = {
  6: ["boundary", "place"],
  8: ["boundary", "place"],
  10: ["boundary", "place", "water", "waterway", "landcover", "landuse", "park", "transportation"],
  12: ["boundary", "place", "water", "waterway", "landcover", "landuse", "park", "transportation"],
};

const GRID = 64;
const NG = GRID + 1;
const MASKN = 128;
const SIMPLIFY = 0.0012; // tile units (~0.5 px at the tile's native zoom)

export function tileMeters(z, y) {
  const n = 2 ** z;
  const lat = (Math.atan(Math.sinh(Math.PI - (2 * Math.PI * (y + 0.5)) / n)) * 180) / Math.PI;
  return (EQUATOR_M * Math.cos((lat * Math.PI) / 180)) / n;
}

// ---------------------------------------------------------------- colours

const LIN = new Uint8Array(256);
for (let i = 0; i < 256; i++) {
  const c = i / 255;
  LIN[i] = Math.round((c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4) * 255);
}
const lc = (v) => LIN[v <= 0 ? 0 : v >= 255 ? 255 : (v + 0.5) | 0];
const hex = (h) => [(h >> 16) & 255, (h >> 8) & 255, h & 255];
const mix = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];

// Same hypsometric ramp as palette.js (sRGB), so the tier ground keeps the
// look of the globe where nothing else is mapped.
const STOPS = [
  [-11000, [5, 16, 46]], [-7000, [8, 34, 82]], [-4000, [12, 64, 124]], [-2000, [16, 98, 158]],
  [-700, [20, 132, 176]], [-180, [34, 166, 186]], [-40, [96, 198, 196]], [0, [214, 196, 146]],
  [30, [176, 190, 114]], [180, [98, 158, 74]], [700, [64, 124, 64]], [1400, [132, 140, 76]],
  [2100, [158, 126, 84]], [3000, [136, 112, 98]], [4100, [176, 170, 162]], [5200, [232, 234, 238]],
  [9000, [255, 255, 255]],
];
function ramp(m) {
  if (m <= STOPS[0][0]) return STOPS[0][1];
  for (let i = 1; i < STOPS.length; i++) {
    if (m <= STOPS[i][0]) {
      const [e0, c0] = STOPS[i - 1];
      const [e1, c1] = STOPS[i];
      return mix(c0, c1, (m - e0) / (e1 - e0));
    }
  }
  return STOPS[STOPS.length - 1][1];
}

const C = { NONE: 0, GRASS: 1, FARM: 2, WOOD: 3, ROCK: 4, SAND: 5, WET: 6, ICE: 7, URBAN: 8, IND: 9, GREEN: 10, WATER: 255 };
const TINT = {
  [C.GRASS]: hex(0x86c864), [C.FARM]: hex(0xdfe08a), [C.WOOD]: hex(0x4fa84a), [C.ROCK]: hex(0xb9b3a8),
  [C.SAND]: hex(0xf5dc9c), [C.WET]: hex(0x7cc9a4), [C.ICE]: hex(0xf2f9ff), [C.URBAN]: hex(0xd9d2c4),
  [C.IND]: hex(0xc7c2ba), [C.GREEN]: hex(0x74c658),
};
const LANDCOVER = { grass: C.GRASS, farmland: C.FARM, wood: C.WOOD, rock: C.ROCK, sand: C.SAND, wetland: C.WET, ice: C.ICE };
const LANDUSE = {
  residential: C.URBAN, suburb: C.URBAN, quarter: C.URBAN, neighbourhood: C.URBAN, commercial: C.URBAN, retail: C.URBAN,
  industrial: C.IND, railway: C.IND, military: C.IND, cemetery: C.GREEN, pitch: C.GREEN, stadium: C.GREEN,
  garden: C.GREEN, zoo: C.GREEN, theme_park: C.GREEN, quarry: C.ROCK, school: C.URBAN, university: C.URBAN, hospital: C.URBAN,
};
const PARKS = { park: C.GREEN, nature_reserve: C.WOOD };

const ROADS = {
  motorway: { hw: 9, px: 2.8, rank: 7, col: 0xf6b04a },
  trunk: { hw: 8, px: 2.5, rank: 6, col: 0xf6c35c },
  primary: { hw: 6, px: 2.1, rank: 5, col: 0xfbe08a },
  secondary: { hw: 4.5, px: 1.7, rank: 4, col: 0xffffff },
  tertiary: { hw: 3.5, px: 1.4, rank: 3, col: 0xf4f1ea },
};
const ROAD_TIER = { 10: 5, 12: 3 }; // minimum rank drawn per tier
const WATERWAY = { river: [18, 1.8], canal: [10, 1.4] };
const WATER_RGB = hex(0x4ab0f0);

// ---------------------------------------------------------------- buffers

class Grow {
  constructor(Type, per) {
    this.Type = Type;
    this.per = per;
    this.n = 0;
    this.cap = 1024;
    this.a = new Type(this.cap * per);
  }

  ensure(extra) {
    if (this.n + extra <= this.cap) return;
    let cap = this.cap;
    while (this.n + extra > cap) cap *= 2;
    const a = new this.Type(cap * this.per);
    a.set(this.a);
    this.a = a;
    this.cap = cap;
  }

  done() {
    return this.a.slice(0, this.n * this.per);
  }
}

class Tris {
  constructor() {
    this.pos = new Grow(Float32Array, 3);
    this.col = new Grow(Uint8Array, 3);
  }

  // Counter-clockwise seen from above (+y) unless `down`.
  tri(ax, ay, az, bx, by, bz, cx, cy, cz, c, hx = 0, hy = 1, hz = 0) {
    const nx = (by - ay) * (cz - az) - (bz - az) * (cy - ay);
    const ny = (bz - az) * (cx - ax) - (bx - ax) * (cz - az);
    const nz = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
    this.pos.ensure(3);
    this.col.ensure(3);
    const flip = nx * hx + ny * hy + nz * hz < 0;
    const P = this.pos.a;
    const Cc = this.col.a;
    const o = this.pos.n * 3;
    const v = flip ? [ax, ay, az, cx, cy, cz, bx, by, bz] : [ax, ay, az, bx, by, bz, cx, cy, cz];
    for (let i = 0; i < 9; i++) P[o + i] = v[i];
    for (let i = 0; i < 3; i++) {
      Cc[o + i * 3] = lc(c[0]);
      Cc[o + i * 3 + 1] = lc(c[1]);
      Cc[o + i * 3 + 2] = lc(c[2]);
    }
    this.pos.n += 3;
    this.col.n += 3;
  }

  done() {
    return { position: this.pos.done(), color: this.col.done() };
  }
}

// Screen-space ribbon geometry. A polyline of n points becomes 2n vertices
// (two per point, side -1 / +1). Per vertex: pos, prev and next point (for the
// mitre), prm = (side, halfWidthM, minPx), col = rgb + code (admin level for
// borders), dist = metres along the line (dashes). The vertex shader does the
// widening in screen space.
class Ribbons {
  constructor() {
    this.pos = new Grow(Float32Array, 3);
    this.prv = new Grow(Float32Array, 3);
    this.nxt = new Grow(Float32Array, 3);
    this.prm = new Grow(Float32Array, 3);
    this.col = new Grow(Uint8Array, 4);
    this.dist = new Grow(Float32Array, 1);
    this.idx = new Grow(Uint32Array, 1);
  }

  // pts: flat [x,y,z,...] (tile units, metres), d: cumulative metres per point
  poly(pts, d, hw, minPx, r, g, b, code) {
    const n = pts.length / 3;
    if (n < 2) return;
    for (const g_ of [this.pos, this.prv, this.nxt, this.prm, this.col, this.dist]) g_.ensure(n * 2);
    this.idx.ensure((n - 1) * 6);
    const base = this.pos.n;
    for (let i = 0; i < n; i++) {
      const p = i * 3;
      const q = i > 0 ? p - 3 : p;
      const w = i < n - 1 ? p + 3 : p;
      for (let side = -1; side <= 1; side += 2) {
        const v = this.pos.n;
        this.pos.a.set([pts[p], pts[p + 1], pts[p + 2]], v * 3);
        // at the ends mirror the single neighbour, so the direction is that of the end segment
        const pv = i > 0 ? [pts[q], pts[q + 1], pts[q + 2]] : [2 * pts[p] - pts[w], 2 * pts[p + 1] - pts[w + 1], 2 * pts[p + 2] - pts[w + 2]];
        const nx = i < n - 1 ? [pts[w], pts[w + 1], pts[w + 2]] : [2 * pts[p] - pts[q], 2 * pts[p + 1] - pts[q + 1], 2 * pts[p + 2] - pts[q + 2]];
        this.prv.a.set(pv, v * 3);
        this.nxt.a.set(nx, v * 3);
        this.prm.a.set([side, hw, minPx], v * 3);
        this.col.a.set([r, g, b, code], v * 4);
        this.dist.a[v] = d[i];
        this.pos.n++;
        this.prv.n++;
        this.nxt.n++;
        this.prm.n++;
        this.col.n++;
        this.dist.n++;
      }
    }
    for (let i = 0; i < n - 1; i++) {
      const v = base + i * 2;
      this.idx.a.set([v, v + 1, v + 2, v + 1, v + 3, v + 2], this.idx.n);
      this.idx.n += 6;
    }
  }

  done() {
    return {
      position: this.pos.done(), prev: this.prv.done(), next: this.nxt.done(), prm: this.prm.done(),
      color: this.col.done(), dist: this.dist.done(), index: this.idx.done(),
    };
  }
}

// ---------------------------------------------------------------- geometry

function simplify(line, tol) {
  const n = line.length / 2;
  if (n <= 2) return line;
  const keep = new Uint8Array(n);
  keep[0] = keep[n - 1] = 1;
  const stack = [[0, n - 1]];
  const t2 = tol * tol;
  while (stack.length) {
    const [a, b] = stack.pop();
    let best = -1;
    let bd = t2;
    const ax = line[a * 2];
    const ay = line[a * 2 + 1];
    const dx = line[b * 2] - ax;
    const dy = line[b * 2 + 1] - ay;
    const l2 = dx * dx + dy * dy;
    for (let i = a + 1; i < b; i++) {
      let t = l2 ? ((line[i * 2] - ax) * dx + (line[i * 2 + 1] - ay) * dy) / l2 : 0;
      t = t < 0 ? 0 : t > 1 ? 1 : t;
      const ex = ax + dx * t - line[i * 2];
      const ey = ay + dy * t - line[i * 2 + 1];
      const d = ex * ex + ey * ey;
      if (d > bd) {
        bd = d;
        best = i;
      }
    }
    if (best >= 0) {
      keep[best] = 1;
      stack.push([a, best], [best, b]);
    }
  }
  const out = [];
  for (let i = 0; i < n; i++) if (keep[i]) out.push(line[i * 2], line[i * 2 + 1]);
  return Float32Array.from(out);
}

// Liang-Barsky clip of one segment to the box; returns null or [x0,z0,x1,z1].
function clipSeg(x0, z0, x1, z1, lo, hi) {
  let t0 = 0;
  let t1 = 1;
  const dx = x1 - x0;
  const dz = z1 - z0;
  for (const [p, q] of [[-dx, x0 - lo], [dx, hi - x0], [-dz, z0 - lo], [dz, hi - z0]]) {
    if (p === 0) {
      if (q < 0) return null;
    } else {
      const r = q / p;
      if (p < 0) {
        if (r > t1) return null;
        if (r > t0) t0 = r;
      } else {
        if (r < t0) return null;
        if (r < t1) t1 = r;
      }
    }
  }
  return [x0 + dx * t0, z0 + dz * t0, x0 + dx * t1, z0 + dz * t1];
}

function fillRings(grid, stride, scale, rings, value, off = 0.5) {
  let ymin = Infinity;
  let ymax = -Infinity;
  for (const r of rings) {
    for (let i = 1; i < r.length; i += 2) {
      const y = r[i] * scale;
      if (y < ymin) ymin = y;
      if (y > ymax) ymax = y;
    }
  }
  const lim = off === 0 ? scale : scale - 1;
  const j0 = Math.max(0, Math.ceil(ymin - off));
  const j1 = Math.min(lim, Math.floor(ymax - off));
  const xs = [];
  for (let j = j0; j <= j1; j++) {
    const sy = j + off;
    xs.length = 0;
    for (const r of rings) {
      const n = r.length / 2;
      for (let i = 0, k = n - 1; i < n; k = i++) {
        const y0 = r[k * 2 + 1] * scale;
        const y1 = r[i * 2 + 1] * scale;
        if ((y0 <= sy && y1 > sy) || (y1 <= sy && y0 > sy)) {
          xs.push(r[k * 2] * scale + ((sy - y0) / (y1 - y0)) * (r[i * 2] * scale - r[k * 2] * scale));
        }
      }
    }
    xs.sort((p, q) => p - q);
    for (let t = 0; t + 1 < xs.length; t += 2) {
      const i0 = Math.max(0, Math.ceil(xs[t] - off));
      const i1 = Math.min(lim, Math.floor(xs[t + 1] - off));
      for (let i = i0; i <= i1; i++) grid[j * stride + i] = value;
    }
  }
}

// ---------------------------------------------------------------- places

// Lower = more important. Used for label priority and the zoom at which a
// name appears (see chunks.js).
export function placeImportance(p) {
  const rank = typeof p.rank === "number" ? p.rank : 10;
  const cap = p.capital === 2 ? 1 : p.capital ? 0.5 : 0;
  switch (p.class) {
    case "country": return 0.3;
    case "state": case "province": return 0.9;
    case "city": return Math.max(0.4, 1.1 + rank / 25 - cap * 0.55);
    case "town": return 2.3 + rank / 40;
    case "village": return 3.0 + rank / 60;
    case "island": return 3.2;
    case "suburb": case "borough": return 3.9;
    case "quarter": return 4.0;
    case "neighbourhood": case "hamlet": case "isolated_dwelling": return 4.2;
    default: return 0;
  }
}

const PLACE_CLASSES = {
  6: new Set(["country", "state", "province", "city", "town"]),
  8: new Set(["state", "province", "city", "town"]),
  10: new Set(["city", "town", "village", "island"]),
  12: new Set(["city", "town", "village", "island", "suburb", "borough", "quarter", "neighbourhood", "hamlet", "isolated_dwelling"]),
};
const MAX_LABELS = 90;

// One polyline as a mitred ribbon, clipped to [lo, hi]² (it may split in several).
function addLineTo(rb, line, hw, minPx, rgb, code, lo, hi, K, heightFn) {
  const l = simplify(line, SIMPLIFY);
  const n = l.length / 2;
  let pts = [];
  let ds = [];
  const flush = () => {
    if (pts.length >= 6) rb.poly(pts, ds, hw, minPx, rgb[0], rgb[1], rgb[2], code);
    pts = [];
    ds = [];
  };
  let acc = 0;
  let lastX = NaN;
  let lastZ = NaN;
  for (let i = 1; i < n; i++) {
    const len = Math.hypot(l[i * 2] - l[i * 2 - 2], l[i * 2 + 1] - l[i * 2 - 1]) * K;
    const d0 = acc;
    acc += len;
    const c = clipSeg(l[i * 2 - 2], l[i * 2 - 1], l[i * 2], l[i * 2 + 1], lo, hi);
    if (!c) {
      flush();
      continue;
    }
    const f0 = len > 0 ? (Math.hypot(c[0] - l[i * 2 - 2], c[1] - l[i * 2 - 1]) * K) / len : 0;
    const f1 = len > 0 ? (Math.hypot(c[2] - l[i * 2 - 2], c[3] - l[i * 2 - 1]) * K) / len : 0;
    if (!(Math.abs(c[0] - lastX) < 1e-7 && Math.abs(c[1] - lastZ) < 1e-7)) {
      flush();
      pts.push(c[0], heightFn(c[0], c[1]), c[1]);
      ds.push(d0 + len * f0);
    }
    pts.push(c[2], heightFn(c[2], c[3]), c[3]);
    ds.push(d0 + len * f1);
    lastX = c[2];
    lastZ = c[3];
  }
  flush();
}

// Border ribbons for a decoded `boundary` layer (used by the z14 chunk mesher too).
export function boundaryRibbons(features, levels, K, heightFn) {
  const rb = new Ribbons();
  for (const f of features) {
    const lv = f.props.admin_level;
    if (f.type !== 2 || f.props.maritime === 1 || !levels.has(lv)) continue;
    for (const line of f.geom) addLineTo(rb, line, 0, 0, [0, 0, 0], lv, 0, 1, K, heightFn);
  }
  return rb.done();
}

// ---------------------------------------------------------------- build

const BND_LEVELS = { 6: [2, 4], 8: [2, 4], 10: [2, 4, 6, 7, 8], 12: [2, 4, 6, 7, 8, 9, 10] };

export function buildTier(tier, x, y, tile, heights, opts = {}) {
  const t0 = performance.now();
  const z = tier.z;
  const T = tile || {};
  const layerOf = (n) => (T[n] ? T[n].features : []);
  const K = tileMeters(z, y);
  const HW = heights ? heights.w : 2;
  const HD = heights ? heights.data : new Float32Array(4);
  const hAt = (px, pz) => {
    const fx = Math.min(1, Math.max(0, px)) * (HW - 1);
    const fz = Math.min(1, Math.max(0, pz)) * (HW - 1);
    const i = Math.min(HW - 2, fx | 0);
    const j = Math.min(HW - 2, fz | 0);
    const tx = fx - i;
    const tz = fz - j;
    const a = HD[j * HW + i] * (1 - tx) + HD[j * HW + i + 1] * tx;
    const b = HD[(j + 1) * HW + i] * (1 - tx) + HD[(j + 1) * HW + i + 1] * tx;
    return a * (1 - tz) + b * tz;
  };

  const GH = new Float32Array(NG * NG);
  for (let j = 0; j < NG; j++) for (let i = 0; i < NG; i++) GH[j * NG + i] = hAt(i / GRID, j / GRID);
  // surface under the ribbons: the ground mesh itself (so lines lie on it)
  const surf = (px, pz) => {
    let fx = px * GRID;
    let fz = pz * GRID;
    fx = fx < 0 ? 0 : fx > GRID - 1e-6 ? GRID - 1e-6 : fx;
    fz = fz < 0 ? 0 : fz > GRID - 1e-6 ? GRID - 1e-6 : fz;
    const i = fx | 0;
    const j = fz | 0;
    const tx = fx - i;
    const tz = fz - j;
    const a = GH[j * NG + i];
    const b = GH[j * NG + i + 1];
    const c = GH[(j + 1) * NG + i];
    const d = GH[(j + 1) * NG + i + 1];
    return tx + tz <= 1 ? a + (b - a) * tx + (c - a) * tz : d + (c - d) * (1 - tx) + (b - d) * (1 - tz);
  };

  const out = { layers: {}, ribbons: {}, labels: [], K };
  const marks = {};
  let tm = performance.now();
  const mark = (k) => {
    const t = performance.now();
    marks[k] = Math.round((t - tm) * 10) / 10;
    tm = t;
  };

  // ---- water + landuse mask + ground ----------------------------------
  if (tier.ground) {
    const waters = [];
    for (const f of layerOf("water")) {
      if (f.type !== 3) continue;
      const cls = f.props.class || "lake";
      if (cls === "swimming_pool") continue;
      for (const poly of f.geom) {
        let L = 0;
        if (cls !== "ocean" && cls !== "sea") {
          L = Infinity;
          const r = poly[0];
          const n = r.length / 2;
          const step = Math.max(1, Math.floor(n / 120));
          for (let i = 0; i < n; i += step) L = Math.min(L, hAt(r[i * 2], r[i * 2 + 1]));
          if (!Number.isFinite(L)) L = 0;
        }
        waters.push({ rings: poly, L, cls });
      }
    }
    const waterIdx = new Uint8Array(NG * NG);
    const waterMask = new Uint8Array(MASKN * MASKN);
    for (let w = 0; w < Math.min(waters.length, 250); w++) {
      fillRings(waterIdx, NG, GRID, waters[w].rings, w + 1, 0);
      fillRings(waterMask, MASKN, MASKN, waters[w].rings, 1, 0.5);
    }
    // carve under water, clamp the bank ring just above the surface
    for (let k = 0; k < NG * NG; k++) {
      const wi = waterIdx[k];
      if (wi) GH[k] = Math.min(GH[k], waters[wi - 1].L - 2.5);
    }
    const bank = new Float32Array(NG * NG).fill(NaN);
    for (let j = 0; j < NG; j++) {
      for (let i = 0; i < NG; i++) {
        const k = j * NG + i;
        if (waterIdx[k]) continue;
        for (let dj = -1; dj <= 1; dj++) {
          for (let di = -1; di <= 1; di++) {
            const jj = j + dj;
            const ii = i + di;
            if (jj < 0 || ii < 0 || jj >= NG || ii >= NG) continue;
            const wi = waterIdx[jj * NG + ii];
            if (wi) bank[k] = Math.min(Number.isNaN(bank[k]) ? Infinity : bank[k], waters[wi - 1].L + 1.2);
          }
        }
      }
    }
    for (let k = 0; k < NG * NG; k++) if (!Number.isNaN(bank[k])) GH[k] = Math.min(GH[k], bank[k]);

    const mask = new Uint8Array(MASKN * MASKN);
    const paint = (name, table, key = "class") => {
      for (const f of layerOf(name)) {
        if (f.type !== 3) continue;
        const code = table[f.props[key]];
        if (!code) continue;
        for (const poly of f.geom) fillRings(mask, MASKN, MASKN, poly, code);
      }
    };
    paint("landcover", LANDCOVER);
    paint("landuse", LANDUSE);
    paint("park", PARKS);
    for (let k = 0; k < mask.length; k++) if (waterMask[k]) mask[k] = C.WATER;
    mark("mask");

    const ground = new Tris();
    const maskAt = (px, pz) => mask[Math.min(MASKN - 1, Math.max(0, (pz * MASKN) | 0)) * MASKN + Math.min(MASKN - 1, Math.max(0, (px * MASKN) | 0))];
    const colourAt = (code, h) => {
      let c = ramp(h);
      if (code === C.WATER) return ramp(Math.min(h, -2));
      const hi = Math.max(0, Math.min(1, (h - 1400) / 1400));
      if (TINT[code]) c = mix(mix(c, TINT[code], 0.8), c, hi);
      else if (h > 0) c = mix(c, [172, 200, 130], 0.22 * (1 - hi));
      return c;
    };
    const nodeX = (i) => i / GRID;
    for (let j = 0; j < GRID; j++) {
      for (let i = 0; i < GRID; i++) {
        for (let q = 0; q < 2; q++) {
          const [i0, j0, i1, j1, i2, j2] = q ? [i + 1, j, i + 1, j + 1, i, j + 1] : [i, j, i + 1, j, i, j + 1];
          const y0 = GH[j0 * NG + i0];
          const y1 = GH[j1 * NG + i1];
          const y2 = GH[j2 * NG + i2];
          const ux = (i0 + i1 + i2) / 3 / GRID;
          const uz = (j0 + j1 + j2) / 3 / GRID;
          const code = maskAt(ux, uz);
          const ym = (y0 + y1 + y2) / 3;
          const c = colourAt(code, ym);
          ground.tri(nodeX(i0), y0, nodeX(j0), nodeX(i1), y1, nodeX(j1), nodeX(i2), y2, nodeX(j2), c);
        }
      }
    }
    // skirts hide hairline cracks against neighbouring tiles
    const drop = Math.max(4, K / GRID);
    const skirt = (x0, z0, y0, x1, z1, y1, nx, nz) => {
      const c = mix(ramp(Math.max(0, (y0 + y1) / 2)), [90, 90, 90], 0.3);
      ground.tri(x0, y0, z0, x1, y1, z1, x1, y1 - drop, z1, c, nx, 0, nz);
      ground.tri(x0, y0, z0, x1, y1 - drop, z1, x0, y0 - drop, z0, c, nx, 0, nz);
    };
    for (let i = 0; i < GRID; i++) {
      skirt(nodeX(i), 0, GH[i], nodeX(i + 1), 0, GH[i + 1], 0, -1);
      skirt(nodeX(i), 1, GH[GRID * NG + i], nodeX(i + 1), 1, GH[GRID * NG + i + 1], 0, 1);
      skirt(0, nodeX(i), GH[i * NG], 0, nodeX(i + 1), GH[(i + 1) * NG], -1, 0);
      skirt(1, nodeX(i), GH[i * NG + GRID], 1, nodeX(i + 1), GH[(i + 1) * NG + GRID], 1, 0);
    }
    out.layers.ground = ground.done();
    mark("ground");

    const wt = new Tris();
    for (const w of waters) {
      const flat = [];
      const holes = [];
      w.rings.forEach((r, ri) => {
        if (ri > 0) holes.push(flat.length / 2);
        for (let i = 0; i < r.length; i++) flat.push(r[i]);
      });
      const idx = earcut(flat, holes, 2);
      for (let i = 0; i < idx.length; i += 3) {
        const a = idx[i] * 2;
        const b = idx[i + 1] * 2;
        const c = idx[i + 2] * 2;
        wt.tri(flat[a], w.L, flat[a + 1], flat[b], w.L, flat[b + 1], flat[c], w.L, flat[c + 1], WATER_RGB);
      }
    }
    out.layers.water = wt.done();
    mark("water");
  }

  // ---- roads and rivers as ribbons -------------------------------------
  const heightFn = tier.ground ? surf : hAt;
  const roads = new Ribbons();
  const addLine = (rb, line, hw, minPx, rgb, code, lo, hi) => addLineTo(rb, line, hw, minPx, rgb, code, lo, hi, K, heightFn);

  const minRank = ROAD_TIER[z];
  if (minRank) {
    for (const f of layerOf("transportation")) {
      if (f.type !== 2) continue;
      const spec = ROADS[f.props.class];
      if (!spec || spec.rank < minRank) continue;
      if (f.props.brunnel === "tunnel") continue;
      const c = hex(spec.col);
      const hw = spec.hw;
      for (const line of f.geom) addLine(roads, line, hw, spec.px, [lc(c[0]), lc(c[1]), lc(c[2])], 0, -0.01, 1.01);
    }
  }
  if (tier.ground) {
    const wc = hex(0x4ab0f0);
    for (const f of layerOf("waterway")) {
      const spec = WATERWAY[f.props.class];
      if (!spec || f.type !== 2 || f.props.intermittent === 1) continue;
      for (const line of f.geom) addLine(roads, line, spec[0] / 2, spec[1], [lc(wc[0]), lc(wc[1]), lc(wc[2])], 0, -0.01, 1.01);
    }
  }
  out.ribbons.roads = roads.done();
  mark("roads");

  // ---- boundaries -------------------------------------------------------
  const bnd = new Ribbons();
  const levels = new Set(BND_LEVELS[z]);
  const addBoundary = (tileData, ox, oy, scale, onlyLevels) => {
    const feats = tileData && tileData.boundary ? tileData.boundary.features : [];
    for (const f of feats) {
      const lv = f.props.admin_level;
      if (f.type !== 2 || f.props.maritime === 1 || !levels.has(lv) || (onlyLevels && !onlyLevels.has(lv))) continue;
      for (const line of f.geom) {
        const mapped = new Float32Array(line.length);
        for (let i = 0; i < line.length; i += 2) {
          mapped[i] = (line[i] + ox) * scale;
          mapped[i + 1] = (line[i + 1] + oy) * scale;
        }
        addLine(bnd, mapped, 0, 0, [0, 0, 0], lv, 0, 1);
      }
    }
  };
  addBoundary(T, 0, 0, 1, z === 10 ? new Set([2, 4, 6]) : null);
  if (opts.extra) for (const e of opts.extra) addBoundary(e.tile, e.ox, e.oy, 0.5, new Set([7, 8]));
  out.ribbons.boundary = bnd.done();
  mark("bounds");

  // ---- place labels -------------------------------------------------------
  const classes = PLACE_CLASSES[z];
  const labels = [];
  for (const f of layerOf("place")) {
    const p = f.props;
    if (f.type !== 1 || !classes.has(p.class)) continue;
    const nm = labelName(p);
    if (!nm) continue;
    const g = f.geom[0];
    const px = g[0];
    const pz = g[1];
    if (px < 0 || px >= 1 || pz < 0 || pz >= 1) continue;
    const imp = placeImportance(p);
    if (!imp) continue;
    labels.push({ text: nm, cls: p.class, cap: p.capital === 2 ? 2 : p.capital ? 1 : 0, imp, x: px, y: heightFn(px, pz), z: pz });
  }
  labels.sort((a, b) => a.imp - b.imp);
  out.labels = labels.slice(0, MAX_LABELS);
  mark("labels");

  let bytes = 0;
  let tris = 0;
  for (const grp of [out.layers, out.ribbons]) {
    for (const l of Object.values(grp)) for (const a of Object.values(l)) bytes += a.byteLength;
  }
  for (const l of Object.values(out.layers)) tris += l.position.length / 9;
  out.stats = {
    ms: Math.round((performance.now() - t0) * 10) / 10,
    parts: marks,
    bytes,
    triangles: tris,
    roadSegs: out.ribbons.roads.index.length / 6,
    boundarySegs: out.ribbons.boundary.index.length / 6,
    ribbonVerts: out.ribbons.roads.position.length / 3 + out.ribbons.boundary.position.length / 3,
    labels: out.labels.length,
  };
  return out;
}

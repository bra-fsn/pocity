// Pure CPU chunk mesher: decoded vector tile + heightmap in, typed arrays out.
// No DOM, no fetch, no three.js — runs in the worker and under Node tests.
//
// Chunk-local space: x, z in [0, 1] across the tile (x east, z south), y in
// metres. Geometry is built in local metres (x*K, z*K) and divided by K on
// the way out, so all the shape maths below is isotropic.

import earcut from "./earcut.js";
import { labelName } from "./label.js";
import { boundaryRibbons, placeImportance } from "./tiers.js";
import {
  HEIGHT_EXAGGERATION,
  MIN_BUILDING_M,
  chunkLat,
  chunkLon,
  isBuildable,
  metersPerUnit,
  plotId,
  slopeDeg,
} from "./rules.js";
import { GROUND_GRID, groundY, gridCrossings } from "./ground.js";
import { CLASS, classFromContext, classFromPlot, packLit } from "./occupancy.js";
import { CATEGORIES, MATCH_RADIUS_M, MAX_BUSINESSES, classifyPlot, classifyPoi, colourOf, isCivicCat } from "./poi-categories.js";

export { GROUND_GRID, groundY, gridCrossings };
const GRID = GROUND_GRID; // ground cells per side
const NG = GRID + 1;
const MASKN = 128; // landuse raster
const WATER_RN = 512; // water raster handed to the crowd
const OCCN = 512; // occupancy raster (buildings, roads) for tree placement
const MAX_TREES = 5000;
const MAX_PLINTH_M = 20; // most ground relief a building raises its roof by
const FLOOR_M = 3.2;

let K = 1; // metres per local unit for the current chunk
let chunkTag = "";

// ---------------------------------------------------------------- colours

const LIN = new Uint8Array(256);
for (let i = 0; i < 256; i++) {
  const c = i / 255;
  LIN[i] = Math.round((c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4) * 255);
}
const lc = (v) => LIN[v <= 0 ? 0 : v >= 255 ? 255 : (v + 0.5) | 0];

function hex(h) {
  return [(h >> 16) & 255, (h >> 8) & 255, h & 255];
}
const mul = (c, f) => [c[0] * f, c[1] * f, c[2] * f];
const mix = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];

const WALLS = [0xfbe9c6, 0x9fd0f2, 0xff9f86, 0xa8e6c1, 0xf5d28a, 0xffffff, 0xffe27a, 0xffb8cc, 0xc9b8f2, 0xb7e3ee, 0xf7c59a].map(hex);
const ROOFS = [0xe0623c, 0xc0392b, 0x4a5d73, 0x1fa3a3, 0x9b5a3c, 0xd9453d, 0xf08a3c, 0x2f7f9e].map(hex);
const GLASS = [0x7fc1ee, 0x8fcdf5, 0x6fb3e0, 0xa4d4f0, 0x86bfe6, 0x9ccbe8].map(hex);
const CONCRETE = [0xd6d4cf, 0xcfd2d6, 0xe1ddd3].map(hex);
const FLAT_ROOF = hex(0xa9afb8);
const FLAT_ROOF_LOW = hex(0xc9c0b0);
const PARAPET = hex(0xe9e6df);
const ROOF_BOX = hex(0xdcdcdc);

const NAMED_COLOURS = {
  white: 0xf4f4f0, red: 0xd9564a, brown: 0xa77a58, grey: 0xbdbdbd, gray: 0xbdbdbd, yellow: 0xf3d96a,
  beige: 0xe8d9b8, orange: 0xefa056, green: 0x9ccf9c, blue: 0x8fb6dc, pink: 0xeeb7c6, black: 0x777777,
  cream: 0xf3e6c8, tan: 0xd9bf94, teal: 0x7fc2bd, maroon: 0xa4524e, ivory: 0xf4efdc, silver: 0xd0d3d6,
};

function parseColour(s) {
  if (typeof s !== "string") return null;
  const t = s.trim().toLowerCase();
  if (t[0] === "#" && (t.length === 7 || t.length === 4)) {
    const full = t.length === 4 ? `#${t[1]}${t[1]}${t[2]}${t[2]}${t[3]}${t[3]}` : t;
    const v = parseInt(full.slice(1), 16);
    return Number.isFinite(v) ? hex(v) : null;
  }
  return NAMED_COLOURS[t] !== undefined ? hex(NAMED_COLOURS[t]) : null;
}

// Land cover codes (mask values) and ground colours.
const C = { DEFAULT: 0, GRASS: 1, FARM: 2, WOOD: 3, ROCK: 4, SAND: 5, WET: 6, ICE: 7, RES: 8, COM: 9, IND: 10, CEM: 11, PITCH: 12, INST: 13, PARK: 14, WATER: 255 };
const GROUND_COLOUR = {
  [C.DEFAULT]: hex(0xd9d4c7),
  [C.GRASS]: hex(0x7cc45a),
  [C.FARM]: hex(0xd9de7c),
  [C.WOOD]: hex(0x4fa84a),
  [C.ROCK]: hex(0xb9b3a8),
  [C.SAND]: hex(0xf5dc9c),
  [C.WET]: hex(0x7cc9a4),
  [C.ICE]: hex(0xf2f9ff),
  [C.RES]: hex(0xdad6c8),
  [C.COM]: hex(0xe2ddd0),
  [C.IND]: hex(0xcfcac1),
  [C.CEM]: hex(0x8fd07c),
  [C.PITCH]: hex(0x5fc06a),
  [C.INST]: hex(0xdfe3c4),
  [C.PARK]: hex(0x6fc254),
};
const SAND_BANK = hex(0xf5dc9c);
const SEABED_SHALLOW = hex(0xcfe6d0);
const SEABED_DEEP = hex(0x5f9fb8);

const LANDCOVER = { grass: C.GRASS, farmland: C.FARM, wood: C.WOOD, rock: C.ROCK, sand: C.SAND, wetland: C.WET, ice: C.ICE };
const LANDUSE = {
  residential: C.RES, suburb: C.RES, quarter: C.RES, neighbourhood: C.RES,
  commercial: C.COM, retail: C.COM, bus_station: C.COM,
  industrial: C.IND, railway: C.IND, military: C.IND,
  cemetery: C.CEM, pitch: C.PITCH, playground: C.PITCH, stadium: C.PITCH, track: C.PITCH,
  school: C.INST, kindergarten: C.INST, college: C.INST, university: C.INST, hospital: C.INST,
  garden: C.PARK, zoo: C.PARK, theme_park: C.PARK, quarry: C.ROCK,
};
const PARKS = { park: C.PARK, nature_reserve: C.WOOD };

// tree density per landuse code: mean spacing in metres (0 = none)
const TREE_SPACING = { [C.WOOD]: 14, [C.PARK]: 11, [C.GRASS]: 20, [C.CEM]: 14, [C.RES]: 30, [C.INST]: 22, [C.WET]: 50 };

// ---------------------------------------------------------------- hashing

function hash2(a, b) {
  let h = Math.imul(a | 0, 0x9e3779b1) ^ Math.imul(b | 0, 0x85ebca6b);
  h ^= h >>> 15;
  h = Math.imul(h, 0x2c1b3c6d);
  h ^= h >>> 12;
  h = Math.imul(h, 0x297a2d39);
  h ^= h >>> 15;
  return (h >>> 0) / 4294967296;
}

// ---------------------------------------------------------------- buffers

class Buf {
  // uvMode: 0 none, 1 uv = local x,z (units), 2 explicit (walls: metres u, v)
  constructor(uvMode = 0) {
    this.cap = 4096;
    this.n = 0;
    this.uvMode = uvMode;
    this.pos = new Float32Array(this.cap * 3);
    this.col = new Uint8Array(this.cap * 3);
    this.uv = uvMode ? new Float32Array(this.cap * 2) : null;
    // Per-vertex lit-window fraction (buildings only). One value per building.
    this.lit = uvMode === 2 ? new Float32Array(this.cap) : null;
    this.curLit = 0.45;
  }

  ensure(extra) {
    if (this.n + extra <= this.cap) return;
    let cap = this.cap;
    while (this.n + extra > cap) cap *= 2;
    const pos = new Float32Array(cap * 3);
    pos.set(this.pos);
    const col = new Uint8Array(cap * 3);
    col.set(this.col);
    this.pos = pos;
    this.col = col;
    if (this.uv) {
      const uv = new Float32Array(cap * 2);
      uv.set(this.uv);
      this.uv = uv;
    }
    if (this.lit) {
      const lit = new Float32Array(cap);
      lit.set(this.lit);
      this.lit = lit;
    }
    this.cap = cap;
  }

  v(x, y, z, r, g, b, u, w) {
    const i = this.n++;
    this.pos[i * 3] = x / K;
    this.pos[i * 3 + 1] = y;
    this.pos[i * 3 + 2] = z / K;
    this.col[i * 3] = lc(r);
    this.col[i * 3 + 1] = lc(g);
    this.col[i * 3 + 2] = lc(b);
    if (this.uv) {
      if (this.uvMode === 1) {
        this.uv[i * 2] = x / K;
        this.uv[i * 2 + 1] = z / K;
      } else {
        this.uv[i * 2] = u;
        this.uv[i * 2 + 1] = w;
      }
    }
    if (this.lit) this.lit[i] = this.curLit;
  }

  // Triangle wound so its geometric normal faces (hx, hy, hz).
  tri(ax, ay, az, bx, by, bz, cx, cy, cz, r, g, b, hx = 0, hy = 1, hz = 0) {
    const ux = bx - ax;
    const uy = by - ay;
    const uz = bz - az;
    const vx = cx - ax;
    const vy = cy - ay;
    const vz = cz - az;
    const nx = uy * vz - uz * vy;
    const ny = uz * vx - ux * vz;
    const nz = ux * vy - uy * vx;
    this.ensure(3);
    const NOUV = -1000;
    if (nx * hx + ny * hy + nz * hz < 0) {
      this.v(ax, ay, az, r, g, b, 0, NOUV);
      this.v(cx, cy, cz, r, g, b, 0, NOUV);
      this.v(bx, by, bz, r, g, b, 0, NOUV);
    } else {
      this.v(ax, ay, az, r, g, b, 0, NOUV);
      this.v(bx, by, bz, r, g, b, 0, NOUV);
      this.v(cx, cy, cz, r, g, b, 0, NOUV);
    }
  }

  // Same, with one red-channel value per vertex (water shore factor).
  triShore(ax, ay, az, sa, bx, by, bz, sb, cx, cy, cz, sc) {
    const ux = bx - ax;
    const uz = bz - az;
    const vx = cx - ax;
    const vz = cz - az;
    const ny = uz * vx - ux * vz;
    this.ensure(3);
    if (ny < 0) {
      this.v(ax, ay, az, sa, 0, 0);
      this.v(cx, cy, cz, sc, 0, 0);
      this.v(bx, by, bz, sb, 0, 0);
    } else {
      this.v(ax, ay, az, sa, 0, 0);
      this.v(bx, by, bz, sb, 0, 0);
      this.v(cx, cy, cz, sc, 0, 0);
    }
  }

  // Vertical quad p0->p1 from yb to yt facing (nx, nz). uv = (metres along, metres up).
  wall(x0, z0, x1, z1, yb, yt, nx, nz, cb, ct, u0, u1, v0, v1) {
    const ex = x1 - x0;
    const ez = z1 - z0;
    this.ensure(6);
    const flip = nx * -ez + nz * ex > 0; // (A,B,C) already faces (nx,nz) when true
    // A=(p0,yb) B=(p1,yb) C=(p1,yt) D=(p0,yt)
    if (flip) {
      this.v(x0, yb, z0, cb[0], cb[1], cb[2], u0, v0);
      this.v(x1, yb, z1, cb[0], cb[1], cb[2], u1, v0);
      this.v(x1, yt, z1, ct[0], ct[1], ct[2], u1, v1);
      this.v(x0, yb, z0, cb[0], cb[1], cb[2], u0, v0);
      this.v(x1, yt, z1, ct[0], ct[1], ct[2], u1, v1);
      this.v(x0, yt, z0, ct[0], ct[1], ct[2], u0, v1);
    } else {
      this.v(x0, yb, z0, cb[0], cb[1], cb[2], u0, v0);
      this.v(x1, yt, z1, ct[0], ct[1], ct[2], u1, v1);
      this.v(x1, yb, z1, cb[0], cb[1], cb[2], u1, v0);
      this.v(x0, yb, z0, cb[0], cb[1], cb[2], u0, v0);
      this.v(x0, yt, z0, ct[0], ct[1], ct[2], u0, v1);
      this.v(x1, yt, z1, ct[0], ct[1], ct[2], u1, v1);
    }
  }

  finish(name = "?") {
    // Never ship non-finite vertices: zero the whole triangle and say so.
    let bad = 0;
    for (let t = 0; t < this.n; t += 3) {
      let ok = true;
      for (let k = 0; k < 9; k++) if (!Number.isFinite(this.pos[t * 3 + k])) ok = false;
      if (!ok) {
        bad++;
        for (let k = 0; k < 9; k++) this.pos[t * 3 + k] = 0;
      }
    }
    if (bad) console.warn(`city build: ${bad} non-finite triangles in layer ${name} (chunk ${chunkTag})`);
    const out = {
      position: this.pos.slice(0, this.n * 3),
      color: this.col.slice(0, this.n * 3),
    };
    if (this.uv) out.uv = this.uv.slice(0, this.n * 2);
    if (this.lit) out.lit = this.lit.slice(0, this.n);
    return out;
  }
}

// ---------------------------------------------------------------- geometry helpers

function ringS(a, n) {
  // Shoelace sum over a flat ring (x,z pairs). > 0: interior on the left.
  let s = 0;
  for (let i = 0, j = n - 1; i < n; j = i++) s += a[j * 2] * a[i * 2 + 1] - a[i * 2] * a[j * 2 + 1];
  return s;
}

function pip(a, n, x, z) {
  let inside = false;
  for (let i = 0, j = n - 1; i < n; j = i++) {
    const zi = a[i * 2 + 1];
    const zj = a[j * 2 + 1];
    if (zi > z !== zj > z && x < ((a[j * 2] - a[i * 2]) * (z - zi)) / (zj - zi) + a[i * 2]) inside = !inside;
  }
  return inside;
}

function simplify(a, tol) {
  // Drops near-duplicate and near-collinear vertices. a: flat metres.
  const pts = [];
  const n0 = a.length / 2;
  for (let i = 0; i < n0; i++) {
    const x = a[i * 2];
    const z = a[i * 2 + 1];
    const m = pts.length;
    if (m && Math.hypot(x - pts[m - 2], z - pts[m - 1]) < 0.25) continue;
    pts.push(x, z);
  }
  if (pts.length >= 4 && Math.hypot(pts[0] - pts[pts.length - 2], pts[1] - pts[pts.length - 1]) < 0.25) pts.length -= 2;
  const out = [];
  const n = pts.length / 2;
  for (let i = 0; i < n; i++) {
    if (n - i + out.length / 2 <= 3) {
      out.push(pts[i * 2], pts[i * 2 + 1]);
      continue;
    }
    const px = out.length ? out[out.length - 2] : pts[(n - 1) * 2];
    const pz = out.length ? out[out.length - 1] : pts[(n - 1) * 2 + 1];
    const q = (i + 1) % n;
    const dx = pts[q * 2] - px;
    const dz = pts[q * 2 + 1] - pz;
    const len = Math.hypot(dx, dz) || 1;
    const dist = Math.abs((pts[i * 2] - px) * dz - (pts[i * 2 + 1] - pz) * dx) / len;
    if (dist < tol) continue;
    out.push(pts[i * 2], pts[i * 2 + 1]);
  }
  return out.length >= 6 ? Float64Array.from(out) : null;
}

function obb(a, n) {
  // Minimum-area rectangle over edge directions.
  let best = null;
  for (let i = 0; i < n; i++) {
    const j = (i + 1) % n;
    let ux = a[j * 2] - a[i * 2];
    let uz = a[j * 2 + 1] - a[i * 2 + 1];
    const l = Math.hypot(ux, uz);
    if (l < 0.5) continue;
    ux /= l;
    uz /= l;
    let t0 = Infinity;
    let t1 = -Infinity;
    let s0 = Infinity;
    let s1 = -Infinity;
    for (let k = 0; k < n; k++) {
      const t = a[k * 2] * ux + a[k * 2 + 1] * uz;
      const s = -a[k * 2] * uz + a[k * 2 + 1] * ux;
      if (t < t0) t0 = t;
      if (t > t1) t1 = t;
      if (s < s0) s0 = s;
      if (s > s1) s1 = s;
    }
    const area = (t1 - t0) * (s1 - s0);
    if (!best || area < best.area) best = { area, ux, uz, t0, t1, s0, s1 };
  }
  if (!best) return null;
  const tc = (best.t0 + best.t1) / 2;
  const sc = (best.s0 + best.s1) / 2;
  let a1 = (best.t1 - best.t0) / 2;
  let b1 = (best.s1 - best.s0) / 2;
  let ux = best.ux;
  let uz = best.uz;
  if (b1 > a1) {
    // make u the long axis
    [a1, b1] = [b1, a1];
    [ux, uz] = [-uz, ux];
    // centre in the rotated basis
    return { cx: tc * best.ux - sc * best.uz, cz: tc * best.uz + sc * best.ux, ux, uz, a: a1, b: b1, area: best.area };
  }
  return { cx: tc * ux - sc * uz, cz: tc * uz + sc * ux, ux, uz, a: a1, b: b1, area: best.area };
}

// ---------------------------------------------------------------- rasters

// Even-odd scanline fill of unit-space rings into grid[j*stride+i].
// scale: cells across [0,1]; off: 0.5 samples cell centres, 0 samples nodes.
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
          const x0 = r[k * 2] * scale;
          const x1 = r[i * 2] * scale;
          xs.push(x0 + ((sy - y0) / (y1 - y0)) * (x1 - x0));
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

// ---------------------------------------------------------------- main build

const ROAD_SPEC = {
  motorway: { hw: 9, rank: 7, col: 0x4a4f5e },
  trunk: { hw: 7.5, rank: 6, col: 0x525766 },
  primary: { hw: 6, rank: 5, col: 0x555a69 },
  secondary: { hw: 5, rank: 4, col: 0x595e6d },
  tertiary: { hw: 4.5, rank: 3, col: 0x5b6170 },
  minor: { hw: 3.5, rank: 2, col: 0x5e6473 },
  service: { hw: 2.25, rank: 1, col: 0x6d7281 },
  busway: { hw: 3, rank: 2, col: 0x8a909a },
  raceway: { hw: 4, rank: 1, col: 0x8a909a },
  path: { hw: 1.25, rank: 0, col: 0xe6d6b0 },
  track: { hw: 1.25, rank: 0, col: 0xe6d6b0 },
  pier: { hw: 1.4, rank: 0, col: 0xcdb68e },
  rail: { hw: 1.2, rank: 0, col: 0x7d7a76 },
};
const SIDEWALK = hex(0xe8e4da);
const MARK_WHITE = hex(0xfafaf5);
const MARK_YELLOW = hex(0xf5c93c);
const BRIDGE_SIDE = hex(0xcbc6ba);
const PIER = hex(0xb9b5ac);
const PLAZA = hex(0xe8e4da);

function roadSpecFor(p) {
  const cls = p.class;
  if (cls === "rail") {
    if (p.subclass && p.subclass !== "rail" && p.subclass !== "light_rail" && p.subclass !== "narrow_gauge" && p.subclass !== "tram") return null;
    return ROAD_SPEC.rail;
  }
  if (!cls || cls.endsWith("_construction") || cls === "ferry" || cls === "aerialway" || cls === "transit" || cls === "bus_guideway") return null;
  const s = ROAD_SPEC[cls];
  if (!s) return null;
  if (p.ramp && s.rank >= 3) return { ...s, hw: s.hw * 0.6 };
  return s;
}

const WATERWAY_HW = { river: 5, canal: 3.5, stream: 1.3, drain: 0.9, ditch: 0.8 };
const WATER_LABEL_CLASSES = new Set(["lake", "ocean", "sea", "bay"]);

export function buildChunk(cx, cy, tile, heights, opts = {}) {
  const detail = opts.detail !== false;
  const t0 = performance.now();
  const marks = {};
  let tm = t0;
  const mark = (k) => {
    const t = performance.now();
    marks[k] = Math.round((t - tm) * 10) / 10;
    tm = t;
  };
  K = metersPerUnit(cy);
  chunkTag = `14/${cx}/${cy}`;
  const T = tile || {};
  const layerOf = (name) => (T[name] ? T[name].features : []);

  // ---- heightmap ------------------------------------------------------
  const HW = heights ? heights.w : 2;
  const HD = heights ? heights.data : new Float32Array(4);
  function hAt(x, z) {
    const fx = Math.min(1, Math.max(0, x)) * (HW - 1);
    const fz = Math.min(1, Math.max(0, z)) * (HW - 1);
    const i = Math.min(HW - 2, fx | 0);
    const j = Math.min(HW - 2, fz | 0);
    const tx = fx - i;
    const tz = fz - j;
    const a = HD[j * HW + i] * (1 - tx) + HD[j * HW + i + 1] * tx;
    const b = HD[(j + 1) * HW + i] * (1 - tx) + HD[(j + 1) * HW + i + 1] * tx;
    return a * (1 - tz) + b * tz;
  }

  const GH = new Float32Array(NG * NG);
  for (let j = 0; j < NG; j++) for (let i = 0; i < NG; i++) GH[j * NG + i] = hAt(i / GRID, j / GRID);

  const surf = (x, z) => groundY(GH, x, z);
  // metre-space convenience
  const surfM = (x, z) => surf(x / K, z / K);

  // ---- water ----------------------------------------------------------
  const waters = []; // { rings (unit), L, cls }
  for (const f of layerOf("water")) {
    if (f.type !== 3) continue;
    const cls = f.props.class || "lake";
    for (const poly of f.geom) {
      let L = 0;
      if (cls !== "ocean" && cls !== "sea") {
        L = Infinity;
        for (const r of poly.slice(0, 1)) {
          const n = r.length / 2;
          const step = Math.max(1, Math.floor(n / 160));
          for (let i = 0; i < n; i += step) {
            const h = hAt(r[i * 2], r[i * 2 + 1]);
            if (h < L) L = h;
          }
        }
        if (!Number.isFinite(L)) L = 0;
      }
      waters.push({ rings: poly, L, cls });
    }
  }
  const waterIdx = new Uint8Array(NG * NG);
  const waterMask = new Uint8Array(MASKN * MASKN);
  // Finer water raster for the crowd (no agent or spot over water): ~3 m cells.
  const waterRaster = new Uint8Array(WATER_RN * WATER_RN);
  for (let w = 0; w < Math.min(waters.length, 250); w++) {
    fillRings(waterIdx, NG, GRID, waters[w].rings, w + 1, 0);
    fillRings(waterMask, MASKN, MASKN, waters[w].rings, 1, 0.5);
    fillRings(waterRaster, WATER_RN, WATER_RN, waters[w].rings, 1, 0.5);
  }
  // Carve the ground under water and ramp the bank so the water polygon
  // always shows above it.
  const nodeL = new Float32Array(NG * NG).fill(NaN);
  for (let k = 0; k < NG * NG; k++) {
    const wi = waterIdx[k];
    if (!wi) continue;
    const { L } = waters[wi - 1];
    nodeL[k] = L;
    GH[k] = Math.min(GH[k], L - 2.5);
  }
  const bankSand = new Uint8Array(NG * NG);
  for (let j = 0; j < NG; j++) {
    for (let i = 0; i < NG; i++) {
      const k = j * NG + i;
      if (waterIdx[k]) continue;
      let wi = 0;
      for (let dj = -1; dj <= 1 && !wi; dj++) {
        for (let di = -1; di <= 1; di++) {
          const jj = j + dj;
          const ii = i + di;
          if (jj < 0 || ii < 0 || jj >= NG || ii >= NG) continue;
          if (waterIdx[jj * NG + ii]) {
            wi = waterIdx[jj * NG + ii];
            break;
          }
        }
      }
      if (wi) {
        GH[k] = Math.min(GH[k], waters[wi - 1].L + 1.2);
        const cls = waters[wi - 1].cls;
        bankSand[k] = cls === "river" || cls === "canal" ? 0 : 1;
      }
    }
  }

  mark("water");
  // ---- landuse raster -------------------------------------------------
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

  const occ = new Uint8Array(OCCN * OCCN); // 1 building, 2 road
  const luName = (x, z) => {
    const c = mask[Math.min(MASKN - 1, Math.max(0, (z * MASKN) | 0)) * MASKN + Math.min(MASKN - 1, Math.max(0, (x * MASKN) | 0))];
    return c === C.RES ? "residential" : c === C.COM ? "commercial" : c === C.IND ? "industrial" : c === C.INST ? "institution" : "";
  };

  mark("landuse");
  // ---- ground mesh ----------------------------------------------------
  const ground = new Buf(0);
  {
    const nodeX = (i) => (i / GRID) * K;
    const maskAt = (x, z) => mask[Math.min(MASKN - 1, Math.max(0, (z * MASKN) | 0)) * MASKN + Math.min(MASKN - 1, Math.max(0, (x * MASKN) | 0))];
    const emit = (i0, j0, i1, j1, i2, j2, tri) => {
      const x0 = nodeX(i0);
      const x1 = nodeX(i1);
      const x2 = nodeX(i2);
      const z0 = nodeX(j0);
      const z1 = nodeX(j1);
      const z2 = nodeX(j2);
      const y0 = GH[j0 * NG + i0];
      const y1 = GH[j1 * NG + i1];
      const y2 = GH[j2 * NG + i2];
      const ux = (i0 + i1 + i2) / 3 / GRID;
      const uz = (j0 + j1 + j2) / 3 / GRID;
      const code = maskAt(ux, uz);
      const ym = (y0 + y1 + y2) / 3;
      let col = code === C.WATER ? SEABED_SHALLOW : GROUND_COLOUR[code] || GROUND_COLOUR[C.DEFAULT];
      // banks of lakes/sea get a sand rim
      if ((bankSand[j0 * NG + i0] || bankSand[j1 * NG + i1] || bankSand[j2 * NG + i2]) && code !== C.PARK && code !== C.WOOD) {
        col = SAND_BANK;
      }
      if (ym < -0.5) col = mix(SEABED_SHALLOW, SEABED_DEEP, Math.min(1, -ym / 40));
      // steep faces turn to rock
      const ex = (x1 - x0) * 1;
      const ez = (z1 - z0) * 1;
      const fx = (x2 - x0) * 1;
      const fz = (z2 - z0) * 1;
      const nx = (y1 - y0) * fz - ez * (y2 - y0);
      const nz = ex * (y2 - y0) - (y1 - y0) * fx;
      const ny = ex * fz - ez * fx;
      const nl = Math.hypot(nx, ny, nz) || 1;
      const up = Math.abs(ny) / nl;
      if (up < 0.84 && ym > 0) col = mix(col, GROUND_COLOUR[C.ROCK], Math.min(0.7, (0.84 - up) * 4));
      const tint = 1 + (hash2(i0 * 131 + j0, tri) - 0.5) * 0.05;
      col = mul(col, tint);
      ground.tri(x0, y0, z0, x1, y1, z1, x2, y2, z2, col[0], col[1], col[2]);
    };
    for (let j = 0; j < GRID; j++) {
      for (let i = 0; i < GRID; i++) {
        emit(i, j, i + 1, j, i, j + 1, 0);
        emit(i + 1, j, i + 1, j + 1, i, j + 1, 1);
      }
    }
    // Skirts hide hairline cracks against the neighbouring chunk.
    const skirt = (x0, z0, y0, x1, z1, y1, nx, nz, col) => {
      const c = mul(col, 0.8);
      ground.tri(x0, y0, z0, x1, y1, z1, x1, y1 - 4, z1, c[0], c[1], c[2], nx, 0, nz);
      ground.tri(x0, y0, z0, x1, y1 - 4, z1, x0, y0 - 4, z0, c[0], c[1], c[2], nx, 0, nz);
    };
    const edge = GROUND_COLOUR[C.DEFAULT];
    for (let i = 0; i < GRID; i++) {
      skirt(nodeX(i), 0, GH[i], nodeX(i + 1), 0, GH[i + 1], 0, -1, edge);
      skirt(nodeX(i), K, GH[GRID * NG + i], nodeX(i + 1), K, GH[GRID * NG + i + 1], 0, 1, edge);
      skirt(0, nodeX(i), GH[i * NG], 0, nodeX(i + 1), GH[(i + 1) * NG], -1, 0, edge);
      skirt(K, nodeX(i), GH[i * NG + GRID], K, nodeX(i + 1), GH[(i + 1) * NG + GRID], 1, 0, edge);
    }
  }

  mark("ground");
  // ---- water mesh -----------------------------------------------------
  const water = new Buf(1);
  const WATER_BASE = [0, 0, 0];
  for (const w of waters) {
    const rings = w.rings.map((r) => {
      const a = new Float64Array(r.length);
      for (let i = 0; i < r.length; i += 2) {
        a[i] = r[i] * K;
        a[i + 1] = r[i + 1] * K;
      }
      return a;
    });
    const flat = [];
    const holes = [];
    for (let ri = 0; ri < rings.length; ri++) {
      if (ri > 0) holes.push(flat.length / 2);
      for (let i = 0; i < rings[ri].length; i++) flat.push(rings[ri][i]);
    }
    const idx = earcut(flat, holes, 2);
    for (let i = 0; i < idx.length; i += 3) {
      const a = idx[i] * 2;
      const b = idx[i + 1] * 2;
      const c = idx[i + 2] * 2;
      water.tri(flat[a], w.L, flat[a + 1], flat[b], w.L, flat[b + 1], flat[c], w.L, flat[c + 1], WATER_BASE[0], WATER_BASE[1], WATER_BASE[2]);
    }
    // shore band: red channel 255 at the bank, 0 five metres in
    const BAND = 5;
    for (const ring of rings) {
      const n = ring.length / 2;
      for (let i = 0; i < n; i++) {
        const j = (i + 1) % n;
        const x0 = ring[i * 2];
        const z0 = ring[i * 2 + 1];
        const x1 = ring[j * 2];
        const z1 = ring[j * 2 + 1];
        if ((x0 <= 0 && x1 <= 0) || (x0 >= K && x1 >= K) || (z0 <= 0 && z1 <= 0) || (z0 >= K && z1 >= K)) continue;
        const ex = x1 - x0;
        const ez = z1 - z0;
        const l = Math.hypot(ex, ez);
        if (l < 0.2 || l > 400) continue;
        // an edge between two water polygons is not a shore
        const ox = (x0 + x1) / 2 + (ez / l) * 8;
        const oz = (z0 + z1) / 2 - (ex / l) * 8;
        if (ox > 0 && ox < K && oz > 0 && oz < K && waterMask[((oz / K * MASKN) | 0) * MASKN + ((ox / K * MASKN) | 0)]) continue;
        const nx = (-ez / l) * BAND;
        const nz = (ex / l) * BAND;
        const y = w.L + 0.03;
        water.ensure(6);
        water.triShore(x0, y, z0, 255, x1, y, z1, 255, x1 + nx, y, z1 + nz, 0);
        water.triShore(x0, y, z0, 255, x1 + nx, y, z1 + nz, 0, x0 + nx, y, z0 + nz, 0);
      }
    }
  }

  mark("watermesh");
  // ---- roads ----------------------------------------------------------
  const roads = new Buf(0);
  const sidewalks = new Buf(0);
  const markings = new Buf(0);
  const lines = [];
  const junctions = new Map();
  const treeLines = [];

  const jkey = (x, z) => Math.round(x * 2048) * 16777216 + Math.round(z * 2048);
  const noteJunction = (x, z, y, spec, isEnd, col) => {
    const key = jkey(x, z);
    let j = junctions.get(key);
    if (!j) {
      j = { x, z, y, hw: 0, rank: -1, col, n: 0, end: false };
      junctions.set(key, j);
    }
    j.n++;
    if (isEnd) j.end = true;
    if (spec.hw > j.hw) j.hw = spec.hw;
    if (spec.rank > j.rank) {
      j.rank = spec.rank;
      j.y = y;
      j.col = col;
    }
  };

  for (const f of layerOf("transportation")) {
    const p = f.props;
    if (p.brunnel === "tunnel") continue;
    const spec = roadSpecFor(p);
    if (f.type === 3) {
      // pedestrian plazas and other area ways
      if (p.class !== "pedestrian" && p.class !== "path" && p.class !== "service" && p.class !== "track") continue;
      for (const poly of f.geom) {
        const flat = [];
        const holes = [];
        let minx = 1e9;
        let maxx = -1e9;
        let minz = 1e9;
        let maxz = -1e9;
        for (let ri = 0; ri < poly.length; ri++) {
          if (ri > 0) holes.push(flat.length / 2);
          const r = poly[ri];
          for (let i = 0; i < r.length; i += 2) {
            const x = r[i] * K;
            const z = r[i + 1] * K;
            flat.push(x, z);
            if (x < minx) minx = x;
            if (x > maxx) maxx = x;
            if (z < minz) minz = z;
            if (z > maxz) maxz = z;
          }
        }
        if (maxx - minx > 220 || maxz - minz > 220) continue;
        const idx = earcut(flat, holes, 2);
        for (let i = 0; i < idx.length; i += 3) {
          const a = idx[i] * 2;
          const b = idx[i + 1] * 2;
          const c = idx[i + 2] * 2;
          roads.tri(flat[a], surfM(flat[a], flat[a + 1]) + 0.14, flat[a + 1], flat[b], surfM(flat[b], flat[b + 1]) + 0.14, flat[b + 1], flat[c], surfM(flat[c], flat[c + 1]) + 0.14, flat[c + 1], PLAZA[0], PLAZA[1], PLAZA[2]);
        }
      }
      continue;
    }
    if (f.type !== 2 || !spec) continue;
    const isBridge = p.brunnel === "bridge";
    const col = hex(spec.col);
    for (const line of f.geom) {
      const n0 = line.length / 2;
      if (n0 < 2) continue;
      // densify to <= 10 m and sample the ground
      const X = [];
      const Z = [];
      let total = 0;
      for (let i = 0; i < n0; i++) {
        const x = line[i * 2] * K;
        const z = line[i * 2 + 1] * K;
        if (i > 0) {
          const px = X[X.length - 1];
          const pz = Z[Z.length - 1];
          const d = Math.hypot(x - px, z - pz);
          if (d < 0.05) continue;
          // Cut at every ground grid line and diagonal (so the ribbon lies exactly on the
          // drawn mesh, not across its creases), and at least every 10 m. Bridges keep 10 m.
          const steps = Math.ceil(d / 10);
          const ts = isBridge ? [] : gridCrossings(px / K, pz / K, x / K, z / K);
          for (let s = 1; s < steps; s++) ts.push(s / steps);
          ts.sort((p, q) => p - q);
          let last = 0;
          for (const t of ts) {
            if (t - last < 1e-4) continue;
            last = t;
            X.push(px + (x - px) * t);
            Z.push(pz + (z - pz) * t);
          }
          total += d;
        }
        X.push(x);
        Z.push(z);
      }
      const n = X.length;
      if (n < 2) continue;
      const Y = new Float64Array(n);
      const lift = 0.1 + spec.rank * 0.012;
      for (let i = 0; i < n; i++) Y[i] = surfM(X[i], Z[i]) + lift;
      if (isBridge && total > 8) {
        const y0 = Y[0];
        const y1 = Y[n - 1];
        const cmax = Math.min(4, Math.max(0.9, total / 16));
        let s = 0;
        for (let i = 0; i < n; i++) {
          if (i > 0) s += Math.hypot(X[i] - X[i - 1], Z[i] - Z[i - 1]);
          const t = s / total;
          Y[i] = y0 + (y1 - y0) * t + cmax * Math.max(0, Math.sin(Math.PI * Math.min(1, t))) ** 0.6;
        }
      }
      // junction bookkeeping on the original vertices (cheap: use ends + any
      // densified vertex that coincides with an original one)
      const ox0 = X[0];
      const oz0 = Z[0];
      noteJunction(ox0, oz0, Y[0], spec, true, col);
      noteJunction(X[n - 1], Z[n - 1], Y[n - 1], spec, true, col);
      if (!isBridge && n0 > 2) {
        let k = 0;
        for (let i = 1; i < n0 - 1; i++) {
          const x = line[i * 2] * K;
          const z = line[i * 2 + 1] * K;
          while (k < n - 1 && (Math.abs(X[k] - x) > 0.06 || Math.abs(Z[k] - z) > 0.06)) k++;
          if (k >= n - 1) break;
          noteJunction(X[k], Z[k], Y[k], spec, false, col);
        }
      }
      lines.push({ X, Z, Y, n, spec, col, bridge: isBridge, total, name: p.class, sub: p.subclass || "", ramp: !!p.ramp });
      // occupancy for trees
      if (!isBridge) {
        const r = Math.ceil((spec.hw + 1) / ((K / OCCN) || 1));
        for (let i = 0; i < n; i++) {
          const ci = Math.round((X[i] / K) * OCCN);
          const cj = Math.round((Z[i] / K) * OCCN);
          for (let dj = -r; dj <= r; dj++) {
            const jj = cj + dj;
            if (jj < 0 || jj >= OCCN) continue;
            for (let di = -r; di <= r; di++) {
              const ii = ci + di;
              if (ii < 0 || ii >= OCCN) continue;
              if (!occ[jj * OCCN + ii]) occ[jj * OCCN + ii] = 2;
            }
          }
        }
        if (spec.rank >= 2 && spec.rank <= 4 && p.class !== "service") treeLines.push(lines[lines.length - 1]);
      }
    }
  }

  // scratch for sub-paths
  const SX = [];
  const SZ = [];
  const SY = [];

  function ribbon(buf, X, Z, Y, n, hw, off, yoff, col) {
    if (n < 2) return;
    let pnx = 0;
    let pnz = 0;
    let lx = 0;
    let lz = 0;
    let rx = 0;
    let rz = 0;
    let ly = 0;
    let ry = 0;
    for (let i = 0; i < n; i++) {
      let dx0 = 0;
      let dz0 = 0;
      let dx1 = 0;
      let dz1 = 0;
      if (i > 0) {
        dx0 = X[i] - X[i - 1];
        dz0 = Z[i] - Z[i - 1];
        const l = Math.hypot(dx0, dz0) || 1;
        dx0 /= l;
        dz0 /= l;
      }
      if (i < n - 1) {
        dx1 = X[i + 1] - X[i];
        dz1 = Z[i + 1] - Z[i];
        const l = Math.hypot(dx1, dz1) || 1;
        dx1 /= l;
        dz1 /= l;
      }
      if (i === 0) {
        dx0 = dx1;
        dz0 = dz1;
      }
      if (i === n - 1) {
        dx1 = dx0;
        dz1 = dz0;
      }
      // left normals
      let mx = -dz0 - dz1;
      let mz = dx0 + dx1;
      const ml = Math.hypot(mx, mz);
      if (ml < 1e-6) {
        mx = -dz0;
        mz = dx0;
      } else {
        mx /= ml;
        mz /= ml;
      }
      const dot = Math.max(0.45, mx * -dz0 + mz * dx0);
      const sc = 1 / dot;
      const cx = X[i] + mx * off * sc;
      const cz = Z[i] + mz * off * sc;
      const nlx = cx + mx * hw * sc;
      const nlz = cz + mz * hw * sc;
      const nrx = cx - mx * hw * sc;
      const nrz = cz - mz * hw * sc;
      const y = Y[i] + yoff;
      if (i > 0) {
        buf.tri(lx, ly, lz, rx, ry, rz, nlx, y, nlz, col[0], col[1], col[2]);
        buf.tri(rx, ry, rz, nrx, y, nrz, nlx, y, nlz, col[0], col[1], col[2]);
      }
      lx = nlx;
      lz = nlz;
      rx = nrx;
      rz = nrz;
      ly = y;
      ry = y;
      pnx = mx;
      pnz = mz;
    }
    void pnx;
    void pnz;
  }

  // Draw strokes (dash, gap) along a path between trim distances.
  function stroke(buf, ln, off, hw, dash, gap, trimS, trimE, yoff, col) {
    const { X, Z, Y, n } = ln;
    const cum = new Float64Array(n);
    for (let i = 1; i < n; i++) cum[i] = cum[i - 1] + Math.hypot(X[i] - X[i - 1], Z[i] - Z[i - 1]);
    const end = cum[n - 1] - trimE;
    let s = trimS;
    let seg = 0;
    while (s < end - 0.5) {
      let s1 = Math.min(s + dash, end);
      if (dash === Infinity) s1 = end;
      if (s1 - s < Math.min(dash, 2) * 0.5) break;
      while (seg < n - 2 && cum[seg + 1] <= s) seg++;
      let m = 0;
      const at = (sv) => {
        let k = seg;
        while (k < n - 2 && cum[k + 1] < sv) k++;
        const t = (sv - cum[k]) / (cum[k + 1] - cum[k] || 1);
        SX[m] = X[k] + (X[k + 1] - X[k]) * t;
        SZ[m] = Z[k] + (Z[k + 1] - Z[k]) * t;
        SY[m] = Y[k] + (Y[k + 1] - Y[k]) * t;
        m++;
      };
      at(s);
      for (let k = seg + 1; k < n - 1; k++) {
        if (cum[k] <= s) continue;
        if (cum[k] >= s1) break;
        SX[m] = X[k];
        SZ[m] = Z[k];
        SY[m] = Y[k];
        m++;
      }
      at(s1);
      ribbon(buf, SX, SZ, SY, m, hw, off, yoff, col);
      s += dash + gap;
      if (dash === Infinity) break;
    }
  }

    for (const ln of lines) {
    const { spec, col, n, X, Z, Y } = ln;
    const lift = ln.bridge ? 0.06 : 0;
    if (detail && spec.rank >= 2 && spec.rank <= 5 && !ln.bridge) ribbon(sidewalks, X, Z, Y, n, spec.hw + 1.5, 0, -0.045, SIDEWALK);
    ribbon(roads, X, Z, Y, n, spec.hw, 0, lift, col);
    // markings
    const trimS = junctions.get(jkey(X[0], Z[0]))?.n > 1 ? spec.hw + 1 : 1;
    const trimE = junctions.get(jkey(X[n - 1], Z[n - 1]))?.n > 1 ? spec.hw + 1 : 1;
    const y = 0.06 + lift;
    if (detail && ln.total > 14) {
      if (spec.rank === 7) {
        stroke(markings, ln, spec.hw - 0.7, 0.18, Infinity, 0, trimS, trimE, y, MARK_WHITE);
        stroke(markings, ln, -(spec.hw - 0.7), 0.18, Infinity, 0, trimS, trimE, y, MARK_WHITE);
        stroke(markings, ln, 0, 0.2, 3, 6, trimS, trimE, y, MARK_WHITE);
      } else if (spec.rank >= 5) {
        stroke(markings, ln, 0.25, 0.14, Infinity, 0, trimS, trimE, y, MARK_YELLOW);
        stroke(markings, ln, -0.25, 0.14, Infinity, 0, trimS, trimE, y, MARK_YELLOW);
      } else if (spec.rank >= 2 && ln.total > 24 && spec.hw >= 3.4) {
        stroke(markings, ln, 0, 0.17, 2.5, 3.5, trimS, trimE, y, MARK_WHITE);
      }
    }
    // piers
    if (detail && ln.bridge && ln.total > 30) {
      let acc = 0;
      let next = 14;
      for (let i = 1; i < n; i++) {
        const dx = X[i] - X[i - 1];
        const dz = Z[i] - Z[i - 1];
        const l = Math.hypot(dx, dz);
        acc += l;
        if (acc < next || acc > ln.total - 10) continue;
        next += 22;
        const g = surfM(X[i], Z[i]);
        const top = Y[i] - 0.9;
        if (top - g < 1.5) continue;
        const ux = dx / l;
        const uz = dz / l;
        const w = spec.hw * 0.7;
        const hl = 0.8;
        const c = [
          [X[i] - ux * hl - -uz * w, Z[i] - uz * hl - ux * w],
          [X[i] + ux * hl - -uz * w, Z[i] + uz * hl - ux * w],
          [X[i] + ux * hl + -uz * w, Z[i] + uz * hl + ux * w],
          [X[i] - ux * hl + -uz * w, Z[i] - uz * hl + ux * w],
        ];
        const cx = X[i];
        const cz = Z[i];
        for (let k = 0; k < 4; k++) {
          const a = c[k];
          const b = c[(k + 1) % 4];
          const mx = (a[0] + b[0]) / 2 - cx;
          const mz = (a[1] + b[1]) / 2 - cz;
          const ml = Math.hypot(mx, mz) || 1;
          roads.wall(a[0], a[1], b[0], b[1], g - 1, top, mx / ml, mz / ml, PIER, mul(PIER, 1.1), 0, 0, 0, 0);
        }
      }
    }
  }
  // fix bridge side walls: they were emitted with zero height; rebuild properly
  // (done above with yb=yt=0 would be degenerate, so patch via second pass)
  for (const ln of lines) {
    if (!ln.bridge) continue;
    const { X, Z, Y, n, spec } = ln;
    for (let i = 1; i < n; i++) {
      const dx = X[i] - X[i - 1];
      const dz = Z[i] - Z[i - 1];
      const l = Math.hypot(dx, dz);
      if (l < 0.05) continue;
      const nx = -dz / l;
      const nz = dx / l;
      for (const side of [1, -1]) {
        const ox = nx * spec.hw * side;
        const oz = nz * spec.hw * side;
        // two-point skirt with sloped bottom edge
        const ya = Y[i - 1] + 0.06;
        const yb = Y[i] + 0.06;
        roads.tri(X[i - 1] + ox, ya, Z[i - 1] + oz, X[i] + ox, yb, Z[i] + oz, X[i] + ox, yb - 0.9, Z[i] + oz, BRIDGE_SIDE[0], BRIDGE_SIDE[1], BRIDGE_SIDE[2], nx * side, 0, nz * side);
        roads.tri(X[i - 1] + ox, ya, Z[i - 1] + oz, X[i] + ox, yb - 0.9, Z[i] + oz, X[i - 1] + ox, ya - 0.9, Z[i - 1] + oz, BRIDGE_SIDE[0], BRIDGE_SIDE[1], BRIDGE_SIDE[2], nx * side, 0, nz * side);
      }
    }
  }

  // junction discs (also round caps on dead ends)
  for (const j of junctions.values()) {
    if (j.n < 2 && !j.end) continue;
    if (j.n < 2 && j.rank === 0) continue;
    const segs = j.hw > 5 ? 14 : 9;
    const r = j.hw;
    const y = j.y + 0.0;
    for (let k = 0; k < segs; k++) {
      const a0 = (k / segs) * Math.PI * 2;
      const a1 = ((k + 1) / segs) * Math.PI * 2;
      roads.tri(j.x, y, j.z, j.x + Math.cos(a0) * r, y, j.z + Math.sin(a0) * r, j.x + Math.cos(a1) * r, y, j.z + Math.sin(a1) * r, j.col[0], j.col[1], j.col[2]);
    }
    if (detail && j.rank >= 2 && j.rank <= 5) {
      const r2 = r + 1.5;
      for (let k = 0; k < segs; k++) {
        const a0 = (k / segs) * Math.PI * 2;
        const a1 = ((k + 1) / segs) * Math.PI * 2;
        sidewalks.tri(j.x, y - 0.045, j.z, j.x + Math.cos(a0) * r2, y - 0.045, j.z + Math.sin(a0) * r2, j.x + Math.cos(a1) * r2, y - 0.045, j.z + Math.sin(a1) * r2, SIDEWALK[0], SIDEWALK[1], SIDEWALK[2]);
      }
    }
  }

  // waterway lines that are not already under a water polygon
  for (const f of layerOf("waterway")) {
    if (f.type !== 2) continue;
    const hw = WATERWAY_HW[f.props.class];
    if (!hw || f.props.brunnel === "tunnel" || f.props.brunnel === "culvert") continue;
    for (const line of f.geom) {
      const n0 = line.length / 2;
      let run = [];
      const flush = () => {
        if (run.length >= 2) {
          const m = run.length;
          const Xs = new Float64Array(m);
          const Zs = new Float64Array(m);
          const Ys = new Float64Array(m);
          for (let i = 0; i < m; i++) {
            Xs[i] = run[i][0];
            Zs[i] = run[i][1];
            Ys[i] = surfM(Xs[i], Zs[i]) - 0.15;
          }
          ribbon(water, Xs, Zs, Ys, m, hw, 0, 0.35, WATER_BASE);
        }
        run = [];
      };
      for (let i = 0; i < n0; i++) {
        const x = line[i * 2];
        const z = line[i * 2 + 1];
        const inW = x >= 0 && x < 1 && z >= 0 && z < 1 && waterMask[((z * MASKN) | 0) * MASKN + ((x * MASKN) | 0)];
        if (inW) {
          flush();
          continue;
        }
        if (i > 0 && run.length) {
          const px = run[run.length - 1][0];
          const pz = run[run.length - 1][1];
          const d = Math.hypot(x * K - px, z * K - pz);
          const steps = Math.ceil(d / 10);
          for (let s = 1; s < steps; s++) run.push([px + ((x * K - px) * s) / steps, pz + ((z * K - pz) * s) / steps]);
        }
        run.push([x * K, z * K]);
      }
      flush();
    }
  }

  mark("roads");
  // ---- buildings ------------------------------------------------------
  const buildings = new Buf(2);
  const plots = [];
  const plotLit = []; // parallel to plots: vertex range and randoms for the window class
  const plotRingParts = [];
  let plotRingLen = 0;
  let featureCount = 0;

  const tallBox = (cxm, czm, ux, uz, hx, hz, y0, y1, col, hashSeed) => {
    const pts = [
      [cxm - ux * hx + uz * hz, czm - uz * hx - ux * hz],
      [cxm + ux * hx + uz * hz, czm + uz * hx - ux * hz],
      [cxm + ux * hx - uz * hz, czm + uz * hx + ux * hz],
      [cxm - ux * hx - uz * hz, czm - uz * hx + ux * hz],
    ];
    for (let k = 0; k < 4; k++) {
      const a = pts[k];
      const b = pts[(k + 1) % 4];
      const mx = (a[0] + b[0]) / 2 - cxm;
      const mz = (a[1] + b[1]) / 2 - czm;
      const ml = Math.hypot(mx, mz) || 1;
      buildings.wall(a[0], a[1], b[0], b[1], y0, y1, mx / ml, mz / ml, col, col, 0, 0, -1000, -1000);
    }
    buildings.tri(pts[0][0], y1, pts[0][1], pts[1][0], y1, pts[1][1], pts[2][0], y1, pts[2][1], col[0] * 1.04, col[1] * 1.04, col[2] * 1.04);
    buildings.tri(pts[0][0], y1, pts[0][1], pts[2][0], y1, pts[2][1], pts[3][0], y1, pts[3][1], col[0] * 1.04, col[1] * 1.04, col[2] * 1.04);
    void hashSeed;
  };

  function processBuilding(poly, props) {
    // bbox / outside tests in unit space
    const outer0 = poly[0];
    let bx0 = 2;
    let bx1 = -1;
    let bz0 = 2;
    let bz1 = -1;
    let straddles = false;
    for (let i = 0; i < outer0.length; i += 2) {
      const x = outer0[i];
      const z = outer0[i + 1];
      if (x < bx0) bx0 = x;
      if (x > bx1) bx1 = x;
      if (z < bz0) bz0 = z;
      if (z > bz1) bz1 = z;
      if (x < 0 || x > 1 || z < 0 || z > 1) straddles = true;
    }
    if (bx1 < 0 || bx0 > 1 || bz1 < 0 || bz0 > 1) return;

    const rings = [];
    for (let ri = 0; ri < poly.length; ri++) {
      const r = poly[ri];
      const m = new Float64Array(r.length);
      for (let i = 0; i < r.length; i++) m[i] = r[i] * K;
      const s = simplify(m, 0.3);
      if (!s) {
        if (ri === 0) return;
        continue;
      }
      rings.push(s);
    }
    const outer = rings[0];
    const n = outer.length / 2;
    let S = ringS(outer, n);
    const area = Math.abs(S) / 2;
    if (area < (detail ? 9 : 25)) return;
    // normalise winding: outer S>0, holes S<0
    for (let ri = 0; ri < rings.length; ri++) {
      const r = rings[ri];
      const rn = r.length / 2;
      const want = ri === 0 ? 1 : -1;
      if (ringS(r, rn) * want < 0) {
        for (let a = 0, b = rn - 1; a < b; a++, b--) {
          let t = r[a * 2];
          r[a * 2] = r[b * 2];
          r[b * 2] = t;
          t = r[a * 2 + 1];
          r[a * 2 + 1] = r[b * 2 + 1];
          r[b * 2 + 1] = t;
        }
      }
    }
    S = Math.abs(S);

    // centroid
    let ccx = 0;
    let ccz = 0;
    for (let i = 0, j = n - 1; i < n; j = i++) {
      const f = outer[j * 2] * outer[i * 2 + 1] - outer[i * 2] * outer[j * 2 + 1];
      ccx += (outer[j * 2] + outer[i * 2]) * f;
      ccz += (outer[j * 2 + 1] + outer[i * 2 + 1]) * f;
    }
    ccx /= 3 * S;
    ccz /= 3 * S;
    const seedA = Math.round((ccx / K) * 65536);
    const seedB = Math.round((ccz / K) * 65536);
    const r1 = hash2(seedA, seedB);
    const r2 = hash2(seedB + 17, seedA - 5);
    const r3 = hash2(seedA * 3 + 1, seedB * 7 + 2);

    // ground under the footprint
    // Exact extremes of the drawn (piecewise linear) ground over the footprint: they sit at
    // a footprint vertex, a mesh node inside it, or where an edge crosses a mesh line.
    let gmin = Infinity;
    let gmax = -Infinity;
    const sample = (x, z) => {
      const h = surfM(x, z);
      if (h < gmin) gmin = h;
      if (h > gmax) gmax = h;
    };
    for (let i = 0; i < n; i++) {
      const j = (i + 1) % n;
      const x0 = outer[i * 2];
      const z0 = outer[i * 2 + 1];
      sample(x0, z0);
      const x1 = outer[j * 2];
      const z1 = outer[j * 2 + 1];
      for (const t of gridCrossings(x0 / K, z0 / K, x1 / K, z1 / K)) sample(x0 + (x1 - x0) * t, z0 + (z1 - z0) * t);
    }
    sample(ccx, ccz);
    {
      let fx0 = Infinity;
      let fx1 = -Infinity;
      let fz0 = Infinity;
      let fz1 = -Infinity;
      for (let i = 0; i < n; i++) {
        fx0 = Math.min(fx0, outer[i * 2]);
        fx1 = Math.max(fx1, outer[i * 2]);
        fz0 = Math.min(fz0, outer[i * 2 + 1]);
        fz1 = Math.max(fz1, outer[i * 2 + 1]);
      }
      const cell = K / GRID;
      const i0 = Math.max(0, Math.ceil(fx0 / cell));
      const i1 = Math.min(GRID, Math.floor(fx1 / cell));
      const j0 = Math.max(0, Math.ceil(fz0 / cell));
      const j1 = Math.min(GRID, Math.floor(fz1 / cell));
      for (let j = j0; j <= j1; j++) {
        for (let i = i0; i <= i1; i++) {
          if (pip(outer, n, i * cell, j * cell)) sample(i * cell, j * cell);
        }
      }
    }

    let rawH = typeof props.render_height === "number" ? props.render_height : 6;
    if (!(rawH > 0)) rawH = 6;
    // Window lighting: building class (from landuse and height here, refined by
    // the POI pass below) and a stable propensity r1, packed into one attribute.
    // occupancy.js turns them into lit windows by local time.
    const lu0 = luName(ccx / K, ccz / K);
    let cls0 = classFromContext(lu0, rawH, r2);
    if (cls0 === CLASS.INDUSTRIAL && r2 > 0.88) cls0 = CLASS.INDUSTRIAL24;
    buildings.curLit = packLit(cls0, r1);
    const vStart = buildings.n;
    const rawMin = typeof props.render_min_height === "number" ? props.render_min_height : 0;
    const hFinal = Math.max(MIN_BUILDING_M, rawH * HEIGHT_EXAGGERATION);
    // Parts with a min height would float; draw them as full columns instead.
    // Foundation: the walls reach down to 1 m under the lowest ground, and the roof is
    // hFinal above the HIGHEST ground, so a slope never buries the uphill side.
    // (relief is capped so a huge footprint on a cliff does not become a skyscraper.)
    const base = gmin - 1;
    const top = Math.min(gmax, gmin + MAX_PLINTH_M) + hFinal;
    if (top <= base + 0.5) return;

    // colours
    const custom = parseColour(props.colour);
    const glass = rawH >= 30 && r1 < 0.35;
    let wall;
    if (glass) wall = GLASS[(r2 * GLASS.length) | 0];
    else if (rawH >= 30 && r1 < 0.65) wall = CONCRETE[(r2 * CONCRETE.length) | 0];
    else wall = custom ? mix(custom, WALLS[(r2 * WALLS.length) | 0], 0.25) : WALLS[(r2 * WALLS.length) | 0];
    wall = mul(wall, 0.97 + r3 * 0.06);
    const wallLow = mul(wall, 0.84);
    let roofCol = ROOFS[(r3 * ROOFS.length) | 0];
    if (props.roof_colour) roofCol = parseColour(props.roof_colour) || roofCol;

    // roof shape
    const ob = n <= 24 ? obb(outer, n) : null;
    const rect = ob ? S / Math.max(1, ob.area) : 0;
    const small = detail && rawH <= 12 && S < 900;
    let shape = "flat";
    if (small && ob && Math.min(ob.a, ob.b) >= 1.6) {
      if (n <= 8 && rect >= 0.85) shape = r1 < 0.34 ? "gable" : "hip";
      else if (n <= 10 && rect >= 0.55 && S < 400) shape = "pyramid";
    }

    let topMax = top;
    const wallEnd = (ex0, ez0, ex1, ez1) =>
      (ex0 <= 0 && ex1 <= 0) || (ex0 >= K && ex1 >= K) || (ez0 <= 0 && ez1 <= 0) || (ez0 >= K && ez1 >= K);

    const parapet = detail && shape === "flat" && hFinal > 12 && ob && Math.min(ob.a, ob.b) > 3.2 && rings.length === 1;
    const wallTop = parapet ? top + 0.7 : top;
    const baseGlass = glass;
    void baseGlass;

    // walls (outward = (ez, -ex)/len for every ring after normalising winding)
    for (const ring of rings) {
      const rn = ring.length / 2;
      let u = 0;
      for (let i = 0; i < rn; i++) {
        const j = (i + 1) % rn;
        const x0 = ring[i * 2];
        const z0 = ring[i * 2 + 1];
        const x1 = ring[j * 2];
        const z1 = ring[j * 2 + 1];
        const ex = x1 - x0;
        const ez = z1 - z0;
        const l = Math.hypot(ex, ez);
        if (l < 0.05) continue;
        if (!wallEnd(x0, z0, x1, z1)) {
          buildings.wall(x0, z0, x1, z1, base, wallTop, ez / l, -ex / l, wallLow, wall, u, u + l, base - gmin, wallTop - gmin);
        }
        u += l;
      }
    }

    // roof
    if (shape === "flat") {
      const flat = [];
      const holes = [];
      for (let ri = 0; ri < rings.length; ri++) {
        if (ri > 0) holes.push(flat.length / 2);
        const r = rings[ri];
        for (let i = 0; i < r.length; i++) flat.push(r[i]);
      }
      const idx = earcut(flat, holes, 2);
      const rc = r1 < 0.4 ? ROOFS[(r2 * ROOFS.length) | 0] : hFinal > 20 ? FLAT_ROOF : FLAT_ROOF_LOW;
      const rcv = mul(rc, 0.96 + r3 * 0.08);
      for (let i = 0; i < idx.length; i += 3) {
        const a = idx[i] * 2;
        const b = idx[i + 1] * 2;
        const c = idx[i + 2] * 2;
        buildings.tri(flat[a], top, flat[a + 1], flat[b], top, flat[b + 1], flat[c], top, flat[c + 1], rcv[0], rcv[1], rcv[2]);
      }
      if (parapet) {
        // inner faces and cap of a 0.45 m parapet
        const ring = outer;
        const rn = n;
        const inset = new Float64Array(rn * 2);
        for (let i = 0; i < rn; i++) {
          const p = (i + rn - 1) % rn;
          const q = (i + 1) % rn;
          let d0x = ring[i * 2] - ring[p * 2];
          let d0z = ring[i * 2 + 1] - ring[p * 2 + 1];
          let d1x = ring[q * 2] - ring[i * 2];
          let d1z = ring[q * 2 + 1] - ring[i * 2 + 1];
          const l0 = Math.hypot(d0x, d0z) || 1;
          const l1 = Math.hypot(d1x, d1z) || 1;
          d0x /= l0;
          d0z /= l0;
          d1x /= l1;
          d1z /= l1;
          let mx = -d0z - d1z;
          let mz = d0x + d1x;
          const ml = Math.hypot(mx, mz) || 1;
          mx /= ml;
          mz /= ml;
          const dot = Math.max(0.5, mx * -d0z + mz * d0x);
          inset[i * 2] = ring[i * 2] + (mx * 0.45) / dot;
          inset[i * 2 + 1] = ring[i * 2 + 1] + (mz * 0.45) / dot;
        }
        const pt = top + 0.7;
        for (let i = 0; i < rn; i++) {
          const j = (i + 1) % rn;
          const x0 = ring[i * 2];
          const z0 = ring[i * 2 + 1];
          const x1 = ring[j * 2];
          const z1 = ring[j * 2 + 1];
          if (wallEnd(x0, z0, x1, z1)) continue;
          const ix0 = inset[i * 2];
          const iz0 = inset[i * 2 + 1];
          const ix1 = inset[j * 2];
          const iz1 = inset[j * 2 + 1];
          buildings.tri(x0, pt, z0, x1, pt, z1, ix1, pt, iz1, PARAPET[0], PARAPET[1], PARAPET[2]);
          buildings.tri(x0, pt, z0, ix1, pt, iz1, ix0, pt, iz0, PARAPET[0], PARAPET[1], PARAPET[2]);
          const l = Math.hypot(ix1 - ix0, iz1 - iz0);
          if (l > 0.05) {
            const ex = x1 - x0;
            const ez = z1 - z0;
            const el = Math.hypot(ex, ez) || 1;
            // inner face looks into the roof: opposite of outward (ez,-ex)
            buildings.wall(ix0, iz0, ix1, iz1, top, pt, -ez / el, ex / el, wallLow, wall, 0, 0, -1000, -1000);
          }
        }
        topMax = pt;
      }
      // rooftop box
      if (detail && S > 140 && hFinal > 10 && ob && r2 < 0.55) {
        const hx = 1.2 + r1 * 1.3;
        const hz = 1 + r3 * 1.1;
        const ox = (r2 * 2 - 0.5) * (ob.a * 0.45);
        const oz = (r1 - 0.5) * (ob.b * 0.5);
        const bxm = ob.cx + ob.ux * ox - ob.uz * oz;
        const bzm = ob.cz + ob.uz * ox + ob.ux * oz;
        const corners = [
          [bxm - ob.ux * hx + ob.uz * hz, bzm - ob.uz * hx - ob.ux * hz],
          [bxm + ob.ux * hx + ob.uz * hz, bzm + ob.uz * hx - ob.ux * hz],
          [bxm + ob.ux * hx - ob.uz * hz, bzm + ob.uz * hx + ob.ux * hz],
          [bxm - ob.ux * hx - ob.uz * hz, bzm - ob.uz * hx + ob.ux * hz],
        ];
        if (corners.every((c) => pip(outer, n, c[0], c[1]))) {
          const bh = 1.3 + r3 * 1.2;
          tallBox(bxm, bzm, ob.ux, ob.uz, hx, hz, top, top + bh, ROOF_BOX, 0);
          topMax = Math.max(topMax, top + bh);
        }
      }
    } else if (shape === "pyramid") {
      const hgt = Math.min(4.2, Math.max(1.4, Math.min(ob.a, ob.b) * 0.7));
      const ax = ob.cx;
      const az = ob.cz;
      const ay = top + hgt;
      for (let i = 0; i < n; i++) {
        const j = (i + 1) % n;
        buildings.tri(outer[i * 2], top, outer[i * 2 + 1], outer[j * 2], top, outer[j * 2 + 1], ax, ay, az, roofCol[0], roofCol[1], roofCol[2]);
      }
      topMax = ay;
    } else {
      // gable or hip on the oriented box with a little overhang
      const { ux, uz } = ob;
      const a = ob.a + 0.4;
      const b = ob.b + 0.4;
      const hgt = Math.min(5, b * 0.62);
      const wx = -uz;
      const wz = ux;
      const P = (t, s) => [ob.cx + ux * t + wx * s, ob.cz + uz * t + wz * s];
      const c00 = P(-a, -b);
      const c10 = P(a, -b);
      const c11 = P(a, b);
      const c01 = P(-a, b);
      const eave = top - 0.05;
      const ry = eave + hgt;
      const shade = mul(roofCol, 0.9);
      if (shape === "gable") {
        const r0 = P(-a, 0);
        const r1p = P(a, 0);
        buildings.tri(c00[0], eave, c00[1], c10[0], eave, c10[1], r1p[0], ry, r1p[1], roofCol[0], roofCol[1], roofCol[2]);
        buildings.tri(c00[0], eave, c00[1], r1p[0], ry, r1p[1], r0[0], ry, r0[1], roofCol[0], roofCol[1], roofCol[2]);
        buildings.tri(c01[0], eave, c01[1], c11[0], eave, c11[1], r1p[0], ry, r1p[1], shade[0], shade[1], shade[2]);
        buildings.tri(c01[0], eave, c01[1], r1p[0], ry, r1p[1], r0[0], ry, r0[1], shade[0], shade[1], shade[2]);
        // gable ends in wall colour
        buildings.tri(c00[0], eave, c00[1], c01[0], eave, c01[1], r0[0], ry, r0[1], wall[0], wall[1], wall[2], -ux, 0, -uz);
        buildings.tri(c10[0], eave, c10[1], c11[0], eave, c11[1], r1p[0], ry, r1p[1], wall[0], wall[1], wall[2], ux, 0, uz);
      } else {
        const rl = Math.max(0, a - b);
        const rA = P(-rl, 0);
        const rB = P(rl, 0);
        buildings.tri(c00[0], eave, c00[1], c10[0], eave, c10[1], rB[0], ry, rB[1], roofCol[0], roofCol[1], roofCol[2]);
        buildings.tri(c00[0], eave, c00[1], rB[0], ry, rB[1], rA[0], ry, rA[1], roofCol[0], roofCol[1], roofCol[2]);
        buildings.tri(c01[0], eave, c01[1], c11[0], eave, c11[1], rB[0], ry, rB[1], shade[0], shade[1], shade[2]);
        buildings.tri(c01[0], eave, c01[1], rB[0], ry, rB[1], rA[0], ry, rA[1], shade[0], shade[1], shade[2]);
        const endA = mul(roofCol, 0.8);
        buildings.tri(c00[0], eave, c00[1], c01[0], eave, c01[1], rA[0], ry, rA[1], endA[0], endA[1], endA[2]);
        const endB = mul(roofCol, 1.05);
        buildings.tri(c10[0], eave, c10[1], c11[0], eave, c11[1], rB[0], ry, rB[1], endB[0], endB[1], endB[2]);
      }
      topMax = ry;
    }

    // occupancy for trees
    fillRings(occ, OCCN, OCCN, poly, 1);

    // plot
    const edgeless = !straddles;
    const cxu = ccx / K;
    const czu = ccz / K;
    if (edgeless && cxu >= 0 && cxu < 1 && czu >= 0 && czu < 1 && area >= 15) {
      // ground statistics with the fine heightmap
      let hmin = Infinity;
      let hmax = -Infinity;
      const hs = (x, z) => {
        const h = hAt(x / K, z / K);
        if (h < hmin) hmin = h;
        if (h > hmax) hmax = h;
      };
      for (let i = 0; i < n; i++) hs(outer[i * 2], outer[i * 2 + 1]);
      hs(ccx, ccz);
      const ex = (bx1 - bx0) * K;
      const ez = (bz1 - bz0) * K;
      if (ex * ez < 40000) {
        for (let a = 1; a < 4; a++) {
          for (let b = 1; b < 4; b++) {
            const x = bx0 * K + (ex * a) / 4;
            const z = bz0 * K + (ez * b) / 4;
            if (pip(outer, n, x, z)) hs(x, z);
          }
        }
      }
      const diameter = Math.hypot(ex, ez);
      const slope = slopeDeg(hmin, hmax, diameter);
      const inWater = waterMask[(Math.min(MASKN - 1, (czu * MASKN) | 0)) * MASKN + Math.min(MASKN - 1, (cxu * MASKN) | 0)] === 1;
      const off = plotRingLen / 2;
      const ringU = new Float32Array(n * 2);
      for (let i = 0; i < n * 2; i++) ringU[i] = outer[i] / K;
      plotRingParts.push(ringU);
      plotRingLen += ringU.length;
      const lon = chunkLon(cx, cxu);
      const lat = chunkLat(cy, czu);
      plotLit.push({ v0: vStart, v1: buildings.n, r1, r2, lu: lu0 });
      plots.push({
        id: plotId(lon, lat),
        off,
        len: n,
        area_m2: Math.round(area),
        height_m: Math.round(hFinal * 10) / 10,
        base_m: Math.round(gmin * 10) / 10,
        top_m: Math.round(topMax * 10) / 10,
        slope_deg: Math.round(slope * 10) / 10,
        buildable: isBuildable(slope, inWater),
        shape: rawH <= 9 ? "house" : rawH <= 25 ? "block" : "tower",
        kind: "residential", // set by the POI pass below
        category: "",
        rank: 99,
        businesses: [],
        lon,
        lat,
        cx: cxu,
        cz: czu,
        bbox: [bx0, bz0, bx1, bz1],
      });
    }
    featureCount++;
  }

  for (const f of layerOf("building")) {
    if (f.type !== 3 || f.props.hide_3d) continue;
    for (const poly of f.geom) processBuilding(poly, f.props);
  }

  mark("buildings");
  // plot names and house numbers (points inside footprints)
  if (plots.length) {
    const BK = 16;
    const bucket = Array.from({ length: BK * BK }, () => []);
    plots.forEach((p, pi) => {
      const [x0, z0, x1, z1] = p.bbox;
      for (let j = Math.max(0, Math.floor(z0 * BK)); j <= Math.min(BK - 1, Math.floor(z1 * BK)); j++) {
        for (let i = Math.max(0, Math.floor(x0 * BK)); i <= Math.min(BK - 1, Math.floor(x1 * BK)); i++) bucket[j * BK + i].push(pi);
      }
    });
    const packed = new Float32Array(plotRingLen);
    {
      let o = 0;
      for (const part of plotRingParts) {
        packed.set(part, o);
        o += part.length;
      }
    }
    const findPlot = (x, z) => {
      if (x < 0 || x >= 1 || z < 0 || z >= 1) return -1;
      for (const pi of bucket[Math.floor(z * BK) * BK + Math.floor(x * BK)]) {
        const p = plots[pi];
        const [x0, z0, x1, z1] = p.bbox;
        if (x < x0 || x > x1 || z < z0 || z > z1) continue;
        if (pip(packed.subarray(p.off * 2, (p.off + p.len) * 2), p.len, x, z)) return pi;
      }
      return -1;
    };
    for (const f of layerOf("housenumber")) {
      if (f.type !== 1 || !f.props.housenumber) continue;
      const g = f.geom[0];
      for (let i = 0; i < g.length; i += 2) {
        const pi = findPlot(g[i], g[i + 1]);
        if (pi >= 0 && !plots[pi].housenumber) plots[pi].housenumber = String(f.props.housenumber);
      }
    }
    for (const f of layerOf("poi")) {
      const nm = labelName(f.props);
      if (f.type !== 1 || !nm) continue;
      const g = f.geom[0];
      for (let i = 0; i < g.length; i += 2) {
        const pi = findPlot(g[i], g[i + 1]);
        if (pi >= 0 && !plots[pi].name) plots[pi].name = String(nm);
      }
    }
  }
  mark("plotnames");

  // ---- businesses: POI points -> footprints, then kind / category ----------
  const poiStats = { total: 0, business: 0, matched: 0, near: 0, unmatched: 0, perCat: {}, ms: 0 };
  let awningCount = 0;
  if (plots.length) {
    const tP = performance.now();
    const packed = new Float32Array(plotRingLen);
    {
      let o = 0;
      for (const part of plotRingParts) {
        packed.set(part, o);
        o += part.length;
      }
    }
    // uniform grid over the footprint boxes, inflated by the snap radius
    const GB = 64;
    const margin = MATCH_RADIUS_M / K;
    const cells = new Array(GB * GB);
    plots.forEach((p, pi) => {
      const [x0, z0, x1, z1] = p.bbox;
      const i0 = Math.max(0, Math.floor((x0 - margin) * GB));
      const i1 = Math.min(GB - 1, Math.floor((x1 + margin) * GB));
      const j0 = Math.max(0, Math.floor((z0 - margin) * GB));
      const j1 = Math.min(GB - 1, Math.floor((z1 + margin) * GB));
      for (let j = j0; j <= j1; j++) {
        for (let i = i0; i <= i1; i++) {
          const c = j * GB + i;
          if (cells[c]) cells[c].push(pi);
          else cells[c] = [pi];
        }
      }
    });
    const edgeDistM = (ring, n, x, z) => {
      let best = Infinity;
      for (let i = 0, j = n - 1; i < n; j = i++) {
        const ax = ring[j * 2] * K;
        const az = ring[j * 2 + 1] * K;
        const ex = ring[i * 2] * K - ax;
        const ez = ring[i * 2 + 1] * K - az;
        const l2 = ex * ex + ez * ez;
        let t = l2 > 0 ? ((x * K - ax) * ex + (z * K - az) * ez) / l2 : 0;
        t = t < 0 ? 0 : t > 1 ? 1 : t;
        const d = Math.hypot(x * K - ax - ex * t, z * K - az - ez * t);
        if (d < best) best = d;
      }
      return best;
    };
    const matchPoint = (x, z) => {
      const cand = cells[Math.floor(z * GB) * GB + Math.floor(x * GB)];
      if (!cand) return null;
      for (const pi of cand) {
        const [x0, z0, x1, z1] = plots[pi].bbox;
        if (x < x0 || x > x1 || z < z0 || z > z1) continue;
        const p = plots[pi];
        if (pip(packed.subarray(p.off * 2, (p.off + p.len) * 2), p.len, x, z)) return { pi, near: false };
      }
      let bestD = MATCH_RADIUS_M;
      let bestPi = -1;
      for (const pi of cand) {
        const p = plots[pi];
        const [x0, z0, x1, z1] = p.bbox;
        if (x < x0 - margin || x > x1 + margin || z < z0 - margin || z > z1 + margin) continue;
        const d = edgeDistM(packed.subarray(p.off * 2, (p.off + p.len) * 2), p.len, x, z);
        if (d <= bestD) {
          bestD = d;
          bestPi = pi;
        }
      }
      return bestPi >= 0 ? { pi: bestPi, near: true } : null;
    };
    const found = new Array(plots.length);
    for (const f of layerOf("poi")) {
      if (f.type !== 1) continue;
      poiStats.total++;
      const cat = classifyPoi(f.props.class, f.props.subclass);
      if (!cat) continue;
      const g = f.geom[0];
      const x = g[0];
      const z = g[1];
      if (x < 0 || x >= 1 || z < 0 || z >= 1) continue;
      poiStats.business++;
      const m = matchPoint(x, z);
      if (!m) {
        poiStats.unmatched++;
        continue;
      }
      if (m.near) poiStats.near++;
      else poiStats.matched++;
      const nm = labelName(f.props);
      (found[m.pi] || (found[m.pi] = [])).push({
        cat, cls: String(f.props.class), sub: String(f.props.subclass || ""), name: String(nm),
        rank: typeof f.props.rank === "number" ? f.props.rank : 50,
      });
    }
    const luOf = (p) => {
      const c = mask[Math.min(MASKN - 1, (p.cz * MASKN) | 0) * MASKN + Math.min(MASKN - 1, (p.cx * MASKN) | 0)];
      return c === C.RES ? "residential" : c === C.COM ? "commercial" : c === C.IND ? "industrial" : c === C.INST ? "institution" : "";
    };
    plots.forEach((p, pi) => {
      let list = found[pi] || [];
      if (list.length > 1) {
        // most important first, named before unnamed; drop exact repeats
        list.sort((a, b) => a.rank - b.rank || (b.name ? 1 : 0) - (a.name ? 1 : 0));
        const seen = new Set();
        list = list.filter((b) => {
          const k = `${b.cat}|${b.name}`;
          if (b.name && seen.has(k)) return false;
          seen.add(k);
          return true;
        });
      }
      const res = classifyPlot(list, { landuse: luOf(p), heightM: p.height_m / HEIGHT_EXAGGERATION, areaM2: p.area_m2 });
      p.kind = res.kind;
      p.category = res.category;
      // refine the window class now the plot's businesses are known
      const pl = plotLit[pi];
      if (pl && buildings.lit) {
        const cls = classFromPlot(p, pl.lu, p.height_m / HEIGHT_EXAGGERATION, pl.r2);
        buildings.lit.fill(packLit(cls, pl.r1), pl.v0, pl.v1);
      }
      if (list.length) {
        const prim = list.find((b) => b.cat === res.category) || list[0];
        p.rank = prim.rank;
        // primary first in the list
        const ordered = [prim, ...list.filter((b) => b !== prim)].slice(0, MAX_BUSINESSES);
        p.businesses = ordered.map((b) => ({ cat: b.cat, cls: b.cls, sub: b.sub, name: b.name }));
        for (const b of p.businesses) poiStats.perCat[b.cat] = (poiStats.perCat[b.cat] || 0) + 1;
        const named = ordered.find((b) => b.name);
        if (named) p.name = prim.name || named.name;
      }
    });
    poiStats.ms = Math.round((performance.now() - tP) * 10) / 10;

    // ---- storefront awnings on shop buildings (part of the building mesh) ----
    if (detail) {
      const AWN_CREAM = [255, 246, 224];
      const occAt = (x, z) => {
        const i = Math.floor((x / K) * OCCN);
        const j = Math.floor((z / K) * OCCN);
        return i < 0 || j < 0 || i >= OCCN || j >= OCCN ? 0 : occ[j * OCCN + i];
      };
      for (const p of plots) {
        if (p.kind === "civic" || !p.category || isCivicCat(p.category)) continue;
        const base = CATEGORIES[p.category];
        if (!base) continue;
        const col = hex(colourOf(p.category));
        const ring = packed.subarray(p.off * 2, (p.off + p.len) * 2);
        const n = p.len;
        const ringM = new Float64Array(n * 2);
        for (let i = 0; i < n * 2; i++) ringM[i] = ring[i] * K;
        const edges = [];
        for (let i = 0, j = n - 1; i < n; j = i++) {
          const ax = ringM[j * 2];
          const az = ringM[j * 2 + 1];
          const bx = ringM[i * 2];
          const bz = ringM[i * 2 + 1];
          const ex = bx - ax;
          const ez = bz - az;
          const L = Math.hypot(ex, ez);
          if (L < 3) continue;
          let nx = ez / L;
          let nz = -ex / L;
          const mx = (ax + bx) / 2;
          const mz = (az + bz) / 2;
          if (pip(ringM, n, mx + nx * 0.4, mz + nz * 0.4)) {
            nx = -nx;
            nz = -nz;
          }
          if (occAt(mx + nx * 2.5, mz + nz * 2.5) === 1) continue; // faces a neighbour
          const road = occAt(mx + nx * 5, mz + nz * 5) === 2 || occAt(mx + nx * 3, mz + nz * 3) === 2;
          edges.push({ ax, az, bx, bz, nx, nz, L, mx, mz, score: L * (road ? 2 : 1) });
        }
        edges.sort((a, b) => b.score - a.score);
        for (const e of edges.slice(0, 1)) {
          const gy = surfM(e.mx, e.mz);
          const y0 = gy + 2.3;
          if (y0 + 1 > p.top_m) continue;
          const nseg = e.L < 4 ? 1 : Math.min(5, Math.round(e.L / 2.2));
          const D = 0.9;
          for (let s = 0; s < nseg; s++) {
            const t0 = s / nseg;
            const t1 = (s + 1) / nseg;
            const x0 = e.ax + (e.bx - e.ax) * t0;
            const z0 = e.az + (e.bz - e.az) * t0;
            const x1 = e.ax + (e.bx - e.ax) * t1;
            const z1 = e.az + (e.bz - e.az) * t1;
            const c = s % 2 === 0 ? col : AWN_CREAM;
            buildings.wall(x0 + e.nx * D, z0 + e.nz * D, x1 + e.nx * D, z1 + e.nz * D, y0, y0 + 0.5, e.nx, e.nz, c, c, 0, 0, -1000, -1000);
            const top = [c[0] * 1.06, c[1] * 1.06, c[2] * 1.06];
            const qa = [x0, y0 + 1.0, z0];
            const qb = [x1, y0 + 1.0, z1];
            const qc = [x1 + e.nx * D, y0 + 0.5, z1 + e.nz * D];
            const qd = [x0 + e.nx * D, y0 + 0.5, z0 + e.nz * D];
            buildings.tri(qa[0], qa[1], qa[2], qb[0], qb[1], qb[2], qc[0], qc[1], qc[2], top[0], top[1], top[2], e.nx * 0.5, 1, e.nz * 0.5);
            buildings.tri(qa[0], qa[1], qa[2], qc[0], qc[1], qc[2], qd[0], qd[1], qd[2], top[0], top[1], top[2], e.nx * 0.5, 1, e.nz * 0.5);
            awningCount += 4;
          }
        }
      }
    }
  }
  mark("businesses");

  // ---- named streets (labels + plot addresses) --------------------------
  const labels = [];
  const streetSegs = [];
  {
    const best = new Map();
    for (const f of layerOf("transportation_name")) {
      const nm = labelName(f.props);
      if (!nm || f.type !== 2) continue;
      if (f.props.class === "rail" || f.props.class === "transit") continue;
      for (const line of f.geom) {
        const n = line.length / 2;
        let len = 0;
        for (let i = 1; i < n; i++) len += Math.hypot((line[i * 2] - line[i * 2 - 2]) * K, (line[i * 2 + 1] - line[i * 2 - 1]) * K);
        if (f.props.class !== "path" && f.props.class !== "service") {
          for (let i = 1; i < n; i++) streetSegs.push([line[i * 2 - 2], line[i * 2 - 1], line[i * 2], line[i * 2 + 1], nm]);
        }
        const cur = best.get(nm);
        if (!cur || len > cur.len) best.set(nm, { line, len, cls: f.props.class });
      }
    }
    const rankOf = { motorway: 1, trunk: 1, primary: 2, secondary: 3, tertiary: 4, minor: 5, service: 6, path: 7, track: 7 };
    for (const [nm, b] of best) {
      if (b.len < 40 || b.cls === "path" || b.cls === "track") continue;
      const n = b.line.length / 2;
      let acc = 0;
      let px = b.line[0];
      let pz = b.line[1];
      let mx = px;
      let mz = pz;
      for (let i = 1; i < n; i++) {
        const x = b.line[i * 2];
        const z = b.line[i * 2 + 1];
        const d = Math.hypot((x - px) * K, (z - pz) * K);
        if (acc + d >= b.len / 2) {
          const t = (b.len / 2 - acc) / (d || 1);
          mx = px + (x - px) * t;
          mz = pz + (z - pz) * t;
          break;
        }
        acc += d;
        px = x;
        pz = z;
      }
      if (mx < 0.02 || mx > 0.98 || mz < 0.02 || mz > 0.98) continue;
      labels.push({ text: nm, kind: "street", x: mx, y: surf(mx, mz) + 2, z: mz, rank: rankOf[b.cls] || 6 });
    }
    // addresses: nearest named street within 60 m (segments bucketed by cell)
    if (plots.some((p) => p.housenumber)) {
      const SB = 16;
      const grid = Array.from({ length: SB * SB }, () => null);
      const pad = 60 / K;
      for (let si = 0; si < streetSegs.length; si++) {
        const sg = streetSegs[si];
        const i0 = Math.max(0, Math.floor((Math.min(sg[0], sg[2]) - pad) * SB));
        const i1 = Math.min(SB - 1, Math.floor((Math.max(sg[0], sg[2]) + pad) * SB));
        const j0 = Math.max(0, Math.floor((Math.min(sg[1], sg[3]) - pad) * SB));
        const j1 = Math.min(SB - 1, Math.floor((Math.max(sg[1], sg[3]) + pad) * SB));
        for (let j = j0; j <= j1; j++) {
          for (let i = i0; i <= i1; i++) (grid[j * SB + i] ||= []).push(si);
        }
      }
      for (const p of plots) {
        if (!p.housenumber) continue;
        const cell = grid[Math.min(SB - 1, Math.floor(p.cz * SB)) * SB + Math.min(SB - 1, Math.floor(p.cx * SB))];
        if (!cell) continue;
        const px = p.cx * K;
        const pz = p.cz * K;
        let bestD = 60 * 60;
        let bestN = "";
        for (const si of cell) {
          const s = streetSegs[si];
          const ax = s[0] * K;
          const az = s[1] * K;
          const dx = s[2] * K - ax;
          const dz = s[3] * K - az;
          const l2 = dx * dx + dz * dz || 1;
          let t = ((px - ax) * dx + (pz - az) * dz) / l2;
          t = t < 0 ? 0 : t > 1 ? 1 : t;
          const qx = ax + dx * t - px;
          const qz = az + dz * t - pz;
          const d = qx * qx + qz * qz;
          if (d < bestD) {
            bestD = d;
            bestN = s[4];
          }
        }
        if (bestN) p.street = bestN;
      }
    }
  }
  const PLACE_RANK = { continent: 0, country: 0, state: 1, city: 1, town: 2, village: 3, suburb: 3, quarter: 4, neighbourhood: 4, island: 3, hamlet: 4, borough: 4, isolated_dwelling: 4 };
  for (const f of layerOf("place")) {
    const nm = labelName(f.props);
    if (!nm || f.type !== 1) continue;
    const r = PLACE_RANK[f.props.class];
    const imp = placeImportance(f.props);
    if (r === undefined || !imp) continue;
    const g = f.geom[0];
    const x = g[0];
    const z = g[1];
    if (x < 0 || x >= 1 || z < 0 || z >= 1) continue;
    labels.push({ text: nm, kind: "place", cls: f.props.class, cap: f.props.capital === 2 ? 2 : f.props.capital ? 1 : 0, imp, x, y: surf(x, z) + 6, z, rank: r });
  }
  for (const f of layerOf("water_name")) {
    const nm = labelName(f.props);
    if (!nm || f.type !== 1 || !WATER_LABEL_CLASSES.has(f.props.class)) continue;
    const g = f.geom[0];
    if (g[0] < 0 || g[0] >= 1 || g[1] < 0 || g[1] >= 1) continue;
    labels.push({ text: nm, kind: "place", cls: "water", cap: 0, imp: 2.5, x: g[0], y: (waters[0]?.L ?? 0) + 3, z: g[1], rank: 3 });
  }
  const stationPts = [];
  for (const f of layerOf("poi")) {
    const p = f.props;
    if (f.type !== 1 || p.class !== "railway" || (p.subclass !== "station" && p.subclass !== "halt")) continue;
    const g = f.geom[0];
    if (g && g[0] >= 0 && g[0] < 1 && g[1] >= 0 && g[1] < 1) stationPts.push(g[0], g[1]);
  }
  {
    const pois = [];
    for (const f of layerOf("poi")) {
      const nm = labelName(f.props);
      if (!nm || f.type !== 1 || typeof f.props.rank !== "number") continue;
      const g = f.geom[0];
      if (g[0] < 0 || g[0] >= 1 || g[1] < 0 || g[1] >= 1) continue;
      pois.push({ nm, x: g[0], z: g[1], rank: f.props.rank });
    }
    pois.sort((a, b) => a.rank - b.rank);
    for (const p of pois.slice(0, 14)) labels.push({ text: p.nm, kind: "poi", x: p.x, y: surf(p.x, p.z) + 8, z: p.z, rank: 5 + p.rank / 20 });
  }

  mark("labels");
  // ---- boundaries -----------------------------------------------------
  const boundary = boundaryRibbons(layerOf("boundary"), new Set([2, 4, 6, 7, 8, 9, 10]), K, surf);

  mark("bounds");
  // ---- trees ----------------------------------------------------------
  const treeCand = [];
  if (detail) {
    const s0 = 10 / K; // base spacing in units
    const cells = Math.ceil(1 / s0);
    for (let j = 0; j < cells; j++) {
      for (let i = 0; i < cells; i++) {
        const x = (i + hash2(i, j * 7 + 1)) * s0;
        const z = (j + hash2(j, i * 13 + 5)) * s0;
        if (x >= 1 || z >= 1) continue;
        const code = mask[((z * MASKN) | 0) * MASKN + ((x * MASKN) | 0)];
        const sp = TREE_SPACING[code];
        if (!sp) continue;
        if (hash2(i * 31 + 7, j * 17 + 3) > (10 / sp) ** 2) continue;
        if (occ[((z * OCCN) | 0) * OCCN + ((x * OCCN) | 0)]) continue;
        const rr = hash2(i + 91, j + 53);
        let variant = 0;
        let scale = 1.0 + rr * 0.6;
        if (code === C.WOOD) variant = rr < 0.5 ? 1 : 0;
        else if (code === C.PARK || code === C.CEM) variant = rr < 0.15 ? 2 : rr < 0.25 ? 1 : 0;
        else variant = rr < 0.12 ? 2 : 0;
        treeCand.push(x, z, variant, scale);
      }
    }
    // street trees
    for (const ln of treeLines) {
      let acc = 0;
      let next = 8;
      let side = 1;
      for (let i = 1; i < ln.n; i++) {
        const dx = ln.X[i] - ln.X[i - 1];
        const dz = ln.Z[i] - ln.Z[i - 1];
        const l = Math.hypot(dx, dz);
        if (l < 0.05) continue;
        acc += l;
        while (acc >= next) {
          next += 11;
          const t = 1 - (acc - (next - 11)) / l;
          const px = ln.X[i - 1] + dx * t;
          const pz = ln.Z[i - 1] + dz * t;
          const off = ln.spec.hw + 2.6;
          const x = (px + (-dz / l) * off * side) / K;
          const z = (pz + (dx / l) * off * side) / K;
          side = -side;
          if (x < 0 || x >= 1 || z < 0 || z >= 1) continue;
          if (hash2(Math.round(px * 3), Math.round(pz * 3)) > 0.88) continue;
          if (occ[((z * OCCN) | 0) * OCCN + ((x * OCCN) | 0)]) continue;
          if (mask[((z * MASKN) | 0) * MASKN + ((x * MASKN) | 0)] === C.WATER) continue;
          treeCand.push(x, z, 0, 0.95 + hash2(Math.round(px), Math.round(pz)) * 0.4);
        }
      }
    }
  }
  let nTrees = treeCand.length / 4;
  const keep = nTrees > MAX_TREES ? MAX_TREES / nTrees : 1;
  const trees = [];
  for (let i = 0; i < nTrees; i++) {
    if (keep < 1 && hash2(i, 99) > keep) continue;
    const x = treeCand[i * 4];
    const z = treeCand[i * 4 + 1];
    trees.push(x, surf(x, z), z, treeCand[i * 4 + 3], treeCand[i * 4 + 2]);
  }
  nTrees = trees.length / 5;

  mark("trees");
  // ---- pack -----------------------------------------------------------
  const layers = {
    ground: ground.finish("ground"),
    water: water.finish("water"),
    roads: roads.finish("roads"),
    markings: markings.finish("markings"),
    sidewalks: sidewalks.finish("sidewalks"),
    buildings: buildings.finish("buildings"),
  };
  const plotRings = new Float32Array(plotRingLen);
  {
    let o = 0;
    for (const part of plotRingParts) {
      plotRings.set(part, o);
      o += part.length;
    }
  }
  const roadLines = lines.map((ln) => {
    const pts = new Float32Array(ln.n * 3);
    for (let i = 0; i < ln.n; i++) {
      pts[i * 3] = ln.X[i] / K;
      pts[i * 3 + 1] = ln.Y[i];
      pts[i * 3 + 2] = ln.Z[i] / K;
    }
    // sub/bridge/hw/ramp: the crowd decides who may use a line (see layers/logic.js roadRule).
    return { cls: ln.name || "", sub: ln.sub || "", bridge: !!ln.bridge, ramp: !!ln.ramp, hw: ln.spec.hw, pts };
  });
  let bytes = plotRings.byteLength;
  for (const l of Object.values(layers)) for (const arr of Object.values(l)) bytes += arr.byteLength;
  for (const r of roadLines) bytes += r.pts.byteLength;
  const treeArr = Float32Array.from(trees);
  bytes += treeArr.byteLength;
  for (const a of Object.values(boundary)) bytes += a.byteLength;

  return {
    layers,
    trees: treeArr,
    plots,
    plotRings,
    labels,
    ribbons: { boundary },
    roads: roadLines,
    wr: waterRaster, // WATER_RN^2 water cells, row-major, 1 = water (crowd: nobody over water)
    stations: stationPts, // x,z tile units of railway=station/halt POIs (crowd: trains stop there)
    gh: GH, // (GROUND_GRID+1)^2 ground node heights in metres, row-major: see groundY()
    stats: {
      ms: Math.round((performance.now() - t0) * 10) / 10,
      parts: marks,
      bytes,
      features: featureCount,
      buildings: featureCount,
      trees: nTrees,
      poi: poiStats,
      awningTris: awningCount,
      triangles: Object.values(layers).reduce((s, l) => s + l.position.length / 9, 0),
    },
    K,
  };
}

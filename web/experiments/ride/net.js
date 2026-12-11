// Ride experiment: road network of the loaded chunks (global z14 tile coordinates),
// crowd-itinerary access, and the kinematic car. No rendering here.
//
// Coordinates: "tile" coordinates are z14 tile units, x east, y south (a chunk "14/X/Y"
// holds [X, X+1) x [Y, Y+1)); heights are metres above sea level. One tile unit is
// K metres (K = 40075016.686 * cos(lat) / 2^14, about 1650 m at Budapest).

import { latFromMercatorY, tileXToLon } from "/js/coords.js";
import {
  CAR_PER_M,
  bucketRuns,
  buildRoadGraph,
  cellAgentCount,
  cellGrid,
  createRoadBook,
  crowdBudget,
  dryRuns,
  ingestRoads,
  itineraryAt,
  itineraryFor,
  localParts,
  makeCarriageTest,
  roadHalfWidth,
  roadRule,
  roadUsable,
  routeLonLat,
  viewCellRange,
} from "/js/layers/logic.js";

const EQ = 40075016.686;
const N14 = 2 ** 14;
export const kAt = (lat) => (EQ * Math.cos((lat * Math.PI) / 180)) / N14;
export const lonOf = (tx) => tileXToLon(tx, 14);
export const latOf = (ty) => latFromMercatorY(ty / N14);

const CELL = 1 / 128; // spatial hash cell, about 13 m
const cellKey = (i, j) => i * 4194304 + j;

export function createNet() {
  const chunks = new Map(); // key -> rec
  let graphGen = -1;
  let G = null;
  const grid = new Map(); // cell -> segment[]
  const book = createRoadBook(); // own book, the crowd keeps its own

  function addSeg(rec, s) {
    rec.segs.push(s);
    const i0 = Math.floor(Math.min(s.ax, s.bx) / CELL);
    const i1 = Math.floor(Math.max(s.ax, s.bx) / CELL);
    const j0 = Math.floor(Math.min(s.ay, s.by) / CELL);
    const j1 = Math.floor(Math.max(s.ay, s.by) / CELL);
    for (let i = i0; i <= i1; i++) {
      for (let j = j0; j <= j1; j++) {
        const k = cellKey(i, j);
        let a = grid.get(k);
        if (!a) grid.set(k, (a = []));
        a.push(s);
        rec.cells.add(k);
      }
    }
  }

  function onChunk(key, info) {
    const ing = ingestRoads(book, key, info);
    const k = ing.cal.k;
    const water = info.water && info.water.n ? info.water : null;
    const waterAt = water ? (x, z) => water.at(x, z) : null;
    const heightAt = typeof info.heightAt === "function" ? info.heightAt : null;
    const carSegs = ing.segs.filter((r) => roadUsable(r.cls, "car", r.sub, r.ramp));
    const carRuns = dryRuns(carSegs, waterAt, k);
    const rec = {
      key, x: info.x, y: info.y, info, cal: ing.cal, k,
      carRuns, carCells: bucketRuns(carRuns, k), graph: null, itCache: new Map(),
      cells: new Set(), lines: null, segs: [],
      env: {
        groundAt: heightAt ? (x, z) => { const ll = ing.cal.unproject(x, z); return heightAt(ll.lon, ll.lat); } : null,
        waterAt,
        roadAt: makeCarriageTest(ing.segs.filter((r) => roadUsable(r.cls, "car", r.sub, r.ramp) && !roadRule(r.cls, r.sub).bike), k),
      },
    };
    chunks.set(key, rec);
    graphGen = -1;
    // Drivable centrelines for snapping (cars only; no rail, paths, footways).
    for (const road of info.roads || []) {
      if (!road || !road.pts) continue;
      const rule = roadRule(road.cls, road.sub, road.ramp);
      if (!rule.car || rule.rail) continue;
      const hw = Number.isFinite(road.hw) ? road.hw : roadHalfWidth(road.cls);
      const p = road.pts;
      for (let i = 0; i + 5 < p.length; i += 3) {
        addSeg(rec, {
          ax: info.x + p[i], ay: info.y + p[i + 2], ay0: p[i + 1],
          bx: info.x + p[i + 3], by: info.y + p[i + 5], by0: p[i + 4],
          hw, cls: road.cls, bridge: !!road.bridge,
        });
      }
    }
  }

  // segments do not point at their rec (memory); remove by chunk bounds
  function offChunkByBounds(key) {
    const rec = chunks.get(key);
    if (!rec) return;
    const x0 = rec.x, y0 = rec.y;
    for (const k of rec.cells) {
      const a = grid.get(k);
      if (!a) continue;
      const rest = a.filter((s) => !(s.ax >= x0 - 1e-9 && s.ax <= x0 + 1 + 1e-9 && s.ay >= y0 - 1e-9 && s.ay <= y0 + 1 + 1e-9));
      if (rest.length) grid.set(k, rest);
      else grid.delete(k);
    }
    chunks.delete(key);
    book.remove(key);
    graphGen = -1;
  }

  const chunkAt = (tx, ty) => chunks.get(`14/${Math.floor(tx)}/${Math.floor(ty)}`) || null;

  /** Ground metres exactly as the chunk mesh draws it, or null where no chunk is loaded. */
  function groundM(tx, ty) {
    const rec = chunkAt(tx, ty);
    if (!rec) return null;
    const v = rec.info.ground.y(tx - rec.x, ty - rec.y);
    return Number.isFinite(v) ? v : null;
  }

  /**
   * Nearest drivable centreline. d, lim are metres; `over` = d - hw (negative on the carriageway).
   * yHint (m) keeps the car on its own level at bridges/overpasses.
   */
  function nearestRoad(tx, ty, K, yHint = null, reach = 1) {
    const ci = Math.floor(tx / CELL);
    const cj = Math.floor(ty / CELL);
    let best = null;
    let bestOver = Infinity;
    for (let i = ci - reach; i <= ci + reach; i++) {
      for (let j = cj - reach; j <= cj + reach; j++) {
        const a = grid.get(cellKey(i, j));
        if (!a) continue;
        for (let n = 0; n < a.length; n++) {
          const s = a[n];
          const dx = s.bx - s.ax;
          const dy = s.by - s.ay;
          const l2 = dx * dx + dy * dy;
          let t = l2 > 0 ? ((tx - s.ax) * dx + (ty - s.ay) * dy) / l2 : 0;
          t = t < 0 ? 0 : t > 1 ? 1 : t;
          const px = s.ax + dx * t;
          const py = s.ay + dy * t;
          const y = s.ay0 + (s.by0 - s.ay0) * t;
          const d = Math.hypot(tx - px, ty - py) * K;
          let over = d - s.hw;
          if (yHint != null && Math.abs(y - yHint) > 4.5) over += 40; // another level
          if (over < bestOver) {
            bestOver = over;
            best = { s, t, px, py, y, d, over, hw: s.hw, cls: s.cls, bridge: s.bridge };
          }
        }
      }
    }
    return best;
  }


  // ---------- own router (planRoute left many loaded roads disconnected) ----------
  const SPEED = { motorway: 25, trunk: 20, primary: 14, secondary: 12, tertiary: 10, minor: 8, service: 5 };
  function buildGraph(K) {
    const nodes = []; // {x,y,m, edges:[{to,len,cost}]}
    const cellN = new Map();
    const R = 2.5 / K; // merge radius in tile units
    const find = (x, y, ym) => {
      const ci = Math.floor(x / R), cj = Math.floor(y / R);
      for (let i = ci - 1; i <= ci + 1; i++) for (let j = cj - 1; j <= cj + 1; j++) {
        const a = cellN.get(cellKey(i, j));
        if (!a) continue;
        for (const n of a) if (Math.hypot(n.x - x, n.y - y) <= R && Math.abs(n.m - ym) < 4) return n;
      }
      const n = { id: nodes.length, x, y, m: ym, edges: [] };
      nodes.push(n);
      const k = cellKey(ci, cj);
      const a = cellN.get(k);
      if (a) a.push(n); else cellN.set(k, [n]);
      return n;
    };
    for (const rec of chunks.values()) {
      for (const s of rec.segs) {
        const a = find(s.ax, s.ay, s.ay0);
        const b = find(s.bx, s.by, s.by0);
        if (a === b) continue;
        const len = Math.hypot(s.bx - s.ax, s.by - s.ay) * K;
        const cost = len / (SPEED[s.cls] || 8);
        a.edges.push({ to: b, len, cost });
        b.edges.push({ to: a, len, cost });
      }
    }
    return { nodes, K };
  }
  function nearestNode(g, x, y) {
    let best = null, bd = Infinity;
    const r = nearestRoad(x, y, g.K, null, 3);
    if (!r) return null;
    for (const n of g.nodes) {
      const d = Math.abs(n.x - r.px) + Math.abs(n.y - r.py);
      if (d < bd) { bd = d; best = n; }
    }
    return best;
  }
  /** Road route in tile space between two tile points, or null. */
  function route2(a, b, K) {
    if (graphGen !== chunks.size || !G || G.K !== K) { G = buildGraph(K); graphGen = chunks.size; }
    const s = nearestNode(G, a.x, a.y), t = nearestNode(G, b.x, b.y);
    if (!s || !t) return null;
    const dist = new Map([[s.id, 0]]), prev = new Map(), done = new Set();
    const open = [[0, s]];
    const h = (n) => (Math.hypot(n.x - t.x, n.y - t.y) * K) / 25;
    let guard = 0;
    while (open.length && guard++ < 400000) {
      // small binary heap on [f, node]
      let best = 0;
      for (let i = 1; i < open.length; i++) if (open[i][0] < open[best][0]) best = i;
      const [, n] = open.splice(best, 1)[0];
      if (done.has(n.id)) continue;
      done.add(n.id);
      if (n === t) break;
      for (const e of n.edges) {
        const nd = dist.get(n.id) + e.cost;
        if (nd < (dist.get(e.to.id) ?? Infinity)) {
          dist.set(e.to.id, nd);
          prev.set(e.to.id, n);
          open.push([nd + h(e.to), e.to]);
        }
      }
    }
    if (!done.has(t.id)) return null;
    const out = [];
    for (let n = t; n; n = prev.get(n.id)) out.push({ x: n.x, y: n.y });
    return out.reverse();
  }

  /** Road lines {pts:[{lon,lat}]} of the loaded chunks inside a lon/lat box. */
  function linesIn(box) {
    const out = [];
    for (const rec of chunks.values()) {
      if (!rec.lines) {
        rec.lines = [];
        for (const road of rec.info.roads || []) {
          if (!road?.pts || road.pts.length < 6) continue;
          const rule = roadRule(road.cls, road.sub, road.ramp);
          if (!rule.car || rule.rail) continue;
          const pts = [];
          let minLon = 1e9, maxLon = -1e9, minLat = 1e9, maxLat = -1e9;
          for (let i = 0; i + 2 < road.pts.length; i += 3) {
            const lon = lonOf(rec.x + road.pts[i]);
            const lat = latOf(rec.y + road.pts[i + 2]);
            pts.push({ lon, lat });
            if (lon < minLon) minLon = lon;
            if (lon > maxLon) maxLon = lon;
            if (lat < minLat) minLat = lat;
            if (lat > maxLat) maxLat = lat;
          }
          rec.lines.push({ pts, minLon, maxLon, minLat, maxLat });
        }
      }
      for (const l of rec.lines) {
        if (l.maxLon < box.minLon || l.minLon > box.maxLon || l.maxLat < box.minLat || l.minLat > box.maxLat) continue;
        out.push(l);
      }
    }
    return out;
  }

  /** Route over the loaded roads. Returns tile-space points [{x,y}] or null (no road route). */
  function route(a, b, padM = 250) {
    const pad = padM / 111320;
    const box = {
      minLon: Math.min(a.lon, b.lon) - pad * 1.5, maxLon: Math.max(a.lon, b.lon) + pad * 1.5,
      minLat: Math.min(a.lat, b.lat) - pad, maxLat: Math.max(a.lat, b.lat) + pad,
    };
    const lines = linesIn(box);
    if (!lines.length) return null;
    const r = routeLonLat(a, b, lines);
    if (r.kind !== "road") return null;
    return r.points;
  }

  // ---------- crowd itineraries (same generator as web/js/layers/crowd.js) ----------

  function dens(ms) {
    const parts = localParts(ms, "Europe/Budapest");
    return crowdBudget({ avatarsPresent: 0, businessCount: 0, hour: parts.hour, minute: parts.minute, zoom: 16 }).carDensity || CAR_PER_M * 0.35;
  }

  /** Car itineraries of the cells within radiusM of (tx, ty). Each: {it, rec}. */
  function carsAround(tx, ty, radiusM, K, ms, mult = 1) {
    const out = [];
    const d = dens(ms) * mult;
    for (const rec of chunks.values()) {
      if (!rec.carRuns.length) continue;
      const range = viewCellRange(tx - rec.x, ty - rec.y, radiusM, rec.k);
      if (!range) continue;
      if (!rec.graph) rec.graph = buildRoadGraph(rec.carRuns, rec.k);
      const { n } = cellGrid(rec.k);
      for (let cz = range.cz0; cz <= range.cz1; cz++) {
        for (let cx = range.cx0; cx <= range.cx1; cx++) {
          const cell = rec.carCells.get(cz * n + cx);
          if (!cell) continue;
          const ckey = `${rec.key}#${cell.id}`;
          const cnt = cellAgentCount(d * cell.lenM, ckey, "car");
          for (let i = 0; i < cnt; i++) {
            const ck = `car|${cell.id}|${i}`;
            let it = rec.itCache.get(ck);
            if (it === undefined) {
              it = itineraryFor(rec.graph, cell.runs, ckey, i, "car", rec.env);
              rec.itCache.set(ck, it);
            }
            if (it) out.push({ it, rec, id: `${ck}@${rec.key}` });
          }
        }
      }
    }
    return out;
  }

  const _o = { x: 0, y: 0, z: 0, h: 0, slope: 0, vis: 1, moving: 0, state: 0 };
  /** Pose of a crowd car at time ms in global tile coordinates. */
  function carPose(c, ms, out) {
    const o = itineraryAt(c.it, ms / 1000, _o);
    out.tx = c.rec.x + o.x;
    out.ty = c.rec.y + o.z;
    out.y = o.y;
    out.h = o.h;
    out.state = o.state;
    out.moving = o.moving;
    out.slope = o.slope;
    return out;
  }

  return {
    onChunk, offChunk: offChunkByBounds, linesIn, route2, chunkAt, groundM, nearestRoad, route, carsAround, carPose,
    get chunkCount() { return chunks.size; },
    get segCells() { return grid.size; },
  };
}

// ---------- kinematic car ----------

const WHEELBASE = 2.7;
const LIMITS = { motorway: 30, trunk: 26, primary: 17, secondary: 15, tertiary: 13, minor: 10, service: 6 };

export function createCar() {
  return {
    tx: 0, ty: 0, y: 0, h: 0, v: 0, steer: 0, pitch: 0, roll: 0,
    lastOk: null, hit: 0, limit: 14, cls: "", onRoad: false, level: null,
  };
}

/**
 * One step of the drive model. in = {thr, brake, steer (-1 left .. 1 right), boost, hand}.
 * Keeps the car inside the road area (centre within hw - 0.9 m of a centreline) and glues y to the road.
 */
export function driveStep(car, inp, dt, net, K) {
  const near0 = net.nearestRoad(car.tx, car.ty, K, car.level);
  const limBase = (LIMITS[near0?.cls] ?? 12) * (inp.boost ? 1.7 : 1);
  car.limit = limBase;
  // speed
  if (inp.thr) car.v += (car.v < limBase ? 4.2 * (1 - Math.max(0, car.v) / (limBase * 1.15)) + 0.6 : -3) * dt;
  if (inp.brake) {
    if (car.v > 0.2) car.v -= 9 * dt;
    else car.v -= 2.2 * dt; // reverse
  }
  if (inp.hand) car.v -= Math.sign(car.v) * Math.min(Math.abs(car.v), 14 * dt);
  if (!inp.thr && !inp.brake) car.v -= Math.sign(car.v) * Math.min(Math.abs(car.v), (0.8 + 0.02 * car.v * car.v) * dt);
  car.v = Math.max(-5, Math.min(limBase * 1.15, car.v));
  // steering: tighter at low speed
  const maxSteer = 0.62 / (1 + Math.abs(car.v) / 7);
  const target = (inp.steer || 0) * maxSteer;
  car.steer += (target - car.steer) * Math.min(1, dt * 7);
  car.h += (car.v / WHEELBASE) * Math.tan(car.steer) * dt;
  const px = car.tx;
  const py = car.ty;
  car.tx += (Math.cos(car.h) * car.v * dt) / K;
  car.ty += (Math.sin(car.h) * car.v * dt) / K;
  // road area clamp
  const near = net.nearestRoad(car.tx, car.ty, K, car.level);
  if (!near || near.over > 25) {
    // no road here (chunk not loaded, tunnel): hold position
    car.tx = px;
    car.ty = py;
    car.v *= 0.5;
    car.onRoad = false;
    return;
  }
  const lim = Math.max(0.6, near.hw - 0.9);
  car.onRoad = true;
  car.cls = near.cls;
  car.hit = Math.max(0, car.hit - dt * 3);
  if (near.d > lim) {
    const nx = (car.tx - near.px) * K;
    const ny = (car.ty - near.py) * K;
    const dl = Math.hypot(nx, ny) || 1;
    const pen = near.d - lim; // metres pushed into the road edge this step
    car.tx = near.px + ((nx / dl) * lim) / K;
    car.ty = near.py + ((ny / dl) * lim) / K;
    // the edge turns the nose along the road and scrapes off speed in proportion to how hard we hit it
    const sx = near.s.bx - near.s.ax;
    const sy = near.s.by - near.s.ay;
    let th = Math.atan2(sy, sx);
    let dh = th - car.h;
    while (dh > Math.PI) dh -= 2 * Math.PI;
    while (dh < -Math.PI) dh += 2 * Math.PI;
    if (Math.abs(dh) > Math.PI / 2) th += Math.PI;
    dh = th - car.h;
    while (dh > Math.PI) dh -= 2 * Math.PI;
    while (dh < -Math.PI) dh += 2 * Math.PI;
    car.h += dh * Math.min(1, dt * 4);
    if (pen > 0.03) {
      car.v *= Math.max(0.2, 1 - Math.min(0.6, pen * 2));
      car.hit = 1;
    }
  }
  // height: the road ribbon at the snapped point (bridges!), else the ground
  const r2 = net.nearestRoad(car.tx, car.ty, K, car.level, 1);
  let y = r2 && r2.over < 2 ? r2.y : net.groundM(car.tx, car.ty);
  if (y == null) y = car.y;
  car.level = r2 && r2.over < 2 ? r2.y : y;
  const dy = y - car.y;
  const dist = Math.hypot(car.tx - px, car.ty - py) * K;
  car.y = y;
  if (dist > 1e-3) car.pitch += (Math.max(-0.3, Math.min(0.3, Math.atan2(dy, dist))) - car.pitch) * Math.min(1, dt * 8);
}

/** A path in tile space with cumulative metres, for route-following. */
export function makePath(points, K) {
  const cum = [0];
  for (let i = 1; i < points.length; i++) cum.push(cum[i - 1] + Math.hypot(points[i].x - points[i - 1].x, points[i].y - points[i - 1].y) * K);
  return { pts: points, cum, len: cum[cum.length - 1] };
}

export function pathAt(path, m, out, K, laneM = 0) {
  const p = path.pts;
  const c = path.cum;
  m = Math.max(0, Math.min(path.len, m));
  let lo = 1, hi = p.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (c[mid] < m) lo = mid + 1;
    else hi = mid;
  }
  const a = p[lo - 1];
  const b = p[lo];
  const seg = c[lo] - c[lo - 1];
  const t = seg > 1e-9 ? (m - c[lo - 1]) / seg : 0;
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const l = Math.hypot(dx, dy) || 1;
  out.tx = a.x + dx * t + (-dy / l) * (laneM / K);
  out.ty = a.y + dy * t + (dx / l) * (laneM / K);
  out.h = Math.atan2(dy, dx);
  return out;
}

/** Turn severity within the next `ahead` metres (0 straight .. 1 sharp), to slow down for corners. */
export function curvatureAhead(path, m, ahead = 25) {
  const a = { tx: 0, ty: 0, h: 0 };
  const b = { tx: 0, ty: 0, h: 0 };
  pathAt(path, m, a, 1, 0);
  pathAt(path, m + ahead, b, 1, 0);
  let d = b.h - a.h;
  while (d > Math.PI) d -= 2 * Math.PI;
  while (d < -Math.PI) d += 2 * Math.PI;
  return Math.min(1, Math.abs(d) / 1.2);
}

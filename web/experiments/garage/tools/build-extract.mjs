// One-off builder for fuel-extract.json: petrol stations (amenity=fuel) and the
// main road skeleton of Budapest, read from the same vector tiles the game
// draws (z14, served by the dev edge at /vt/, decoded by web/js/city/mvt.js).
//   node web/experiments/garage/tools/build-extract.mjs [http://localhost:8091]
import { readFileSync, writeFileSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import zlib from "node:zlib";

const here = dirname(fileURLToPath(import.meta.url));
const base = process.argv[2] || "http://localhost:8091";
// mvt.js is a plain ES module with a .js name; node needs .mjs, so copy it.
const tmp = mkdtempSync(join(tmpdir(), "garage-"));
writeFileSync(join(tmp, "mvt.mjs"), readFileSync(join(here, "../../../js/city/mvt.js")));
const { decodeTile } = await import(pathToFileURL(join(tmp, "mvt.mjs")).href);

const BBOX = [18.9, 47.38, 19.25, 47.62]; // west, south, east, north
const Z = 14;
const n = 2 ** Z;
const xOf = (lon) => Math.floor(((lon + 180) / 360) * n);
const yOf = (lat) => {
  const r = (lat * Math.PI) / 180;
  return Math.floor(((1 - Math.log(Math.tan(r) + 1 / Math.cos(r)) / Math.PI) / 2) * n);
};
const lonOf = (x) => (x / n) * 360 - 180;
const latOf = (y) => (Math.atan(Math.sinh(Math.PI * (1 - (2 * y) / n))) * 180) / Math.PI;

const RANK = { motorway: 6, trunk: 5, primary: 4, secondary: 3, tertiary: 2, minor: 1, service: 0 };
const DRAW = new Set(["motorway", "trunk", "primary"]);

const stations = [];
const roadSegs = []; // {rc, lon0,lat0,lon1,lat1} for all classes >= service
const named = []; // {name, rc, segs}
const drawn = Object.fromEntries([...DRAW].map((k) => [k, []]));
const seen = new Set();

function dp(pts, eps) {
  if (pts.length < 3) return pts;
  const [ax, ay] = pts[0];
  const [bx, by] = pts[pts.length - 1];
  let worst = -1;
  let wi = 0;
  for (let i = 1; i < pts.length - 1; i++) {
    const [px, py] = pts[i];
    const dx = bx - ax;
    const dy = by - ay;
    const L = dx * dx + dy * dy || 1e-12;
    const t = Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / L));
    const d = Math.hypot(px - (ax + t * dx), py - (ay + t * dy));
    if (d > worst) {
      worst = d;
      wi = i;
    }
  }
  if (worst <= eps) return [pts[0], pts[pts.length - 1]];
  return [...dp(pts.slice(0, wi + 1), eps).slice(0, -1), ...dp(pts.slice(wi), eps)];
}

async function tile(x, y) {
  const r = await fetch(`${base}/vt/${Z}/${x}/${y}.pbf`);
  if (r.status === 404 || r.status === 204) return;
  if (!r.ok) throw new Error(`${x}/${y}: ${r.status}`);
  let b = Buffer.from(await r.arrayBuffer());
  if (b[0] === 0x1f && b[1] === 0x8b) b = zlib.gunzipSync(b);
  const t = decodeTile(new Uint8Array(b), new Set(["poi", "transportation", "transportation_name"]));
  const toLL = (fx, fy) => [lonOf(x + fx), latOf(y + fy)];
  for (const f of t.poi?.features ?? []) {
    if (f.props.class !== "fuel" || f.type !== 1) continue;
    const g = f.geom[0];
    const [lon, lat] = toLL(g[0], g[1]);
    if (lon < BBOX[0] || lon > BBOX[2] || lat < BBOX[1] || lat > BBOX[3]) continue;
    stations.push({ name: f.props.name || "", lon, lat, ev: f.props.subclass === "charging_station" });
  }
  for (const f of t.transportation?.features ?? []) {
    const rc = f.props.class;
    if (!(rc in RANK) || f.type !== 2) continue;
    for (const line of f.geom) {
      const pts = [];
      for (let i = 0; i < line.length; i += 2) pts.push(toLL(line[i], line[i + 1]));
      for (let i = 0; i + 1 < pts.length; i++) roadSegs.push([RANK[rc], ...pts[i], ...pts[i + 1]]);
      if (DRAW.has(rc)) {
        const m = pts.map(([lo, la]) => [lo * Math.cos((47.5 * Math.PI) / 180), la]);
        const s = dp(m, 30 / 111320).map(([lo, la]) => [Math.round((lo / Math.cos((47.5 * Math.PI) / 180)) * 1e4), Math.round(la * 1e4)]);
        const key = rc + s.map((p) => p.join(",")).join(";");
        const rev = rc + [...s].reverse().map((p) => p.join(",")).join(";");
        if (s.length > 1 && !seen.has(key) && !seen.has(rev)) {
          seen.add(key);
          drawn[rc].push(s);
        }
      }
    }
  }
  for (const f of t.transportation_name?.features ?? []) {
    if (!f.props.name || f.props.class === "path" || f.type !== 2) continue;
    for (const line of f.geom) {
      const pts = [];
      for (let i = 0; i < line.length; i += 2) pts.push(toLL(line[i], line[i + 1]));
      named.push({ name: f.props.name, pts });
    }
  }
}

const jobs = [];
for (let x = xOf(BBOX[0]); x <= xOf(BBOX[2]); x++) for (let y = yOf(BBOX[3]); y <= yOf(BBOX[1]); y++) jobs.push([x, y]);
let next = 0;
await Promise.all(Array.from({ length: 8 }, async () => { while (next < jobs.length) { const [x, y] = jobs[next++]; await tile(x, y); } }));
console.error(`${jobs.length} tiles, ${stations.length} raw fuel POIs, ${roadSegs.length} road segments`);

const KX = Math.cos((47.5 * Math.PI) / 180) * 111320;
const KY = 110574;
function distSeg(lon, lat, ax, ay, bx, by) {
  const px = (lon - ax) * KX, py = (lat - ay) * KY, dx = (bx - ax) * KX, dy = (by - ay) * KY;
  const L = dx * dx + dy * dy || 1e-9;
  const t = Math.max(0, Math.min(1, (px * dx + py * dy) / L));
  return Math.hypot(px - t * dx, py - t * dy);
}

// de-duplicate stations: same place from the tile buffers, within 15 m
const uniq = [];
for (const s of stations) {
  if (uniq.some((u) => u.ev === s.ev && Math.hypot((u.lon - s.lon) * KX, (u.lat - s.lat) * KY) < 15)) continue;
  uniq.push(s);
}
const rcName = Object.fromEntries(Object.entries(RANK).map(([k, v]) => [v, k]));
const chargers = uniq.filter((s) => s.ev).map((s) => [Math.round(s.lon * 1e5), Math.round(s.lat * 1e5)]);
const out = uniq
  .filter((s) => !s.ev)
  .map((s) => {
    let best = -1;
    for (const [r, ax, ay, bx, by] of roadSegs) if (r > best && distSeg(s.lon, s.lat, ax, ay, bx, by) < 40) best = r;
    let street = "", sd = 60;
    for (const nm of named) {
      for (let i = 0; i + 1 < nm.pts.length; i++) {
        const d = distSeg(s.lon, s.lat, nm.pts[i][0], nm.pts[i][1], nm.pts[i + 1][0], nm.pts[i + 1][1]);
        if (d < sd) { sd = d; street = nm.name; }
      }
    }
    return { name: s.name || "Fuel", lon: +s.lon.toFixed(5), lat: +s.lat.toFixed(5), street, road: best < 0 ? "minor" : rcName[best] };
  })
  .sort((a, b) => a.lat - b.lat || a.lon - b.lon)
  .map((s, i) => ({ id: i + 1, ...s }));

const json = {
  meta: {
    what: "amenity=fuel POIs and the main road skeleton, Budapest area",
    source: "OpenMapTiles vector tiles z14 (the game basemap, /vt/ proxy), decoded with web/js/city/mvt.js",
    bbox: BBOX,
    built: new Date().toISOString().slice(0, 10),
    road: "road = highest road class within 40 m; street = nearest named road within 60 m",
    chargersEncoding: "amenity=charging_station as [lon*1e5, lat*1e5]; only counted, not simulated",
    roadsEncoding: "polylines of [lon*1e4, lat*1e4] integer pairs",
  },
  stations: out,
  chargers,
  roads: drawn,
};
const text = JSON.stringify(json);
writeFileSync(join(here, "../fuel-extract.json"), text);
console.error(`${out.length} stations, ${chargers.length} chargers; ${text.length} bytes; roads: ` + Object.entries(drawn).map(([k, v]) => `${k}=${v.length}`).join(" "));

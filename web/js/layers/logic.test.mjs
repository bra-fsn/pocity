// Run with: node --test web/js/layers/logic.test.mjs
// The map-layer modules are plain browser modules (no "type": "module"
// package), so the test copies the files it needs into a temp tree.
import test from "node:test";
import assert from "node:assert/strict";
import { cpSync, mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tmp = mkdtempSync(join(tmpdir(), "layers-test-"));
mkdirSync(join(tmp, "layers"));
mkdirSync(join(tmp, "city"));
writeFileSync(join(tmp, "package.json"), '{"type":"module"}');
cpSync(join(here, "logic.js"), join(tmp, "layers", "logic.js"));
cpSync(join(here, "..", "coords.js"), join(tmp, "coords.js"));
cpSync(join(here, "..", "city", "rules.js"), join(tmp, "city", "rules.js"));
const L = await import(join(tmp, "layers", "logic.js"));
const { weedScale, onlyViewChanged, createMinuteCache, animFps, wantedFps, createFrameGate, createIdleTracker, viewMoved } = await import(join(tmp, "layers", "logic.js"));

test("weed tufts are metre sized: horizontal scale is divided by metres per unit", () => {
  // Budapest chunk: ~1652 m per tile unit. A 0.85 m tuft is ~5e-4 tile units wide.
  const k = 1652;
  const sc = weedScale(0.85, k);
  assert.ok(Math.abs(sc.x * k - 0.85) < 1e-9);
  assert.equal(sc.z, sc.x);
  assert.equal(sc.y, 0.85);
  // The old unscaled value spanned about a kilometre (the dark grey blanket).
  assert.ok(sc.x < 0.01);
});

test("weedScale tolerates a missing calibration", () => {
  for (const k of [0, -1, NaN, undefined]) assert.deepEqual(weedScale(1, k), { x: 1, y: 1, z: 1 });
});

test("onlyViewChanged ignores the map view but sees real store changes", () => {
  const me = { id: 1 };
  const prev = { me, view: { zoom: 15 }, openPanels: new Set(["a"]) };
  assert.equal(onlyViewChanged({ me, view: { zoom: 15.5 }, openPanels: new Set(["a"]) }, prev), true);
  assert.equal(onlyViewChanged({ me: { id: 1 }, view: prev.view, openPanels: new Set(["a"]) }, prev), false);
  assert.equal(onlyViewChanged({ me, view: prev.view, openPanels: new Set(["a", "b"]) }, prev), false);
  assert.equal(onlyViewChanged({ me, view: prev.view }, null), false);
});

test("minute cache follows the time zone, so a frozen clock stays stable", () => {
  const c = createMinuteCache();
  const ms = Date.UTC(2026, 11, 11, 8, 0);
  assert.equal(c.get(ms, undefined), 480); // UTC until the city zone arrives
  assert.equal(c.get(ms, "Europe/Budapest"), 540); // not the stale UTC minute
  assert.equal(c.get(ms, "Europe/Budapest"), 540);
});

test("frame gate holds each animation to its rate", () => {
  const g = createFrameGate();
  let n = 0;
  for (let t = 0; t < 1000; t += 1000 / 60) if (g.due(t, 15)) n++; // 60 Hz rAF, 15 fps wanted
  assert.ok(n >= 15 && n <= 16, `15 fps over 1 s gave ${n}`);
  const g8 = createFrameGate();
  let m = 0;
  for (let t = 0; t < 2000; t += 1000 / 60) if (g8.due(t, 8)) m++;
  assert.ok(m >= 14 && m <= 17, `8 fps over 2 s gave ${m}`);
  assert.equal(createFrameGate().due(0, 0), false);
});

test("the highest requested rate wins", () => {
  assert.equal(wantedFps(["sign", "crowd"], {}), 15);
  assert.equal(wantedFps(["sign", "crowd", "walk"], {}), 30);
  assert.equal(wantedFps([], {}), 0);
});

test("decorative loops sleep after the idle pause and wake on input", () => {
  const idle = createIdleTracker(20000);
  idle.touch(1000);
  assert.equal(idle.idle(20999), false);
  assert.equal(idle.idle(21000), true);
  assert.equal(animFps("sign", { idle: idle.idle(21000) }), 0);
  assert.equal(animFps("pulse", { idle: true }), 0);
  idle.touch(25000); // pointer, key, wheel or view change
  assert.equal(idle.idle(26000), false);
  assert.equal(animFps("sign", { idle: false }), 8);
  assert.equal(animFps("crowd", { idle: true }), 15); // the crowd is not decorative
});

test("a frozen clock stops everything that is a function of the clock", () => {
  const env = { frozen: true };
  assert.equal(animFps("crowd", env), 0);
  assert.equal(animFps("sign", env), 0);
  assert.equal(animFps("pulse", env), 0);
  assert.equal(animFps("walk", env), 0); // the walk advances by clock time, so it is still too
});

test("reduced motion: no decorative loops, crowd at 2 fps, walking stays", () => {
  const env = { reduced: true };
  assert.equal(animFps("sign", env), 0);
  assert.equal(animFps("pulse", env), 0);
  assert.equal(animFps("crowd", env), 2);
  assert.equal(animFps("walk", env), 30);
  assert.equal(animFps("nope", env), 0);
});

test("viewMoved sees any camera change", () => {
  const a = { lon: 1, lat: 2, zoom: 15, azimuth: 0 };
  assert.equal(viewMoved(a, { ...a }), false);
  assert.equal(viewMoved(a, { ...a, zoom: 15.1 }), true);
  assert.equal(viewMoved(null, a), true);
});

// ---------- crowd ----------
const K = 1650; // metres per chunk unit
// A grid of straight 100 m streets: (i, j) nodes at i*100/K.
function gridRuns(n = 6) {
  const u = 100 / K;
  const runs = [];
  for (let j = 0; j < n; j++) {
    for (let i = 0; i < n - 1; i++) runs.push({ x0: 0.3 + i * u, z0: 0.3 + j * u, x1: 0.3 + (i + 1) * u, z1: 0.3 + j * u, y0: 100, y1: 100, y: 100, len: u, cls: "secondary" });
  }
  for (let i = 0; i < n; i++) {
    for (let j = 0; j < n - 1; j++) runs.push({ x0: 0.3 + i * u, z0: 0.3 + j * u, x1: 0.3 + i * u, z1: 0.3 + (j + 1) * u, y0: 100 + j, y1: 101 + j, y: 100.5 + j, len: u, cls: "secondary" });
  }
  return runs;
}

test("zoom scale: biggest at z16, eases to a modest boost, cars smaller than people", () => {
  assert.ok(L.crowdExaggeration(16, "ped") >= 2.5 && L.crowdExaggeration(16, "ped") <= 6.51);
  assert.ok(L.crowdExaggeration(15.6, "ped") === L.crowdExaggeration(16, "ped"));
  assert.ok(L.crowdExaggeration(17.5, "ped") < L.crowdExaggeration(16.7, "ped"));
  assert.ok(L.crowdExaggeration(17.5, "ped") >= 1.5 && L.crowdExaggeration(17.5, "ped") <= 2.7);
  assert.ok(L.crowdExaggeration(16, "car") < L.crowdExaggeration(16, "ped"));
  assert.ok(L.crowdExaggeration(18, "car") >= 1.5);
});

test("vehicle mix: shares add up and a big sample matches them", () => {
  const sum = Object.values(L.VEHICLES).reduce((s, v) => s + v.share, 0);
  assert.ok(Math.abs(sum - 1) < 1e-9);
  const rng = L.mulberry32(7);
  const c = { bike: 0, moto: 0, van: 0, car: 0 };
  const N = 20000;
  for (let i = 0; i < N; i++) c[L.pickVehicle(rng())]++;
  assert.ok(Math.abs(c.bike / N - 0.1) < 0.01);
  assert.ok(Math.abs(c.moto / N - 0.08) < 0.01);
  assert.ok(Math.abs(c.van / N - 0.07) < 0.01);
  assert.ok(c.car / N > 0.7);
  assert.ok(L.VEHICLES.bike.shape[0] < L.VEHICLES.car.shape[0] && L.VEHICLES.moto.mps > L.VEHICLES.car.mps && L.VEHICLES.bike.mps < L.VEHICLES.car.mps);
});

test("budget: rush hour is busier than the small hours; no city data still has a floor; below the crowd zoom nothing", () => {
  const rush = L.crowdBudget({ zoom: 16.5, hour: 8, minute: 0 });
  const night = L.crowdBudget({ zoom: 16.5, hour: 3, minute: 0 });
  assert.ok(rush.pedestrians > night.pedestrians * 4);
  assert.ok(rush.pedDensity > night.pedDensity && rush.carDensity > night.carDensity);
  assert.ok(night.cars > 0 && night.pedestrians > 0);
  const far = L.crowdBudget({ zoom: 14, hour: 8, minute: 0 });
  assert.equal(far.pedestrians + far.cars, 0);
  const rain = L.crowdBudget({ zoom: 16.5, hour: 8, minute: 0, raining: true });
  assert.ok(rain.pedestrians < rush.pedestrians && rain.umbrellas);
  assert.ok(rush.pedestrians <= L.MAX_PEDS && rush.cars <= L.MAX_CARS);
});

test("crowd clock stays small and wraps without a jump in a 1/4096 speed", () => {
  const t = L.crowdClock(1.797e12);
  assert.ok(t >= 0 && t < L.CLOCK_WRAP_S);
  assert.ok(L.crowdClock(-1000) >= 0);
});

test("runs merge short segments of a straight road", () => {
  const pts = [];
  for (let i = 0; i < 20; i++) pts.push(0.2 + (i * 9) / K, 100, 0.5);
  const runs = L.runsFromTriplets(pts, "minor", K);
  assert.ok(runs.length <= 3, `got ${runs.length}`);
  assert.ok(runs[0].len * K > 60);
  // A right angle is never merged.
  const bend = [0.2, 100, 0.5, 0.2 + 50 / K, 100, 0.5, 0.2 + 50 / K, 100, 0.5 + 50 / K];
  assert.equal(L.runsFromTriplets(bend, "minor", K).length, 2);
});

test("road graph joins runs at shared corners and routes follow it", () => {
  const runs = gridRuns();
  const g = L.buildRoadGraph(runs, K);
  assert.equal(g.nodes.length, 36);
  const rng = L.mulberry32(3);
  const r = L.routeFrom(g, runs[0], rng, 400);
  assert.ok(r.pts.length >= 4, "a 400 m route crosses several segments");
  for (let i = 1; i < r.pts.length; i++) {
    const d = Math.hypot(r.pts[i].x - r.pts[i - 1].x, r.pts[i].z - r.pts[i - 1].z) * K;
    assert.ok(Math.abs(d - 100) < 1, "every hop is one street");
  }
});

function carIt(index = 0) {
  const runs = gridRuns();
  const g = L.buildRoadGraph(runs, K);
  return L.itineraryFor(g, runs, "14/9058/5728#4", index, "car", null);
}

test("itinerary is deterministic for the same seed and differs between agents", () => {
  const a = carIt(2);
  const b = carIt(2);
  const o1 = {};
  const o2 = {};
  L.itineraryAt(a, 12345.6, o1);
  L.itineraryAt(b, 12345.6, o2);
  assert.deepEqual(o1, o2);
  assert.notDeepEqual(L.itineraryAt(carIt(3), 12345.6, {}), o1);
});

test("itinerary loops: the clock wraps at the period and time is continuous", () => {
  const it = carIt(1);
  const a = L.itineraryAt(it, 100, {});
  const b = L.itineraryAt(it, 100 + it.period, {});
  assert.ok(Math.abs(a.x - b.x) < 1e-12 && Math.abs(a.z - b.z) < 1e-12 && a.state === b.state);
  // No teleport between 20 ms samples over two whole loops (fastest agent: moto 11 m/s x1.15).
  const maxStepM = 14 * 0.02 + 0.5 * 0.02 + 1e-6;
  let prev = L.itineraryAt(it, 0, {});
  const states = new Set();
  for (let t = 0.02; t < it.period * 2; t += 0.02) {
    const cur = L.itineraryAt(it, t, {});
    states.add(cur.state);
    const d = Math.hypot(cur.x - prev.x, cur.z - prev.z) * K;
    assert.ok(d <= Math.max(maxStepM, (it.A.len + 20) / it.durs[1] * 0.02 * 2) + 1e-6, `jump of ${d} m at t=${t}`);
    prev = { x: cur.x, z: cur.z };
  }
  assert.equal(states.size, 8, "visits drive, park, wait, leave, return, park, wait, leave");
});

test("cars park off the carriageway, on the kerb beside the driving lane", () => {
  const runs = gridRuns();
  const g = L.buildRoadGraph(runs, K);
  for (let i = 0; i < 12; i++) {
    const it = L.itineraryFor(g, runs, "cell", i, "car", null);
    const hw = L.roadHalfWidth("secondary");
    for (const [spot, path] of [[it.spotA, it.A], [it.spotB, it.B]]) {
      // Distance from the spot to the nearest point of the route's centre line (the way is the
      // grid, so use the lane polyline end shifted back by its lane offset).
      const end = path.pts[path.pts.length - 1];
      const lat = Math.hypot(spot.x - end.x, spot.z - end.z) * K;
      const laneM = L.laneOffset("secondary", it.vehicle);
      assert.ok(laneM + lat >= hw + 0.85, `parked ${laneM + lat} m from the centre, road half width ${hw}`);
      assert.ok(lat > hw - laneM, "off the lane it drove in");
    }
  }
});

test("a parked car stands still, leaves again and stays on one side of the road", () => {
  const it = carIt(5);
  // Find the first wait and sample inside it.
  const t0 = it.durs[0] + it.durs[1] - it.phase;
  const a = L.itineraryAt(it, t0 + 1, {});
  const b = L.itineraryAt(it, t0 + 1 + it.durs[2] * 0.5, {});
  assert.equal(a.state, 2);
  assert.equal(b.state, 2);
  assert.equal(a.x, b.x);
  assert.equal(a.moving, 0);
  const after = L.itineraryAt(it, t0 + it.durs[2] + it.durs[3] + 1, {});
  assert.equal(after.state, 4);
  assert.equal(after.moving, 1);
});

test("pedestrians walk several segments, enter a building and vanish while waiting", () => {
  const runs = gridRuns();
  const g = L.buildRoadGraph(runs, K);
  let doors = 0;
  for (let i = 0; i < 20; i++) {
    const it = L.itineraryFor(g, runs, "ped", i, "ped", null);
    assert.ok(it.A.pts.length >= 2);
    if (!it.door) continue;
    doors++;
    const wait = -it.phase + it.durs[0] + it.durs[1] + it.durs[2] * 0.5;
    const o = L.itineraryAt(it, wait, {});
    assert.equal(o.state, 2);
    assert.equal(o.vis, 0);
    const walking = L.itineraryAt(it, -it.phase + it.durs[0] * 0.5, {});
    assert.equal(walking.vis, 1);
    // The door is beyond the sidewalk, away from the carriageway.
    const end = it.A.pts[it.A.pts.length - 1];
    assert.ok(Math.hypot(it.spotA.x - end.x, it.spotA.z - end.z) * K > 3);
  }
  assert.ok(doors > 5);
});

test("ground: spots beside the road follow the terrain and never sink below the road", () => {
  const runs = gridRuns();
  const g = L.buildRoadGraph(runs, K);
  const hill = (x, z) => 100 + (z - 0.3) * K * 0.2; // 20% slope towards the south
  for (let i = 0; i < 10; i++) {
    const it = L.itineraryFor(g, runs, "cell", i, "car", hill);
    const end = it.A.pts[it.A.pts.length - 1];
    assert.ok(it.spotA.y >= end.y - 1e-9);
  }
  // Road heights are followed along a slope: the y at a point is between its two vertices.
  const it = carIt(0);
  const o = {};
  for (let t = 0; t < it.durs[0]; t += 1) {
    L.itineraryAt(it, t - it.phase, o);
    assert.ok(o.y >= 99.9 && o.y <= 110.1);
  }
});

test("view cells and per-cell counts are stable", () => {
  const r = L.viewCellRange(0.5, 0.5, 300, K);
  assert.ok(r && r.cx1 >= r.cx0 && r.cz1 >= r.cz0);
  assert.equal(L.viewCellRange(3, 3, 300, K), null);
  assert.equal(L.cellAgentCount(0, "a", "ped"), 0);
  assert.equal(L.cellAgentCount(2.4, "a", "ped"), L.cellAgentCount(2.4, "a", "ped"));
  assert.ok(L.cellAgentCount(2.4, "a", "ped") >= 2);
});

test("pointerToLonLat: default pitch is isometric, tilt moves off-centre picks", async () => {
  const { pointerToLonLat } = L;
  const base = { nx: 0, ny: 0.5, zoom: 16, lon: 19.05, lat: 47.5, azimuth: 0.7, aspect: 1.5 };
  const iso = pointerToLonLat(base);
  const isoExplicit = pointerToLonLat({ ...base, pitch: Math.asin(1 / Math.sqrt(3)) });
  assert.ok(Math.abs(iso.lon - isoExplicit.lon) < 1e-12 && Math.abs(iso.lat - isoExplicit.lat) < 1e-12);
  const flat = pointerToLonLat({ ...base, pitch: (25 * Math.PI) / 180 });
  const top = pointerToLonLat({ ...base, pitch: (80 * Math.PI) / 180 });
  const d = (p) => Math.hypot(p.lon - base.lon, p.lat - base.lat);
  // The same screen offset reaches further across the ground when the view is flatter.
  assert.ok(d(flat) > d(iso) && d(iso) > d(top));
  const centre = pointerToLonLat({ ...base, ny: 0, pitch: (60 * Math.PI) / 180 });
  assert.ok(Math.abs(centre.lon - base.lon) < 1e-9 && Math.abs(centre.lat - base.lat) < 1e-9);
});

// ---------- who walks and drives where, water, rails, trains ----------

/** A straight east-west road of `lenM` metres along z = 0.5, as runs with the given class and meta. */
function straight(cls, o = {}) {
  const pts = [];
  for (let i = 0; i <= 20; i++) pts.push(0.2 + (i * 12) / K, 100, 0.5);
  const hw = o.hw ?? L.roadHalfWidth(cls);
  return L.runsFromTriplets(pts, cls, K, 120, 1.5, { sub: o.sub || "", br: !!o.br, hw });
}

function sampleAll(it, step = 2) {
  const out = [];
  const o = {};
  for (let t = 0; t < it.period; t += step) {
    L.itineraryAt(it, t - it.phase * it.period, o);
    out.push({ x: o.x, y: o.y, z: o.z, vis: o.vis, state: o.state });
  }
  return out;
}

test("pedestrian classes: footpaths and sidewalk streets yes; motorway, trunk, rail, pier, ferry, cycleway no", () => {
  for (const [cls, sub] of [["path", "footway"], ["path", "pedestrian"], ["path", "steps"], ["path", "path"], ["track", ""], ["minor", ""], ["service", ""], ["tertiary", ""], ["secondary", ""], ["primary", ""]]) {
    assert.ok(L.roadUsable(cls, "ped", sub), `${cls}/${sub} is walkable`);
  }
  for (const [cls, sub] of [["motorway", ""], ["trunk", ""], ["rail", "rail"], ["pier", ""], ["ferry", ""], ["path", "cycleway"], ["path", "platform"], ["busway", ""], ["transit", "tram"], ["aerialway", ""], ["bridge", ""], ["", ""], ["minor_construction", ""]]) {
    assert.ok(!L.roadUsable(cls, "ped", sub), `${cls}/${sub} is not walkable`);
  }
  assert.ok(!L.roadUsable("primary", "ped", "", true), "ramps have no sidewalk");
  assert.equal(L.roadRule("path", "footway").ped, "centre");
  assert.equal(L.roadRule("minor", "").ped, "side");
});

test("vehicle classes: roads yes; footways, rail, ferries, piers no; cycleways are for bikes only", () => {
  for (const cls of ["motorway", "trunk", "primary", "secondary", "tertiary", "minor", "service"]) assert.ok(L.roadUsable(cls, "car", ""), cls);
  for (const [cls, sub] of [["path", "footway"], ["path", "steps"], ["rail", "rail"], ["rail", "light_rail"], ["pier", ""], ["ferry", ""], ["transit", "subway"], ["track", ""]]) {
    assert.ok(!L.roadUsable(cls, "car", sub), `${cls}/${sub} is not for vehicles`);
  }
  assert.ok(L.roadRule("path", "cycleway").bike);
  assert.ok(L.roadUsable("path", "car", "cycleway"), "the car graph holds cycleways for bikes");
  // ... and only bikes ride them.
  const runs = straight("path", { sub: "cycleway" });
  const g = L.buildRoadGraph(runs, K);
  for (let i = 0; i < 12; i++) {
    const it = L.itineraryFor(g, runs, "bikes", i, "car", null);
    assert.equal(it.vehicle, "bike");
  }
});

test("rails are never road: ingest keeps them out of the runs and hands them to the trains", () => {
  const line = (cls, sub) => ({ cls, sub, bridge: false, hw: 1.2, pts: Float32Array.from([0.3, 100, 0.5, 0.31, 100, 0.5, 0.32, 100, 0.5]) });
  const info = { x: 9058, y: 5728, scale: 1, roads: [line("rail", "rail"), line("rail", "light_rail"), line("rail", "narrow_gauge"), line("ferry", ""), line("minor", "")] };
  const book = L.createRoadBook();
  const ing = L.ingestRoads(book, "k", info);
  for (const kind of ["ped", "car"]) {
    const usable = ing.segs.filter((s) => L.roadUsable(s.cls, kind, s.sub, s.ramp));
    assert.ok(usable.length > 0 && usable.every((s) => s.cls === "minor"), `only the street reaches the ${kind} agents`);
  }
  const classes = new Set(ing.segs.map((s) => s.cls));
  assert.ok(!classes.has("rail"), "rails never become runs");
  assert.equal(ing.rails.length, 3, "rail, light rail and narrow gauge feed the trains");
  assert.ok(ing.segs.length > 0 && classes.has("minor"));
  assert.ok(!L.roadRule("rail", "funicular").rail && !L.roadRule("rail", "tram").rail, "funiculars and trams are not train track");
});

test("sidewalk offset: half the carriageway plus 1 m, on either side, perpendicular to the road", () => {
  const runs = straight("minor"); // hw 3.5
  const g = L.buildRoadGraph(runs, K);
  const sides = new Set();
  for (let i = 0; i < 30; i++) {
    const it = L.itineraryFor(g, runs, "walk", i, "ped", null);
    assert.ok(it, "a walker exists");
    for (const [path, heading] of [[it.A.pts, it.hA0], [it.B.pts, it.hB0]]) {
      for (const p of path) {
        const lat = (p.z - 0.5) * K; // east-west road: lateral offset is z
        assert.ok(Math.abs(Math.abs(lat) - 4.5) < 0.05, `walks ${lat} m off the centre line, wanted 4.5`);
        // Right of travel: heading east (0) puts the right-hand side at +z.
        const travelEast = Math.cos(heading) > 0;
        sides.add(lat > 0 === travelEast ? "right" : "left");
      }
    }
  }
  assert.equal(sides.size, 2, "both sides of the road are used");
});

test("footways are walked on the line itself with a small jitter", () => {
  const runs = straight("path", { sub: "footway" });
  const g = L.buildRoadGraph(runs, K);
  for (let i = 0; i < 20; i++) {
    const it = L.itineraryFor(g, runs, "foot", i, "ped", null);
    for (const p of it.A.pts) assert.ok(Math.abs((p.z - 0.5) * K) <= 0.51);
  }
});

test("bridges: walkers stay on the deck, at deck height, and nobody uses a door there", () => {
  const hw = 6; // a primary road deck
  const runs = straight("primary", { br: true, hw });
  for (const r of runs) { r.y0 = 112; r.y1 = 112; r.y = 112; }
  const g = L.buildRoadGraph(runs, K);
  let n = 0;
  for (let i = 0; i < 30; i++) {
    const it = L.itineraryFor(g, runs, "deck", i, "ped", (x, z) => 95); // river and carved ground far below
    if (!it) continue;
    n++;
    assert.equal(it.door, false, "no door on a bridge");
    for (const s of sampleAll(it)) {
      assert.ok(Math.abs((s.z - 0.5) * K) <= hw - 0.5, `${(s.z - 0.5) * K} m is off the deck (half width ${hw})`);
      assert.ok(Math.abs(s.y - 112) < 1e-6, "deck height, not the river or the ground");
    }
  }
  assert.ok(n > 10);
  // A street that crosses a bridge: doors only where both ends are on land.
  const land = straight("primary");
  const mix = land.map((r, i) => ({ ...r, br: i >= 1 && i < land.length - 1 }));
  const g2 = L.buildRoadGraph(mix, K);
  for (let i = 0; i < 30; i++) {
    const it = L.itineraryFor(g2, mix, "mix", i, "ped", null);
    if (!it) continue;
    if (it.door) {
      // The set-down point of a door walker is on land: never strictly inside the bridge span.
      const lo = mix[1].x0;
      const hi = mix[mix.length - 2].x1;
      for (const p of [it.A.pts[it.A.pts.length - 1], it.B.pts[it.B.pts.length - 1]]) assert.ok(p.x <= lo + 1e-6 || p.x >= hi - 1e-6, "door on the bridge");
    }
  }
});

test("water: nobody walks on water, the other side of the road is used, and none if both are wet", () => {
  const runs = straight("minor");
  const g = L.buildRoadGraph(runs, K);
  const wetRight = (x, z) => z > 0.5 + 1.5 / K; // water from 1.5 m south of the centre line
  let seen = 0;
  for (let i = 0; i < 40; i++) {
    const it = L.itineraryFor(g, runs, "w", i, "ped", { waterAt: wetRight });
    if (!it) continue;
    seen++;
    for (const s of sampleAll(it)) assert.ok(!wetRight(s.x, s.z), "a walker on the water");
  }
  assert.ok(seen > 10, "walkers use the dry side");
  const wetBoth = (x, z) => Math.abs(z - 0.5) > 1.5 / K;
  for (let i = 0; i < 40; i++) assert.equal(L.itineraryFor(g, runs, "w", i, "ped", { waterAt: wetBoth }), null);
  // Road runs standing in water (not bridges) are dropped; a bridge over the same water stays.
  const wetAll = () => true;
  assert.equal(L.dryRuns(runs, wetAll, K).length, 0);
  assert.equal(L.dryRuns(straight("primary", { br: true }), wetAll, K).length, straight("primary", { br: true }).length);
  assert.equal(L.dryRuns(runs, null, K).length, runs.length);
});

test("vehicles: no park spot over water or off an embankment; the other kerb, else no parking", () => {
  const runs = straight("secondary"); // hw 5: kerb at 5.9 m, driving lane 2.5 m
  const g = L.buildRoadGraph(runs, K);
  const wetRight = (x, z) => z > 0.5 + 4 / K; // the lane is dry, the right-hand kerb is in the water
  let parked = 0;
  const sidesUsed = new Set();
  for (let i = 0; i < 40; i++) {
    const it = L.itineraryFor(g, runs, "riverside", i, "car", { waterAt: wetRight });
    if (!it) continue;
    parked++;
    for (const sp of [it.spotA, it.spotB]) {
      assert.ok(!wetRight(sp.x, sp.z), "a car parked on the water");
      sidesUsed.add(sp.z > 0.5 ? "south" : "north");
    }
    for (const s of sampleAll(it)) assert.ok(!wetRight(s.x, s.z), "a car on the water");
  }
  assert.ok(parked > 10);
  assert.ok(sidesUsed.has("north"), "parks on the land side");
  // Both kerbs wet: no parking at all, so no itinerary.
  const wetBoth = (x, z) => Math.abs(z - 0.5) > 4 / K;
  for (let i = 0; i < 40; i++) assert.equal(L.itineraryFor(g, runs, "riverside", i, "car", { waterAt: wetBoth }), null);
  // Embankment: the ground falls away 3 m beside the road on the south side.
  const drop = { groundAt: (x, z) => (z > 0.5 + 4 / K ? 97 : 100) };
  for (let i = 0; i < 40; i++) {
    const it = L.itineraryFor(g, runs, "quay", i, "car", drop);
    if (!it) continue;
    for (const sp of [it.spotA, it.spotB]) assert.ok(drop.groundAt(sp.x, sp.z) > 99, "parked off the edge");
  }
  // No parking on a bridge deck.
  const deck = straight("secondary", { br: true });
  const gd = L.buildRoadGraph(deck, K);
  for (let i = 0; i < 20; i++) assert.equal(L.itineraryFor(gd, deck, "deck", i, "car", null), null);
});

test("agents are deterministic: the same inputs give the same journeys, with water and meta too", () => {
  const runs = straight("minor");
  const g = L.buildRoadGraph(runs, K);
  const env = { waterAt: (x, z) => z > 0.5 + 2 / K, groundAt: () => 100 };
  for (let i = 0; i < 10; i++) {
    const a = L.itineraryFor(g, runs, "det", i, "ped", env);
    const b = L.itineraryFor(g, runs, "det", i, "ped", env);
    assert.deepEqual(a && sampleAll(a, 10), b && sampleAll(b, 10));
  }
});

// A gentle curve (radius 400 m, 1 km of arc) as a chain.
function curvedChain() {
  const k = 1000;
  const pts = [];
  const R = 400;
  for (let i = 0; i <= 100; i++) {
    const a = (i / 100) * (1000 / R);
    pts.push(0.2 + (R * Math.sin(a)) / k, 100 + i * 0.01, 0.5 + (R * (1 - Math.cos(a))) / k);
  }
  return { k, chain: L.chainRails([{ pts: Float32Array.from(pts) }], k)[0] };
}

test("chainRails joins lines end to end and splits at junctions", () => {
  const k = 1000;
  const seg = (x0, z0, x1, z1) => ({ pts: Float32Array.from([x0, 100, z0, x1, 100, z1]) });
  const one = L.chainRails([seg(0.1, 0.5, 0.2, 0.5), seg(0.2, 0.5, 0.3, 0.5)], k);
  assert.equal(one.length, 1);
  assert.ok(Math.abs(one[0].len - 200) < 1);
  const fork = L.chainRails([seg(0.1, 0.5, 0.2, 0.5), seg(0.2, 0.5, 0.3, 0.5), seg(0.2, 0.5, 0.3, 0.6)], k);
  assert.equal(fork.length, 2, "at a switch the line carries straight on and the branch is a chain of its own");
  assert.ok(Math.abs(Math.max(...fork.map((c) => c.len)) - 200) < 1);
  const tee = L.chainRails([seg(0.1, 0.5, 0.2, 0.5), seg(0.2, 0.5, 0.2, 0.6), seg(0.2, 0.5, 0.2, 0.4)], k);
  assert.equal(tee.length, 3, "a sharp turn is a junction: chains end there");
});

test("train cars sit at a constant arc distance along a curve, on the track, along the tangent", () => {
  const { k, chain } = curvedChain();
  const pitch = 21.8 * 1.75;
  const poses = L.trainCarPoses(chain, 4, 500, 1, pitch, []);
  assert.equal(poses.length, 4);
  for (let j = 1; j < 4; j++) {
    assert.ok(Math.abs(poses[j - 1].s - poses[j].s - pitch) < 1e-9, "constant arc distance between neighbouring cars");
    const chord = Math.hypot(poses[j - 1].x - poses[j].x, poses[j - 1].z - poses[j].z) * k;
    assert.ok(chord < pitch && chord > pitch * 0.995, `chord ${chord} for arc ${pitch}`);
    assert.ok(poses[j - 1].h !== poses[j].h, "each car follows the local tangent (the heading turns along the curve)");
  }
  const tmp = {};
  for (const p of poses) {
    L.chainAt(chain, p.s, tmp);
    assert.ok(Math.hypot(tmp.x - p.x, tmp.z - p.z) < 1e-12);
    const want = p.cab && p === poses[3] ? tmp.h + Math.PI : tmp.h;
    assert.ok(Math.abs(Math.atan2(Math.sin(p.h - want), Math.cos(p.h - want))) < 1e-9);
  }
  assert.ok(poses[0].cab && poses[3].cab && !poses[1].cab);
  // Running the other way flips the order and the heading, the spacing stays.
  const back = L.trainCarPoses(chain, 4, 500, -1, pitch, []);
  assert.ok(Math.abs(back[1].s - back[0].s - pitch) < 1e-9);
});

test("a train stops at the station for 30-60 s, then departs; it reverses at the line end", () => {
  const k = 1000;
  const chain = L.chainRails([{ pts: Float32Array.from([0.1, 100, 0.5, 0.1 + 6000 / k, 100, 0.5]) }], k)[0];
  assert.ok(Math.abs(chain.len - 6000) < 1);
  assert.equal(L.chainProject(chain, 0.1 + 3000 / k, 0.5 + 20 / k, k).d.toFixed(0), "20");
  const stops = L.stationStops(chain, [0.1 + 3000 / k, 0.5 + 20 / k], k);
  assert.equal(stops.length, 1);
  assert.ok(Math.abs(stops[0] - 3000) < 1);
  const tr = L.makeTrain(chain, stops, k, "line", 0);
  assert.ok(tr.n >= 3 && tr.n <= 6);
  const st = {};
  let dwell = 0;
  let maxDwell = 0;
  let prev = null;
  let maxV = 0;
  const dt = 0.5;
  const dwellsAtStation = [];
  for (let t = 0; t < tr.period; t += dt) {
    L.trainStateAt(tr, t, st);
    if (prev !== null) assert.ok(Math.abs(st.s - prev) <= 31 * dt + 1e-6, "no jumps");
    prev = st.s;
    maxV = Math.max(maxV, st.v);
    assert.ok(st.s >= 0 && st.s <= chain.len);
    if (st.dwell && st.station) {
      assert.ok(Math.abs(st.s - stops[0]) < 1e-6 && st.v === 0, "stopped at the station");
      dwell += dt;
    } else if (dwell > 0) {
      dwellsAtStation.push(dwell);
      dwell = 0;
    }
  }
  if (dwell > 0) dwellsAtStation.push(dwell);
  void maxDwell;
  assert.ok(dwellsAtStation.length >= 2, "stops once each way");
  for (const d of dwellsAtStation) assert.ok(d >= 30 - dt && d <= 60 + dt, `dwell ${d} s`);
  assert.ok(maxV >= 19.9 && maxV <= 30.1, `cruise ${maxV} m/s`);
  // Reverses: it reaches both ends of its range and travels both ways.
  const dirs = new Set();
  for (let t = 0; t < tr.period; t += 5) dirs.add(L.trainStateAt(tr, t, st).dir);
  assert.equal(dirs.size, 2);
  // Leaves in the direction it comes from when a leg ends: continuous in time over the period wrap.
  const a = L.trainStateAt(tr, tr.period - 0.01, {});
  const b = L.trainStateAt(tr, 0.01, {});
  assert.ok(Math.abs(a.s - b.s) < 1);
});

test("trains are deterministic, only on chains long enough, and density follows the hour", () => {
  const k = 1000;
  const chain = L.chainRails([{ pts: Float32Array.from([0.1, 100, 0.5, 0.1 + 5000 / k, 100, 0.5]) }], k)[0];
  const a = L.makeTrain(chain, [2500], k, "x", 1);
  const b = L.makeTrain(chain, [2500], k, "x", 1);
  assert.deepEqual({ ...a, chain: 0 }, { ...b, chain: 0 });
  assert.notEqual(a.phase, L.makeTrain(chain, [2500], k, "x", 2).phase);
  const short = L.chainRails([{ pts: Float32Array.from([0.1, 100, 0.5, 0.1 + 150 / k, 100, 0.5]) }], k)[0];
  assert.equal(L.makeTrain(short, [], k, "x", 0), null);
  // About one train per few km at midday, more at rush hour, nearly none at night.
  let day = 0;
  let rush = 0;
  let night = 0;
  for (let i = 0; i < 200; i++) {
    const long = { ...chain, len: 6000 };
    day += L.trainsForChain(long, [], k, "c" + i, 12, 0).length;
    rush += L.trainsForChain(long, [], k, "c" + i, 8, 0).length;
    night += L.trainsForChain(long, [], k, "c" + i, 3, 0).length;
  }
  assert.ok(rush > day && day > night * 2, `rush ${rush} day ${day} night ${night}`);
  assert.deepEqual(L.trainsForChain(chain, [2500], k, "same", 12, 0).map((t) => t.phase), L.trainsForChain(chain, [2500], k, "same", 12, 0).map((t) => t.phase));
  // Zoom: hidden below z14.5, 1.5 .. 2 times bigger than life.
  assert.equal(L.zoomFadeTrain(14.4), 0);
  assert.equal(L.zoomFadeTrain(15.5), 1);
  assert.ok(L.trainExaggeration(14) <= 2 && L.trainExaggeration(19) >= 1.5);
});

test("waiting spots stay out of the street a footpath ends on", () => {
  const street = straight("minor");
  // A footpath running north-south across the street (the street is not a node of its graph) and one that ends on it.
  const pathPts = [];
  for (let i = 0; i <= 20; i++) pathPts.push(0.3, 100, 0.5 - ((10 - i) * 10) / K);
  const foot = L.runsFromTriplets(pathPts, "path", K, 120, 1.5, { sub: "footway", hw: 1.25 });
  const g = L.buildRoadGraph(foot, K);
  const roadAt = L.makeCarriageTest(street, K);
  assert.ok(roadAt(0.3, 0.5, 100), "the street centre is carriageway");
  assert.ok(!roadAt(0.3, 0.5 + 5 / K, 100), "the sidewalk is not");
  assert.ok(!roadAt(0.3, 0.5, 120), "a bridge 20 m above is another level");
  let n = 0;
  for (let i = 0; i < 40; i++) {
    const it = L.itineraryFor(g, foot, "end", i, "ped", { roadAt });
    if (!it) continue;
    n++;
    for (const sp of [it.spotA, it.spotB]) assert.ok(!roadAt(sp.x, sp.z, sp.y), "waits in the carriageway");
  }
  assert.ok(n > 0);
});

test("a footpath that dead-ends on a street has nowhere to wait", () => {
  const street = straight("minor");
  const pts = [];
  for (let i = 0; i <= 10; i++) pts.push(0.3, 100, 0.5 - ((10 - i) * 10) / K);
  const foot = L.runsFromTriplets(pts, "path", K, 120, 1.5, { sub: "footway", hw: 1.25 });
  const g = L.buildRoadGraph(foot, K);
  const roadAt = L.makeCarriageTest(street, K);
  for (let i = 0; i < 20; i++) assert.equal(L.itineraryFor(g, foot, "dead", i, "ped", { roadAt }), null);
});

test("travelProgress follows the server's depart and arrive times on the great circle", async () => {
  const { travelProgress } = await import("./logic.js");
  const trip = { from: [0, 0], to: [90, 0], depart: "2026-12-17T12:00:00Z", arrive: "2026-12-17T12:01:40Z" };
  const t0 = Date.parse(trip.depart);
  const out = { lon: 0, lat: 0 };
  assert.equal(travelProgress(trip, t0 - 5000, out), 0);
  assert.deepEqual(out, { lon: 0, lat: 0 });
  assert.equal(travelProgress(trip, t0 + 50000, out), 0.5);
  assert.ok(Math.abs(out.lon - 45) < 1e-9 && Math.abs(out.lat) < 1e-9, JSON.stringify(out));
  assert.equal(travelProgress(trip, t0 + 3600000, out), 1);
  assert.deepEqual(out, { lon: 90, lat: 0 });
  assert.equal(travelProgress(null, t0, out), -1);
  assert.equal(travelProgress({ ...trip, arrive: "nope" }, t0, out), -1);
});

test("great-circle interpolation crosses the antimeridian and bends over the poles", async () => {
  const { greatCirclePoint, metersBetween } = await import("./logic.js");
  const out = { lon: 0, lat: 0 };
  greatCirclePoint(170, 0, -170, 0, 0.25, out);
  assert.ok(Math.abs(out.lon - 175) < 1e-9 && Math.abs(out.lat) < 1e-9, JSON.stringify(out));
  greatCirclePoint(170, 10, -170, 10, 0.5, out);
  assert.ok(Math.abs(Math.abs(out.lon) - 180) < 1e-9 && out.lat > 10, JSON.stringify(out));
  greatCirclePoint(0, 80, 180, 80, 0.5, out);
  assert.ok(Math.abs(out.lat - 90) < 1e-9, JSON.stringify(out));
  // Tokyo to San Francisco: the middle is far north of both, and half way by distance.
  const tokyo = [139.69, 35.69];
  const sf = [-122.42, 37.77];
  greatCirclePoint(tokyo[0], tokyo[1], sf[0], sf[1], 0.5, out);
  assert.ok(out.lat > 45, JSON.stringify(out));
  const whole = metersBetween(tokyo[0], tokyo[1], sf[0], sf[1]);
  assert.ok(Math.abs(metersBetween(tokyo[0], tokyo[1], out.lon, out.lat) - whole / 2) < whole * 1e-4);
  greatCirclePoint(5, 5, 5, 5, 0.5, out);
  assert.deepEqual(out, { lon: 5, lat: 5 });
});

test("the game clock follows the server anchor, accelerated or not", async () => {
  const { clockAnchor, gameNowMs, realMsUntil, tripFps } = await import("./logic.js");
  assert.equal(clockAnchor({}, 0), null);
  assert.equal(gameNowMs(null, 123), 123);
  const server = Date.parse("2026-12-17T12:00:00Z");
  const a = clockAnchor({ server_now: "2026-12-17T12:00:00Z", clock_rate: 60 }, 1000);
  assert.equal(gameNowMs(a, 1000), server);
  assert.equal(gameNowMs(a, 2000), server + 60000); // one real second is a game minute
  assert.equal(realMsUntil(a, server + 120000, 1000), 2000);
  const plain = clockAnchor({ server_now: "2026-12-17T12:00:00Z", clock_rate: 1 }, 1000);
  assert.equal(realMsUntil(plain, server + 5000, 1000), 5000);
  // redraw rate follows the pixels moved
  assert.equal(tripFps(0, 1), 2);
  assert.equal(tripFps(10, 1), 10);
  assert.equal(tripFps(10000, 1), 30);
  assert.equal(tripFps(0.5, 1), 2);
});

test("a trip redraws at the rate the avatar moves, not at the walking rate", () => {
  assert.equal(wantedFps(["trip"], { tripFps: 4 }), 4);
  assert.equal(wantedFps(["trip"], { tripFps: 100 }), 30);
  assert.equal(wantedFps(["trip"], { frozen: true, tripFps: 4 }), 0);
  assert.equal(wantedFps(["trip"], { reduced: true, tripFps: 20 }), 2);
});

// Client-only crowd. Every agent has a looped itinerary (drive or walk a route over
// several connected roads, park or step into a building, wait, come back) that is a
// pure function of the seed and the clock, so two viewers see the same crowd. The
// itineraries are built once per cell on the CPU; update() evaluates each one at the
// clock (a few hundred agents, cheap) and the vertex shader only places the instance.

import * as THREE from "/js/vendor/three.module.js";
import { latToTileY, lonToTileX } from "../coords.js";
import {
  CROWD_ZOOM,
  MAX_CARS,
  MAX_PEDS,
  TILE_Z,
  asMs,
  bucketRuns,
  cellAgentCount,
  cellGrid,
  crowdBudget,
  crowdClock,
  crowdExaggeration,
  crowdRadiusM,
  chainRails,
  dryRuns,
  makeCarriageTest,
  stationStops,
  trainCarPoses,
  trainExaggeration,
  trainStateAt,
  trainsForChain,
  zoomFadeTrain,
  TRAIN,
  TRAIN_ZOOM,
  ingestRoads,
  localParts,
  roadUsable,
  roadRule,
  itineraryAt,
  itineraryFor,
  buildRoadGraph,
  VEHICLES,
  viewCellRange,
  weatherCrowd,
  zoomFade,
  createMinuteCache,
  prefersReducedMotion,
} from "./logic.js";
import { disposeTree, shapeGeometry, trainCarGeometry, umbrellaGeometry } from "./draw.js";
import { PART, VEHICLE_SHAPES, personShape, personTraits } from "./shapes.js";

// Umbrellas: a plain scaled copy at the person's position (no bounce).
const UMB_VS = `
attribute vec3 aPos;
attribute vec4 aDir;
attribute vec3 aColor;
uniform float uInvK;
uniform float uExag;
varying vec3 vColor;
varying float vShade;
void main() {
  // x/z are tile units (1/uInvK metres each), y is metres: scale them separately.
  vec3 local = vec3(position.x * uInvK * uExag, position.y * uExag, position.z * uInvK * uExag) * aDir.w;
  vec3 p = local + aPos;
  p.y += 0.25;
  vColor = aColor;
  vShade = 0.72 + 0.34 * clamp((position.y - 1.86) / 0.28, 0.0, 1.0);
  gl_Position = projectionMatrix * modelViewMatrix * vec4(p, 1.0);
}
`;

// A fixed sun-ish light so the faces of the little models read (world x/z, y up).
const LIGHT = "vec3(-0.35, 0.82, -0.45)";

// People. aDir = (cos heading, sin heading, moving 0/1, visibility). aShape.x = walk phase.
// The legs and arms (aSwing.x = +-1, aSwing.y = pivot height) rotate about their hip / shoulder
// pivots by a sine of the shared clock, so nothing is computed per vertex on the CPU. Standing
// (moving = 0) or reduced motion (uSwing = 0) freezes the pose.
const PERSON_VS = `
attribute vec3 aPos;
attribute vec4 aDir;
attribute vec3 aColor;
attribute vec4 aShape;
attribute vec3 aSkin;
attribute vec3 aHair;
attribute float aPart;
attribute vec2 aSwing;
uniform float uWalk;
uniform float uInvK;
uniform float uExag;
uniform float uSwing;
varying vec3 vColor;
varying vec3 vAlt;
varying float vY;
varying float vTh;
varying float vShade;
void main() {
  float walk = aDir.z * uSwing;
  // uWalk is the shared walk phase accumulated on the CPU (its rate follows the exaggeration,
  // so it never jumps while zooming); aShape.x staggers the people.
  float ph = uWalk + aShape.x;
  float ang = sin(ph) * (aSwing.y > 1.2 ? 0.5 : 0.6) * walk * aSwing.x;
  float cs = cos(ang);
  float sn = sin(ang);
  float dy = position.y - aSwing.y;
  vec3 q = position;
  if (aSwing.x != 0.0) {
    q.y = aSwing.y + dy * cs + position.z * sn;
    q.z = position.z * cs - dy * sn;
  }
  q.y += abs(cos(ph)) * 0.03 * walk;
  vec2 f = aDir.xy;
  float lzM = q.z * uExag * aDir.w;
  float lxM = q.x * uExag * aDir.w;
  vec3 p;
  p.x = aPos.x + (f.x * lzM + f.y * lxM) * uInvK;
  p.y = aPos.y + 0.25 + q.y * uExag * aDir.w;
  p.z = aPos.z + (f.y * lzM - f.x * lxM) * uInvK;
  // Part colour: clothes from aColor, trousers a darker mix; the fragment shader swaps in the
  // shoes (below 9 cm) and hands (below 90 cm on a sleeve) by the unposed height.
  vec3 c = aColor;
  vec3 alt = aColor;
  float th = -1.0;
  float id = aPart;
  if (id > 10.5 && id < 11.5) c = aSkin;
  else if (id > 11.5 && id < 12.5) c = aHair;
  else if (id > 12.5 && id < 13.5) { c = mix(aColor * 0.4, vec3(0.16, 0.19, 0.3), 0.55); alt = vec3(0.08, 0.07, 0.07); th = 0.09; }
  else if (id > 13.5) { alt = aSkin; th = 0.9; }
  vColor = c;
  vAlt = alt;
  vY = position.y;
  vTh = th;
  vec3 n = normal;
  if (aSwing.x != 0.0) n = vec3(n.x, n.y * cs + n.z * sn, n.z * cs - n.y * sn);
  vec3 nw = vec3(f.x * n.z + f.y * n.x, n.y, f.y * n.z - f.x * n.x);
  vShade = 0.62 + 0.38 * clamp(dot(nw, normalize(${LIGHT})), 0.0, 1.0);
  gl_Position = projectionMatrix * modelViewMatrix * vec4(p, 1.0);
}
`;

// Vehicles. aPos is the position at the clock, aDir = (cos heading, sin heading, slope, visibility),
// aShape = (width, height, length multipliers); the model's front is +z (the travel direction).
const CAR_VS = `
attribute vec3 aPos;
attribute vec4 aDir;
attribute vec3 aColor;
attribute vec4 aShape;
attribute float aPart;
uniform float uInvK;
uniform float uExag;
varying vec3 vColor;
varying float vPart;
varying float vShade;
void main() {
  vec2 f = aDir.xy;
  float lzM = position.z * aShape.z * uExag * aDir.w;
  float lx = position.x * aShape.x * uInvK * uExag * aDir.w;
  float lz = lzM * uInvK;
  vec3 p;
  p.x = aPos.x + f.x * lz + f.y * lx;
  p.y = aPos.y + 0.2 + position.y * aShape.y * uExag * aDir.w + lzM * aDir.z;
  p.z = aPos.z + f.y * lz - f.x * lx;
  vColor = aColor;
  vPart = aPart;
  vec3 n = normal;
  vec3 nw = vec3(f.x * n.z + f.y * n.x, n.y, f.y * n.z - f.x * n.x);
  vShade = 0.6 + 0.4 * clamp(dot(nw, normalize(${LIGHT})), 0.0, 1.0);
  gl_Position = projectionMatrix * modelViewMatrix * vec4(p, 1.0);
}
`;

// The trains keep their own vertex shader (the original vehicle one): the fragment shader
// colours by the model-space position.
const TRAIN_VS = `
attribute vec3 aPos;
attribute vec4 aDir;
attribute vec3 aColor;
attribute vec4 aShape;
uniform float uInvK;
uniform float uExag;
varying vec3 vColor;
varying vec3 vLocal;
varying float vShade;
void main() {
  vec2 f = aDir.xy;
  float lzM = position.z * aShape.z * uExag * aDir.w;
  float lx = position.x * aShape.x * uInvK * uExag * aDir.w;
  float lz = lzM * uInvK;
  vec3 p;
  p.x = aPos.x + f.x * lz + f.y * lx;
  p.y = aPos.y + 0.2 + position.y * aShape.y * uExag * aDir.w + lzM * aDir.z;
  p.z = aPos.z + f.y * lz - f.x * lx;
  vColor = aColor;
  vLocal = position;
  vShade = 0.8 + 0.22 * step(1.0, position.y);
  gl_Position = projectionMatrix * modelViewMatrix * vec4(p, 1.0);
}
`;

// Moonlit streets are dark blue: lift dark colours a little so the crowd keeps reading.
const FS = `
varying vec3 vColor;
varying float vShade;
uniform float uFade;
uniform float uNight;
void main() {
  vec3 c = vColor * vShade;
  c = c * (1.0 - 0.15 * uNight) + vec3(0.13, 0.14, 0.17) * uNight;
  gl_FragColor = vec4(c, uFade);
}
`;

const PERSON_FS = `
varying vec3 vColor;
varying vec3 vAlt;
varying float vY;
varying float vTh;
varying float vShade;
uniform float uFade;
uniform float uNight;
void main() {
  vec3 c = mix(vColor, vAlt, step(vY, vTh)) * vShade;
  c = c * (1.0 - 0.15 * uNight) + vec3(0.13, 0.14, 0.17) * uNight;
  gl_FragColor = vec4(c, uFade);
}
`;

const CAR_FS = `
varying vec3 vColor;
varying float vPart;
varying float vShade;
uniform float uFade;
uniform float uNight;
void main() {
  float id = vPart;
  vec3 base = vColor;
  float lamp = 0.0;
  vec3 lampCol = vec3(0.0);
  if (id > 0.5 && id < 1.5) base = vec3(0.07, 0.09, 0.13);                       // glass
  else if (id > 1.5 && id < 2.5) base = vColor * 0.72;                           // roof
  else if (id > 2.5 && id < 3.5) base = vec3(0.07, 0.07, 0.08);                  // tyres
  else if (id > 3.5 && id < 4.5) { base = vec3(0.86, 0.86, 0.8); lamp = 1.0; lampCol = vec3(1.0, 0.92, 0.6); }
  else if (id > 4.5 && id < 5.5) { base = vec3(0.45, 0.07, 0.07); lamp = 1.0; lampCol = vec3(1.0, 0.1, 0.08); }
  else if (id > 5.5 && id < 6.5) base = vec3(0.12, 0.12, 0.14);                  // trim
  else if (id > 6.5 && id < 7.5) base = mix(vColor, vec3(0.14, 0.17, 0.26), 0.65); // rider jacket
  else if (id > 7.5 && id < 8.5) base = vec3(0.85, 0.66, 0.52);                  // skin
  else if (id > 8.5 && id < 9.5) base = mix(vColor, vec3(1.0), 0.25);            // helmet
  vec3 c = base * vShade;
  c = c * (1.0 - 0.15 * uNight) + vec3(0.13, 0.14, 0.17) * uNight;
  c = mix(c, lampCol, lamp * uNight * 0.95);
  gl_FragColor = vec4(c, uFade);
}
`;

// A modern passenger unit: white/grey body, a coloured stripe (aColor), a dark skirt and a roof,
// a band of windows (lit warm at night) and a dark windscreen at the cab end.
const TRAIN_FS = `
varying vec3 vColor;
varying vec3 vLocal;
varying float vShade;
uniform float uFade;
uniform float uNight;
void main() {
  float y = vLocal.y;
  vec3 body = vec3(0.90, 0.91, 0.93);
  vec3 c = body;
  c = mix(c, vec3(0.20, 0.21, 0.24), step(y, 0.62));
  c = mix(c, vColor, step(0.78, y) * step(y, 1.22));
  c = mix(c, vec3(0.62, 0.64, 0.68), step(3.45, y));
  float side = step(1.18, abs(vLocal.x));
  float band = step(1.6, y) * step(y, 2.8);
  float pane = step(mod(vLocal.z + 60.0, 3.6), 2.5) * step(abs(vLocal.z), 9.0);
  vec3 glass = mix(vec3(0.10, 0.14, 0.2), vec3(1.0, 0.88, 0.55), uNight);
  c = mix(c, glass, side * band * pane);
  float screen = step(8.6, vLocal.z) * step(1.5, y) * step(y, 3.0);
  c = mix(c, vec3(0.08, 0.1, 0.14), screen);
  c = c * (vShade * 1.0) ;
  c = c * (1.0 - 0.15 * uNight * (1.0 - side * band * pane)) + vec3(0.13, 0.14, 0.17) * uNight * 0.6 * (1.0 - side * band * pane);
  gl_FragColor = vec4(c, uFade);
}
`;
const TRAIN_STRIPES = [[0.78, 0.12, 0.14], [0.12, 0.34, 0.66], [0.1, 0.55, 0.36], [0.92, 0.55, 0.1], [0.45, 0.2, 0.62]];

const PED_PAL = [
  [0.22, 0.45, 0.78],
  [0.80, 0.32, 0.28],
  [0.28, 0.58, 0.34],
  [0.48, 0.36, 0.70],
  [0.30, 0.32, 0.38],
  [0.85, 0.62, 0.22],
  [0.90, 0.88, 0.80],
  [0.82, 0.42, 0.62],
];
const CAR_PAL = [
  [0.75, 0.18, 0.16],
  [0.16, 0.28, 0.55],
  [0.22, 0.22, 0.25],
  [0.85, 0.85, 0.88],
  [0.15, 0.45, 0.38],
  [0.70, 0.72, 0.76],
  [0.92, 0.72, 0.15],
  [0.40, 0.18, 0.45],
  [0.88, 0.45, 0.14],
  [0.35, 0.55, 0.78],
];
const VAN_PAL = [[0.92, 0.92, 0.94], [0.80, 0.82, 0.85], [0.20, 0.35, 0.62], [0.85, 0.80, 0.55], [0.75, 0.22, 0.20]];
const MOTO_PAL = [[0.12, 0.12, 0.14], [0.78, 0.15, 0.12], [0.2, 0.4, 0.75], [0.85, 0.85, 0.2]];
const BIKE_PAL = [[0.95, 0.55, 0.1], [0.2, 0.75, 0.45], [0.95, 0.9, 0.2], [0.3, 0.6, 0.95], [0.9, 0.3, 0.55]];
const UMB_PAL = [[0.12, 0.18, 0.28], [0.7, 0.2, 0.25], [0.2, 0.45, 0.6]];

function colorOf(it, palette) {
  let pal = palette;
  if (it.vehicle === "van") pal = VAN_PAL;
  else if (it.vehicle === "moto") pal = MOTO_PAL;
  else if (it.vehicle === "bike") pal = BIKE_PAL;
  return pal[Math.min(pal.length - 1, Math.floor(it.hue * pal.length))];
}

let personGeo = null;
let vehicleGeos = null;
let umbGeo = null;
let trainCabGeo = null;
let trainMidGeo = null;

export function createCrowd({ world, roads, requestRender, night, trains = true }) {
  const chunks = new Map();
  let dirty = true;
  let lastSig = "";
  let lastZoom = 0;
  let agentsOn = false;
  let trainsOn = trains !== false;
  let trainsActive = false;
  let lastTfade = 0;
  const exagTrain = { value: trainExaggeration(16) };
  const trainPoses = [];
  const trainSt = { s: 0, dir: 1, dwell: false, station: false, v: 0 };
  let counts = { pedestrians: 0, cars: 0, umbrellas: 0, trains: 0 };
  const minuteClock = createMinuteCache();
  let rainCache = false;
  let rainValidUntil = 0;
  // Shared by every fleet, so one write per frame moves them all.
  const uNight = { value: 0 };
  const exagPed = { value: crowdExaggeration(16, "ped") };
  const exagCar = { value: crowdExaggeration(16, "car") };
  // 1 lets the people swing their legs and arms, 0 holds the pose (reduced motion).
  const uSwing = { value: 1 };
  // Shared walk phase (radians), advanced per frame at a stride rate that follows the exaggeration.
  const uWalk = { value: 0 };
  let lastWalkMs = 0;
  const scratch = { x: 0, y: 0, z: 0, h: 0, slope: 0, vis: 1, moving: 0, state: 0 };

  function geos() {
    if (!personGeo) {
      personGeo = shapeGeometry(personShape());
      personGeo.userData.shared = true;
      vehicleGeos = {};
      for (const name of Object.keys(VEHICLE_SHAPES)) {
        vehicleGeos[name] = shapeGeometry(VEHICLE_SHAPES[name]());
        vehicleGeos[name].userData.shared = true;
      }
      umbGeo = umbrellaGeometry();
      umbGeo.userData.shared = true;
      trainCabGeo = trainCarGeometry(true, TRAIN.carLenM);
      trainMidGeo = trainCarGeometry(false, TRAIN.carLenM);
    }
  }

  // The cells of each chunk the view needs, as {rec, range}.
  function wanted(frame, fade, tfade) {
    const out = [];
    if (fade <= 0 && !(tfade > 0)) return out;
    const lon = frame?.lon ?? 0;
    const lat = frame?.lat ?? 0;
    const w = typeof window !== "undefined" ? window.innerWidth : 1200;
    const h = typeof window !== "undefined" ? window.innerHeight : 800;
    const radius = crowdRadiusM(frame?.zoom ?? 16, lat, w, h);
    const tx = lonToTileX(lon, TILE_Z);
    const ty = latToTileY(lat, TILE_Z);
    for (const rec of chunks.values()) {
      if (!rec.segs.length && !(tfade > 0 && rec.chains.length)) continue;
      const range = viewCellRange(tx - rec.x, ty - rec.y, radius, rec.cal.k);
      if (range) out.push({ rec, range });
    }
    return out;
  }

  function signature(list, minute, rain, zoom, tfade) {
    let s = minute + (rain ? "r" : "d") + (zoom >= CROWD_ZOOM ? "z" : "-") + (tfade > 0 ? "t" : "-");
    for (let i = 0; i < list.length; i++) {
      const r = list[i].range;
      s += `|${list[i].rec.key}:${r.cx0},${r.cx1},${r.cz0},${r.cz1}`;
    }
    return s;
  }

  function cellsOf(rec, range, map) {
    const { n } = cellGrid(rec.cal.k);
    const out = [];
    for (let cz = range.cz0; cz <= range.cz1; cz++) {
      for (let cx = range.cx0; cx <= range.cx1; cx++) {
        const cell = map.get(cz * n + cx);
        if (cell) out.push(cell);
      }
    }
    return out;
  }

  // Itineraries are cached per (kind, cell, index): the density changes with the hour,
  // the journeys of the agents that stay do not.
  function itinerariesFor(rec, kind, cells, dens) {
    const out = [];
    let graph = rec.graphs[kind];
    if (!graph) {
      graph = buildRoadGraph(kind === "car" ? rec.carRuns : rec.pedRuns, rec.cal.k);
      rec.graphs[kind] = graph;
    }
    if (rec.itCache.size > 4000) rec.itCache.clear();
    for (let j = 0; j < cells.length; j++) {
      const cell = cells[j];
      const key = `${rec.key}#${cell.id}`;
      const n = cellAgentCount(dens * cell.lenM, key, kind);
      for (let i = 0; i < n; i++) {
        const ck = `${kind}|${cell.id}|${i}`;
        let it = rec.itCache.get(ck);
        if (it === undefined) {
          it = itineraryFor(graph, cell.runs, key, i, kind, rec.env);
          rec.itCache.set(ck, it);
        }
        if (it) out.push(it);
      }
    }
    return out;
  }

  function rebuild(frame, list, minute) {
    geos();
    const zoom = frame?.zoom ?? 0;
    const ms = asMs(frame?.time);
    const parts = localParts(ms, world.tz || "UTC");
    const wx = world.wx || weatherCrowd(world.metrics?.weather);
    const budget = crowdBudget({
      avatarsPresent: world.metrics?.avatars_present ?? world.metrics?.avatarsPresent ?? 0,
      businessCount: world.metrics?.business_count ?? world.metrics?.businessCount ?? 0,
      hour: parts.hour,
      minute: parts.minute,
      raining: !!wx.raining,
      wet: !!wx.wet,
      zoom,
    });
    const fade = zoomFade(zoom);
    const active = new Set();
    let pedLen = 0;
    let carLen = 0;
    const picked = [];
    for (let i = 0; i < list.length; i++) {
      const { rec, range } = list[i];
      const pc = cellsOf(rec, range, rec.pedCells);
      const cc = cellsOf(rec, range, rec.carCells);
      for (let j = 0; j < pc.length; j++) pedLen += pc[j].lenM;
      for (let j = 0; j < cc.length; j++) carLen += cc[j].lenM;
      picked.push({ rec, pc, cc });
      active.add(rec);
    }
    const pedDens = pedLen > 0 ? Math.min(budget.pedDensity, MAX_PEDS / pedLen) : 0;
    const carDens = carLen > 0 ? Math.min(budget.carDensity, MAX_CARS / carLen) : 0;
    for (const rec of chunks.values()) if (!active.has(rec)) clearMeshes(rec);
    let peds = 0;
    let cars = 0;
    let umbs = 0;
    let trainCount = 0;
    const tfadeNow = trainsOn ? zoomFadeTrain(zoom) : 0;
    for (let i = 0; i < picked.length; i++) {
      const { rec, pc, cc } = picked[i];
      clearMeshes(rec);
      const k = rec.cal.k;
      const pedIts = itinerariesFor(rec, "ped", pc, pedDens);
      const carIts = itinerariesFor(rec, "car", cc, carDens);
      peds += pedIts.length;
      cars += carIts.length;
      const add = (fleet) => {
        if (!fleet) return;
        rec.root.add(fleet.mesh);
        rec.fleets.push(fleet);
      };
      add(makeFleet(personGeo, pedIts, k, exagPed, uNight, "ped", PED_PAL, "ped", uSwing, uWalk));
      if (budget.umbrellas && pedIts.length) {
        umbs += pedIts.length;
        add(makeFleet(umbGeo, pedIts, k, exagPed, uNight, "umb", UMB_PAL, "umb", uSwing, uWalk));
      }
      // One fleet (one draw) per vehicle class: each class has its own model.
      for (const name of Object.keys(vehicleGeos)) {
        const list = carIts.filter((it) => (VEHICLE_SHAPES[it.vehicle] ? it.vehicle : "car") === name);
        add(makeFleet(vehicleGeos[name], list, k, exagCar, uNight, "veh", CAR_PAL, "car", uSwing, uWalk));
      }
      if (trainsOn && zoom >= TRAIN_ZOOM && rec.chains.length) {
        const list2 = [];
        for (let c = 0; c < rec.chains.length; c++) {
          const ch = rec.chains[c];
          const ts = trainsForChain(ch.chain, ch.stops, k, `${rec.key}#${c}`, parts.hour, parts.minute);
          for (let t = 0; t < ts.length; t++) list2.push(ts[t]);
        }
        trainCount += list2.length;
        add(makeTrainFleet(trainCabGeo, list2, "cab", k, exagTrain, uNight));
        add(makeTrainFleet(trainMidGeo, list2, "mid", k, exagTrain, uNight));
      }
      applyFade(rec, fade, tfadeNow);
    }
    counts = { pedestrians: peds, cars, umbrellas: umbs, trains: trainCount };
    trainsActive = trainCount > 0 && tfadeNow > 0;
    agentsOn = peds + cars > 0 && fade > 0;
    dirty = false;
    requestRender();
    return { pedestrians: peds, cars, umbrellas: umbs, budget };
  }

  function applyFade(rec, fade, tfade) {
    for (let i = 0; i < rec.fleets.length; i++) {
      const f = rec.fleets[i];
      const v = f.kind === "train" ? tfade : fade;
      f.mesh.visible = v > 0.001;
      f.fade.value = v;
      if (f.kind !== "train") f.mesh.material.depthWrite = v >= 0.999;
    }
  }

  // Evaluate every itinerary at the clock and upload positions and headings.
  function place(sec) {
    for (const rec of chunks.values()) {
      for (let i = 0; i < rec.fleets.length; i++) {
        const f = rec.fleets[i];
        if (!f.mesh.visible) continue;
        const pos = f.aPos.array;
        const dir = f.aDir.array;
        if (f.kind === "train") {
          const pitch = (TRAIN.carLenM + TRAIN.gapM) * exagTrain.value;
          let idx = 0;
          for (let t = 0; t < f.trains.length; t++) {
            const tr = f.trains[t];
            trainStateAt(tr, sec, trainSt);
            trainCarPoses(tr.chain, tr.n, trainSt.s, trainSt.dir, pitch, trainPoses);
            for (let c = 0; c < tr.n; c++) {
              const p = trainPoses[c];
              if (p.cab !== (f.role === "cab")) continue;
              pos[idx * 3] = p.x;
              pos[idx * 3 + 1] = p.y;
              pos[idx * 3 + 2] = p.z;
              dir[idx * 4] = Math.cos(p.h);
              dir[idx * 4 + 1] = Math.sin(p.h);
              dir[idx * 4 + 2] = p.slope;
              dir[idx * 4 + 3] = 1;
              idx++;
            }
          }
          f.aPos.needsUpdate = true;
          f.aDir.needsUpdate = true;
          continue;
        }
        const its = f.its;
        for (let j = 0; j < its.length; j++) {
          const o = itineraryAt(its[j], sec, scratch);
          pos[j * 3] = o.x;
          pos[j * 3 + 1] = o.y;
          pos[j * 3 + 2] = o.z;
          dir[j * 4] = Math.cos(o.h);
          dir[j * 4 + 1] = Math.sin(o.h);
          dir[j * 4 + 2] = f.mode === "veh" ? o.slope : o.moving;
          dir[j * 4 + 3] = o.vis;
        }
        f.aPos.needsUpdate = true;
        f.aDir.needsUpdate = true;
      }
    }
  }

  return {
    id: "crowd",
    onChunk(key, info, group) {
      const ingested = ingestRoads(roads, key, info);
      const root = new THREE.Group();
      root.name = "crowd";
      group.add(root);
      const k = ingested.cal.k;
      const cal = ingested.cal;
      const heightAt = typeof info.heightAt === "function" ? info.heightAt : null;
      // Nobody walks or drives over water (off a bridge): the chunk's water raster decides.
      const water = info.water && info.water.n ? info.water : null;
      const waterAt = water ? (x, z) => water.at(x, z) : null;
      const pedRuns = dryRuns(filterSegs(ingested.segs, "ped"), waterAt, k);
      const carRuns = dryRuns(filterSegs(ingested.segs, "car"), waterAt, k);
      chunks.set(key, {
        key, x: info.x, y: info.y, group, root, fleets: [],
        cal, segs: ingested.segs, pedRuns, carRuns,
        pedCells: bucketRuns(pedRuns, k),
        carCells: bucketRuns(carRuns, k),
        graphs: { ped: null, car: null },
        itCache: new Map(),
        // Rail chains with the stations beside them (trains).
        chains: chainRails(ingested.rails, k).map((chain) => ({ chain, stops: stationStops(chain, info.stations, k) })),
        // Terrain beside the road (spots off the carriageway) and the water test.
        env: {
          groundAt: heightAt
            ? (x, z) => {
                const ll = cal.unproject(x, z);
                return heightAt(ll.lon, ll.lat);
              }
            : null,
          waterAt,
          // Waiting spots stay out of the street a path ends on.
          roadAt: makeCarriageTest(ingested.segs.filter((r) => roadUsable(r.cls, "car", r.sub, r.ramp) && !roadRule(r.cls, r.sub).bike), k),
        },
      });
      dirty = true;
    },
    offChunk(key) {
      const rec = chunks.get(key);
      if (!rec) return;
      roads.remove(key);
      clearMeshes(rec);
      disposeTree(rec.root);
      chunks.delete(key);
      dirty = true;
    },
    update(frame) {
      const zoom = frame?.zoom ?? 0;
      const ms = asMs(frame?.time);
      const minute = minuteClock.get(ms, world.tz);
      let rain = rainCache;
      if (ms >= rainValidUntil || ms < rainValidUntil - 10000) {
        const wx = world.wx || weatherCrowd(world.metrics?.weather);
        rain = !!wx.raining;
        rainCache = rain;
        rainValidUntil = ms + 5000;
      }
      const fade = zoomFade(zoom);
      const tfade = trainsOn ? zoomFadeTrain(zoom) : 0;
      // The crowd follows the view, so this runs on pans too (it cannot rely on onStore,
      // which the layer host skips for view-only changes).
      const list = wanted(frame, fade, tfade);
      const sig = signature(list, minute, rain, zoom, tfade);
      const fadeChanged = fade !== zoomFade(lastZoom) || tfade !== lastTfade;
      lastTfade = tfade;
      // wantsFrames() reads lastZoom, and rebuild() pokes the frame scheduler: set it first,
      // or the scheduler sees the old zoom and never starts the loop (the crowd then froze
      // until the next input).
      lastZoom = zoom;
      if (dirty || sig !== lastSig) {
        lastSig = sig;
        rebuild(frame, list, minute);
      } else if (fadeChanged) {
        for (const rec of chunks.values()) applyFade(rec, fade, tfade);
      }
      exagPed.value = crowdExaggeration(zoom, "ped");
      exagCar.value = crowdExaggeration(zoom, "car");
      exagTrain.value = trainExaggeration(zoom);
      uSwing.value = prefersReducedMotion() ? 0 : 1;
      const dtWalk = lastWalkMs ? Math.min(0.25, Math.max(0, (ms - lastWalkMs) / 1000)) : 0;
      lastWalkMs = ms;
      uWalk.value = (uWalk.value + dtWalk * (6 / Math.sqrt(exagPed.value))) % (Math.PI * 2);
      uNight.value = Math.min(1, Math.max(0, Number(night ? night() : 0) || 0));
      const sec = crowdClock(ms);
      for (const rec of chunks.values()) {
        for (let i = 0; i < rec.fleets.length; i++) rec.fleets[i].uTime.value = sec;
      }
      if (fade > 0 || tfade > 0) place(ms / 1000);
      agentsOn = fade > 0 && counts.pedestrians + counts.cars > 0;
      trainsActive = tfade > 0 && counts.trains > 0;
    },
    markDirty() { dirty = true; },
    wantsFrames() { return (agentsOn && lastZoom >= CROWD_ZOOM) || (trainsActive && lastZoom >= TRAIN_ZOOM); },
    /** Switch the generic procedural trains (plan 36 replaces them with timetabled ones). */
    setTrains(on) { trainsOn = !!on; dirty = true; },
    trainsEnabled() { return trainsOn; },
    counts() { return { ...counts }; },
    dispose() {
      for (const rec of chunks.values()) {
        clearMeshes(rec);
        disposeTree(rec.root);
      }
      chunks.clear();
    },
  };
}

function filterSegs(segs, kind) {
  const out = [];
  for (let i = 0; i < segs.length; i++) {
    if (roadUsable(segs[i].cls, kind, segs[i].sub, segs[i].ramp)) out.push(segs[i]);
  }
  return out;
}

function releaseFleet(fleet) {
  if (!fleet) return;
  const mesh = fleet.mesh;
  const geo = mesh.geometry;
  // The model's own attributes belong to the shared base geometry: detach before dispose.
  for (const name of SHARED_ATTRS) {
    const attr = geo.getAttribute(name);
    if (attr && attr.userData && attr.userData.sharedBase) geo.deleteAttribute(name);
  }
  const index = geo.getIndex();
  if (index && index.userData && index.userData.sharedBase) geo.setIndex(null);
  geo.dispose();
  mesh.material.dispose();
  mesh.removeFromParent();
}

function clearMeshes(rec) {
  for (let i = 0; i < rec.fleets.length; i++) releaseFleet(rec.fleets[i]);
  rec.fleets.length = 0;
}

const SHARED_ATTRS = ["position", "normal", "aPart", "aSwing"];

// mode: "ped" (walking people), "umb" (umbrellas), "veh" (a vehicle class).
function makeFleet(base, its, k, exag, uNight, mode, palette, kind, uSwing, uWalk) {
  const n = its.length;
  if (!n) return null;
  const veh = mode === "veh";
  const geo = new THREE.InstancedBufferGeometry();
  for (const name of SHARED_ATTRS) {
    if (mode === "umb" && name !== "position") continue;
    const attr = base.getAttribute(name);
    if (!attr) continue;
    if (!attr.userData) attr.userData = {};
    attr.userData.sharedBase = true;
    geo.setAttribute(name, attr);
  }
  const index = base.getIndex();
  if (index) {
    if (!index.userData) index.userData = {};
    index.userData.sharedBase = true;
    geo.setIndex(index);
  }
  const aColor = new Float32Array(n * 3);
  const aShape = new Float32Array(n * 4);
  const person = mode === "ped";
  const aSkin = person ? new Float32Array(n * 3) : null;
  const aHair = person ? new Float32Array(n * 3) : null;
  for (let i = 0; i < n; i++) {
    const it = its[i];
    const col = colorOf(it, palette);
    aColor[i * 3] = col[0];
    aColor[i * 3 + 1] = col[1];
    aColor[i * 3 + 2] = col[2];
    // The vehicle models are authored at real size: no per-class scaling any more.
    aShape[i * 4] = 1;
    aShape[i * 4 + 1] = 1;
    aShape[i * 4 + 2] = 1;
    if (person) {
      const t = personTraits(it);
      aShape[i * 4] = t.phase;
      aSkin.set(t.skin, i * 3);
      aHair.set(t.hair, i * 3);
    }
  }
  const aPos = new THREE.InstancedBufferAttribute(new Float32Array(n * 3), 3);
  const aDir = new THREE.InstancedBufferAttribute(new Float32Array(n * 4), 4);
  aPos.setUsage(THREE.DynamicDrawUsage);
  aDir.setUsage(THREE.DynamicDrawUsage);
  geo.setAttribute("aPos", aPos);
  geo.setAttribute("aDir", aDir);
  geo.setAttribute("aColor", new THREE.InstancedBufferAttribute(aColor, 3));
  geo.setAttribute("aShape", new THREE.InstancedBufferAttribute(aShape, 4));
  if (person) {
    geo.setAttribute("aSkin", new THREE.InstancedBufferAttribute(aSkin, 3));
    geo.setAttribute("aHair", new THREE.InstancedBufferAttribute(aHair, 3));
  }
  geo.instanceCount = n;
  const uTime = { value: 0 };
  const uFade = { value: 1 };
  const uniforms = { uTime, uInvK: { value: k > 0 ? 1 / k : 1 }, uExag: exag, uNight, uFade };
  if (person) {
    uniforms.uSwing = uSwing;
    uniforms.uWalk = uWalk;
  }
  const mat = new THREE.ShaderMaterial({
    uniforms,
    vertexShader: veh ? CAR_VS : person ? PERSON_VS : UMB_VS,
    fragmentShader: veh ? CAR_FS : person ? PERSON_FS : FS,
    transparent: true,
    // Multi-part models need their own depth, or a far limb paints over a near one.
    depthWrite: true,
  });
  const mesh = new THREE.Mesh(geo, mat);
  mesh.frustumCulled = false;
  mesh.renderOrder = 4;
  return { mesh, uTime, fade: uFade, kind, its, aPos, aDir, mode };
}

// The cars of the trains of one chunk: `role` "cab" are the two driving cars of each unit, "mid" the rest.
function makeTrainFleet(base, trainList, role, k, exag, uNight) {
  let n = 0;
  for (let i = 0; i < trainList.length; i++) n += role === "cab" ? 2 : Math.max(0, trainList[i].n - 2);
  if (!n) return null;
  const geo = new THREE.InstancedBufferGeometry();
  const pos = base.getAttribute("position");
  if (!pos.userData) pos.userData = {};
  pos.userData.sharedBase = true;
  geo.setAttribute("position", pos);
  const aColor = new Float32Array(n * 3);
  const aShape = new Float32Array(n * 4).fill(1);
  let o = 0;
  for (let i = 0; i < trainList.length; i++) {
    const t = trainList[i];
    const cnt = role === "cab" ? 2 : Math.max(0, t.n - 2);
    const col = TRAIN_STRIPES[Math.min(TRAIN_STRIPES.length - 1, Math.floor(t.hue * TRAIN_STRIPES.length))];
    for (let c = 0; c < cnt; c++, o++) {
      aColor[o * 3] = col[0];
      aColor[o * 3 + 1] = col[1];
      aColor[o * 3 + 2] = col[2];
    }
  }
  const aPos = new THREE.InstancedBufferAttribute(new Float32Array(n * 3), 3);
  const aDir = new THREE.InstancedBufferAttribute(new Float32Array(n * 4), 4);
  aPos.setUsage(THREE.DynamicDrawUsage);
  aDir.setUsage(THREE.DynamicDrawUsage);
  geo.setAttribute("aPos", aPos);
  geo.setAttribute("aDir", aDir);
  geo.setAttribute("aColor", new THREE.InstancedBufferAttribute(aColor, 3));
  geo.setAttribute("aShape", new THREE.InstancedBufferAttribute(aShape, 4));
  geo.instanceCount = n;
  const uTime = { value: 0 };
  const uFade = { value: 1 };
  const mat = new THREE.ShaderMaterial({
    uniforms: { uTime, uInvK: { value: k > 0 ? 1 / k : 1 }, uExag: exag, uNight, uFade },
    vertexShader: TRAIN_VS,
    fragmentShader: TRAIN_FS,
    transparent: true,
    depthWrite: true,
    side: THREE.DoubleSide,
  });
  const mesh = new THREE.Mesh(geo, mat);
  mesh.frustumCulled = false;
  mesh.renderOrder = 4;
  return { mesh, uTime, fade: uFade, kind: "train", role, trains: trainList, aPos, aDir };
}

export const CROWD_CAPS = { pedestrians: MAX_PEDS, cars: MAX_CARS };

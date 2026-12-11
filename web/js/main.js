import * as THREE from "/js/vendor/three.module.js";
import {
  MAX_ZOOM,
  MIN_ZOOM,
  clampLat,
  dataZoomFor,
  exaggeration,
  latFromMercatorY,
  latToTileY,
  lonToTileX,
  orthoSizeFor,
  STREET_BLEND_LEN,
  STREET_BLEND_START,
  tileXToLon,
  verticalScale,
  wrapLon,
} from "./coords.js";
import { createFeatures } from "./features.js";
import { createCity } from "./city/chunks.js";
import { createTerrain } from "./terrain.js";
import { installLayers } from "./layers/index.js";
import { createWeather } from "./weather/weather.js";
import { createWeatherFx } from "./weather/fx.js";
import { createDayNight } from "./city/daynight.js";
import { chipIconAt, defaultUnit, formatTemp, readUnit, writeUnit } from "./weather/chip.js";
import { clock } from "./clock.js";
import { t } from "./i18n.js";
import { mapPickActive, deliverMapPick } from "./game/mappick.js";
import { DEFAULT_PITCH, clampPitch, eyeOffset, formatHash, groundStretch, parseHash } from "./city/view.js";

const PLACES = [
  ["Budapest — Parliament", 19.0457, 47.5071, 15.5],
  ["Manhattan — Midtown", -73.9857, 40.758, 15.5],
  ["Paris — Eiffel Tower", 2.2945, 48.8584, 15.5],
  ["San Francisco — Downtown", -122.401, 37.7899, 15.5],
  ["Tokyo — Shinjuku", 139.7005, 35.69, 15.5],
  ["Monaco", 7.4246, 43.7384, 15.7],
  ["World", 12, 18, 2],
  ["Mid-Atlantic Ridge", -33, 26, 4.7],
  ["Mariana Trench", 142.6, 12.2, 5.4],
  ["Mediterranean", 18, 35, 5.3],
  ["Nile", 31.2, 22, 5.5],
  ["Amazon", -60, -3.2, 5.7],
  ["Great Lakes", -84.6, 45.4, 6.3],
  ["Japan", 138.4, 36.4, 6.5],
  ["Alps", 8.6, 46.4, 7.7],
  ["Himalayas", 86.9, 28.15, 7.9],
  ["Grand Canyon", -112.14, 36.2, 10.3],
  ["East Africa", 35.6, 0.4, 6.4],
  ["Csömör", 19.2215, 47.5606, 16.55],
  ["Pilisvörösvár", 18.9106, 47.6139, 16.55],
];

const DEFAULT_AZIMUTH = Math.PI / 4;
const PITCH_PER_PX = 0.006; // rad per pixel of vertical drag

const canvas = document.querySelector("#view");
const coordsEl = document.querySelector("#coords");
const elevEl = document.querySelector("#elev");
const reliefEl = document.querySelector("#relief");
const statusEl = document.querySelector("#status");
const zoomSlider = document.querySelector("#zoom");
const placeSelect = document.querySelector("#place");
const compass = document.querySelector("#compass");
const veil = document.querySelector("#veil");

const START = PLACES[0];
const adminPick = new URLSearchParams(location.search).get("admin_pick") === "1";
const view = {
  lon: START[1],
  lat: START[2],
  zoom: START[3],
  azimuth: DEFAULT_AZIMUTH,
  pitch: DEFAULT_PITCH, // camera elevation above the horizon, rad
};

const timing = { chunkAdded: 0, firstChunk: 0, firstTick: 0 }; // ms since navigation start
let fly = null;
let spin = null;
let gateOrbit = 0; // rad/s while the landing gate is up
let gateActive = false;
let lastOrbitAt = 0;
let interacted = false;

const renderer = new THREE.WebGLRenderer({ canvas, antialias: true });
renderer.outputColorSpace = THREE.SRGBColorSpace;
renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 1.75));

const skyCanvas = document.createElement("canvas");
skyCanvas.width = 4;
skyCanvas.height = 512;
const skyTex = new THREE.CanvasTexture(skyCanvas);
skyTex.colorSpace = THREE.SRGBColorSpace;
function lerpHex(a, b, t) {
  const ar = parseInt(a.slice(1, 3), 16);
  const ag = parseInt(a.slice(3, 5), 16);
  const ab = parseInt(a.slice(5, 7), 16);
  const br = parseInt(b.slice(1, 3), 16);
  const bg = parseInt(b.slice(3, 5), 16);
  const bb = parseInt(b.slice(5, 7), 16);
  const h = (n) => Math.round(n).toString(16).padStart(2, "0");
  return `#${h(ar + (br - ar) * t)}${h(ag + (bg - ag) * t)}${h(ab + (bb - ab) * t)}`;
}
function paintSky(night) {
  const g = skyCanvas.getContext("2d");
  const grd = g.createLinearGradient(0, 0, 0, 512);
  grd.addColorStop(0, lerpHex("#8eb7dc", "#1a2a48", night));
  grd.addColorStop(0.42, lerpHex("#d5e4f0", "#243452", night));
  grd.addColorStop(0.78, lerpHex("#e7efe4", "#2a3044", night));
  grd.addColorStop(1, lerpHex("#e6dcc8", "#222838", night));
  g.fillStyle = grd;
  g.fillRect(0, 0, 4, 512);
  skyTex.needsUpdate = true;
}
function skyTexture() {
  paintSky(0);
  return skyTex;
}

const scene = new THREE.Scene();
scene.background = skyTexture();

const camera = new THREE.OrthographicCamera(-1, 1, 1, -1, 0.1, 4000);
const hemi = new THREE.HemisphereLight(0xd7ecff, 0x8d7b64, 0.72);
scene.add(hemi);
const sun = new THREE.DirectionalLight(0xfff6ea, 1.65);
sun.position.set(-0.62, 1.05, -0.42);
scene.add(sun);
const fill = new THREE.DirectionalLight(0xc9d7ea, 0.38);
fill.position.set(0.7, 0.45, 0.85);
scene.add(fill);

// Open water beyond the mercator sheet, so the isometric frame does not
// fall off into the sky at the poles or between wrap copies.
const voidSea = new THREE.Mesh(
  new THREE.PlaneGeometry(1, 1),
  new THREE.MeshLambertMaterial({ color: 0x0c4e86 }),
);
voidSea.rotation.x = -Math.PI / 2;
voidSea.renderOrder = -2;
scene.add(voidSea);

const terrain = createTerrain(scene);
const features = createFeatures(scene);
const city = createCity({ renderer, scene, camera, terrain, sun, lights: { hemi, fill } });
const dayNight = createDayNight({ scene, camera });
const weather = createWeather();
const wxFx = createWeatherFx({ scene, camera, renderer, weather, city });
let featuresReady = false;
let featuresError = "";
let featuresRequested = false;
// Rivers, lakes and sea names are only needed by globe mode, so they are
// fetched the first time the globe is shown, not on the city start path.
function requestFeatures() {
  if (featuresRequested) return;
  featuresRequested = true;
  features.ensureLoaded().then(
    () => {
      featuresReady = true;
    },
    (err) => {
      featuresError = err?.message || "Water data failed to load";
    },
  );
}

const raycaster = new THREE.Raycaster();
const sea = new THREE.Plane(new THREE.Vector3(0, 1, 0), 0);
const ndc = new THREE.Vector2();
const hit = new THREE.Vector3();
const north = new THREE.Vector3();

for (const [name] of PLACES) {
  const opt = document.createElement("option");
  opt.value = name;
  opt.textContent = name;
  placeSelect.append(opt);
}
placeSelect.value = START[0];
zoomSlider.min = String(MIN_ZOOM);
zoomSlider.max = String(MAX_ZOOM);
zoomSlider.step = "0.01";

function frameState() {
  const zoom = view.zoom;
  const dataZoom = dataZoomFor(zoom);
  const aspect = canvas.clientWidth / Math.max(1, canvas.clientHeight);
  const orthoSize = orthoSizeFor(zoom);
  return {
    lon: view.lon,
    lat: view.lat,
    zoom,
    azimuth: view.azimuth,
    pitch: view.pitch,
    dataZoom,
    aspect,
    orthoSize,
    verticalScale: verticalScale(zoom, view.lat),
    halfReach: Math.hypot((orthoSize / 2) * groundStretch(view.pitch), (orthoSize / 2) * aspect) + 2.6,
    cx: lonToTileX(view.lon, dataZoom),
    cy: latToTileY(view.lat, dataZoom),
    canvasHeight: canvas.clientHeight,
  };
}

function focusHeight(state) {
  // Street level sits hundreds of meters above the sea. Aim there once the
  // view is a neighborhood, so a house is not clipped off the top of the frame.
  const x = Math.min(1, Math.max(0, (state.zoom - STREET_BLEND_START) / STREET_BLEND_LEN));
  const blend = x * x * (3 - 2 * x);
  if (blend <= 0) return 0;
  const meters = Math.max(0, terrain.sample(state.lon, state.lat) || 0);
  return (meters / 9000) * state.verticalScale * blend;
}

function updateCamera(state) {
  const ground = focusHeight(state);
  camera.position
    .set(...eyeOffset(view.pitch, view.azimuth, 120));
  camera.position.y += ground;
  camera.up.set(0, 1, 0);
  camera.lookAt(0, ground, 0);
  sea.constant = -ground;
  const h = state.orthoSize / 2;
  camera.left = -h * state.aspect;
  camera.right = h * state.aspect;
  camera.top = h;
  camera.bottom = -h;
  camera.updateProjectionMatrix();
  camera.updateMatrixWorld();
}

// The canvas size comes from a ResizeObserver: reading clientWidth every frame forces layout.
let cssW = canvas.clientWidth;
let cssH = canvas.clientHeight;
if (typeof ResizeObserver === "function") {
  new ResizeObserver((entries) => {
    const box = entries[entries.length - 1].contentRect;
    cssW = Math.round(box.width);
    cssH = Math.round(box.height);
  }).observe(canvas);
}

let sizeKey = "";
function resize() {
  const w = cssW;
  const h = cssH;
  if (w === 0 || h === 0) return;
  // Resizing clears the canvas, so only do it when something changed.
  const key = `${w}x${h}@${window.devicePixelRatio}`;
  if (key === sizeKey) return;
  sizeKey = key;
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 1.75));
  renderer.setSize(w, h, false);
  needsRender = true;
}

function groundOffset(clientX, clientY) {
  const rect = canvas.getBoundingClientRect();
  ndc.x = ((clientX - rect.left) / rect.width) * 2 - 1;
  ndc.y = -((clientY - rect.top) / rect.height) * 2 + 1;
  raycaster.setFromCamera(ndc, camera);
  if (!raycaster.ray.intersectPlane(sea, hit)) return null;
  return hit.clone();
}

function lonLatAt(offset, state) {
  const n = 2 ** state.dataZoom;
  return {
    lon: wrapLon(state.lon + (offset.x / n) * 360),
    lat: clampLat(latFromMercatorY(Math.min(0.999999, Math.max(0.000001, (state.cy + offset.z) / n)))),
  };
}

function centerOn(target, offset) {
  const state = frameState();
  const n = 2 ** state.dataZoom;
  const cx = lonToTileX(target.lon, state.dataZoom) - offset.x;
  let cy = latToTileY(target.lat, state.dataZoom) - offset.z;
  cy = Math.min(n - 1e-4, Math.max(1e-4, cy));
  view.lon = wrapLon(tileXToLon(cx, state.dataZoom));
  view.lat = latFromMercatorY(cy / n);
}

function flyTo(lon, lat, zoom) {
  const dlon = wrapLon(lon - view.lon);
  fly = {
    lon0: view.lon,
    dlon,
    lat0: view.lat,
    lat1: lat,
    z0: view.zoom,
    z1: zoom,
    t0: performance.now(),
    dur: 780,
  };
}

function stepMotion(now) {
  view.pitch = clampPitch(view.pitch, view.zoom);
  if (gateOrbit && !fly) {
    if (lastOrbitAt) view.azimuth += gateOrbit * Math.min(0.1, (now - lastOrbitAt) / 1000);
    lastOrbitAt = now;
  } else {
    lastOrbitAt = 0;
  }
  if (fly) {
    const t = Math.min(1, (now - fly.t0) / fly.dur);
    const e = t * t * (3 - 2 * t);
    view.lon = wrapLon(fly.lon0 + fly.dlon * e);
    view.lat = fly.lat0 + (fly.lat1 - fly.lat0) * e;
    view.zoom = fly.z0 + (fly.z1 - fly.z0) * e;
    if (t >= 1) fly = null;
  }
  if (spin) {
    const t = Math.min(1, (now - spin.t0) / spin.dur);
    const e = t * t * (3 - 2 * t);
    view.azimuth = spin.from + (spin.to - spin.from) * e;
    if (spin.pitchTo !== undefined) view.pitch = spin.pitchFrom + (spin.pitchTo - spin.pitchFrom) * e;
    if (t >= 1) {
      view.azimuth = spin.to;
      if (spin.pitchTo !== undefined) view.pitch = spin.pitchTo;
      spin = null;
    }
  }
}

function fmtCoord(v, pos, neg) {
  const hemi = t(v >= 0 ? pos : neg);
  const a = Math.abs(v);
  const d = Math.floor(a);
  const m = Math.floor((a - d) * 60);
  return `${d}°${String(m).padStart(2, "0")}′ ${hemi}`;
}

// DOM writes cost style recalculation even when the value is the same, so only write changes.
function setText(el, value) {
  if (el.textContent !== value) el.textContent = value;
}

let lastCompass = "";
function updateHud(state) {
  setText(coordsEl, `${fmtCoord(view.lat, "map.north", "map.south")}   ${fmtCoord(view.lon, "map.east", "map.west")}`);
  const meters = terrain.sample(view.lon, view.lat);
  const rounded = Math.round(meters);
  setText(elevEl, rounded < 0
    ? t("map.belowSea", { n: Math.abs(rounded) })
    : t("map.meters", { n: rounded }));
  const ex = exaggeration(view.zoom, view.lat);
  setText(reliefEl, t("map.relief", { n: ex >= 10 ? Math.round(ex) : ex.toFixed(1) }));
  if (document.activeElement !== zoomSlider && zoomSlider.value !== String(view.zoom)) zoomSlider.value = String(view.zoom);
  north.set(0, 0, -1).transformDirection(camera.matrixWorldInverse);
  const rot = `rotate(${Math.atan2(north.x, north.y).toFixed(4)}rad)`;
  if (rot !== lastCompass) {
    lastCompass = rot;
    compass.style.transform = rot;
  }
  if (featuresError) setText(statusEl, featuresError);
  else if (featuresRequested && !featuresReady) setText(statusEl, t("map.loadingWater"));
  else if (city.busy) setText(statusEl, t("map.buildingCity"));
  else if (terrain.loading) setText(statusEl, t("map.loadingTerrain", { n: terrain.loading }));
  else setText(statusEl, "");
  if (terrain.revision > 0 || city.loaded > 0) veil.classList.add("hide");
  if (!city.lodGround) requestFeatures();
  syncHud(state);
}

// ---- session (T19) + HUD ---------------------------------------------------
let api = null;
let rt = null;
let store = null;
let hud = null;
let pickGen = 0;
let watchedKey = "";
let lastViewPush = 0;
const lowFxBox = document.querySelector("#low-fx");
if (lowFxBox) {
  lowFxBox.checked = wxFx.lowEffects;
  lowFxBox.addEventListener("change", () => wxFx.setLowEffects(lowFxBox.checked));
}
// Temperature unit: the viewer's stored choice, else GeoIP country, else locale region.
let tempUnit = readUnit(localStorage) || defaultUnit("", navigator.language);
if (!readUnit(localStorage)) {
  import("./net/api.js")
    .then((m) => m.api.geo())
    .then((g) => {
      if (g?.country && !readUnit(localStorage)) {
        tempUnit = defaultUnit(g.country, navigator.language);
        lastWxPill = 0;
      }
    })
    .catch(() => {});
}
let lastWxPill = 0;
function toggleTempUnit() {
  tempUnit = tempUnit === "F" ? "C" : "F";
  writeUnit(localStorage, tempUnit);
  lastWxPill = 0;
  updateWeatherPill();
}
function updateWeatherPill() {
  if (!hud) return;
  const now = clock.now();
  const s = weather.sample(view.lon, view.lat, clock.liveNow());
  if (!s) {
    hud.setWeather(null);
    return;
  }
  const d = weather.describe(s);
  hud.setWeather({
    kind: chipIconAt(d.kind, view.lat, view.lon, now),
    text: formatTemp(s.tempC, tempUnit),
    label: `${t(d.key)}${weather.override ? " (debug)" : `, ${t("wx.forecast")}`}. ${t(tempUnit === "F" ? "wx.unit.toC" : "wx.unit.toF")}`,
  });
}
weather.onChange(() => { lastWxPill = 0; needsRender = true; });
city.onPlotsChanged(() => {
  if (!timing.chunkAdded) timing.chunkAdded = Math.round(performance.now());
});
const plotCard = document.querySelector("#plot");
let selectedId = "";
let hudMode = "";
let lastHudSlow = 0;

function sameOriginParent() {
  if (!window.parent || window.parent === window) return false;
  try {
    return window.parent.location.origin === window.location.origin;
  } catch {
    return false;
  }
}

function postPick(plotId, lon, lat) {
  if (!sameOriginParent()) return;
  window.parent.postMessage({ type: "terra.pick", plot_id: plotId, lon, lat }, window.location.origin);
}

function onParentFly(ev) {
  if (ev.origin !== window.location.origin) return;
  const d = ev.data;
  if (!d || d.type !== "terra.flyTo") return;
  if (typeof d.lon !== "number" || typeof d.lat !== "number") return;
  flyTo(d.lon, d.lat, typeof d.zoom === "number" ? d.zoom : view.zoom);
}

function viewBbox(state) {
  const halfX = (state.orthoSize / 2) * state.aspect;
  const halfZ = (state.orthoSize / 2) * groundStretch(state.pitch);
  const n = 2 ** state.dataZoom;
  const west = tileXToLon(state.cx - halfX, state.dataZoom);
  const east = tileXToLon(state.cx + halfX, state.dataZoom);
  const north = latFromMercatorY(Math.min(0.999999, Math.max(0, (state.cy - halfZ) / n)));
  const south = latFromMercatorY(Math.min(0.999999, Math.max(0, (state.cy + halfZ) / n)));
  return [Math.min(west, east), Math.min(south, north), Math.max(west, east), Math.max(south, north)];
}

async function neighbourIds(cityJson, lon, lat) {
  const ids = [];
  const push = (id) => {
    const n = Number(id);
    if (Number.isFinite(n) && n > 0 && !ids.includes(n) && ids.length < 9) ids.push(n);
  };
  push(cityJson.city_id);
  const extra = cityJson.neighbours || cityJson.neighbor_ids || cityJson.neighbors;
  if (Array.isArray(extra)) for (const id of extra) push(id);
  if (ids.length >= 2) return ids;
  try {
    const res = await fetch("/world/snap/index.json");
    if (!res.ok) return ids;
    const index = await res.json();
    const cities = index.cities || [];
    const near = [];
    for (const c of cities) {
      if (c.city_id === cityJson.city_id) continue;
      const dlon = (c.lon - lon) * Math.cos((lat * Math.PI) / 180);
      const d = Math.hypot(dlon, c.lat - lat) * 111.32;
      if (d <= 120) near.push({ id: c.city_id, d });
    }
    near.sort((a, b) => a.d - b.d);
    for (const c of near) push(c.id);
  } catch { /* snapshot index is optional until T18 */ }
  return ids;
}

async function watchCity(name, lon, lat) {
  if (!api || !hud || adminPick) return;
  const key = `${name}|${lon.toFixed(2)}|${lat.toFixed(2)}`;
  if (key === watchedKey) return;
  watchedKey = key;
  if (!name || name === "Earth") {
    hud.setCity({ city_id: null, name: "Earth" });
    if (rt) rt.watch([]);
    return;
  }
  try {
    const found = await api.cityAt(lon, lat);
    if (`${name}|${lon.toFixed(2)}|${lat.toFixed(2)}` !== watchedKey) return;
    hud.setCity({ city_id: found.city_id, name: found.name || name });
    const ids = await neighbourIds(found, lon, lat);
    if (rt) rt.watch(ids);
  } catch {
    hud.setCity({ city_id: null, name });
  }
}

async function selectPlotId(id) {
  if (!api || !hud || adminPick) return;
  const gen = ++pickGen;
  try {
    const plot = await api.plot(id);
    if (gen !== pickGen) return;
    const lon = plot.lon ?? plot.centroid?.[0] ?? plot.c?.[0];
    const lat = plot.lat ?? plot.centroid?.[1] ?? plot.c?.[1];
    if (Number.isFinite(lon) && Number.isFinite(lat)) {
      flyTo(lon, lat, Math.max(view.zoom, 16.2));
      const local = city.pick(lon, lat);
      selectedId = local ? local.id : "";
      city.setSelected(selectedId);
    }
    hud.showPlot(plot);
    needsRender = true;
  } catch (err) {
    if (gen !== pickGen) return;
    if (err && err.status === 404) hud.hidePlot();
  }
}

async function resolveClick(lon, lat, local) {
  if (local) {
    selectedId = local.id;
    city.setSelected(local.id);
    needsRender = true;
  }
  if (!api) return;
  const gen = ++pickGen;
  try {
    const plot = await api.plotAt(lon, lat);
    if (gen !== pickGen) return;
    if (adminPick) {
      postPick(plot.plot_id, lon, lat);
      return;
    }
    if (hud) hud.showPlot(plot);
    if (local) city.setSelected(local.id);
    needsRender = true;
  } catch (err) {
    if (gen !== pickGen) return;
    if (err && err.status === 404) {
      if (hud) hud.hidePlot();
      selectedId = "";
      city.setSelected("");
      needsRender = true;
    }
  }
}

async function bootSession() {
  try {
    api = (await import("./net/api.js")).api;
  } catch (err) {
    console.warn("api unavailable", err);
  }
  if (adminPick) {
    window.addEventListener("message", onParentFly);
    for (const id of ["hud-top", "hud-tools", "hud-toasts", "plot"]) {
      const el = document.getElementById(id);
      if (el) el.hidden = true;
    }
    return;
  }
  try {
    rt = (await import("./net/rt.js")).rt;
    store = (await import("./game/store.js")).store;
    const { createHud } = await import("./game/hud.js");
    hud = createHud({ root: document.body });
    hud.onWeatherClick(toggleTempUnit);
    hud.onFlyTo((dest) => flyTo(dest.lon, dest.lat, dest.zoom ?? Math.max(view.zoom, 15)));
    hud.onSelectPlotId((id) => { selectPlotId(id); });
    installLayers(city, { api, rt, store, hud });
    rt.connect();
  } catch (err) {
    console.warn("session services unavailable", err);
  }
}

function syncHud(state) {
  if (selectedId && plotCard && plotCard.hidden) {
    selectedId = "";
    city.setSelected("");
    needsRender = true;
  }
  if (!hud || adminPick) return;
  const mode = city.active ? "city" : "globe";
  if (mode !== hudMode) {
    hudMode = mode;
    hud.setMode(mode);
  }
  const now = performance.now();
  if (now - lastHudSlow > 600) {
    lastHudSlow = now;
    hud.setStats(city.stats());
    if (!city.lodActive || view.zoom < 6) watchCity("Earth", view.lon, view.lat);
    else {
      const name = city.placeName();
      if (name) watchCity(name, view.lon, view.lat);
    }
  }
  void state;
}

const pointers = new Map();
let drag = null;
let press = null;

function beginDrag(e) {
  spin = null;
  if (e.button === 2 || e.shiftKey) {
    canvas.classList.add("turning");
    return { mode: "spin", x: e.clientX, y: e.clientY, azimuth: view.azimuth, pitch: view.pitch };
  }
  const state = frameState();
  updateCamera(state);
  const hitPt = groundOffset(e.clientX, e.clientY);
  return hitPt ? { mode: "pan", anchor: lonLatAt(hitPt, state) } : null;
}

canvas.addEventListener("pointerdown", (e) => {
  interacted = true;
  if (e.button === 0 && !e.shiftKey) press = { id: e.pointerId, x: e.clientX, y: e.clientY };
  pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
  try { canvas.setPointerCapture(e.pointerId); } catch { /* already released */ }
  fly = null;
  if (pointers.size >= 2) {
    drag = null;
    canvas.classList.remove("turning");
    return;
  }
  drag = beginDrag(e);
});

canvas.addEventListener("pointermove", (e) => {
  if (!pointers.has(e.pointerId)) return;
  pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
  if (pointers.size >= 2) {
    const [a, b] = [...pointers.values()];
    const dist = Math.hypot(a.x - b.x, a.y - b.y);
    const midX = (a.x + b.x) / 2;
    const midY = (a.y + b.y) / 2;
    if (!canvas.dataset.pinch) {
      canvas.dataset.pinch = String(dist);
      canvas.dataset.midY = String(midY);
      return;
    }
    const prev = Number(canvas.dataset.pinch);
    const prevMidY = Number(canvas.dataset.midY ?? midY);
    canvas.dataset.pinch = String(dist);
    canvas.dataset.midY = String(midY);
    // a mostly vertical two-finger drag tilts, a pinch zooms
    if (Math.abs(midY - prevMidY) > Math.abs(dist - prev) + 1) {
      view.pitch = clampPitch(view.pitch + (midY - prevMidY) * PITCH_PER_PX, view.zoom);
      return;
    }
    const before = frameState();
    updateCamera(before);
    const hitBefore = groundOffset(midX, midY);
    const anchor = hitBefore ? lonLatAt(hitBefore, before) : null;
    view.zoom = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, view.zoom + Math.log2(dist / prev) * 1.4));
    const after = frameState();
    updateCamera(after);
    if (anchor) {
      const hitAfter = groundOffset(midX, midY);
      if (hitAfter) centerOn(anchor, hitAfter);
    }
    return;
  }
  if (!drag) return;
  if (drag.mode === "spin") {
    view.azimuth = drag.azimuth - (e.clientX - drag.x) * 0.007;
    // drag up = flatter (towards the horizon), drag down = towards top-down
    view.pitch = clampPitch(drag.pitch + (e.clientY - drag.y) * PITCH_PER_PX, view.zoom);
    return;
  }
  const state = frameState();
  updateCamera(state);
  const hitPt = groundOffset(e.clientX, e.clientY);
  if (hitPt) centerOn(drag.anchor, hitPt);
});

function endPointer(e) {
  if (press && e.pointerId === press.id && e.button === 0) {
    const dx = e.clientX - press.x;
    const dy = e.clientY - press.y;
    const at = press;
    press = null;
    if (dx * dx + dy * dy < 36) {
      const state = frameState();
      updateCamera(state);
      if (mapPickActive()) {
        const ground = groundOffset(at.x, at.y);
        if (ground) {
          const ll = lonLatAt(ground, state);
          deliverMapPick(ll.lon, ll.lat);
        }
      } else if (city.active) {
        const rect = canvas.getBoundingClientRect();
        ndc.x = ((at.x - rect.left) / rect.width) * 2 - 1;
        ndc.y = -((at.y - rect.top) / rect.height) * 2 + 1;
        raycaster.setFromCamera(ndc, camera);
        const local = city.pickRay(raycaster.ray);
        let lon = null;
        let lat = null;
        if (local) {
          lon = local.lon;
          lat = local.lat;
        } else {
          const ground = groundOffset(at.x, at.y);
          if (ground) {
            const ll = lonLatAt(ground, state);
            lon = ll.lon;
            lat = ll.lat;
          }
        }
        if (lon != null) resolveClick(lon, lat, local);
      }
    }
  }
  pointers.delete(e.pointerId);
  if (pointers.size < 2) {
    delete canvas.dataset.pinch;
    delete canvas.dataset.midY;
  }
  drag = null;
  canvas.classList.remove("turning");
  if (pointers.size === 1) {
    const [p] = [...pointers.values()];
    const state = frameState();
    updateCamera(state);
    const hitPt = groundOffset(p.x, p.y);
    drag = hitPt ? { mode: "pan", anchor: lonLatAt(hitPt, state) } : null;
  }
}
canvas.addEventListener("pointerup", endPointer);
canvas.addEventListener("pointercancel", endPointer);
canvas.addEventListener("contextmenu", (e) => e.preventDefault());

canvas.addEventListener("wheel", (e) => {
  e.preventDefault();
  fly = null;
  const dy = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
  const before = frameState();
  updateCamera(before);
  const hitBefore = groundOffset(e.clientX, e.clientY);
  const anchor = hitBefore ? lonLatAt(hitBefore, before) : null;
  view.zoom = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, view.zoom - dy * 0.00115));
  const after = frameState();
  updateCamera(after);
  if (anchor) {
    const hitAfter = groundOffset(e.clientX, e.clientY);
    if (hitAfter) centerOn(anchor, hitAfter);
  }
}, { passive: false });

canvas.addEventListener("dblclick", (e) => {
  const before = frameState();
  updateCamera(before);
  const hitBefore = groundOffset(e.clientX, e.clientY);
  const anchor = hitBefore ? lonLatAt(hitBefore, before) : { lon: view.lon, lat: view.lat };
  view.zoom = Math.min(MAX_ZOOM, view.zoom + 0.85);
  const after = frameState();
  updateCamera(after);
  const hitAfter = groundOffset(e.clientX, e.clientY);
  if (hitAfter) centerOn(anchor, hitAfter);
});

zoomSlider.addEventListener("input", () => {
  fly = null;
  view.zoom = Number(zoomSlider.value);
});

placeSelect.addEventListener("change", () => {
  const place = PLACES.find((p) => p[0] === placeSelect.value);
  if (place) flyTo(place[1], place[2], place[3]);
});

function rotateView() {
  spin = {
    from: view.azimuth,
    to: view.azimuth + Math.PI / 2,
    t0: performance.now(),
    dur: 340,
  };
}

// Back to the default isometric view: north-east azimuth, default pitch.
function resetView() {
  let da = (DEFAULT_AZIMUTH - view.azimuth) % (2 * Math.PI);
  if (da > Math.PI) da -= 2 * Math.PI;
  if (da < -Math.PI) da += 2 * Math.PI;
  spin = {
    from: view.azimuth,
    to: view.azimuth + da,
    pitchFrom: view.pitch,
    pitchTo: clampPitch(DEFAULT_PITCH, view.zoom),
    t0: performance.now(),
    dur: 420,
  };
}

const rotateBtn = document.querySelector("#rotate");
let compassDrag = null;
rotateBtn.addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  compassDrag = { x: e.clientX, azimuth: view.azimuth, moved: false };
  spin = null;
  fly = null;
  try { rotateBtn.setPointerCapture(e.pointerId); } catch { /* already released */ }
  e.preventDefault();
});
rotateBtn.addEventListener("pointermove", (e) => {
  if (!compassDrag) return;
  const dx = e.clientX - compassDrag.x;
  if (Math.abs(dx) > 4) compassDrag.moved = true;
  view.azimuth = compassDrag.azimuth - dx * 0.01;
});
rotateBtn.addEventListener("pointerup", () => {
  if (compassDrag && !compassDrag.moved) rotateView();
  compassDrag = null;
});
rotateBtn.addEventListener("pointercancel", () => { compassDrag = null; });
rotateBtn.addEventListener("dblclick", resetView);

window.addEventListener("keydown", (e) => {
  interacted = true;
  if (gateActive) return;
  if (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return;
  if (e.shiftKey && ["PageUp", "PageDown", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(e.key)) {
    e.preventDefault();
    spin = null;
    if (e.key === "PageUp" || e.key === "ArrowUp") view.pitch = clampPitch(view.pitch - 0.06, view.zoom);
    else if (e.key === "PageDown" || e.key === "ArrowDown") view.pitch = clampPitch(view.pitch + 0.06, view.zoom);
    else view.azimuth += (e.key === "ArrowLeft" ? -1 : 1) * 0.08;
  } else if (e.key === "PageUp") view.pitch = clampPitch(view.pitch - 0.06, view.zoom);
  else if (e.key === "PageDown") view.pitch = clampPitch(view.pitch + 0.06, view.zoom);
  else if (e.key === "Home" || e.key === "0") resetView();
  else if (e.key === "r" || e.key === "R") rotateView();
  else if (e.key === "[" || e.key === "q" || e.key === "Q") view.azimuth -= 0.08;
  else if (e.key === "]" || e.key === "e" || e.key === "E") view.azimuth += 0.08;
  else if (e.key === "+" || e.key === "=") view.zoom = Math.min(MAX_ZOOM, view.zoom + 0.18);
  else if (e.key === "-" || e.key === "_") view.zoom = Math.max(MIN_ZOOM, view.zoom - 0.18);
  else if (["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(e.key)) {
    e.preventDefault();
    const rect = canvas.getBoundingClientRect();
    const step = Math.min(rect.width, rect.height) * 0.08;
    const dx = e.key === "ArrowLeft" ? -step : e.key === "ArrowRight" ? step : 0;
    const dy = e.key === "ArrowUp" ? -step : e.key === "ArrowDown" ? step : 0;
    const state = frameState();
    updateCamera(state);
    const there = groundOffset(rect.left + rect.width / 2 + dx, rect.top + rect.height / 2 + dy);
    if (there) centerOn(lonLatAt(there, state), new THREE.Vector3(0, 0, 0));
  }
});

window.addEventListener("resize", resize);

// Handy for the console and for the game layer: window.pocity.city etc.
window.pocity = {
  THREE, city, scene, camera, renderer, terrain, view, timing, weather, wxFx,
  resetView, viewHash: () => formatHash(view),
  get api() { return api; },
  get rt() { return rt; },
  get store() { return store; },
  get hud() { return hud; },
  // Renders in the last 2 s (idle should read ~0 after the water settles) and total.
  stats: () => ({ renders, rendersLast2s: fpsWin.filter((t) => performance.now() - t < 2000).length, ...city.stats() }),
};

// Opt-in experiment (web/experiments/ride/): ?exp=ride adds a street-level ride-along camera.
if (new URLSearchParams(location.search).get("exp") === "ride") {
  import("/experiments/ride/ride.js").then((m) => m.start(window.pocity), (err) => console.warn("ride experiment", err));
}

let needsRender = true;
let lastSig = "";
let lastRevision = -1;
let lastFeaturesReady = false;
let busyUntil = 0;
let lastActive = 0;
let renders = 0;
const fpsWin = [];
const seaDay = new THREE.Color(0x0c4e86);
const seaNight = new THREE.Color(0x0a2036);
let paintedNight = -1;

// The tab was hidden: animation frames stopped and the clock moved on. Repaint at once
// with the current sun, lights and weather instead of waiting for the next change.
document.addEventListener("visibilitychange", () => {
  if (document.hidden) return;
  needsRender = true;
  lastWxPill = 0;
});

let lastGateFrame = 0;
function tick(now) {
  requestAnimationFrame(tick);
  // The landing gate only orbits the camera: 30 fps is plenty behind the overlay.
  if (gateOrbit && !fly) {
    if (now - lastGateFrame < 32) return;
    lastGateFrame = now;
  }
  if (!timing.firstTick) timing.firstTick = Math.round(performance.now());
  stepMotion(now);
  resize();
  const state = frameState();
  const span = Math.max(state.halfReach * 8, 12);
  voidSea.scale.set(span, span, 1);
  voidSea.position.y = (-12000 / 9000) * state.verticalScale - 0.02;
  updateCamera(state);
  wxFx.update(state, now);
  city.update(state);
  if (dayNight.update(state, 1 - city.lightBlend)) needsRender = true;
  // The globe's night is the GPU overlay; the backdrop only follows the city look.
  const night = city.sunState.night * city.lightBlend;
  if (Math.abs(night - paintedNight) > 0.02) {
    paintedNight = night;
    paintSky(night);
    voidSea.material.color.copy(seaDay).lerp(seaNight, night);
    needsRender = true;
  }
  if (store && now - lastViewPush > 250) {
    lastViewPush = now;
    store.set({ view: { bbox: viewBbox(state), zoom: view.zoom, center: [view.lon, view.lat] } });
  }
  state.cityActive = city.lodGround;
  state.terrainDrop = city.terrainDrop;
  terrain.update(state);
  features.update(state, terrain);
  updateHud(state);

  const sig = `${view.lon}|${view.lat}|${view.zoom}|${view.azimuth}|${view.pitch}|${state.aspect}|${state.canvasHeight}|${city.active}`;
  if (sig !== lastSig) {
    lastSig = sig;
    needsRender = true;
  }
  if (terrain.revision !== lastRevision || featuresReady !== lastFeaturesReady) {
    lastRevision = terrain.revision;
    lastFeaturesReady = featuresReady;
    busyUntil = now + 600; // features resample their heights a moment later
  }
  if (terrain.loading || now < busyUntil) needsRender = true;
  if (now - lastWxPill > 1000) {
    lastWxPill = now;
    updateWeatherPill();
  }
  if (wxFx.takeDirty(now)) needsRender = true;
  const d = city.takeDirty(now, now - lastActive < 8000);
  if (d === 2) needsRender = true;
  if (needsRender) lastActive = now;
  else if (d === 1 || d === 3) needsRender = true; // water shimmer only, or a paced animation frame: neither extends the active period
  if (!needsRender) return;
  needsRender = false;
  renderer.render(scene, camera);
  if (!timing.firstChunk && city.loaded > 0) timing.firstChunk = Math.round(performance.now());
  renders++;
  fpsWin.push(now);
  while (fpsWin.length && now - fpsWin[0] > 2000) fpsWin.shift();
}

if (renderer.getContext()) {
  // Queue the first city chunks now instead of waiting for the first animation
  // frame, which the browser may hold back (fonts, first paint, hidden tab).
  const first = frameState();
  updateCamera(first);
  city.update(first);
}
if (!renderer.getContext()) {
  veil.classList.add("hide");
  statusEl.textContent = t("map.webglMissing");
} else {
  requestAnimationFrame(tick);
}
bootSession();
startLanding();

// ---------- landing: IP location, #@lon,lat,z deep link and the gate (T26) ----------
// #@lon,lat[,zoom[,tilt,bearing]] (tilt and bearing in degrees, optional)
function hashView() {
  return parseHash(location.hash, START[3], MIN_ZOOM, MAX_ZOOM);
}

/** GET /geo, or null on any failure (the endpoint may not exist yet). */
function loadGeo() {
  return import("./net/api.js")
    .then((m) => m.api.geo())
    .then((g) => (g && Number.isFinite(g.lon) && Number.isFinite(g.lat) ? g : null))
    .catch(() => null);
}

async function startLanding() {
  if (adminPick) return;
  const start = hashView();
  if (start) {
    view.lon = start.lon;
    view.lat = start.lat;
    view.zoom = start.zoom;
    if (start.pitch !== null) {
      view.pitch = start.pitch;
      view.azimuth = start.azimuth;
    }
  }
  let gateMod;
  try {
    gateMod = await import("./game/gate.js");
  } catch (err) {
    console.warn("gate unavailable", err);
    return;
  }
  const url = location.href;
  const deep = gateMod.isDeepLink(url);
  const forced = new URLSearchParams(location.search).get("gate") === "1";
  const stored = gateMod.readStored();

  const geoP = deep && !forced ? Promise.resolve(null) : loadGeo();
  geoP.then((g) => {
    if (g && !interacted && !start) {
      view.lon = g.lon;
      view.lat = g.lat;
      view.zoom = START[3];
    }
  });

  if (!forced && (deep || stored === "player")) return;
  const meP = import("./net/api.js")
    .then((m) => m.api.me())
    .then((me) => me || null, () => null);
  let me = null;
  if (!forced) {
    me = await Promise.race([meP, new Promise((r) => setTimeout(() => r(null), gateMod.ME_WAIT_MS))]);
  }
  if (!gateMod.shouldShowGate({ me, stored, url })) return;

  const gate = await gateMod.createGate({
    inertEls: [canvas, document.getElementById("hud")],
    hooks: {
      orbit: (rate) => { gateOrbit = rate; },
      onClose: () => { gateActive = false; },
      openAuth: () => {
        const auth = document.getElementById("auth-modal");
        if (!auth) return;
        auth.hidden = false;
        auth.querySelector("input")?.focus();
      },
    },
  });
  gateActive = true;
  geoP.then((g) => { if (g?.city) gate.setCity(g.city); });
  fetch("/world/snap/index.json")
    .then((r) => (r.ok ? r.json() : null))
    .then((idx) => { const c = gateMod.countsFromIndex(idx); if (c) gate.setCounts(c); })
    .catch(() => {});
  import("./game/store.js")
    .then((m) => m.loadConfig())
    .then((cfg) => { if (cfg?.business_url) gate.setBusinessUrl(cfg.business_url); })
    .catch(() => {});
  if (!forced) meP.then((m) => { if (m) gate.close(); });
}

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
import { createGameState } from "./game/state.js";
import { createHud } from "./game/hud.js";
import { createWeather } from "./weather/weather.js";
import { createWeatherFx } from "./weather/fx.js";
import { t } from "./i18n.js";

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

const POLAR = Math.acos(1 / Math.sqrt(3));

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
const view = {
  lon: START[1],
  lat: START[2],
  zoom: START[3],
  azimuth: Math.PI / 4,
};

const timing = { chunkAdded: 0, firstChunk: 0, firstTick: 0 }; // ms since navigation start
let fly = null;
let spin = null;

const renderer = new THREE.WebGLRenderer({ canvas, antialias: true });
renderer.outputColorSpace = THREE.SRGBColorSpace;
renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 1.75));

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

function skyTexture() {
  const c = document.createElement("canvas");
  c.width = 4;
  c.height = 512;
  const g = c.getContext("2d");
  const grd = g.createLinearGradient(0, 0, 0, 512);
  grd.addColorStop(0, "#8eb7dc");
  grd.addColorStop(0.42, "#d5e4f0");
  grd.addColorStop(0.78, "#e7efe4");
  grd.addColorStop(1, "#e6dcc8");
  g.fillStyle = grd;
  g.fillRect(0, 0, 4, 512);
  const tex = new THREE.CanvasTexture(c);
  tex.colorSpace = THREE.SRGBColorSpace;
  return tex;
}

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
    dataZoom,
    aspect,
    orthoSize,
    verticalScale: verticalScale(zoom, view.lat),
    halfReach: Math.hypot((orthoSize / 2) * Math.sqrt(3), (orthoSize / 2) * aspect) + 2.6,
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
    .set(
      Math.sin(POLAR) * Math.sin(view.azimuth),
      Math.cos(POLAR),
      Math.sin(POLAR) * Math.cos(view.azimuth),
    )
    .multiplyScalar(120);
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

let sizeKey = "";
function resize() {
  const w = canvas.clientWidth;
  const h = canvas.clientHeight;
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
    if (t >= 1) {
      view.azimuth = spin.to;
      spin = null;
    }
  }
}

function fmtCoord(v, pos, neg) {
  const hemi = v >= 0 ? pos : neg;
  const a = Math.abs(v);
  const d = Math.floor(a);
  const m = Math.floor((a - d) * 60);
  return `${d}°${String(m).padStart(2, "0")}′ ${hemi}`;
}

function updateHud(state) {
  coordsEl.textContent = `${fmtCoord(view.lat, "N", "S")}   ${fmtCoord(view.lon, "E", "W")}`;
  const meters = terrain.sample(view.lon, view.lat);
  const rounded = Math.round(meters);
  elevEl.textContent = rounded < 0
    ? `${Math.abs(rounded).toLocaleString()} m below sea level`
    : `${rounded.toLocaleString()} m`;
  const ex = exaggeration(view.zoom, view.lat);
  reliefEl.textContent = `Relief ×${ex >= 10 ? Math.round(ex) : ex.toFixed(1)}`;
  if (document.activeElement !== zoomSlider) zoomSlider.value = String(view.zoom);
  north.set(0, 0, -1).transformDirection(camera.matrixWorldInverse);
  compass.style.transform = `rotate(${Math.atan2(north.x, north.y)}rad)`;
  if (featuresError) statusEl.textContent = featuresError;
  else if (featuresRequested && !featuresReady) statusEl.textContent = "Loading rivers, lakes, and sea names…";
  else if (city.busy) statusEl.textContent = "Building the city…";
  else if (terrain.loading) statusEl.textContent = `Loading terrain · ${terrain.loading} tiles`;
  else statusEl.textContent = "";
  if (terrain.revision > 0 || city.loaded > 0) veil.classList.add("hide");
  if (!city.lodGround) requestFeatures();
  syncHud(state);
}

// ---- game + HUD ------------------------------------------------------------
const CITY_FACTOR = { Budapest: 1, "New York": 3, Manhattan: 3, Paris: 2.5, "San Francisco": 2.5, Tokyo: 2.5, Monaco: 5 };
let cityFactor = 1;
const game = createGameState();
const hud = createHud({ game });
const lowFxBox = document.querySelector("#low-fx");
if (lowFxBox) {
  document.querySelector("#low-fx-label").textContent = t("settings.lowFx");
  lowFxBox.checked = wxFx.lowEffects;
  lowFxBox.addEventListener("change", () => wxFx.setLowEffects(lowFxBox.checked));
}
const FAHRENHEIT = /^en-(US|LR)$/.test(navigator.language || "");
let lastWxPill = 0;
function updateWeatherPill() {
  const s = weather.sample(view.lon, view.lat, Date.now());
  if (!s) {
    hud.setWeather(null);
    return;
  }
  const d = weather.describe(s);
  const deg = FAHRENHEIT ? Math.round((s.tempC * 9) / 5 + 32) : Math.round(s.tempC);
  hud.setWeather({
    kind: d.kind,
    text: `${deg} °${FAHRENHEIT ? "F" : "C"}`,
    label: `${t(d.key)}${weather.override ? " (debug)" : `, ${t("wx.forecast")}`}`,
  });
}
weather.onChange(() => { lastWxPill = 0; needsRender = true; });
hud.onPlotStateChange((id, st) => {
  city.setPlotState(id, st === "bidding" ? "bid" : st === "public" ? "free" : st);
  needsRender = true;
});
city.onPlotsChanged((plots) => {
  if (!timing.chunkAdded) timing.chunkAdded = Math.round(performance.now());
  hud.syncPlots(plots, { cityFactor });
});
// Escape/close on the card clears the selection outline.
const plotCard = document.querySelector("#plot");
let selectedId = "";
let hudMode = "";
let hudCity = "";
let lastHudSlow = 0;

function selectPlot(plot) {
  selectedId = plot ? plot.id : "";
  city.setSelected(selectedId);
  if (plot) hud.showPlot(plot, { cityFactor });
  else hud.hidePlot();
  needsRender = true;
}

function syncHud(state) {
  const mode = city.active ? "city" : "globe";
  if (mode !== hudMode) {
    hudMode = mode;
    hud.setMode(mode);
    if (mode === "globe" && !city.lodActive) hud.setCity("Earth");
  }
  if ((!city.lodActive || view.zoom < 6) && hudCity !== "Earth") {
    hudCity = "Earth";
    hud.setCity("Earth");
  }
  if (selectedId && plotCard.hidden) {
    selectedId = "";
    city.setSelected("");
    needsRender = true;
  }
  const now = performance.now();
  if (now - lastHudSlow > 600) {
    lastHudSlow = now;
    hud.setStats(city.stats());
    if (city.lodActive && view.zoom >= 6) {
      const name = city.placeName();
      if (name) {
        if (name !== hudCity) {
          hudCity = name;
          hud.setCity(name);
        }
        const f = CITY_FACTOR[name] ?? 1.5;
        if (f !== cityFactor) {
          cityFactor = f;
          hud.setCityFactor(f);
        }
      }
    }
  }
}

const pointers = new Map();
let drag = null;
let press = null;

function beginDrag(e) {
  spin = null;
  if (e.button === 2 || e.shiftKey) {
    canvas.classList.add("turning");
    return { mode: "spin", x: e.clientX, azimuth: view.azimuth };
  }
  const state = frameState();
  updateCamera(state);
  const hitPt = groundOffset(e.clientX, e.clientY);
  return hitPt ? { mode: "pan", anchor: lonLatAt(hitPt, state) } : null;
}

canvas.addEventListener("pointerdown", (e) => {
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
      return;
    }
    const prev = Number(canvas.dataset.pinch);
    canvas.dataset.pinch = String(dist);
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
      if (city.active) {
        const rect = canvas.getBoundingClientRect();
        ndc.x = ((at.x - rect.left) / rect.width) * 2 - 1;
        ndc.y = -((at.y - rect.top) / rect.height) * 2 + 1;
        raycaster.setFromCamera(ndc, camera);
        selectPlot(city.pickRay(raycaster.ray));
      }
    }
  }
  pointers.delete(e.pointerId);
  if (pointers.size < 2) delete canvas.dataset.pinch;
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

window.addEventListener("keydown", (e) => {
  if (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return;
  if (e.key === "r" || e.key === "R") rotateView();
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
  city, scene, camera, renderer, terrain, view, game, hud, timing, weather, wxFx,
  // Renders in the last 2 s (idle should read ~0 after the water settles) and total.
  stats: () => ({ renders, rendersLast2s: fpsWin.filter((t) => performance.now() - t < 2000).length, ...city.stats() }),
};

let needsRender = true;
let lastSig = "";
let lastRevision = -1;
let lastFeaturesReady = false;
let busyUntil = 0;
let lastActive = 0;
let renders = 0;
const fpsWin = [];

function tick(now) {
  requestAnimationFrame(tick);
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
  state.cityActive = city.lodGround;
  state.terrainDrop = city.terrainDrop;
  terrain.update(state);
  features.update(state, terrain);
  updateHud(state);

  const sig = `${view.lon}|${view.lat}|${view.zoom}|${view.azimuth}|${state.aspect}|${state.canvasHeight}|${city.active}`;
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
  else if (d === 1) needsRender = true; // water shimmer only, for a few seconds after the last change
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
  statusEl.textContent = "WebGL is not available in this browser.";
} else {
  requestAnimationFrame(tick);
}

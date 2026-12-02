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
  tileXToLon,
  verticalScale,
  wrapLon,
} from "./coords.js";
import { createFeatures } from "./features.js";
import { createOsm } from "./osm.js";
import { createTerrain } from "./terrain.js";

const PLACES = [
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

const view = {
  lon: 12,
  lat: 18,
  zoom: 2,
  azimuth: Math.PI / 4,
};

let fly = null;
let spin = null;

const renderer = new THREE.WebGLRenderer({ canvas, antialias: true });
renderer.outputColorSpace = THREE.SRGBColorSpace;
renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 1.75));

const scene = new THREE.Scene();
scene.background = skyTexture();

const camera = new THREE.OrthographicCamera(-1, 1, 1, -1, 0.1, 4000);
scene.add(new THREE.HemisphereLight(0xd7ecff, 0x8d7b64, 0.72));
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
const osm = createOsm(scene);
let featuresReady = false;
let featuresError = "";
features.ready.then(
  () => {
    featuresReady = true;
  },
  (err) => {
    featuresError = err?.message || "Water data failed to load";
  },
);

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
    verticalScale: verticalScale(zoom),
    halfReach: Math.hypot((orthoSize / 2) * Math.sqrt(3), (orthoSize / 2) * aspect) + 2.6,
    cx: lonToTileX(view.lon, dataZoom),
    cy: latToTileY(view.lat, dataZoom),
    canvasHeight: canvas.clientHeight,
  };
}

function updateCamera(state) {
  camera.position
    .set(
      Math.sin(POLAR) * Math.sin(view.azimuth),
      Math.cos(POLAR),
      Math.sin(POLAR) * Math.cos(view.azimuth),
    )
    .multiplyScalar(120);
  camera.up.set(0, 1, 0);
  camera.lookAt(0, 0, 0);
  const h = state.orthoSize / 2;
  camera.left = -h * state.aspect;
  camera.right = h * state.aspect;
  camera.top = h;
  camera.bottom = -h;
  camera.updateProjectionMatrix();
  camera.updateMatrixWorld();
}

function resize() {
  const w = canvas.clientWidth;
  const h = canvas.clientHeight;
  if (w === 0 || h === 0) return;
  renderer.setSize(w, h, false);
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
  else if (!featuresReady) statusEl.textContent = "Loading rivers, lakes, and sea names…";
  else if (osm.status) statusEl.textContent = osm.status;
  else if (terrain.loading) statusEl.textContent = `Loading terrain · ${terrain.loading} tiles`;
  else statusEl.textContent = "";
  if (terrain.revision > 0) veil.classList.add("hide");
}

const pointers = new Map();
let drag = null;

canvas.addEventListener("pointerdown", (e) => {
  pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
  try { canvas.setPointerCapture(e.pointerId); } catch { /* already released */ }
  fly = null;
  if (pointers.size >= 2) {
    drag = null;
    return;
  }
  const state = frameState();
  updateCamera(state);
  const hitPt = groundOffset(e.clientX, e.clientY);
  drag = hitPt ? { anchor: lonLatAt(hitPt, state) } : null;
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
  const state = frameState();
  updateCamera(state);
  const hitPt = groundOffset(e.clientX, e.clientY);
  if (hitPt) centerOn(drag.anchor, hitPt);
});

function endPointer(e) {
  pointers.delete(e.pointerId);
  if (pointers.size < 2) delete canvas.dataset.pinch;
  drag = null;
  if (pointers.size === 1) {
    const [p] = [...pointers.values()];
    const state = frameState();
    updateCamera(state);
    const hitPt = groundOffset(p.x, p.y);
    drag = hitPt ? { anchor: lonLatAt(hitPt, state) } : null;
  }
}
canvas.addEventListener("pointerup", endPointer);
canvas.addEventListener("pointercancel", endPointer);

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
document.querySelector("#rotate").addEventListener("click", rotateView);

window.addEventListener("keydown", (e) => {
  if (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return;
  if (e.key === "r" || e.key === "R") rotateView();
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

function tick(now) {
  requestAnimationFrame(tick);
  stepMotion(now);
  resize();
  const state = frameState();
  const span = Math.max(state.halfReach * 8, 12);
  voidSea.scale.set(span, span, 1);
  voidSea.position.y = (-12000 / 9000) * state.verticalScale - 0.02;
  updateCamera(state);
  terrain.update(state);
  features.update(state, terrain);
  osm.update(state, terrain);
  updateHud(state);
  renderer.render(scene, camera);
}

if (!renderer.getContext()) {
  veil.classList.add("hide");
  statusEl.textContent = "WebGL is not available in this browser.";
} else {
  requestAnimationFrame(tick);
}

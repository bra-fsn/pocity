// City mode: chunk streaming, rendering and picking.
//
//   const city = createCity({ renderer, scene, camera, terrain, sun })
//   city.update(frame)  // per frame, after the camera is placed
//
// See docs/explanation/city-engine.md for the contract.

import * as THREE from "/js/vendor/three.module.js";
import { latToTileY, lonToTileX } from "../coords.js";
import earcut from "./earcut.js";
import { CHUNK_Z, EQUATOR_M, TREE_STRIDE, metersPerUnit, wrapChunkX } from "./rules.js";
import { PALETTE, PLOT_STATE, createMaterials, createTreeGeometries } from "./style.js";
import { TIERS, placeImportance } from "./tiers.js";
import { decodeTile } from "./mvt.js";
import { BADGE_CAP, createBadgeLayer } from "./badges.js";
import { getVectorTile } from "./source.js";
import { labelName } from "./label.js";
import { getLang, onLangChange } from "../i18n.js";
import { occupancyAll } from "./occupancy.js";
import { clock } from "../clock.js";
import { DEFAULT_PITCH, cameraHeight, groundStretch } from "./view.js";
import { groundY } from "./ground.js";
import { lightLook, solarPosition, sunVector } from "./sun.js";

// Level of detail. Tiles of five vector-tile zooms (6, 8, 10, 12, 14) are
// streamed into one shared pool. Each tier owns a view-zoom range [lo, hi]
// (tiers.js; z14 = 13.1 and up). Inside it the tier is requested; its weight
// ramps 0 -> 1 over TIER_BLEND zoom levels above `lo`, as a dissolve, so the
// next coarser tier underneath shows through while it comes in. A coarse tile
// is only hidden when every finer tile covering it is loaded and opaque.
const ENTER_ZOOM = 13.5; // HUD "city mode" flag only; changes no visuals
const LEAVE_ZOOM = 13.2;
const LOD_MIN_ZOOM = 5.4;
const TIER_BLEND = 0.7;
const KEEP_BELOW = 1.2; // keep requesting a tier this far above its `hi` as the fallback underlay
const Z14_TIER = { id: 14, z: 14, lo: 13.1, hi: 99, ground: true };
const TIER_LIST = [...TIERS, Z14_TIER];
const MAX_VISIBLE = { 6: 64, 8: 64, 10: 64, 12: 64, 14: 30 };
const MAX_RESIDENT = { 6: 120, 8: 120, 10: 120, 12: 120, 14: 56 };
const MAX_BYTES = 480e6; // resident geometry budget over all tiers
const DETAIL_ZOOM = 14.8;
const TERRAIN_DROP_M = 24;
const TIER_SINK = 0.15; // coarse ground sits this many of its own cells below the finer tier
const FADE_MS = 220;
const POOL_SIZE = Math.max(1, Math.min(4, (navigator.hardwareConcurrency || 4) - 1));
const MAX_INFLIGHT = POOL_SIZE * 2;
const WATER_FRAME_MS = 33;
const LABEL_CAP = 64;
const LAYERS = ["ground", "sidewalks", "roads", "markings", "water", "buildings"];
const SUN_DIR = new THREE.Vector3(-0.62, 1.05, -0.42).normalize();

const sstep = (x, a, b) => {
  const t = Math.min(1, Math.max(0, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
};
const lerp = (a, b, t) => a + (b - a) * t;

function pipF(ring, n, x, z) {
  let inside = false;
  for (let i = 0, j = n - 1; i < n; j = i++) {
    const zi = ring[i * 2 + 1];
    const zj = ring[j * 2 + 1];
    if (zi > z !== zj > z && x < ((ring[j * 2] - ring[i * 2]) * (z - zi)) / (zj - zi) + ring[i * 2]) inside = !inside;
  }
  return inside;
}

export function createCity({ renderer, scene, camera, terrain, sun, lights = {} }) {
  const mats = createMaterials();
  const treeGeos = createTreeGeometries();
  const waterDeepDay = mats.water.uniforms.uDeep.value.clone();
  const waterShallowDay = mats.water.uniforms.uShallow.value.clone();
  const waterDeepNight = new THREE.Color(0x0e2e4a);
  const waterShallowNight = new THREE.Color(0x24506e);
  const LAMP_CLS = new Set(["motorway", "trunk", "primary", "secondary"]);
  const lampMat = new THREE.PointsMaterial({
    color: 0xffe1a8,
    size: 3.2,
    sizeAttenuation: false,
    transparent: true,
    opacity: 0,
    blending: THREE.AdditiveBlending,
    depthWrite: false,
    toneMapped: false,
  });
  const root = new THREE.Group();
  root.visible = false;
  root.name = "city";
  scene.add(root);
  const labelGroup = new THREE.Group();
  labelGroup.visible = false;
  scene.add(labelGroup);
  const badges = createBadgeLayer();
  labelGroup.add(badges.mesh);

  const workers = [];
  for (let i = 0; i < POOL_SIZE; i++) {
    const w = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
    const rec = { worker: w, load: 0 };
    w.onmessage = (e) => onWorker(rec, e.data);
    w.onerror = (e) => console.warn("city worker error", e.message || e);
    workers.push(rec);
  }

  const chunks = new Map(); // "z/x/y" -> tile record (every tier)
  const inflight = new Map(); // key -> { rec, t0, gen }
  // Bumped on every language change. Build messages and results carry it, so a
  // result built with the old language never replaces or races a fresh build.
  let gen = 0;
  const failures = new Map(); // key -> { n, until }
  const plotIndex = new Map(); // id -> plot
  const plotStates = new Map();
  const listeners = [];
  let selectedId = "";
  let queue = []; // [{ key, z, x, y, dist }]
  const arrived = []; // worker results waiting for their frame slot
  let active = false; // HUD "city mode" flag (hysteresis), no visual effect
  let lodOn = false; // any vector tier is being drawn
  let groundOn = false; // the ground tiers have taken over from the globe terrain
  let dropM = 0;
  let dirty = true;
  let pacedDirty = false;
  let lastWater = 0;
  let waterVisible = false;
  let frameNo = 0;
  let last = null; // z14 view info for picking
  let needNow = new Set(); // keys wanted this frame (all tiers)
  let lodState = null; // per-frame tier info shared with the label pass
  const totals = { jobs: 0, workerMs: 0, buildMs: 0, bytes: 0 };
  const timing = { addMax: 0, labelMax: 0, updMax: 0 }; // worst main-thread slices since the last stats() read
  const perTier = {};
  for (const t of TIER_LIST) perTier[t.id] = { tiles: 0, bytes: 0, jobs: 0, ms: 0 };

  const fog = new THREE.Fog(PALETTE.haze, 1e6, 2e6);
  const sunHome = sun ? sun.position.clone() : null;
  if (sun) {
    scene.add(sun.target);
    sun.shadow.mapSize.set(2048, 2048);
    sun.shadow.bias = -0.00003;
    sun.shadow.normalBias = 0;
    sun.shadow.radius = 4;
  }
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = THREE.PCFSoftShadowMap;

  // ------------------------------------------------------------ chunk build

  function onWorker(rec, msg) {
    if (msg.type === "error") {
      const job = inflight.get(msg.key);
      if (job && job.gen === msg.gen) {
        job.rec.load--;
        inflight.delete(msg.key);
        const f = failures.get(msg.key) || { n: 0, until: 0 };
        f.n++;
        f.until = performance.now() + Math.min(30000, 1500 * 2 ** f.n);
        failures.set(msg.key, f);
      }
      console.warn("city chunk", msg.key, msg.message);
      return;
    }
    const job = inflight.get(msg.key);
    if (!job || job.gen !== msg.gen) return; // cancelled, or built before a language change
    job.rec.load--;
    inflight.delete(msg.key);
    failures.delete(msg.key);
    totals.jobs++;
    const ms = msg.stats.ms + (msg.stats.decodeMs || 0);
    totals.workerMs += (msg.stats.fetchMs || 0) + ms;
    totals.buildMs += ms;
    totals.bytes += msg.stats.bytes;
    const pt = perTier[msg.z || CHUNK_Z];
    if (pt) {
      pt.jobs++;
      pt.ms += ms;
    }
    // Uploading several MB per chunk in one go janks the frame, so results
    // wait here and update() adds a couple per frame.
    arrived.push(msg);
  }

  function ribbonMesh(arr, material, name) {
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.BufferAttribute(arr.position, 3));
    geo.setAttribute("prev", new THREE.BufferAttribute(arr.prev, 3));
    geo.setAttribute("next", new THREE.BufferAttribute(arr.next, 3));
    geo.setAttribute("prm", new THREE.BufferAttribute(arr.prm, 3));
    geo.setAttribute("aCol", new THREE.BufferAttribute(arr.color, 4, true));
    geo.setAttribute("dist", new THREE.BufferAttribute(arr.dist, 1));
    geo.setIndex(new THREE.BufferAttribute(arr.index, 1));
    const mesh = new THREE.Mesh(geo, material);
    mesh.frustumCulled = false;
    mesh.name = name;
    return mesh;
  }

  // Every mesh pushes its tile's current fade into the (shared) material right
  // before it is drawn.
  function bindFade(mesh, rec, key) {
    mesh.onBeforeRender = () => {
      const m = mesh.material;
      const u = m.userData.fade;
      if (u) {
        u.value = rec[key];
        m.uniformsNeedUpdate = true;
      }
    };
  }

  function addChunk(msg) {
    const z = msg.z || CHUNK_Z;
    const old = chunks.get(msg.key);
    if (old) forgetPlots(old);
    const x = msg.x;
    const y = msg.y;
    const group = new THREE.Group();
    group.visible = false;
    const K = z === CHUNK_Z ? metersPerUnit(y) : msg.K;
    const meshes = [];
    const trees = [];
    const rec = {
      key: msg.key, z, x, y, K, group, meshes, trees,
      plots: [], labels: msg.labels || [],
      overlay: null, overlayDirty: false,
      detail: msg.detail !== false,
      hasWater: false, triangles: 0, stats: msg.stats,
      bytes: msg.stats.bytes || 0,
      lastUsed: performance.now(),
      gen: msg.gen,
      t0: performance.now(), fade: 0, fg: 0, fb: 0,
      ox: 0, oz: 0, s: 1, yo: 0,
      under: old || null, // replaced chunk stays until this one has faded in
    };
    let triangles = 0;
    const addLayer = (name, L, material, opts = {}) => {
      if (!L || !L.position.length) return;
      const geo = new THREE.BufferGeometry();
      geo.setAttribute("position", new THREE.BufferAttribute(L.position, 3));
      geo.setAttribute("color", new THREE.BufferAttribute(L.color, 3, true));
      if (L.uv) geo.setAttribute("uv", new THREE.BufferAttribute(L.uv, 2));
      if (L.lit) geo.setAttribute("aLit", new THREE.BufferAttribute(L.lit, 1));
      const mesh = new THREE.Mesh(geo, material);
      mesh.frustumCulled = false;
      mesh.castShadow = !!opts.shadow;
      mesh.receiveShadow = !!opts.receive;
      mesh.renderOrder = opts.order || 0;
      mesh.name = name;
      bindFade(mesh, rec, name === "buildings" ? "fb" : "fg");
      group.add(mesh);
      meshes.push(mesh);
      triangles += L.position.length / 9;
    };

    if (z === CHUNK_Z) {
      for (const name of LAYERS) {
        addLayer(name, msg.layers[name], mats[name], { shadow: name === "buildings", receive: name !== "water", order: name === "water" ? 3 : 0 });
      }
      rec.hasWater = !!msg.layers.water?.position.length;
      // trees: one InstancedMesh per variant, scaled to chunk-local units
      const T = msg.trees;
      const counts = [0, 0, 0];
      for (let i = 0; i < T.length; i += TREE_STRIDE) counts[T[i + 4]]++;
      const fill = [0, 0, 0];
      const mat4 = new THREE.Matrix4();
      const pos = new THREE.Vector3();
      const quat = new THREE.Quaternion();
      const scl = new THREE.Vector3();
      const up = new THREE.Vector3(0, 1, 0);
      const tint = new THREE.Color();
      for (let v = 0; v < 3; v++) {
        if (!counts[v]) continue;
        const im = new THREE.InstancedMesh(treeGeos[v], mats.trees, counts[v]);
        im.frustumCulled = false;
        im.castShadow = true;
        im.receiveShadow = true;
        im.userData.variant = v;
        bindFade(im, rec, "fg");
        trees.push(im);
        group.add(im);
      }
      for (let i = 0; i < T.length; i += TREE_STRIDE) {
        const v = T[i + 4];
        const im = trees.find((m) => m.userData.variant === v);
        const k = fill[v]++;
        const sc = T[i + 3];
        pos.set(T[i], T[i + 1], T[i + 2]);
        quat.setFromAxisAngle(up, (T[i] * 977 + T[i + 2] * 311) % 6.283);
        scl.set(sc / K, sc, sc / K);
        mat4.compose(pos, quat, scl);
        im.setMatrixAt(k, mat4);
        const sh = Math.floor(((T[i] * 7919 + T[i + 2] * 104729) % 1) * 3);
        if (sh === 0) tint.setRGB(1, 1, 1);
        else if (sh === 1) tint.setRGB(0.78, 1.12, 0.7);
        else tint.setRGB(1.12, 1.08, 0.55);
        im.setColorAt(k, tint);
      }
      for (const im of trees) {
        im.instanceMatrix.needsUpdate = true;
        if (im.instanceColor) im.instanceColor.needsUpdate = true;
        triangles += im.count * 30;
      }
      rec.plots = msg.plots.map((p) => {
        const plot = { ...p, ring: msg.plotRings.subarray(p.off * 2, (p.off + p.len) * 2), chunkKey: msg.key };
        delete plot.off;
        return plot;
      });
      rec.roads = msg.roads || [];
      rec.gh = msg.gh || null; // ground node heights (metres), see ground.js
      rec.wr = msg.wr || null; // water raster for the crowd (WATER_RN^2 cells, 1 = water)
      rec.stations = msg.stations || [];
      const lamps = lampPoints(rec.roads, K);
      if (lamps) {
        rec.lamps = lamps;
        group.add(lamps);
      }
    } else {
      addLayer("ground", msg.layers.ground, mats.tierGround, {});
      addLayer("water", msg.layers.water, mats.tierWater, { order: 1 });
      if (msg.ribbons.roads.index.length) {
        const m = ribbonMesh(msg.ribbons.roads, mats.ribbonRoad, "ribbonRoad");
        bindFade(m, rec, "fg");
        group.add(m);
        meshes.push(m);
      }
      // coarse ground sinks below the next finer tier; overlay tiers lie on the terrain
      rec.yo = TIER_BY_Z[z].ground ? TIER_SINK * (K / 64) : 0;
    }
    if (msg.ribbons.boundary.index.length) {
      const m = ribbonMesh(msg.ribbons.boundary, mats.ribbonBorder, "boundary");
      m.renderOrder = 8;
      bindFade(m, rec, "fg");
      group.add(m);
      meshes.push(m);
      rec.boundary = m;
    }
    rec.triangles = triangles;
    root.add(group);
    chunks.set(msg.key, rec);
    for (const p of rec.plots) {
      plotIndex.set(p.id, p);
      if (plotStates.has(p.id) || p.id === selectedId) rec.overlayDirty = true;
    }
    if (old && old.z === CHUNK_Z) notifyOff(old);
    if (!old) rec.under = null;
    dirty = true;
    if (z === CHUNK_Z) notifyOn(rec);
    if (rec.plots.length || z === CHUNK_Z) for (const cb of listeners) cb(rec.plots, msg.key);
  }

  const TIER_BY_Z = Object.fromEntries(TIER_LIST.map((t) => [t.z, t]));

  function forgetPlots(rec) {
    for (const p of rec.plots) if (plotIndex.get(p.id) === p) plotIndex.delete(p.id);
  }

  function disposeMeshes(rec) {
    root.remove(rec.group);
    for (const m of rec.meshes) m.geometry.dispose();
    for (const t of rec.trees) t.dispose();
    if (rec.lamps) rec.lamps.geometry.dispose();
    disposeOverlay(rec);
    if (rec.under) {
      disposeMeshes(rec.under);
      rec.under = null;
    }
  }

  function disposeChunk(rec) {
    notifyOff(rec);
    forgetPlots(rec);
    disposeMeshes(rec);
    if (chunks.get(rec.key) === rec) chunks.delete(rec.key);
  }

  function disposeOverlay(rec) {
    if (!rec.overlay) return;
    for (const o of rec.overlay) {
      rec.group.remove(o);
      o.geometry.dispose();
      o.material.dispose();
    }
    rec.overlay = null;
  }

  // ------------------------------------------------------------ overlays

  function rebuildOverlay(rec) {
    rec.overlayDirty = false;
    disposeOverlay(rec);
    const fillPos = [];
    const fillCol = [];
    const linePos = [];
    const lineCol = [];
    const c = new THREE.Color();
    for (const p of rec.plots) {
      const sel = p.id === selectedId;
      const base = PLOT_STATE[plotStates.get(p.id)];
      if (!base && !sel) continue;
      const st = base ? (sel ? { ...base, edge: PLOT_STATE.selected.edge } : base) : PLOT_STATE.selected;
      const n = p.len;
      const ring = p.ring;
      const idx = earcut(Array.from(ring), [], 2);
      const yt = p.top_m + 0.4;
      const yb = p.base_m + 0.3;
      c.setHex(st.fill);
      for (let i = 0; i < idx.length; i++) {
        fillPos.push(ring[idx[i] * 2], yt, ring[idx[i] * 2 + 1]);
        fillCol.push(c.r, c.g, c.b);
      }
      // translucent curtain so the whole building reads as tinted
      for (let i = 0; i < n; i++) {
        const j = (i + 1) % n;
        const x0 = ring[i * 2];
        const z0 = ring[i * 2 + 1];
        const x1 = ring[j * 2];
        const z1 = ring[j * 2 + 1];
        fillPos.push(x0, yb, z0, x1, yb, z1, x1, yt, z1, x0, yb, z0, x1, yt, z1, x0, yt, z0);
        for (let k = 0; k < 6; k++) fillCol.push(c.r, c.g, c.b);
      }
      c.setHex(st.edge);
      for (let i = 0; i < n; i++) {
        const j = (i + 1) % n;
        const x0 = ring[i * 2];
        const z0 = ring[i * 2 + 1];
        const x1 = ring[j * 2];
        const z1 = ring[j * 2 + 1];
        linePos.push(x0, yt, z0, x1, yt, z1, x0, yb, z0, x1, yb, z1, x0, yb, z0, x0, yt, z0);
        for (let k = 0; k < 6; k++) lineCol.push(c.r, c.g, c.b);
      }
    }
    if (!fillPos.length) return;
    const fg = new THREE.BufferGeometry();
    fg.setAttribute("position", new THREE.Float32BufferAttribute(fillPos, 3));
    fg.setAttribute("color", new THREE.Float32BufferAttribute(fillCol, 3));
    const fillMat = mats.overlayFill.clone(); // per-chunk, so it can fade with the chunk
    fillMat.opacity = 0.36;
    const fm = new THREE.Mesh(fg, fillMat);
    fm.frustumCulled = false;
    fm.renderOrder = 6;
    const lg = new THREE.BufferGeometry();
    lg.setAttribute("position", new THREE.Float32BufferAttribute(linePos, 3));
    lg.setAttribute("color", new THREE.Float32BufferAttribute(lineCol, 3));
    const lm = new THREE.LineSegments(lg, mats.overlayLine.clone());
    lm.frustumCulled = false;
    lm.renderOrder = 7;
    rec.group.add(fm, lm);
    rec.overlay = [fm, lm];
  }

  function markOverlay(id) {
    const p = plotIndex.get(id);
    if (!p) return;
    const rec = chunks.get(p.chunkKey);
    if (rec) rec.overlayDirty = true;
    dirty = true;
  }

  // ------------------------------------------------------------ labels

  const labelCache = new Map();
  const sprites = [];
  const FONT = '"Fredoka", "Nunito", "Segoe UI", system-ui, "Noto Sans JP", "Hiragino Sans", "Hiragino Kaku Gothic ProN", "Yu Gothic", "Meiryo", "Noto Sans CJK JP", sans-serif';
  const DISTRICT = new Set(["suburb", "borough", "quarter", "neighbourhood", "hamlet", "isolated_dwelling"]);

  // Name-plate hierarchy: capitals > cities > towns > villages, all big, bold
  // white with a dark outline; districts are ~60% of a city, lighter weight,
  // slate blue, upper-case and letter-spaced on a light outline.
  function placeStyle(l, boost) {
    const cls = l.cls || "city";
    if (DISTRICT.has(cls)) return { px: 17, weight: 600, fill: "#3a4a74", stroke: "rgba(255,255,255,0.92)", sw: 5, caps: true, spacing: 1.6 };
    if (cls === "country") return { px: 26, weight: 600, fill: "rgba(255,255,255,0.85)", stroke: "rgba(40,70,120,0.6)", sw: 5, caps: true, spacing: 4 };
    if (cls === "state" || cls === "province") return { px: 18, weight: 600, fill: "rgba(235,242,255,0.85)", stroke: "rgba(40,60,110,0.55)", sw: 4, caps: true, spacing: 2.5 };
    if (cls === "water") return { px: 19, weight: 600, fill: "#e9f7ff", stroke: "rgba(20,70,140,0.85)", sw: 5 };
    const bump = boost ? 1.18 : 1;
    if (cls === "city") {
      if (l.cap === 2) return { px: 36 * bump, weight: 800, fill: "#fff", stroke: "rgba(22,34,70,0.96)", sw: 9, badge: "star" };
      return { px: 31 * bump, weight: 800, fill: "#fff", stroke: "rgba(22,34,70,0.95)", sw: 8, badge: l.imp < 1.35 ? "dot" : "" };
    }
    if (cls === "town") return { px: 25 * bump, weight: 700, fill: "#fff", stroke: "rgba(22,34,70,0.92)", sw: 7 };
    return { px: 21 * bump, weight: 700, fill: "#fff", stroke: "rgba(22,34,70,0.9)", sw: 6 };
  }

  function labelTexture(l, boost) {
    const kind = l.kind || "place";
    const place = kind === "place";
    const st = place ? placeStyle(l, boost) : null;
    const key = place ? `${l.cls}|${l.cap}|${boost ? 1 : 0}|${l.imp < 1.35 ? 1 : 0}|${l.text}` : `${kind}|${l.text}`;
    let rec = labelCache.get(key);
    if (rec) {
      labelCache.delete(key);
      labelCache.set(key, rec);
      return rec;
    }
    const px = place ? st.px : 13;
    const text = place && st.caps ? l.text.toUpperCase() : l.text;
    const font = `${place ? st.weight : 600} ${px}px ${FONT}`;
    const c = document.createElement("canvas");
    const g0 = c.getContext("2d");
    g0.font = font;
    if (place && st.spacing && "letterSpacing" in g0) g0.letterSpacing = `${st.spacing}px`;
    const padX = place ? 10 + (place ? st.sw / 2 : 0) : 9;
    const badgeW = place && st.badge ? (st.badge === "star" ? px * 0.8 : px * 0.5) + 6 : 0;
    const textW = Math.ceil(g0.measureText(text).width);
    const tw = textW + badgeW + padX * 2;
    const th = Math.ceil(px * (place ? 1.5 : 1.7)) + (place ? st.sw : 0);
    c.width = tw * 2;
    c.height = th * 2;
    const g = c.getContext("2d");
    g.scale(2, 2);
    g.font = font;
    g.textBaseline = "middle";
    g.textAlign = "left";
    g.lineJoin = "round";
    if (place) {
      if (st.spacing && "letterSpacing" in g) g.letterSpacing = `${st.spacing}px`;
      const tx = padX + badgeW;
      const ty = th / 2 + 1;
      g.lineWidth = st.sw;
      g.strokeStyle = st.stroke;
      g.strokeText(text, tx, ty);
      g.fillStyle = st.fill;
      g.fillText(text, tx, ty);
      if (st.badge) {
        const r = st.badge === "star" ? px * 0.38 : px * 0.2;
        const bx = padX + r + 1;
        g.beginPath();
        g.arc(bx, th / 2 + 1, r, 0, Math.PI * 2);
        g.fillStyle = st.badge === "star" ? "#ffcf3a" : "#5fb4ff";
        g.fill();
        g.lineWidth = 2.5;
        g.strokeStyle = "rgba(22,34,70,0.95)";
        g.stroke();
        if (st.badge === "star") {
          g.fillStyle = "#7a4b00";
          g.font = `800 ${Math.round(r * 1.5)}px ${FONT}`;
          g.textAlign = "center";
          g.fillText("★", bx, th / 2 + 2);
        }
      }
    } else {
      g.textAlign = "center";
      const r = th / 2 - 1;
      g.beginPath();
      g.moveTo(1 + r, 1);
      g.arcTo(tw - 1, 1, tw - 1, th - 1, r);
      g.arcTo(tw - 1, th - 1, 1, th - 1, r);
      g.arcTo(1, th - 1, 1, 1, r);
      g.arcTo(1, 1, tw - 1, 1, r);
      g.closePath();
      g.fillStyle = "rgba(255,255,255,0.96)";
      g.fill();
      g.lineWidth = 1.5;
      g.strokeStyle = kind === "poi" ? "rgba(150,90,190,0.7)" : "rgba(60,75,100,0.25)";
      g.stroke();
      g.fillStyle = kind === "poi" ? "#6d3a8a" : "#2b3445";
      g.fillText(text, tw / 2, th / 2 + 1);
    }
    const tex = new THREE.CanvasTexture(c);
    tex.colorSpace = THREE.SRGBColorSpace;
    tex.minFilter = THREE.LinearFilter;
    tex.generateMipmaps = false;
    rec = { tex, w: tw, h: th };
    labelCache.set(key, rec);
    if (labelCache.size > 220) {
      const [oldKey, old] = labelCache.entries().next().value;
      labelCache.delete(oldKey);
      old.tex.dispose();
    }
    return rec;
  }

  // Which labels exist at this zoom, and how opaque. Density follows importance:
  // big cities from ~6, towns from ~10, villages ~11, districts only from 13.
  function labelOpacity(l, Z) {
    if (l.kind === "street") {
      if (l.rank <= 4) return sstep(Z, 14.9, 15.3);
      return sstep(Z, 16.4, 16.7);
    }
    if (l.kind === "poi") return sstep(Z, 16.4, 16.7);
    const cls = l.cls || "city";
    if (cls === "country") return sstep(Z, 5.4, 5.8) * (1 - sstep(Z, 6.8, 7.6));
    if (cls === "water") return sstep(Z, 13.0, 13.6) * (1 - sstep(Z, 16.8, 17.6));
    if (cls === "state" || cls === "province") return sstep(Z, 5.9, 6.4) * (1 - sstep(Z, 8.2, 9.0));
    if (DISTRICT.has(cls)) return sstep(Z, cls === "suburb" || cls === "borough" ? 13.0 : 13.5, cls === "suburb" || cls === "borough" ? 13.6 : 14.1);
    const zmin = 5.6 + Math.max(0, l.imp - 0.4) * 2;
    // the big name plates recede when the view is a single street
    return sstep(Z, zmin, zmin + 0.5) * (1 - sstep(Z, 16.8, 17.6) * 0.75);
  }
  const LABEL_MAX = { street: 10, poi: 4, place: 34, district: 14, area: 5 };

  const projV = new THREE.Vector3();
  let cityName = "";
  function updateLabels(frame, vs9) {
    const cands = [];
    const seen = new Set();
    for (const t of lodState.order) {
      for (const v of t.need) {
        const rec = chunks.get(v.key);
        if (!rec || !rec.labels.length || rec.fg <= 0.05) continue;
        for (const l of rec.labels) {
          const op = labelOpacity(l, frame.zoom);
          if (op <= 0.03) continue;
          if (l.kind === undefined || l.kind === "place") {
            // one name plate per place, taken from the finest tier that has it
            const k = `${l.text}|${Math.round((rec.x + l.x) * 2 ** (13 - rec.z))}|${Math.round((rec.y + l.z) * 2 ** (13 - rec.z))}`;
            const k2 = `${l.text}|${l.cls}`;
            if (seen.has(k2)) continue;
            seen.add(k2);
            seen.add(k);
          }
          cands.push({ l, op, rec, ox: v.ox, oz: v.oz, s: v.s });
        }
      }
    }
    const order = { place: 0, street: 1, poi: 2 };
    const area = (l) => (l.kind === "place" || l.kind === undefined ? (DISTRICT.has(l.cls) ? 1.5 : 0) : order[l.kind]);
    // country and region names rank below the big cities but above towns
    const prio = (l) => (l.cls === "country" ? 1.4 : l.cls === "state" || l.cls === "province" ? 1.8 : l.imp ?? l.rank);
    cands.sort((a, b) => area(a.l) - area(b.l) || prio(a.l) - prio(b.l));
    const pxWorld = frame.orthoSize / Math.max(1, frame.canvasHeight);
    const W = frame.canvasHeight * frame.aspect;
    const H = frame.canvasHeight;
    const taken = [];
    const count = {};
    let used = 0;
    for (const cd of cands) {
      if (used >= LABEL_CAP) break;
      const { l, rec } = cd;
      const place = l.kind === undefined || l.kind === "place";
      const grp = place ? (DISTRICT.has(l.cls) ? "district" : "place") : l.kind;
      if ((count[grp] || 0) >= LABEL_MAX[grp]) continue;
      const wx = cd.ox + l.x * cd.s;
      const wz = cd.oz + l.z * cd.s;
      projV.set(wx, (l.y - rec.yo) * vs9, wz).project(camera);
      const sx = (projV.x * 0.5 + 0.5) * W;
      const sy = (-projV.y * 0.5 + 0.5) * H;
      if (sx < 40 || sx > W - 40 || sy < 60 || sy > H - 40) continue;
      const boost = place && l.text === cityName;
      const tex = labelTexture(l, boost);
      const hw = tex.w / 2 + (place ? 6 : 14);
      const hh = tex.h / 2 + (place ? 3 : 8);
      let clash = false;
      for (const t of taken) {
        if (Math.abs(t.x - sx) < t.hw + hw && Math.abs(t.y - sy) < t.hh + hh) {
          clash = true;
          break;
        }
      }
      if (clash) continue;
      taken.push({ x: sx, y: sy, hw, hh });
      count[grp] = (count[grp] || 0) + 1;
      let sp = sprites[used];
      if (!sp) {
        sp = new THREE.Sprite(new THREE.SpriteMaterial({ transparent: true, depthTest: false, depthWrite: false, fog: false, toneMapped: false }));
        sp.renderOrder = 20;
        sp.frustumCulled = false;
        sprites.push(sp);
        labelGroup.add(sp);
      }
      used++;
      if (sp.material.map !== tex.tex) {
        sp.material.map = tex.tex;
        sp.material.needsUpdate = true;
      }
      sp.material.opacity = cd.op;
      sp.visible = true;
      sp.position.set(wx, (l.y - rec.yo) * vs9, wz);
      sp.scale.set(tex.w * pxWorld, tex.h * pxWorld, 1);
    }
    for (let i = used; i < sprites.length; i++) sprites[i].visible = false;
  }

  // ---- city name for the HUD. Independent of which tiers are on screen: at
  // high zoom the coarse tiers that hold the place points are no longer
  // requested, so the name comes from its own small index of z10 place points
  // (city/town/village, decoded on the main thread, cached, 3x3 around the view).
  const PLACE_Z = 10;
  const PLACE_RADIUS_KM = { city: 14, town: 5, village: 2.5 };
  const placeTiles = new Map(); // "x/y" -> [{ name, cls, lon, lat }] | null while loading
  async function loadPlaceTile(x, y) {
    const key = `${x}/${y}`;
    if (placeTiles.has(key)) return;
    placeTiles.set(key, null);
    try {
      const buf = await getVectorTile(PLACE_Z, x, y);
      if (!buf) { placeTiles.set(key, []); return; }
      const layer = decodeTile(buf, new Set(["place"])).place;
      const n = 2 ** PLACE_Z;
      const out = [];
      for (const f of layer ? layer.features : []) {
        if (f.type !== 1 || !PLACE_RADIUS_KM[f.props.class]) continue;
        const nm = labelName(f.props, getLang());
        const g = f.geom[0];
        if (!nm || !g || g[0] < 0 || g[0] >= 1 || g[1] < 0 || g[1] >= 1) continue;
        const lat = (Math.atan(Math.sinh(Math.PI * (1 - (2 * (y + g[1])) / n))) * 180) / Math.PI;
        out.push({ name: nm, cls: f.props.class, lon: ((x + g[0]) / n) * 360 - 180, lat, imp: placeImportance(f.props) });
      }
      placeTiles.set(key, out);
      dirty = true;
      placeSig = "";
    } catch {
      placeTiles.delete(key); // retried on a later frame
    }
  }
  let placeSig = "";
  function updatePlaceName(frame) {
    const n = 2 ** PLACE_Z;
    const tx = Math.floor(((frame.lon + 180) / 360) * n);
    const latR = (frame.lat * Math.PI) / 180;
    const ty = Math.floor(((1 - Math.log(Math.tan(latR) + 1 / Math.cos(latR)) / Math.PI) / 2) * n);
    const sig = `${tx}/${ty}|${frame.lon.toFixed(3)}|${frame.lat.toFixed(3)}|${placeTiles.size}`;
    if (sig === placeSig) return;
    placeSig = sig;
    for (let dy = -1; dy <= 1; dy++) {
      for (let dx = -1; dx <= 1; dx++) {
        const y = ty + dy;
        if (y < 0 || y >= n) continue;
        loadPlaceTile((((tx + dx) % n) + n) % n, y);
      }
    }
    // nearest place, each class with its own reach (a city name holds over its whole urban area)
    const kx = 111.32 * Math.cos(latR);
    let best = null;
    let bestS = Infinity;
    let pending = false;
    for (let dy = -1; dy <= 1; dy++) {
      for (let dx = -1; dx <= 1; dx++) {
        const list = placeTiles.get(`${(((tx + dx) % n) + n) % n}/${ty + dy}`);
        // null while the tile is in flight; an empty list has loaded
        if (!list) {
          pending = true;
          continue;
        }
        for (const p of list) {
          let dlon = p.lon - frame.lon;
          dlon -= 360 * Math.round(dlon / 360);
          const d = Math.hypot(dlon * kx, (p.lat - frame.lat) * 111.32);
          const score = d / PLACE_RADIUS_KM[p.cls];
          if (score < bestS) {
            bestS = score;
            best = p;
          }
        }
      }
    }
    // Drop the previous city once this view's tiles are in. An extract tile
    // can be empty of places, and keeping the last name would label Monaco
    // as Budapest after a fly.
    if (!pending) cityName = best ? best.name : "";
  }

  // ------------------------------------------------------------ badges
  // Category icons above business / civic buildings: from zoom 15.3, best-ranked
  // first, no screen overlap, at most BADGE_CAP. Cheap enough to redo on change.
  const BADGE_PX = 30;
  let badgeSig = "";
  let badgePrevSig = "";
  const badgeItems = [];
  for (let i = 0; i < BADGE_CAP; i++) badgeItems.push({ x: 0, y: 0, z: 0, cat: "", op: 1 });
  const badgeV = new THREE.Vector3();
  function updateBadges(frame, vs9) {
    const op = sstep(frame.zoom, 15.3, 15.7);
    if (op <= 0.02) {
      if (badges.mesh.visible) {
        badges.hide();
        badgeSig = "";
      }
      return;
    }
    const sig = `${frame.cx}|${frame.cy}|${frame.orthoSize}|${frame.azimuth}|${frame.pitch}|${vs9}|${frame.canvasHeight}|${frame.aspect}|${op}|${chunks.size}`;
    const still = sig === badgePrevSig;
    badgePrevSig = sig;
    // while the camera moves redo it every other frame, once it stops redo it at once
    if (sig === badgeSig || (!still && frameNo % 2 !== 0)) return;
    badgeSig = sig;
    const cands = [];
    for (const t of lodState.order) {
      if (t.tier.z !== CHUNK_Z) continue;
      for (const v of t.need) {
        const rec = chunks.get(v.key);
        if (!rec || rec.z !== CHUNK_Z || !rec.group.visible || rec.fb < 0.5) continue;
        if (!rec.badgePlots) rec.badgePlots = rec.plots.filter((p) => p.category);
        for (const p of rec.badgePlots) cands.push({ p, rec, v });
      }
    }
    cands.sort((a, b) => a.p.rank - b.p.rank || b.p.area_m2 - a.p.area_m2);
    const W = frame.canvasHeight * frame.aspect;
    const H = frame.canvasHeight;
    const pxWorld = frame.orthoSize / Math.max(1, frame.canvasHeight);
    const taken = [];
    let n = 0;
    const half = BADGE_PX * 0.5 + 2;
    for (const c of cands) {
      if (n >= BADGE_CAP) break;
      const { p, rec, v } = c;
      const wx = v.ox + p.cx * v.s;
      const wz = v.oz + p.cz * v.s;
      const wy = (Math.max(p.base_m + p.height_m, p.top_m) + 3 - rec.yo) * vs9;
      badgeV.set(wx, wy, wz).project(camera);
      const sx = (badgeV.x * 0.5 + 0.5) * W;
      const sy = (-badgeV.y * 0.5 + 0.5) * H;
      if (sx < half || sx > W - half || sy < half + 40 || sy > H - 20) continue;
      // the badge body floats above the anchor, so test the box over it
      const by = sy - BADGE_PX * 0.45;
      let clash = false;
      for (const t of taken) {
        if (Math.abs(t[0] - sx) < half * 1.7 && Math.abs(t[1] - by) < half * 1.7) {
          clash = true;
          break;
        }
      }
      if (clash) continue;
      taken.push([sx, by]);
      const it = badgeItems[n++];
      it.x = wx;
      it.y = wy;
      it.z = wz;
      it.cat = p.category;
      it.op = op;
    }
    badges.set(badgeItems, n, pxWorld, BADGE_PX);
    dirty = true;
  }

  // ------------------------------------------------------------ streaming

  // Tiles of zoom `z` whose square overlaps the rotated screen footprint,
  // nearest first.
  function pickVisible(frame, z) {
    const out = [];
    const s = 2 ** (frame.dataZoom - z);
    const n = 2 ** frame.dataZoom;
    const h = frame.orthoSize / 2;
    const hw = h * frame.aspect;
    const hd = h * groundStretch(frame.pitch ?? DEFAULT_PITCH);
    const sa = Math.sin(frame.azimuth);
    const ca = Math.cos(frame.azimuth);
    const reach = Math.hypot(hw, hd) + s;
    const cxT = frame.cx / s;
    const cyT = frame.cy / s;
    const r = Math.ceil(reach / s) + 1;
    const x0 = Math.floor(cxT);
    const y0 = Math.floor(cyT);
    const nTiles = 2 ** z;
    const mr = 0.72 * s + 0.05 * h;
    const mf = 0.87 * s + 0.05 * h;
    for (let dy = -r; dy <= r; dy++) {
      const y = y0 + dy;
      if (y < 0 || y >= nTiles) continue;
      for (let dx = -r; dx <= r; dx++) {
        const xr = x0 + dx;
        const x = ((xr % nTiles) + nTiles) % nTiles;
        let ox = xr * s - frame.cx;
        const oz = y * s - frame.cy;
        ox -= n * Math.round(ox / n);
        const px = ox + s / 2;
        const pz = oz + s / 2;
        const pr = px * ca - pz * sa;
        const pf = -px * sa - pz * ca;
        if (Math.abs(pr) > hw + mr || Math.abs(pf) > hd + mf) continue;
        out.push({ key: `${z}/${x}/${y}`, z, x, y, ox, oz, s, dist: Math.hypot(px, pz) });
      }
    }
    out.sort((a, b) => a.dist - b.dist);
    return out;
  }

  function schedule(wanted, needDetail) {
    const now = performance.now();
    const want = new Set(wanted.map((w) => w.key));
    // cancel work nobody needs any more
    for (const [key, job] of inflight) {
      if (want.has(key)) continue;
      job.rec.worker.postMessage({ type: "cancel", key, gen: job.gen });
      job.rec.load--;
      inflight.delete(key);
    }
    queue = wanted.filter((w) => {
      if (inflight.has(w.key)) return false;
      const have = chunks.get(w.key);
      if (have && have.gen === gen && (w.z !== CHUNK_Z || have.detail || !needDetail)) return false;
      const f = failures.get(w.key);
      return !(f && f.until > now);
    });
    // cheap coarse tiles first (they are the fallback), then z14 nearest first
    queue.sort((a, b) => (a.z === b.z ? a.dist - b.dist : a.z - b.z));
    while (inflight.size < MAX_INFLIGHT && queue.length) {
      const job = queue.shift();
      let rec = workers[0];
      for (const w of workers) if (w.load < rec.load) rec = w;
      rec.load++;
      inflight.set(job.key, { rec, t0: now, gen });
      rec.worker.postMessage({ type: "build", key: job.key, z: job.z, x: job.x, y: job.y, detail: needDetail, lang: getLang(), gen });
    }
  }

  // Labels are baked into the tile meshes by the workers, so a language change
  // rebuilds every tile. The built tiles stay on screen (rec.gen is stale) and
  // schedule() queues a rebuild for each one that is wanted; addChunk() keeps
  // the old mesh underneath until the replacement has faded in, so the city
  // never blanks. Results from the old generation are dropped.
  onLangChange(() => {
    gen++;
    for (const [key, job] of inflight) {
      job.rec.worker.postMessage({ type: "cancel", key, gen: job.gen });
      job.rec.load--;
    }
    inflight.clear();
    arrived.length = 0;
    failures.clear();
    placeTiles.clear();
    placeSig = "";
    dirty = true;
  });

  // One LRU over all tiers: per-tier resident caps plus a byte budget. Tiles
  // wanted this frame are never evicted.
  function evict(keep) {
    const byTier = new Map();
    let bytes = 0;
    for (const c of chunks.values()) {
      bytes += c.bytes;
      byTier.set(c.z, (byTier.get(c.z) || 0) + 1);
    }
    const over = (c) => (byTier.get(c.z) || 0) > MAX_RESIDENT[c.z];
    if (bytes <= MAX_BYTES && ![...chunks.values()].some(over)) return;
    const list = [...chunks.values()].filter((c) => !keep.has(c.key)).sort((a, b) => a.lastUsed - b.lastUsed);
    for (const rec of list) {
      if (bytes <= MAX_BYTES && !over(rec)) continue;
      bytes -= rec.bytes;
      byTier.set(rec.z, byTier.get(rec.z) - 1);
      disposeChunk(rec);
    }
  }

  // ------------------------------------------------------------ continuous look

  // Globe values come from main.js at construction; city values blend in over
  // zoom, so nothing flips at a threshold.
  let sunState = lightLook(40);
  let sunDirty = false;
  let sunKey = "";
  let occStamp = "";
  let lightBlend = 0; // 0 = globe look (GPU day/night overlay), 1 = city lights
  let layerTime = performance.now();
  const globeLights = {};
  for (const k of ["hemi", "sun", "fill"]) {
    const l = lights[k] || (k === "sun" ? sun : null);
    if (l) globeLights[k] = { l, i: l.intensity, c: l.color.clone(), g: l.groundColor ? l.groundColor.clone() : null };
  }
  const tmpC = new THREE.Color();
  // Weather look (weather/fx.js): { k:{hemi,sun,fill}, tint, flash, shadowK, fogAmt, fogColor }.
  // It scales the city lights and fog by the same blend `f`, so zoomed-out
  // views keep their own look and nothing pops.
  let wxLook = null;
  const COOL = new THREE.Color(0xb9c4cf);
  const FOG_MAX = 0.4; // weather fog never hazes more than this at the far edge
  const FLASH = new THREE.Color(0xdfe8ff);
  function cityTargets() {
    const look = sunState;
    return {
      hemi: { intensity: look.hemiIntensity, color: look.hemiSky, ground: look.hemiGround },
      sun: { intensity: look.sunIntensity, color: look.sunColor },
      fill: { intensity: look.fillIntensity, color: look.fillColor },
    };
  }
  function applyLights(f) {
    const targets = cityTargets();
    const night = sunState.night;
    const w = wxLook ? f : 0;
    for (const k of Object.keys(globeLights)) {
      const { l, i, c, g } = globeLights[k];
      const C = targets[k];
      // City zoom uses the time-of-day targets. The globe (f near 0) keeps
      // its own colours in daylight and eases into the same night look.
      const blend = f; // the globe's own night is the GPU overlay (daynight.js)
      l.intensity = lerp(i, C.intensity, blend);
      l.color.copy(c).lerp(tmpC.setHex(C.color), blend);
      if (g && C.ground != null) l.groundColor.copy(g).lerp(tmpC.setHex(C.ground), blend);
      if (w > 0) {
        l.intensity = l.intensity * lerp(1, wxLook.k[k] ?? 1, w) + wxLook.flash * w * (k === "hemi" ? 2.2 : k === "sun" ? 1.6 : 0.4);
        l.color.lerp(COOL, wxLook.tint * w).lerp(FLASH, Math.min(1, wxLook.flash) * 0.6 * w);
        if (g && C.ground != null) l.groundColor.lerp(COOL, wxLook.tint * w * 0.6);
      }
    }
  }

  function startLod() {
    lodOn = true;
    root.visible = true;
    labelGroup.visible = true;
    scene.fog = fog;
    dirty = true;
  }

  function stopLod() {
    lodOn = false;
    groundOn = false;
    dropM = 0;
    root.visible = false;
    labelGroup.visible = false;
    if (sun) {
      sun.castShadow = false;
      sun.position.copy(sunHome);
      sun.target.position.set(0, 0, 0);
    }
    scene.fog = null;
    applyLights(0);
    camera.near = 0.1;
    camera.far = 4000;
    camera.updateProjectionMatrix();
    dirty = true;
  }

  // ------------------------------------------------------------ per frame

  function update(frame) {
    const tU = performance.now();
    const dt = Math.min(0.1, (tU - layerTime) / 1000);
    layerTime = tU;
    applySun(frame);
    const Z = frame.zoom;
    active = Z >= (active ? LEAVE_ZOOM : ENTER_ZOOM);
    const should = Z >= LOD_MIN_ZOOM;
    if (should && !lodOn) startLod();
    else if (!should && lodOn) stopLod();
    if (!lodOn) {
      if (sun) sun.position.copy(SUN_DIR).multiplyScalar(60);
      lightBlend = 0;
      applyLights(0);
      updateLayers(frame, dt);
      return;
    }
    frameNo++;
    const now = performance.now();

    // ---- which tiles each tier wants
    const order = [];
    const wantedAll = [];
    needNow = new Set();
    for (const t of TIER_LIST) {
      const on = Z >= t.lo - 0.01 && Z <= t.hi + KEEP_BELOW;
      const all = on ? pickVisible(frame, t.z) : [];
      const cap = MAX_VISIBLE[t.id];
      const need = all.length > cap ? all.slice(0, cap) : all;
      const w = sstep(Z, t.lo, t.lo + TIER_BLEND);
      order.push({ tier: t, all, need, w });
      for (const v of need) {
        needNow.add(v.key);
        wantedAll.push(v);
      }
    }
    order.reverse(); // finest first for the label pass
    lodState = { order };
    const byId = Object.fromEntries(order.map((o) => [o.tier.id, o]));

    if (arrived.length) {
      // Centre-most first; drop results for tiles that left the view meanwhile.
      const keep = arrived.filter((m) => m.gen === gen && needNow.has(m.key));
      arrived.length = 0;
      arrived.push(...keep);
      arrived.sort((a, b) => (a.z || 14) - (b.z || 14) || a.x - b.x);
      // A couple of tiles per frame keeps the upload slice short.
      let budget = 0;
      while (arrived.length && budget < 2) {
        const m = arrived.shift();
        const tA = performance.now();
        addChunk(m);
        timing.addMax = Math.max(timing.addMax, performance.now() - tA);
        budget += (m.z || 14) === CHUNK_Z ? 1 : 0.35;
      }
    }

    const detail = Z >= DETAIL_ZOOM;
    schedule(wantedAll, detail);

    // ---- coverage: a coarse tile may be hidden once everything finer over it is ready
    const covered = new Set();
    for (let i = 0; i < TIER_LIST.length - 1; i++) {
      const coarse = TIER_LIST[i];
      const fine = byId[TIER_LIST[i + 1].id];
      if (!fine.all.length || fine.w < 0.999) continue;
      const sh = fine.tier.z - coarse.z;
      const bad = new Set();
      const ok = new Set();
      for (const v of fine.all) {
        const pk = `${coarse.z}/${v.x >> sh}/${v.y >> sh}`;
        const r = chunks.get(v.key);
        if (r && r.fade >= 0.999 && fine.need.includes(v)) ok.add(pk);
        else bad.add(pk);
      }
      for (const pk of ok) if (!bad.has(pk)) covered.add(pk);
    }

    // ---- place and fade every tile
    const vs9 = frame.verticalScale / 9000;
    waterVisible = false;
    const bW = sstep(Z, 13.3, 14.4); // building height-less dissolve for z14
    let fading = false;
    for (const o of order) {
      for (const v of o.need) {
        const rec = chunks.get(v.key);
        if (!rec) continue;
        rec.lastUsed = now;
        if (rec.fade < 1) {
          rec.fade = Math.min(1, (now - rec.t0) / FADE_MS);
          fading = true;
          if (rec.fade >= 1 && rec.under) {
            disposeMeshes(rec.under);
            rec.under = null;
          }
        }
        const hide = covered.has(v.key);
        rec.covered = hide;
        rec.fg = o.w * rec.fade;
        rec.fb = (rec.z === CHUNK_Z ? Math.min(o.w, bW) : o.w) * rec.fade;
        rec.ox = v.ox;
        rec.oz = v.oz;
        rec.s = v.s;
        const vis = !hide && rec.fg > 0.004;
        rec.group.visible = vis;
        rec.group.position.set(v.ox, -rec.yo * vs9, v.oz);
        rec.group.scale.set(v.s, vs9, v.s);
        if (rec.under) {
          const u = rec.under;
          u.fg = o.w;
          u.fb = rec.z === CHUNK_Z ? Math.min(o.w, bW) : o.w;
          u.group.visible = vis;
          u.group.position.copy(rec.group.position);
          u.group.scale.copy(rec.group.scale);
        }
        if (vis && rec.z === CHUNK_Z) {
          const sw = rec.detail;
          for (const m of rec.meshes) if (m.name === "markings" || m.name === "sidewalks") m.visible = sw;
          for (const t of rec.trees) t.visible = sw;
          if (rec.hasWater) waterVisible = true;
          syncLayerInfo(rec);
          if (rec.lamps) rec.lamps.visible = Z >= 15 && sunState.night > 0.04;
          if (rec.overlayDirty) rebuildOverlay(rec);
          if (rec.overlay) {
            rec.overlay[0].material.opacity = 0.36 * rec.fb;
            rec.overlay[1].material.opacity = rec.fb;
          }
        }
      }
    }
    for (const rec of chunks.values()) {
      if (needNow.has(rec.key)) continue;
      rec.group.visible = false;
      if (rec.under) rec.under.group.visible = false;
    }
    if (fading) dirty = true;
    evict(needNow);
    const z14 = byId[14];
    last = { frame, s: 2 ** (frame.dataZoom - CHUNK_Z), vs9, visible: z14.need };

    // ---- continuous scene parameters
    groundOn = Z >= 9.45;
    const gw = sstep(Z, 9.0, 9.6);
    const mpt = (EQUATOR_M * Math.cos((frame.lat * Math.PI) / 180)) / 2 ** frame.dataZoom; // metres per dataZoom tile
    dropM = gw > 0 ? gw * (TERRAIN_DROP_M + 0.5 * (mpt / 72)) : 0;
    lightBlend = sstep(Z, 12.6, 14.0);
    applyLights(lightBlend);

    // camera depth slab, tight so depth precision survives tiny local units
    const h = frame.orthoSize / 2;
    const slab = 5 * h + 3;
    const near = Math.max(0.1, 120 - slab);
    const far = 120 + slab;
    if (camera.near !== near || camera.far !== far) {
      camera.near = near;
      camera.far = far;
      camera.updateProjectionMatrix();
    }
    const fogF = sstep(Z, 12.0, 14.0);
    fog.near = 120 + 0.15 * h + (1 - fogF) * 12 * h;
    // a flatter view sees ground much farther behind the focus: pull the haze in so the
    // streamed area (nearest chunks first) ends in fog, not in a hard edge
    const pitch = frame.pitch ?? DEFAULT_PITCH;
    const farD = 4 * h - 2.5 * h * Math.max(0, 1 / Math.tan(pitch) - 1 / Math.tan(DEFAULT_PITCH));
    fog.far = 120 + farD + (1 - fogF) * 120 * h;
    fog.color.setHex(PALETTE.haze);
    if (wxLook) {
      // Capped: the near half of the view stays crisp and the farthest
      // things in view are at most ~40% hazed; the colour is only tinted.
      const a = wxLook.fogAmt * fogF;
      const near = lerp(fog.near, 120 + 1.0 * h, a);
      const farEdge = 120 + farD; // deepest visible ground
      const far = near + (farEdge - near) / FOG_MAX; // factor at farEdge = FOG_MAX
      fog.far = lerp(fog.far, far, a);
      fog.near = near;
      fog.color.lerp(wxLook.fogColor, 0.55 * a);
    }

    // shadows fade in with the buildings, only where they exist
    const shF = sstep(Z, 13.7, 14.5);
    if (sun) {
      sun.shadow.intensity = shF * (wxLook ? wxLook.shadowK : 1);
      const on = shF > 0.02;
      if (sun.castShadow !== on) sun.castShadow = on;
      const ground = camera.position.y - cameraHeight(pitch);
      sun.target.position.set(0, ground, 0);
      sun.position.copy(SUN_DIR).multiplyScalar(60).add(sun.target.position);
      const R = Math.hypot(h * frame.aspect, h * groundStretch(pitch)) * 1.04 + 0.2;
      const cam = sun.shadow.camera;
      if (Math.abs(cam.right - R) > 1e-4) {
        cam.left = -R;
        cam.right = R;
        cam.top = R;
        cam.bottom = -R;
        cam.near = 60 - R - 3;
        cam.far = 60 + R + 3;
        cam.updateProjectionMatrix();
      }
      sun.updateMatrixWorld();
      sun.target.updateMatrixWorld();
    }

    // ribbon shaders: pixel size, metres per pixel, depth bias
    const pr = renderer.getPixelRatio();
    const sh = mats.ribbonShared;
    renderer.getDrawingBufferSize(sh.uRes.value);
    const pxWorld = frame.orthoSize / Math.max(1, frame.canvasHeight);
    sh.uMPP.value = (pxWorld * mpt) / pr;
    sh.uPR.value = pr;
    sh.uZoom.value = Z;
    const ndcPerWorld = 2 / (far - near);
    // the ribbons sit on the tier's own heights, the ground mesh is decimated: lift
    // them by a few pixels plus a share of the mesh cell so they are never buried
    const cellW = (mpt / 72) * (frame.verticalScale / 9000);
    mats.ribbonRoad.uniforms.uBias.value = (3 * pxWorld + 0.12 * cellW) * ndcPerWorld * 1.8;
    mats.ribbonBorder.uniforms.uBias.value = (10 * pxWorld + 0.3 * cellW) * ndcPerWorld * 1.8;

    mats.water.uniforms.uTime.value = now / 1000;
    const tL = performance.now();
    updatePlaceName(frame);
    if (frameNo % 3 === 0 || dirty) updateLabels(frame, vs9);
    updateBadges(frame, vs9);
    updateLayers(frame, dt);
    timing.labelMax = Math.max(timing.labelMax, performance.now() - tL);
    timing.updMax = Math.max(timing.updMax, performance.now() - tU);
  }

  // ------------------------------------------------------------ day and night

  function applySun(frame) {
    const when = clock.now();
    const sol = solarPosition(when, frame.lon, frame.lat);
    sunState = lightLook(sol.elevationDeg);
    const v = sunVector(sol.azimuthDeg, sol.elevationDeg);
    SUN_DIR.set(v.x, Math.max(0.08, v.y), v.z).normalize();
    // Coarse on purpose: the sun moves up to 0.25 deg/min, so this repaints an idle
    // page every ~20-30 s instead of every few seconds.
    const key = `${sunState.night.toFixed(2)}|${(Math.round(sol.azimuthDeg * 2) / 2).toFixed(1)}|${sol.elevationDeg.toFixed(1)}`;
    if (key !== sunKey) {
      sunKey = key;
      sunDirty = true;
    }
    if (mats.buildings.userData.uNight) mats.buildings.userData.uNight.value = sunState.night;
    // Window occupancy x darkness per building class. Local time moves one
    // minute per game minute, so refresh at most once a minute (and when the
    // view moves a degree, as local time follows longitude).
    const occKey = `${Math.floor(when / 60000)}|${Math.round(frame.lon)}|${Math.round(frame.lat)}|${sol.elevationDeg.toFixed(1)}`;
    if (occKey !== occStamp) {
      occStamp = occKey;
      sunDirty = true; // the new window lights need a repaint even if the sun key held
      occupancyAll(when, frame.lon, frame.lat, sol.elevationDeg, mats.buildings.userData.uOcc.value);
    }
    mats.water.uniforms.uDeep.value.copy(waterDeepDay).lerp(waterDeepNight, sunState.night);
    mats.water.uniforms.uShallow.value.copy(waterShallowDay).lerp(waterShallowNight, sunState.night);
    lampMat.opacity = sunState.night;
    if (terrain && terrain.setNight) terrain.setNight(sunState.night * lightBlend);
  }

  function lampPoints(roads, K) {
    const step = 52;
    const pts = [];
    for (const road of roads) {
      if (!LAMP_CLS.has(road.cls)) continue;
      const p = road.pts;
      if (!p || p.length < 6) continue;
      const n = p.length / 3;
      let carry = step * 0.5;
      for (let i = 1; i < n; i++) {
        const x0 = p[(i - 1) * 3];
        const y0 = p[(i - 1) * 3 + 1];
        const z0 = p[(i - 1) * 3 + 2];
        const x1 = p[i * 3];
        const y1 = p[i * 3 + 1];
        const z1 = p[i * 3 + 2];
        const seg = Math.hypot((x1 - x0) * K, (z1 - z0) * K);
        if (seg < 0.05) continue;
        let dist = carry;
        while (dist <= seg) {
          const t = dist / seg;
          pts.push(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t + 8, z0 + (z1 - z0) * t);
          dist += step;
        }
        carry = dist - seg;
      }
    }
    if (pts.length < 3) return null;
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.BufferAttribute(new Float32Array(pts), 3));
    const mesh = new THREE.Points(geo, lampMat);
    mesh.frustumCulled = false;
    mesh.renderOrder = 6;
    mesh.visible = false;
    mesh.name = "lamps";
    return mesh;
  }

  // ------------------------------------------------------------ layer hook
  //
  // Layers draw inside a chunk's THREE.Group, so they inherit its transform
  // and stay stuck to the ground through pan and zoom.
  //
  // Chunk-local space (group children, road pts, toWorld, footprintWorld):
  //   x  east,  0 at the tile's west edge,  1 at the east edge
  //   z  south, 0 at the tile's north edge, 1 at the south edge
  //   y  metres above sea level
  // The group's Y scale is verticalScale/9000. Its XZ scale is `info.scale`
  // (2^(dataZoom-14)). Scene position of a local point is
  //   (origin.x + x * scale,  y * verticalScale/9000,  origin.y + z * scale)
  // with an extra vertical sink on coarse tiers. origin/scale are updated
  // in place every frame; local coordinates are not.
  // heightWorld is metres, the same unit as local y.
  //
  // onChunk(key, info, group) when a z14 chunk becomes resident.
  // offChunk(key) when that chunk is evicted or replaced. Remove meshes
  // you added to the group. info.roads is
  //   [{ cls, pts: Float32Array /* chunk-local x,y,z triplets */ }]
  // the centrelines the road ribbons were built from.
  //
  // Dummy layer, from the console (pocity.THREE is three.js):
  //   const THREE = pocity.THREE;
  //   pocity.city.addLayer({
  //     id: "debug",
  //     meshes: new Map(),
  //     onChunk(key, info, group) {
  //       console.log("onChunk", key, info.roads.length);
  //       const m = new THREE.Mesh(
  //         new THREE.BoxGeometry(0.02, 40, 0.02),
  //         new THREE.MeshBasicMaterial({ color: 0xff00aa }),
  //       );
  //       const p = info.toWorld(pocity.view.lon, pocity.view.lat, info.heightAt(pocity.view.lon, pocity.view.lat));
  //       m.position.copy(p);
  //       m.position.y += 20;
  //       group.add(m);
  //       this.meshes.set(key, m);
  //     },
  //     offChunk(key) {
  //       console.log("offChunk", key);
  //       const m = this.meshes.get(key);
  //       if (m) { m.parent && m.parent.remove(m); this.meshes.delete(key); }
  //     },
  //     update(frame) { /* frame.sunDir, frame.isNight, frame.zoom */ },
  //   });

  const layers = [];

  function localOf(lon, lat, tileX, tileY) {
    const n = 2 ** CHUNK_Z;
    let tx = lonToTileX(lon, CHUNK_Z);
    tx -= n * Math.round((tx - (tileX + 0.5)) / n);
    const tz = latToTileY(lat, CHUNK_Z);
    return { x: tx - tileX, z: tz - tileY };
  }

  function makeInfo(rec) {
    const info = {
      z: CHUNK_Z,
      x: rec.x,
      y: rec.y,
      origin: { x: rec.ox, y: rec.oz },
      scale: rec.s,
      roads: rec.roads || [],
      toWorld(lon, lat, h = 0) {
        const p = localOf(lon, lat, rec.x, rec.y);
        return new THREE.Vector3(p.x, h, p.z);
      },
      // Metres of the ground exactly as this chunk draws it (buildings and roads sit on the
      // same surface); falls back to the coarse globe terrain until the grid exists.
      heightAt(lon, lat) {
        if (rec.gh) {
          const p = localOf(lon, lat, rec.x, rec.y);
          return groundY(rec.gh, p.x, p.z);
        }
        return terrain && terrain.sample ? terrain.sample(lon, lat) : 0;
      },
      ground: { grid: () => rec.gh, y: (x, z) => (rec.gh ? groundY(rec.gh, x, z) : 0) },
      // Water raster for the crowd: at(x, z) is true over a water polygon (tile units).
      water: {
        n: rec.wr ? Math.round(Math.sqrt(rec.wr.length)) : 0,
        at(x, z) {
          const w = rec.wr;
          if (!w || !(x >= 0 && x < 1 && z >= 0 && z < 1)) return false;
          const n = Math.round(Math.sqrt(w.length));
          return w[((z * n) | 0) * n + ((x * n) | 0)] === 1;
        },
      },
      stations: rec.stations || [], // x,z tile units of railway stations and halts
    };
    rec.layerInfo = info;
    return info;
  }

  function syncLayerInfo(rec) {
    if (!rec.layerInfo) return;
    rec.layerInfo.origin.x = rec.ox;
    rec.layerInfo.origin.y = rec.oz;
    rec.layerInfo.scale = rec.s;
  }

  function notifyOn(rec) {
    if (rec.z !== CHUNK_Z || rec.layerOn) return;
    rec.layerOn = true;
    const info = rec.layerInfo || makeInfo(rec);
    for (const layer of layers) {
      try {
        if (layer.onChunk) layer.onChunk(rec.key, info, rec.group);
      } catch (err) {
        console.warn("layer onChunk", layer && layer.id, err);
      }
    }
  }

  function notifyOff(rec) {
    if (!rec || rec.z !== CHUNK_Z || !rec.layerOn) return;
    rec.layerOn = false;
    for (const layer of layers) {
      try {
        if (layer.offChunk) layer.offChunk(rec.key);
      } catch (err) {
        console.warn("layer offChunk", layer && layer.id, err);
      }
    }
  }

  function updateLayers(frame, dt) {
    if (!layers.length) return;
    const when = clock.now();
    const frameInfo = {
      zoom: frame.zoom,
      lon: frame.lon,
      lat: frame.lat,
      azimuth: frame.azimuth,
      time: when,
      dt,
      sunDir: SUN_DIR,
      isNight: sunState.isNight,
    };
    for (const layer of layers) {
      try {
        if (layer.update) layer.update(frameInfo);
      } catch (err) {
        console.warn("layer update", layer && layer.id, err);
      }
    }
  }

  function addLayer(layer) {
    layers.push(layer);
    for (const rec of chunks.values()) {
      if (rec.z !== CHUNK_Z || !rec.layerOn) continue;
      try {
        if (layer.onChunk) layer.onChunk(rec.key, rec.layerInfo || makeInfo(rec), rec.group);
      } catch (err) {
        console.warn("layer onChunk", layer && layer.id, err);
      }
    }
    dirty = true;
    return () => {
      const i = layers.indexOf(layer);
      if (i >= 0) layers.splice(i, 1);
      try {
        if (layer.dispose) layer.dispose();
      } catch (err) {
        console.warn("layer dispose", layer && layer.id, err);
      }
    };
  }

  function footprintToWorld(ring, heightM) {
    if (!ring || ring.length < 3) return null;
    let lon = 0;
    let lat = 0;
    for (const p of ring) {
      lon += p[0];
      lat += p[1];
    }
    lon /= ring.length;
    lat /= ring.length;
    const y = Math.floor(latToTileY(lat, CHUNK_Z));
    if (y < 0 || y >= 2 ** CHUNK_Z) return null;
    const x = wrapChunkX(Math.floor(lonToTileX(lon, CHUNK_Z)));
    const key = `${CHUNK_Z}/${x}/${y}`;
    const rec = chunks.get(key);
    if (!rec) return null;
    const footprintWorld = ring.map(([plon, plat]) => {
      const p = localOf(plon, plat, x, y);
      const h = terrain && terrain.sample ? terrain.sample(plon, plat) : 0;
      return new THREE.Vector3(p.x, h, p.z);
    });
    return { key, footprintWorld, heightWorld: heightM };
  }

  // ------------------------------------------------------------ picking

  function plotAt(rec, x, z) {
    for (const p of rec.plots) {
      const b = p.bbox;
      if (x < b[0] || x > b[2] || z < b[1] || z > b[3]) continue;
      if (pipF(p.ring, p.len, x, z)) return p;
    }
    return null;
  }

  function pick(lon, lat) {
    const fx = lonToTileX(lon, CHUNK_Z);
    const fy = latToTileY(lat, CHUNK_Z);
    const x = wrapChunkX(Math.floor(fx));
    const y = Math.floor(fy);
    const rec = chunks.get(`${CHUNK_Z}/${x}/${y}`);
    if (!rec) return null;
    return plotAt(rec, fx - Math.floor(fx), fy - y);
  }

  const lo = new THREE.Vector3();
  const ld = new THREE.Vector3();
  // Ray (world space) against the plot prisms. Returns the nearest plot hit.
  function pickRay(ray) {
    if (!active || !last) return null;
    const { s, vs9, visible: vis } = last;
    let best = null;
    let bestT = Infinity;
    for (const v of vis) {
      const rec = chunks.get(v.key);
      if (!rec || !rec.plots.length) continue;
      lo.set((ray.origin.x - v.ox) / s, ray.origin.y / vs9, (ray.origin.z - v.oz) / s);
      ld.set(ray.direction.x / s, ray.direction.y / vs9, ray.direction.z / s);
      if (ld.y > -1e-9) continue;
      for (const p of rec.plots) {
        const top = p.top_m;
        const bot = p.base_m - 0.5;
        const t0 = (top - lo.y) / ld.y;
        const t1 = (bot - lo.y) / ld.y;
        const ax = lo.x + ld.x * t0;
        const az = lo.z + ld.z * t0;
        const bx = lo.x + ld.x * t1;
        const bz = lo.z + ld.z * t1;
        const b = p.bbox;
        if (Math.max(ax, bx) < b[0] || Math.min(ax, bx) > b[2] || Math.max(az, bz) < b[1] || Math.min(az, bz) > b[3]) continue;
        for (let k = 0; k <= 6; k++) {
          const t = t0 + ((t1 - t0) * k) / 6;
          if (t >= bestT) break;
          const px = lo.x + ld.x * t;
          const pz = lo.z + ld.z * t;
          if (px < b[0] || px > b[2] || pz < b[1] || pz > b[3]) continue;
          if (pipF(p.ring, p.len, px, pz)) {
            best = p;
            bestT = t;
            break;
          }
        }
      }
    }
    return best;
  }

  // ------------------------------------------------------------ public API

  return {
    update,
    // HUD "city mode" flag: thresholded with hysteresis, changes no visuals
    get active() {
      return active;
    },
    // vector tiers are drawn at all (zoom >= 5.4)
    get lodActive() {
      return lodOn;
    },
    // ground tiers have taken over from the globe terrain: hide Natural Earth overlays
    get lodGround() {
      return groundOn;
    },
    placeName: () => cityName,
    // console helper: per-tile state
    debugTiles: () => [...chunks.values()].map((r) => ({ key: r.key, visible: r.group.visible, fade: +r.fade.toFixed(2), fg: +r.fg.toFixed(2), needed: needNow.has(r.key), covered: r.covered === true, meshes: r.meshes.map((m) => m.name).join("/") })),
    get loaded() {
      return chunks.size;
    },
    // metres the globe terrain sinks so the tier ground is the visible surface
    get terrainDrop() {
      return lodOn ? dropM : 0;
    },
    setWeatherLook(look) {
      wxLook = look;
    },
    addLayer,
    // paced = a frame for a running animation (crowd, signs): it renders, but is not a
    // change, so it neither wakes the water shimmer nor extends the active period.
    requestRender(paced = false) {
      if (paced) pacedDirty = true;
      else dirty = true;
    },
    footprintToWorld,
    get sunState() {
      return sunState;
    },
    get lightBlend() {
      return lightBlend;
    },
    pick,
    pickRay,
    plotById: (id) => plotIndex.get(id) || null,
    setPlotState(id, state) {
      if (!state || state === "free" || state === "built") plotStates.delete(id);
      else plotStates.set(id, state);
      markOverlay(id);
    },
    setSelected(id) {
      const prev = selectedId;
      selectedId = id || "";
      if (prev) markOverlay(prev);
      if (selectedId) markOverlay(selectedId);
    },
    onPlotsChanged(cb) {
      listeners.push(cb);
    },
    // 0 = nothing, 1 = only the water animation is due, 2 = real change,
    // 3 = only a paced animation frame (the water moves with it).
    takeDirty(now, animate = true) {
      if (sunDirty) {
        sunDirty = false;
        if (!lodOn) return 2;
        dirty = true;
      }
      if (!lodOn) return 0;
      if (dirty) {
        dirty = false;
        lastWater = now; // this render shows the water too: no extra shimmer-only frame on top
        pacedDirty = false;
        return 2;
      }
      if (pacedDirty) {
        pacedDirty = false;
        lastWater = now;
        return 3;
      }
      if (animate && waterVisible && now - lastWater >= WATER_FRAME_MS) {
        lastWater = now;
        return 1;
      }
      return 0;
    },
    get busy() {
      return lodOn && (inflight.size > 0 || queue.length > 0 || arrived.length > 0);
    },
    stats() {
      let triangles = 0;
      let plots = 0;
      let bytes = 0;
      const tiers = {};
      for (const t of TIER_LIST) tiers[t.id] = { tiles: 0, mb: 0, avgMs: perTier[t.id].jobs ? perTier[t.id].ms / perTier[t.id].jobs : 0 };
      for (const c of chunks.values()) {
        triangles += c.triangles;
        plots += c.plots.length;
        bytes += c.bytes;
        tiers[c.z].tiles++;
        tiers[c.z].mb += c.bytes / 1e6;
      }
      return {
        chunks: chunks.size,
        loading: inflight.size + queue.length + arrived.length,
        triangles,
        plots,
        jobs: totals.jobs,
        avgBuildMs: totals.jobs ? totals.buildMs / totals.jobs : 0,
        avgBytes: totals.jobs ? totals.bytes / totals.jobs : 0,
        residentMB: bytes / 1e6,
        tiers,
        mainMs: (() => {
          const t = { ...timing };
          timing.addMax = timing.labelMax = timing.updMax = 0;
          return t;
        })(),
      };
    },
  };
}

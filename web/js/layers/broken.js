// Boarded-up bankrupt plots: a dark prism, plank texture, weed tufts, and a
// bouncing fire-sale sign. Clicking the footprint or the sign selects the plot.

import * as THREE from "/js/vendor/three.module.js";
import { t } from "../i18n.js";
import {
  COLOR,
  asMs,
  calibrate,
  formatCoins,
  hash32,
  holdingsById,
  isBroken,
  pointInRing,
  ringCentroid,
  prefersReducedMotion,
  weedScale,
} from "./logic.js";
import { brokenMaterials, disposeTree, labelTexture, makeSprite, prismGroup, weedGeometry } from "./draw.js";

const _m = new THREE.Matrix4();
const _p = new THREE.Vector3();
const _q = new THREE.Quaternion();
const _s = new THREE.Vector3();

export function createBroken({ city, store, hud, snap, requestRender }) {
  const chunks = new Map();
  const hits = []; // { plotId, ring }
  const signs = []; // { sprite, baseY }
  let weedGeo = null;

  function holdingMap() {
    return holdingsById(store?.get?.()?.me);
  }

  function fresh(parent) {
    const g = new THREE.Group();
    g.name = "broken";
    parent.add(g);
    return g;
  }

  async function load(rec, force) {
    const tile = await snap.tile(rec.x, rec.y, { force });
    if (!chunks.has(rec.key)) return;
    build(rec, tile && tile.data);
  }

  function build(rec, data) {
    disposeTree(rec.root);
    rec.root = fresh(rec.group);
    dropHits(rec.key);
    const map = holdingMap();
    const plots = data?.plots || {};
    const mats = brokenMaterials();
    const weeds = [];
    for (const pid of Object.keys(plots)) {
      const plot = plots[pid];
      if (!isBroken(plot, map.get(pid)) || !Array.isArray(plot.g) || plot.g.length < 3) continue;
      const drawn = drawOne(rec, pid, plot, mats, weeds);
      if (!drawn) continue;
      hits.push({ key: rec.key, plotId: pid, ring: plot.g });
    }
    if (weeds.length) {
      if (!weedGeo) {
        weedGeo = weedGeometry();
        weedGeo.userData.shared = true;
      }
      const mesh = new THREE.InstancedMesh(weedGeo, mats.roof, weeds.length);
      mesh.instanceMatrix.setUsage(THREE.DynamicDrawUsage);
      mesh.frustumCulled = false;
      for (let i = 0; i < weeds.length; i++) {
        const w = weeds[i];
        _p.set(w.x, w.y, w.z);
        _q.setFromAxisAngle(_up, w.rot);
        const ws = weedScale(w.s, rec.cal.k);
        _s.set(ws.x, ws.y, ws.z);
        _m.compose(_p, _q, _s);
        mesh.setMatrixAt(i, _m);
      }
      mesh.instanceMatrix.needsUpdate = true;
      mesh.userData.weeds = weeds.length;
      rec.root.add(mesh);
    }
    requestRender();
  }

  function drawOne(rec, pid, plot, mats, weeds) {
    const h = Number(plot.h) || 8;
    let pts = null;
    let lift = h;
    if (typeof city.footprintToWorld === "function") {
      const fp = city.footprintToWorld(plot.g, h);
      if (fp && fp.key === rec.key && fp.footprintWorld?.length >= 3) {
        pts = fp.footprintWorld.map((v) => ({ x: v.x, y: v.y || 0, z: v.z }));
        if (fp.heightWorld > 0) lift = fp.heightWorld;
      }
    }
    if (!pts) pts = plot.g.map(([lon, lat]) => rec.cal.to(lon, lat, 0));
    if (pts.length < 3) return null;
    const prism = prismGroup(pts, lift, mats.wall, mats.roof);
    prism.userData.plotId = pid;
    rec.root.add(prism);
    const k = rec.cal.k || 1;
    const seed = hash32(pid);
    const nWeed = 8;
    for (let i = 0; i < nWeed; i++) {
      const a = pts[i % pts.length];
      const b = pts[(i + 1) % pts.length];
      const tMix = ((seed >>> (i % 16)) & 255) / 255;
      const outward = 1.6 / k;
      weeds.push({
        x: a.x + (b.x - a.x) * tMix,
        y: a.y || 0,
        z: a.z + (b.z - a.z) * tMix + ((i % 2 === 0 ? 1 : -1) * outward),
        s: 0.7 + (i % 3) * 0.15,
        rot: (seed % 628) / 100,
      });
    }
    const c = ringCentroid(plot.g);
    const anchor = rec.cal.to(c.lon, c.lat, lift + 3.2);
    const price = Number.isFinite(Number(plot.fs)) ? t("layer.broken.price", { price: formatCoins(plot.fs) }) : "";
    const signText = t("layer.broken.sign");
    const tex = labelTexture("broken:" + signText + "|" + price, [
      { text: signText, font: "700 26px Fredoka, sans-serif", color: "#5c3b08" },
      { text: price, font: "700 32px Fredoka, sans-serif", color: "#26323d" },
    ], { w: 360, h: 140, bg: "#f6d56a", stroke: "#8a5a10" });
    const sprite = makeSprite(tex, 22, 9, k);
    sprite.position.set(anchor.x, anchor.y, anchor.z);
    sprite.userData.plotId = pid;
    sprite.userData.signText = signText;
    sprite.userData.priceText = price;
    rec.root.add(sprite);
    signs.push({ sprite, baseY: anchor.y, key: rec.key });
    return true;
  }

  function dropHits(key) {
    for (let i = hits.length - 1; i >= 0; i--) if (hits[i].key === key) hits.splice(i, 1);
    for (let i = signs.length - 1; i >= 0; i--) if (signs[i].key === key) signs.splice(i, 1);
  }

  return {
    id: "broken",
    onChunk(key, info, group) {
      const rec = { key, x: info.x, y: info.y, group, cal: calibrate(info), root: fresh(group) };
      chunks.set(key, rec);
      void load(rec, false);
    },
    offChunk(key) {
      const rec = chunks.get(key);
      if (!rec) return;
      disposeTree(rec.root);
      dropHits(key);
      chunks.delete(key);
    },
    hasSigns() {
      return signs.length > 0;
    },
    update(frame) {
      const tSec = asMs(frame?.time) / 1000;
      const bob = prefersReducedMotion() ? 0 : Math.sin(tSec * 3) * 0.35;
      for (let i = 0; i < signs.length; i++) {
        const s = signs[i];
        s.sprite.position.y = s.baseY + bob;
      }
    },
    pick(lon, lat) {
      for (let i = 0; i < hits.length; i++) {
        if (pointInRing(hits[i].ring, lon, lat)) {
          hud?.selectPlotId?.(hits[i].plotId);
          return hits[i].plotId;
        }
      }
      return null;
    },
    onCity() {
      for (const rec of chunks.values()) void load(rec, true);
    },
    onStore() {
      for (const rec of chunks.values()) {
        const tile = snap.peekTile(rec.x, rec.y);
        if (tile) build(rec, tile.data);
      }
    },
    dispose() {
      for (const rec of chunks.values()) disposeTree(rec.root);
      chunks.clear();
      hits.length = 0;
      signs.length = 0;
      if (weedGeo) weedGeo.dispose();
      weedGeo = null;
    },
  };
}

const _up = new THREE.Vector3(0, 1, 0);

export const BROKEN_COLOR = COLOR.broken;

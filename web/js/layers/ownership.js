// Ownership rims. Green comes from store.me.holdings as soon as an outline is
// known, so a buyer does not wait for the snapshot's owner field. Blue is
// other players (name label on hover or select, name-builder names only).
// Gold is landmark. Bankrupt plots are left to the broken layer.

import * as THREE from "/js/vendor/three.module.js";
import {
  COLOR,
  calibrate,
  cityEventTile,
  holdingsById,
  inflateFlat,
  myAccountId,
  ownershipColor,
  pointInRing,
  ringCentroid,
  tileOf,
} from "./logic.js";
import { addRibbon, disposeTree, labelTexture, makeSprite } from "./draw.js";

export function createOwnership({ city, api, store, snap, names, requestRender }) {
  const chunks = new Map();
  const geom = new Map();
  let hoverId = "";
  let shownId = "";

  function meState() {
    const me = store?.get?.()?.me;
    return { map: holdingsById(me), accountId: myAccountId(me) };
  }

  function selectedId() {
    return store?.get?.()?.selectedPlot?.plot_id || "";
  }

  function freshGroup(parent) {
    const g = new THREE.Group();
    g.name = "ownership";
    parent.add(g);
    return g;
  }

  async function loadTile(rec, force) {
    const tile = await snap.tile(rec.x, rec.y, { force });
    if (!chunks.has(rec.key)) return;
    paint(rec, tile && tile.data);
    const { map } = meState();
    for (const id of map.keys()) {
      if (map.get(id) === "owned" && !geom.has(id)) void fetchPlotGeom(id);
    }
  }

  // Workaround until Plot JSON carries a ring: use g/c/h when a server sends them.
  async function fetchPlotGeom(plotId) {
    if (!api || typeof api.plot !== "function" || geom.has(plotId)) return;
    let plot = null;
    try { plot = await api.plot(plotId); } catch { return; }
    const ring = plot && (plot.g || plot.ring);
    if (!Array.isArray(ring) || ring.length < 3) return;
    const c = Array.isArray(plot.c) ? { lon: plot.c[0], lat: plot.c[1] } : ringCentroid(ring);
    if (!c || !Number.isFinite(c.lon)) return;
    const key = tileOf(c.lon, c.lat).key;
    geom.set(plotId, { ring, c, h: Number(plot.h ?? plot.height_m) || 8, key, s: "owned", o: "" });
    const rec = chunks.get(key);
    if (rec) paint(rec, snap.peekTile(rec.x, rec.y)?.data || { plots: {} });
    requestRender();
  }

  function paint(rec, data) {
    disposeTree(rec.root);
    rec.root = freshGroup(rec.group);
    rec.labels = [];
    const { map, accountId } = meState();
    const plots = Object.assign({}, data?.plots || {});
    for (const [pid, extra] of geom) {
      if (extra.key === rec.key && !plots[pid]) {
        plots[pid] = { s: "owned", g: extra.ring, c: [extra.c.lon, extra.c.lat], h: extra.h, o: extra.o || "" };
      }
    }
    for (const pid of Object.keys(plots)) {
      const plot = plots[pid];
      const holding = map.get(pid);
      const color = ownershipColor(plot, holding, accountId);
      if (color == null || !Array.isArray(plot.g) || plot.g.length < 3) continue;
      const drawn = drawPlot(rec, pid, plot, color);
      if (!drawn) continue;
      const c = (Number.isFinite(plot.c?.[0]) && { lon: plot.c[0], lat: plot.c[1] }) || ringCentroid(plot.g);
      if (c) geom.set(pid, { ring: plot.g, c, h: Number(plot.h) || drawn.lift, key: rec.key, s: plot.s, o: plot.o || "" });
      if (color === COLOR.other && names.check(plot.o)) rec.labels.push(makeLabel(rec, pid, plot.o, drawn.anchor));
    }
    applyLabels();
    requestRender();
  }

  function drawPlot(rec, pid, plot, color) {
    const h = Number(plot.h) || 8;
    let pts = null;
    let lift = h;
    if (typeof city.footprintToWorld === "function") {
      const fp = city.footprintToWorld(plot.g, h);
      if (fp && fp.key === rec.key && fp.footprintWorld && fp.footprintWorld.length >= 3) {
        pts = [];
        for (let i = 0; i < fp.footprintWorld.length; i++) {
          const v = fp.footprintWorld[i];
          pts.push({ x: v.x, y: v.y || 0, z: v.z });
        }
        if (fp.heightWorld > 0) lift = fp.heightWorld;
      }
    }
    if (!pts) pts = plot.g.map(([lon, lat]) => rec.cal.to(lon, lat, 0));
    if (!pts || pts.length < 3) return null;
    const k = rec.cal.k || 1;
    addRibbon(rec.root, inflateFlat(pts, 1.1 / k), 0.65 / k, color, 0.95, lift + 0.5);
    addRibbon(rec.root, inflateFlat(pts, 2.4 / k), 1.5 / k, color, 0.3, 0.45);
    let sx = 0;
    let sy = 0;
    let sz = 0;
    for (let i = 0; i < pts.length; i++) {
      sx += pts[i].x;
      sy += pts[i].y;
      sz += pts[i].z;
    }
    const n = pts.length;
    return { lift, anchor: { x: sx / n, y: sy / n + lift + 2, z: sz / n } };
  }

  function makeLabel(rec, pid, name, anchor) {
    const tex = labelTexture("own:" + name, [{ text: name, font: "700 28px Fredoka, sans-serif" }], {
      w: 256, h: 72, bg: "rgba(255,255,255,0.94)",
    });
    const sprite = makeSprite(tex, 28, 8, rec.cal.k);
    sprite.position.set(anchor.x, anchor.y, anchor.z);
    sprite.visible = false;
    sprite.userData.plotId = pid;
    rec.root.add(sprite);
    return sprite;
  }

  function applyLabels() {
    const show = hoverId || selectedId();
    shownId = show;
    for (const rec of chunks.values()) {
      const labels = rec.labels || [];
      for (let i = 0; i < labels.length; i++) labels[i].visible = labels[i].userData.plotId === show;
    }
  }

  return {
    id: "ownership",
    onChunk(key, info, group) {
      const rec = {
        key, x: info.x, y: info.y, info, group,
        cal: calibrate(info),
        root: freshGroup(group),
        labels: [],
      };
      chunks.set(key, rec);
      void loadTile(rec, false);
    },
    offChunk(key) {
      const rec = chunks.get(key);
      if (!rec) return;
      disposeTree(rec.root);
      chunks.delete(key);
    },
    update() {
      const sel = selectedId();
      if (sel !== shownId && !hoverId) applyLabels();
    },
    hover(lon, lat) {
      let hit = "";
      for (const [pid, g] of geom) {
        if (g.s === "bankrupt") continue;
        if (g.ring && pointInRing(g.ring, lon, lat)) { hit = pid; break; }
      }
      if (hit !== hoverId) {
        hoverId = hit;
        applyLabels();
        requestRender();
      }
      return hit;
    },
    onCity(ev) {
      const key = cityEventTile(ev, (id) => geom.get(id)?.key || null);
      if (!key) {
        for (const rec of chunks.values()) {
          snap.invalidateTile(rec.x, rec.y);
          void loadTile(rec, true);
        }
        return;
      }
      const parts = key.split("/");
      snap.invalidateTile(Number(parts[1]), Number(parts[2]));
      const rec = chunks.get(key);
      if (rec) void loadTile(rec, true);
    },
    onStore() {
      const { map } = meState();
      for (const rec of chunks.values()) paint(rec, snap.peekTile(rec.x, rec.y)?.data || { plots: {} });
      let missing = false;
      for (const id of map.keys()) if (map.get(id) === "owned" && !geom.has(id)) missing = true;
      if (missing) {
        for (const rec of chunks.values()) void loadTile(rec, true);
      }
    },
    tileOfPlot(id) {
      return geom.get(id)?.key || null;
    },
    dispose() {
      for (const rec of chunks.values()) disposeTree(rec.root);
      chunks.clear();
    },
  };
}

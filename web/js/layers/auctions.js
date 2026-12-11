// Open auctions: a gavel pin and a countdown ring, refreshed every 60 seconds.
// The pin pulses after an `outbid` notification until the auction leaves the list.

import * as THREE from "/js/vendor/three.module.js";
import { t } from "../i18n.js";
import {
  asMs,
  calibrate,
  countdown,
  metersPerPixel,
  pickNearest,
  prefersReducedMotion,
  ringFraction,
  tileOf,
  viewBBox,
} from "./logic.js";
import { disposeTree, gavelTexture, makeSprite, ringTexture } from "./draw.js";

const POLL_MS = 60_000;

export function createAuctions({ api, store, hud, requestRender }) {
  const chunks = new Map();
  const outbid = new Set();
  let rows = [];
  let marks = [];
  let timer = 0;
  let lastRing = 0;
  let lastFrame = null;

  function bbox() {
    const view = store?.get?.()?.view;
    if (view?.bbox?.length === 4) return view.bbox;
    if (lastFrame) return viewBBox(lastFrame);
    return null;
  }

  async function pull() {
    if (!api || typeof api.auctions !== "function") return;
    const box = bbox();
    if (!box) return;
    let list = null;
    try { list = await api.auctions(box); } catch { return; }
    rows = Array.isArray(list) ? list : [];
    rebuild();
  }

  function arm() {
    if (timer) clearInterval(timer);
    timer = setInterval(() => { void pull(); }, POLL_MS);
    timer.unref?.();
  }

  function rebuild() {
    for (const rec of chunks.values()) {
      disposeTree(rec.root);
      rec.root = fresh(rec.group);
    }
    marks = [];
    const now = Date.now();
    const gavel = gavelTexture();
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i];
      if (!Number.isFinite(row.lon) || !Number.isFinite(row.lat)) continue;
      if (row.ends_at && Date.parse(row.ends_at) <= now) continue;
      const key = tileOf(row.lon, row.lat).key;
      const rec = chunks.get(key);
      if (!rec) continue;
      const group = new THREE.Group();
      const icon = makeSprite(gavel, 14, 14, rec.cal.k);
      const p = rec.cal.to(row.lon, row.lat, 18);
      icon.position.set(p.x, p.y, p.z);
      const ring = makeSprite(ringTexture(ringFraction(row.ends_at, now)), 18, 18, rec.cal.k);
      ring.position.set(p.x, p.y, p.z);
      ring.userData.baseW = 18;
      ring.userData.baseH = 18;
      icon.userData.baseW = 14;
      icon.userData.baseH = 14;
      group.add(ring);
      group.add(icon);
      group.userData.plotId = row.plot_id || "";
      group.userData.auctionId = row.auction_id || "";
      group.userData.endsAt = row.ends_at || "";
      group.userData.hot = outbid.has(row.auction_id);
      group.userData.k = rec.cal.k;
      rec.root.add(group);
      marks.push({ lon: row.lon, lat: row.lat, plot_id: row.plot_id || "", auction_id: row.auction_id || "", group });
    }
    requestRender();
  }

  function fresh(parent) {
    const g = new THREE.Group();
    g.name = "auctions";
    parent.add(g);
    return g;
  }

  function refreshRings(now) {
    for (let i = 0; i < marks.length; i++) {
      const g = marks[i].group;
      if (!g) continue;
      const ring = g.children[0];
      const frac = ringFraction(g.userData.endsAt, now);
      const tex = ringTexture(frac);
      if (tex && ring.material.map !== tex) {
        ring.material.map = tex;
        ring.material.needsUpdate = true;
      }
    }
  }

  return {
    id: "auctions",
    onChunk(key, info, group) {
      const rec = { key, group, cal: calibrate(info), root: fresh(group) };
      chunks.set(key, rec);
      if (rows.length) rebuild();
      else void pull();
    },
    offChunk(key) {
      const rec = chunks.get(key);
      if (!rec) return;
      disposeTree(rec.root);
      chunks.delete(key);
      for (let i = marks.length - 1; i >= 0; i--) {
        if (!chunks.has(tileOf(marks[i].lon, marks[i].lat).key)) marks.splice(i, 1);
      }
    },
    update(frame) {
      lastFrame = frame;
      const now = asMs(frame?.time);
      if (now - lastRing > 1000) {
        lastRing = now;
        refreshRings(now);
      }
      const tSec = now / 1000;
      for (let i = 0; i < marks.length; i++) {
        const g = marks[i].group;
        if (!g || !g.userData.hot) continue;
        const pulse = prefersReducedMotion() ? 1 : 1 + Math.sin(tSec * 6) * 0.12;
        const icon = g.children[1];
        const k = g.userData.k || 1;
        icon.scale.set((icon.userData.baseW * pulse) / k, icon.userData.baseH * pulse, 1);
      }
    },
    onNotify(frame) {
      const kind = frame?.kind;
      const payload = frame?.payload || frame?.data || {};
      const id = payload.auction_id;
      if (!id) return;
      if (kind === "outbid") outbid.add(id);
      else if (kind === "auction_won" || kind === "auction_lost") outbid.delete(id);
      else return;
      for (let i = 0; i < marks.length; i++) {
        if (marks[i].auction_id === id && marks[i].group) marks[i].group.userData.hot = outbid.has(id);
      }
      requestRender();
    },
    pick(lon, lat, zoom, canvasH) {
      const tol = metersPerPixel(zoom || 16, lat, canvasH) * 20;
      const hit = pickNearest(lon, lat, marks, Math.max(14, tol));
      if (!hit || !hit.plot_id) return null;
      hud?.selectPlotId?.(hit.plot_id);
      return hit.plot_id;
    },
    start() {
      arm();
      void pull();
    },
    dispose() {
      if (timer) clearInterval(timer);
      for (const rec of chunks.values()) disposeTree(rec.root);
      chunks.clear();
    },
    get outbid() { return outbid; },
  };
}

export function auctionLabel(endsAt, now) {
  return t("layer.auction.left", { time: countdown(endsAt, now) });
}

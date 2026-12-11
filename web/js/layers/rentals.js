// Rental map. Zoomed out: cluster bubbles. Zoomed in: price pins.
// Drawn only while the rentals panel is open or the map chip is on.

import * as THREE from "/js/vendor/three.module.js";
import { t, getLang } from "../i18n.js";
import {
  RENT_DEBOUNCE_MS,
  calibrate,
  formatCoins,
  metersPerPixel,
  pickNearest,
  rentalMarks,
  rentalMode,
  rentalsShown,
  tileOf,
  viewBBox,
} from "./logic.js";
import { disposeTree, labelTexture, makeSprite } from "./draw.js";

export function createRentals({ api, store, hud, requestRender }) {
  const chunks = new Map();
  let toggleOn = false;
  let button = null;
  let timer = 0;
  let lastRes = null;
  let lastZoom = null;
  let seenLon = NaN;
  let seenLat = NaN;
  let marks = [];
  let mode = "clusters";
  const chip = mountChip((on) => {
    toggleOn = on;
    sync();
    if (shown()) schedule(0);
  });
  button = chip.button;

  function shown() {
    return rentalsShown(store?.get?.()?.openPanels, toggleOn);
  }

  function frameBBox(frame) {
    const view = store?.get?.()?.view;
    if (view?.bbox && view.bbox.length === 4) return view.bbox;
    if (!frame) return null;
    return viewBBox(frame);
  }

  function schedule(delay) {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => { timer = 0; void search(); }, delay);
    timer.unref?.();
  }

  async function search() {
    if (!shown() || !api || typeof api.rentalsSearch !== "function") return;
    const bbox = frameBBox(lastFrame);
    if (!bbox) return;
    let res = null;
    try { res = await api.rentalsSearch({ bbox }); } catch { return; }
    lastRes = res;
    rebuild();
  }

  let lastFrame = null;

  function rebuild() {
    for (const rec of chunks.values()) {
      disposeTree(rec.root);
      rec.root = fresh(rec.group);
    }
    marks = [];
    if (!shown() || !lastRes) {
      requestRender();
      return;
    }
    const zoom = lastFrame?.zoom ?? store?.get?.()?.view?.zoom ?? 14;
    mode = rentalMode(zoom);
    const built = rentalMarks(zoom, lastRes);
    mode = built.mode;
    const lang = getLang();
    for (let i = 0; i < built.marks.length; i++) {
      const m = built.marks[i];
      const key = tileOf(m.lon, m.lat).key;
      const rec = chunks.get(key);
      if (!rec) continue;
      const sprite = mode === "clusters" ? clusterSprite(rec, m, lang) : pinSprite(rec, m, lang);
      if (!sprite) continue;
      rec.root.add(sprite);
      marks.push({ lon: m.lon, lat: m.lat, plot_id: m.plot_id || "", mode });
    }
    requestRender();
  }

  function clusterSprite(rec, m, lang) {
    const price = formatCoins(m.min_rent, lang);
    const from = t("layer.rent.from", { price });
    const count = String(m.count || 0);
    const tex = labelTexture("rent:c:" + count + ":" + from + ":" + lang, [
      { text: count, font: "700 54px Fredoka, sans-serif", color: "#1f6fbf" },
      { text: from, font: "600 28px Fredoka, sans-serif", color: "#52606d" },
    ], { w: 220, h: 220, bg: "rgba(255,255,255,0.94)", stroke: "#3a8dde" });
    const size = Math.min(120, 36 + 8 * Math.sqrt(m.count || 1));
    const s = makeSprite(tex, size, size, rec.cal.k);
    const p = rec.cal.to(m.lon, m.lat, 30);
    s.position.set(p.x, p.y, p.z);
    s.userData.kind = "cluster";
    s.userData.count = count;
    s.userData.label = from;
    return s;
  }

  function pinSprite(rec, m, lang) {
    const price = formatCoins(m.rent_per_day, lang);
    const tex = labelTexture("rent:p:" + price + ":" + lang, [
      { text: price, font: "700 36px Fredoka, sans-serif", color: "#145c3a" },
    ], { w: 180, h: 72, bg: "#e5f8ee", stroke: "#2f9e5f" });
    const s = makeSprite(tex, 16, 7, rec.cal.k);
    const p = rec.cal.to(m.lon, m.lat, 14 + (Number(m.unit_no) || 0) * 2);
    s.position.set(p.x, p.y, p.z);
    s.userData.plotId = m.plot_id || "";
    s.userData.kind = "pin";
    s.userData.priceText = price;
    return s;
  }

  function sync() {
    const on = shown();
    if (button) {
      button.classList.toggle("is-on", on);
      button.setAttribute("aria-pressed", toggleOn ? "true" : "false");
    }
    for (const rec of chunks.values()) if (rec.root) rec.root.visible = on;
    if (!on) requestRender();
  }

  function fresh(parent) {
    const g = new THREE.Group();
    g.name = "rentals";
    g.visible = shown();
    parent.add(g);
    return g;
  }

  return {
    id: "rentals",
    get toggleOn() { return toggleOn; },
    setToggle(on) { toggleOn = !!on; chip.setOn(toggleOn); sync(); if (shown()) schedule(0); },
    onChunk(key, info, group) {
      const rec = { key, x: info.x, y: info.y, group, cal: calibrate(info), root: fresh(group) };
      chunks.set(key, rec);
      if (lastRes) rebuild();
    },
    offChunk(key) {
      const rec = chunks.get(key);
      if (!rec) return;
      disposeTree(rec.root);
      chunks.delete(key);
    },
    update(frame) {
      lastFrame = frame;
      const zoom = frame?.zoom;
      if (shown() && frame && (frame.lon !== seenLon || frame.lat !== seenLat)) {
        seenLon = frame.lon;
        seenLat = frame.lat;
        schedule(RENT_DEBOUNCE_MS);
      }
      if (lastZoom == null) lastZoom = zoom;
      if (shown() && zoom != null && rentalMode(zoom) !== rentalMode(lastZoom)) {
        lastZoom = zoom;
        // The payload is clusters or listings depending on the bbox, so a zoom
        // band change has to ask again instead of reusing the other shape.
        schedule(RENT_DEBOUNCE_MS);
      } else if (zoom != null) lastZoom = zoom;
    },
    onView() {
      if (!shown()) return;
      schedule(RENT_DEBOUNCE_MS);
    },
    onStore() {
      sync();
      if (shown() && !lastRes) schedule(0);
      else if (shown()) rebuild();
    },
    pick(lon, lat, zoom, canvasH) {
      if (!shown() || mode !== "pins") return null;
      const tol = metersPerPixel(zoom || 17, lat, canvasH) * 22;
      const hit = pickNearest(lon, lat, marks.filter((m) => m.mode === "pins" && m.plot_id), Math.max(12, tol));
      if (!hit) return null;
      hud?.selectPlotId?.(hit.plot_id);
      return hit.plot_id;
    },
    dispose() {
      if (timer) clearTimeout(timer);
      chip.dispose();
      for (const rec of chunks.values()) disposeTree(rec.root);
      chunks.clear();
    },
  };
}

function mountChip(onToggle) {
  if (typeof document === "undefined") {
    return { button: null, setOn() {}, dispose() {} };
  }
  const button = document.createElement("button");
  button.type = "button";
  button.className = "terra-rent-chip";
  button.setAttribute("aria-pressed", "false");
  const dot = document.createElement("span");
  dot.className = "terra-rent-dot";
  const label = document.createElement("span");
  label.className = "terra-rent-label";
  button.append(dot, label);
  const paint = () => {
    label.textContent = t("layer.rent.toggle");
    button.setAttribute("aria-label", t("layer.rent.aria"));
  };
  paint();
  button.addEventListener("click", (e) => {
    e.stopPropagation();
    const next = button.getAttribute("aria-pressed") !== "true";
    button.setAttribute("aria-pressed", next ? "true" : "false");
    onToggle(next);
  });
  const host = document.getElementById("hud") || document.body;
  host.appendChild(button);
  return {
    button,
    setOn(on) { button.setAttribute("aria-pressed", on ? "true" : "false"); button.classList.toggle("is-on", on); },
    dispose() { button.remove(); },
  };
}


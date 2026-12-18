// Map layers: ownership, broken buildings, rentals, auctions, the player's
// avatar and a client-side crowd. installLayers(city, ctx) is the hook T20
// calls once the HUD exists.
//
// Coordinates: info.toWorld, footprintToWorld and road pts are treated as
// chunk-group local space (x east, y metres, z south), the space of `group`.
// An affine fit also accepts tile fractions and metre offsets.
//
// The crowd, a walking avatar, bouncing sale signs and outbid pulses ask the
// city for frames at their own rate (ANIM in logic.js). One rAF loop renders at
// the highest rate wanted, through a timestamp gate. It stops when the clock is
// frozen (the animations are pure functions of it), when decorative loops have
// had no input for IDLE_PAUSE_MS, and under prefers-reduced-motion.

import { bindFace } from "./face.js";
import "./messages.js";
import {
  compileNameChecker,
  createFrameGate,
  createIdleTracker,
  createRoadBook,
  onlyViewChanged,
  pointerToLonLat,
  prefersReducedMotion,
  viewMoved,
  wantedFps,
  wxOverride,
} from "./logic.js";
import { createSnapCache } from "./snap.js";
import { createOwnership } from "./ownership.js";
import { createBroken } from "./broken.js";
import { createRentals } from "./rentals.js";
import { createAuctions } from "./auctions.js";
import { createMe } from "./me.js";
import { createCrowd } from "./crowd.js";
import { clock } from "../clock.js";

const timing = { byId: {}, reset() { this.byId = {}; } };

export function layerTiming() {
  return timing;
}

export function installLayers(city, ctx) {
  if (!city || typeof city.addLayer !== "function") {
    console.warn("layers: city.addLayer is missing; the layer hook has not landed");
    return;
  }
  const api = ctx?.api;
  const rt = ctx?.rt;
  const store = ctx?.store;
  const hud = ctx?.hud;
  const snap = createSnapCache();
  const roads = createRoadBook();
  const names = { check: () => false };
  const world = {
    tz: "UTC",
    metrics: { avatars_present: 0, business_count: 0, weather: null },
    wx: wxOverride(null),
  };
  timing.reset();

  let alive = true;
  let raf = 0;
  let lastView = null;
  let lastFrame = null;
  let downX = 0;
  let downY = 0;
  let down = false;
  const unsubs = [];

  const requestRender = () => {
    try { city.requestRender?.(); } catch { /* city still booting */ }
    poke();
  };

  // Clock-driven repaints (the crowd re-planning each minute) are paced frames, not changes.
  const requestPaced = () => {
    try { city.requestRender?.(true); } catch { /* city still booting */ }
    poke();
  };

  const ownership = createOwnership({ city, api, store, snap, names, requestRender });
  const broken = createBroken({ city, store, hud, snap, requestRender });
  const rentals = createRentals({ api, store, hud, requestRender });
  const auctions = createAuctions({ api, store, hud, requestRender });
  const me = createMe({ api, store, roads, requestRender });
  const crowd = createCrowd({ world, roads, requestRender: requestPaced, night: () => city.sunState?.night ?? 0 });
  const layers = [ownership, broken, rentals, auctions, me, crowd];

  const gate = createFrameGate();
  const idle = createIdleTracker();
  idle.touch(performance.now());

  function poke() {
    if (!alive || raf || typeof requestAnimationFrame !== "function") return;
    if (!animFpsNow(performance.now())) return;
    raf = requestAnimationFrame(loop);
  }

  function loop(now) {
    raf = 0;
    if (!alive) return;
    const fps = animFpsNow(now);
    if (!fps) return; // poke() restarts it on input, a view change or new data
    if (gate.due(now, fps)) {
      try { city.requestRender?.(true); } catch { /* ignore */ }
    }
    if (!raf) raf = requestAnimationFrame(loop); // an update inside the render may have poked already
  }

  function animFpsNow(now) {
    const kinds = [];
    if (crowd.wantsFrames?.()) kinds.push("crowd");
    if (me.walking?.()) kinds.push("walk");
    const tripRate = me.tripFps?.() || 0;
    if (tripRate > 0) kinds.push("trip");
    if (broken.hasSigns?.()) kinds.push("sign");
    if (auctions.outbid?.size) kinds.push("pulse");
    if (!kinds.length) return 0;
    return wantedFps(kinds, { reduced: prefersReducedMotion(), frozen: !!clock.frozen, idle: idle.idle(now), tripFps: tripRate });
  }

  function onInput() {
    idle.touch(performance.now());
    poke();
  }
  if (typeof window !== "undefined") {
    for (const ev of ["pointerdown", "pointermove", "wheel", "keydown", "touchstart"]) {
      window.addEventListener(ev, onInput, { passive: true, capture: true });
      unsubs.push(() => window.removeEventListener(ev, onInput, { capture: true }));
    }
  }

  for (let i = 0; i < layers.length; i++) {
    const layer = layers[i];
    const stat = { last: 0, max: 0, n: 0, sum: 0 };
    timing.byId[layer.id] = stat;
    const fn = typeof layer.update === "function" ? layer.update.bind(layer) : null;
    const origDispose = typeof layer.dispose === "function" ? layer.dispose.bind(layer) : null;
    layer.update = (frame) => {
      if (frame && viewMoved(lastView, frame)) {
        lastView = { lon: frame.lon, lat: frame.lat, zoom: frame.zoom, azimuth: frame.azimuth };
        idle.touch(performance.now());
        poke();
      }
      lastFrame = frame || lastFrame;
      if (!fn) return;
      const t0 = performance.now();
      fn(frame);
      poke(); // an update can start an animation (the avatar coming on screen mid-trip)
      const ms = performance.now() - t0;
      stat.last = ms;
      if (ms > stat.max) stat.max = ms;
      stat.n += 1;
      stat.sum += ms;
    };
    layer.dispose = () => {
      if (origDispose) origDispose();
    };
    try { city.addLayer(layer); } catch (err) { console.warn("layers: addLayer", layer.id, err); }
  }

  function listen(type, fn) {
    if (!rt || typeof rt.on !== "function") return;
    try {
      const off = rt.on(type, fn);
      if (typeof off === "function") unsubs.push(off);
    } catch { /* rt not ready */ }
  }

  listen("city", (ev) => {
    ownership.onCity?.(ev);
    broken.onCity?.(ev);
  });
  listen("state", (ev) => {
    me.onState?.(ev);
    if (ev?.holdings_changed || ev?.data?.holdings_changed) {
      if (typeof store?.refreshMe === "function") void store.refreshMe();
      ownership.onStore?.();
    }
  });
  listen("notify", (ev) => auctions.onNotify?.(ev));

  if (store && typeof store.subscribe === "function") {
    try {
      const off = store.subscribe((cur, prev) => {
        // main.js publishes the view every 250 ms; rebuilding every layer for that
        // kept the city re-rendering while idle.
        const viewOnly = onlyViewChanged(cur, prev);
        if (!viewOnly) {
          ownership.onStore?.();
          broken.onStore?.();
          rentals.onStore?.();
          me.onStore?.();
        }
        const id = store.get?.()?.city?.city_id;
        if (id && id !== world.cityId) {
          world.cityId = id;
          void loadCity(id);
        }
        rentals.onView?.();
      });
      if (typeof off === "function") unsubs.push(off);
    } catch { /* ignore */ }
  }

  function attachPointer() {
    if (typeof document === "undefined") return;
    const canvas = document.querySelector("#view");
    if (!canvas) return;
    const downFn = (e) => {
      if (e.target && e.target.closest && e.target.closest(".terra-rent-chip, button, a, input")) return;
      down = true;
      downX = e.clientX;
      downY = e.clientY;
    };
    const upFn = (e) => {
      if (!down) return;
      down = false;
      const dx = e.clientX - downX;
      const dy = e.clientY - downY;
      if (dx * dx + dy * dy > 36) return;
      const ll = eventToLonLat(e.clientX, e.clientY);
      if (!ll) return;
      const zoom = lastFrame?.zoom;
      const h = canvas.clientHeight || 800;
      if (rentals.pick?.(ll.lon, ll.lat, zoom, h) || auctions.pick?.(ll.lon, ll.lat, zoom, h) || broken.pick?.(ll.lon, ll.lat, zoom, h)) {
        e.stopPropagation();
      }
    };
    let moveQueued = false;
    let moveX = 0;
    let moveY = 0;
    const moveFn = (e) => {
      moveX = e.clientX;
      moveY = e.clientY;
      if (moveQueued) return;
      moveQueued = true;
      requestAnimationFrame(() => {
        moveQueued = false;
        const ll = eventToLonLat(moveX, moveY);
        if (ll) ownership.hover?.(ll.lon, ll.lat);
      });
    };
    canvas.addEventListener("pointerdown", downFn, true);
    canvas.addEventListener("pointerup", upFn, true);
    canvas.addEventListener("pointermove", moveFn, true);
    unsubs.push(() => {
      canvas.removeEventListener("pointerdown", downFn, true);
      canvas.removeEventListener("pointerup", upFn, true);
      canvas.removeEventListener("pointermove", moveFn, true);
    });
  }

  function eventToLonLat(clientX, clientY) {
    if (!lastFrame || typeof document === "undefined") return null;
    const canvas = document.querySelector("#view");
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    if (!rect.width || !rect.height) return null;
    const nx = ((clientX - rect.left) / rect.width) * 2 - 1;
    const ny = -((clientY - rect.top) / rect.height) * 2 + 1;
    return pointerToLonLat({
      nx, ny,
      zoom: lastFrame.zoom,
      lon: lastFrame.lon,
      lat: lastFrame.lat,
      azimuth: lastFrame.azimuth || 0,
      pitch: lastFrame.pitch,
      aspect: rect.width / rect.height,
    });
  }

  async function loadNames() {
    if (!api || typeof api.names !== "function") return;
    const locales = ["en", "hu"];
    const mine = store?.get?.()?.me?.account?.locale;
    if (mine && locales.indexOf(mine) < 0) locales.push(mine);
    const payloads = [];
    for (let i = 0; i < locales.length; i++) {
      try {
        const data = await api.names(locales[i]);
        if (data) payloads.push(data);
      } catch { /* names stay hidden until they load */ }
    }
    if (!payloads.length) return;
    const check = compileNameChecker(payloads);
    names.check = (n) => check(n);
    ownership.onStore?.();
  }

  async function loadCity(id) {
    const rec = await snap.city(id);
    const metrics = rec?.data?.metrics;
    if (metrics) world.metrics = metrics;
    if (api && typeof api.city === "function") {
      try {
        const cityRow = await api.city(id);
        if (cityRow?.tz) world.tz = cityRow.tz;
      } catch { /* keep UTC */ }
    }
    crowd.markDirty?.();
    requestRender();
  }

  attachPointer();
  void bindFace();
  void loadNames();
  me.start?.();
  auctions.start?.();
  const initialCity = store?.get?.()?.city?.city_id;
  if (initialCity) {
    world.cityId = initialCity;
    void loadCity(initialCity);
  }
}

export { messages } from "./messages.js";

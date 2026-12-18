// The player's avatar: a chibi billboard that walks the road network between
// activity places. A straight line is used only when no road is within 50 m.
// Sleep shows a "z" bubble; otherwise a mood glyph.
// The per-frame path only writes numbers into objects created up front.

import * as THREE from "/js/vendor/three.module.js";
import { latToTileY, lonToTileX } from "../coords.js";
import { t } from "../i18n.js";
import { renderFace } from "./face.js";
import {
  ROAD_SNAP_M,
  TILE_Z,
  advanceCursor,
  anchorOf,
  asMs,
  asleep,
  createRoadBook,
  gameNowMs,
  metersPerPixel,
  realMsUntil,
  tripFps,
  cursorLonLat,
  hash32,
  ingestRoads,
  metersBetween,
  moodOf,
  packPath,
  routeLonLat,
  travelProgress,
  walkStep,
} from "./logic.js";
import { disposeTree, fitSprite, hasCanvas, makeSprite, moodTexture, zzzTexture } from "./draw.js";

const _out = { lon: 0, lat: 0 };
const _trip = { lon: 0, lat: 0 };
const _want = { lon: 0, lat: 0, kind: "", until: "", placeId: "", ok: false };

function xyKey(x, y) {
  return x * 131072 + y;
}

export function createMe({ api, store, roads, requestRender }) {
  const book = roads || createRoadBook();
  const chunks = new Map();
  const byXY = new Map();
  const cursor = { dist: 0, i: 0 };
  let path = null;
  let avatar = null;
  let places = [];
  let root = null;
  let faceSprite = null;
  let moodSprite = null;
  let zzzSprite = null;
  let parentRec = null;
  let lastMs = 0;
  let placed = false;
  let faceKey = "";
  let moodKey = "";
  let wantLon = NaN;
  let wantLat = NaN;
  let wantKind = "";
  let accountSeed = 1;
  let tripPollAt = 0;
  let tripTimer = 0;
  let tripSpeed = 0; // real-time ground speed of the current trip, m/s
  let tripShownFps = 0; // redraw rate wanted while the avatar is on screen on a trip
  const pos = { lon: 0, lat: 0 };

  function ensureSprites(k) {
    if (root) return;
    root = new THREE.Group();
    root.name = "me";
    faceSprite = makeSprite(null, 7, 9, k || 1);
    moodSprite = makeSprite(null, 4.2, 4.2, k || 1);
    zzzSprite = makeSprite(zzzTexture(t("layer.me.zzz")), 4.6, 3.2, k || 1);
    faceSprite.userData.aria = t("layer.me.avatar");
    root.add(faceSprite);
    root.add(moodSprite);
    root.add(zzzSprite);
  }

  function reparent(rec) {
    if (!rec) {
      if (root) root.visible = false;
      parentRec = null;
      return;
    }
    if (parentRec === rec && root && root.parent === rec.group) return;
    ensureSprites(rec.cal.k);
    if (root.parent !== rec.group) rec.group.add(root);
    fitSprite(faceSprite, 7, 9, rec.cal.k);
    fitSprite(moodSprite, 4.2, 4.2, rec.cal.k);
    fitSprite(zzzSprite, 4.6, 3.2, rec.cal.k);
    root.visible = true;
    parentRec = rec;
  }

  function setFace(seed, mood) {
    const key = seed + "|" + mood;
    if (key === faceKey || !hasCanvas() || typeof Image === "undefined") return;
    faceKey = key;
    const svg = renderFace(seed, mood);
    const blob = new Blob([svg], { type: "image/svg+xml" });
    const url = URL.createObjectURL(blob);
    const img = new Image();
    img.onload = () => {
      const c = document.createElement("canvas");
      c.width = 128;
      c.height = 160;
      const g = c.getContext("2d");
      if (g) g.drawImage(img, 0, 0, 128, 160);
      const tex = new THREE.CanvasTexture(c);
      tex.colorSpace = THREE.SRGBColorSpace;
      tex.needsUpdate = true;
      if (faceSprite && faceSprite.material.map && !faceSprite.material.map.userData?.shared) faceSprite.material.map.dispose();
      if (faceSprite) {
        faceSprite.material.map = tex;
        faceSprite.material.needsUpdate = true;
      }
      URL.revokeObjectURL(url);
      requestRender();
    };
    img.onerror = () => URL.revokeObjectURL(url);
    img.src = url;
  }

  function fillWant() {
    _want.ok = false;
    const act = avatar && avatar.activity;
    if (act && Number.isFinite(act.lon) && Number.isFinite(act.lat)) {
      _want.lon = act.lon;
      _want.lat = act.lat;
      _want.kind = act.kind || "";
      _want.until = act.until || "";
      _want.placeId = act.place_id || "";
      _want.ok = true;
      return;
    }
    if (act && act.place_id) {
      for (let i = 0; i < places.length; i++) {
        const p = places[i];
        if (p && p.place_id === act.place_id && Number.isFinite(p.lon) && Number.isFinite(p.lat)) {
          _want.lon = p.lon;
          _want.lat = p.lat;
          _want.kind = act.kind || "";
          _want.until = act.until || "";
          _want.placeId = act.place_id;
          _want.ok = true;
          return;
        }
      }
    }
    if (avatar && Number.isFinite(avatar.lon) && Number.isFinite(avatar.lat)) {
      _want.lon = avatar.lon;
      _want.lat = avatar.lat;
      _want.kind = (act && act.kind) || "";
      _want.until = (act && act.until) || "";
      _want.placeId = "";
      _want.ok = true;
    }
  }

  function retarget(nowMs) {
    if (!placed) {
      pos.lon = _want.lon;
      pos.lat = _want.lat;
      placed = true;
      path = packPath([{ lon: _want.lon, lat: _want.lat }, { lon: _want.lon, lat: _want.lat }]);
      path.kind = "straight";
      path.untilMs = _want.until ? Date.parse(_want.until) : nowMs;
      cursor.dist = path.total;
      cursor.i = 0;
      return;
    }
    const near = book.near(pos.lon, pos.lat, 900);
    const routed = routeLonLat({ lon: pos.lon, lat: pos.lat }, { lon: _want.lon, lat: _want.lat }, near, ROAD_SNAP_M);
    path = packPath(routed.points);
    path.kind = routed.kind;
    path.untilMs = _want.until ? Date.parse(_want.until) : nowMs + Math.max(8, path.total / 1.4) * 1000;
    cursor.dist = 0;
    cursor.i = 0;
  }

  async function refreshAvatar() {
    if (!api || typeof api.avatar !== "function") return;
    try {
      const next = await api.avatar();
      if (next) applyAvatar(next);
    } catch { /* spectator or offline */ }
  }

  async function refreshPlaces() {
    if (!api || typeof api.places !== "function") return;
    try {
      const list = await api.places();
      if (Array.isArray(list)) {
        places = list;
        wantLon = NaN;
      }
    } catch { /* ignore */ }
  }

  function applyAvatar(next) {
    avatar = next;
    clearTimeout(tripTimer);
    const arriveMs = next?.travel ? Date.parse(next.travel.arrive) : NaN;
    tripSpeed = 0;
    tripShownFps = 0;
    if (Number.isFinite(arriveMs)) {
      // Ask the server where we ended up once the trip's own arrive time has passed (game time,
      // mapped to the real clock through the server's clock anchor).
      const anchor = anchorOf(next);
      tripTimer = setTimeout(() => {
        void refreshAvatar();
        requestRender();
      }, Math.max(2000, realMsUntil(anchor, arriveMs, Date.now()) + 500));
      const t = next.travel;
      const span = (arriveMs - Date.parse(t.depart)) / (anchor ? anchor.rate : 1) / 1000;
      if (Array.isArray(t.from) && Array.isArray(t.to) && span > 0) {
        tripSpeed = metersBetween(t.from[0], t.from[1], t.to[0], t.to[1]) / span;
      }
    }
    wantLon = NaN;
    const id = store?.get?.()?.me?.account?.account_id || next?.account_id || "me";
    accountSeed = hash32(id);
    requestRender();
  }

  return {
    id: "me",
    roads: book,
    onChunk(key, info, group) {
      const ingested = ingestRoads(book, key, info);
      const rec = { key, x: info.x, y: info.y, group, cal: ingested.cal };
      chunks.set(key, rec);
      byXY.set(xyKey(info.x, info.y), rec);
      if (placed) parentRec = null;
    },
    offChunk(key) {
      const rec = chunks.get(key);
      if (!rec) return;
      book.remove(key);
      byXY.delete(xyKey(rec.x, rec.y));
      chunks.delete(key);
      if (parentRec === rec) {
        parentRec = null;
        if (root) root.visible = false;
      }
    },
    update(frame) {
      const now = asMs(frame?.time);
      let dt = 0;
      if (lastMs && now >= lastMs) dt = Math.min(3600, (now - lastMs) / 1000);
      lastMs = now;
      if (!avatar) {
        const stored = store?.get?.()?.me?.avatar;
        if (stored) avatar = stored;
      }
      if (!avatar) {
        if (root) root.visible = false;
        return;
      }
      const tripU = avatar.travel ? travelProgress(avatar.travel, gameNowMs(anchorOf(avatar), Date.now()), _trip) : -1;
      if (tripU >= 0) {
        // On a trip the server's own depart/arrive times drive the position.
        _want.ok = true;
        _want.kind = "travel";
        _want.lon = _trip.lon;
        _want.lat = _trip.lat;
        wantLon = NaN;
        path = null;
        pos.lon = _trip.lon;
        pos.lat = _trip.lat;
        placed = true;
        tripShownFps = 0;
        if (tripU >= 1 && now - tripPollAt > 4000) {
          // The server settles arrival at the trip's own time; ask until it has.
          tripPollAt = now;
          void refreshAvatar();
        }
      } else {
        fillWant();
      }
      if (!_want.ok) return;
      if (tripU < 0 && (_want.lon !== wantLon || _want.lat !== wantLat || _want.kind !== wantKind || !path)) {
        wantLon = _want.lon;
        wantLat = _want.lat;
        wantKind = _want.kind;
        retarget(now);
      }
      if (tripU < 0 && path && path.total > 0 && dt > 0 && cursor.dist < path.total) {
        const remain = path.total - cursor.dist;
        const secondsUntil = path.untilMs ? (path.untilMs - now) / 1000 : remain / 1.4;
        advanceCursor(path, cursor, walkStep(remain, secondsUntil, dt));
      }
      if (tripU >= 0) {
        _out.lon = _trip.lon;
        _out.lat = _trip.lat;
      } else if (path) cursorLonLat(path, cursor, _out);
      else {
        _out.lon = _want.lon;
        _out.lat = _want.lat;
      }
      pos.lon = _out.lon;
      pos.lat = _out.lat;
      placed = true;
      const tx = Math.floor(lonToTileX(pos.lon, TILE_Z));
      const ty = Math.floor(latToTileY(pos.lat, TILE_Z));
      const rec = byXY.get(xyKey(tx, ty));
      if (!rec) {
        if (root) root.visible = false;
        parentRec = null;
        return;
      }
      reparent(rec);
      if (tripU >= 0 && tripU < 1) {
        const h = typeof window !== "undefined" ? window.innerHeight : 800;
        tripShownFps = tripFps(tripSpeed, metersPerPixel(frame.zoom || 17, pos.lat, h));
      }
      const p = rec.cal.to(pos.lon, pos.lat, 0);
      const ground = p.y || 0;
      faceSprite.position.set(p.x, ground, p.z);
      moodSprite.position.set(p.x, ground + 8.4, p.z);
      zzzSprite.position.set(p.x, ground + 8.6, p.z);
      const sleep = _want.kind === "sleep";
      zzzSprite.visible = sleep;
      moodSprite.visible = !sleep;
      const mood = moodOf(avatar);
      if (!sleep && mood !== moodKey) {
        moodKey = mood;
        const tex = moodTexture(mood);
        if (tex) {
          moodSprite.material.map = tex;
          moodSprite.material.needsUpdate = true;
        }
      }
      setFace(accountSeed, sleep ? "tired" : mood);
      root.visible = true;
    },
    onState(frame) {
      const avatarNext = frame?.avatar || frame?.data?.avatar;
      if (avatarNext) applyAvatar(avatarNext);
      else void refreshAvatar();
    },
    onStore() {
      const stored = store?.get?.()?.me?.avatar;
      if (stored && stored !== avatar) applyAvatar(stored);
    },
    start() {
      const stored = store?.get?.()?.me?.avatar;
      if (stored) applyAvatar(stored);
      void refreshAvatar();
      void refreshPlaces();
    },
    walking() {
      return !!(path && cursor.dist < path.total - 0.2);
    },
    /**
     * Frames per second a trip wants: 0 when the avatar is not on a trip or is off screen (the
     * trip timer redraws once at the end), else about one frame per pixel it moves.
     */
    tripFps() {
      return tripShownFps;
    },
    pose() {
      return {
        lon: pos.lon,
        lat: pos.lat,
        dist: cursor.dist,
        total: path ? path.total : 0,
        kind: path ? path.kind : "",
        asleep: asleep(avatar?.activity),
        mood: moodOf(avatar),
      };
    },
    dispose() {
      clearTimeout(tripTimer);
      if (root) disposeTree(root);
      root = null;
      chunks.clear();
      byXY.clear();
    },
  };
}

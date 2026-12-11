// Weather data layer: loads the baked GFS frames (see docs/explanation/weather.md) and
// answers point queries. No network use beyond our own /world/wx/ files.
//
//   const wx = createWeather();
//   wx.sample(lon, lat, Date.now()) -> { cloud, precip, type, tempC, wind:{u,v}, vis, thunder } | null
//
// Frames are decoded once into typed arrays (own PNG reader, so the alpha
// channel keeps its RGB: canvas decoding premultiplies and would wreck the
// visibility-in-alpha packing).

import {
  GRID, TYPE, decodeCloud, decodePrecip, decodeTemp, decodeThunder, decodeVis, decodeWind,
} from "./codec.js";
import { clock } from "../clock.js";

const HOUR = 3600e3;
const MANIFEST_POLL_MS = 5 * 60e3;

// ---- debug override: ?wx=rain|snow|storm|fog|clear -------------------------
const OVERRIDES = {
  clear: { cloud: 0.06, precip: 0, type: 0, tempC: 18, wind: { u: 1.5, v: 0.5 }, vis: 20000, thunder: 0 },
  rain: { cloud: 0.95, precip: 4, type: TYPE.RAIN, tempC: 11, wind: { u: 3, v: 1.5 }, vis: 8000, thunder: 0 },
  snow: { cloud: 0.95, precip: 3, type: TYPE.SNOW, tempC: -3, wind: { u: 2, v: -1 }, vis: 3500, thunder: 0 },
  storm: { cloud: 1, precip: 22, type: TYPE.RAIN, tempC: 23, wind: { u: 12, v: 6 }, vis: 5000, thunder: 0.9 },
  fog: { cloud: 0.55, precip: 0, type: 0, tempC: 5, wind: { u: 0.4, v: 0 }, vis: 220, thunder: 0 },
};

function readOverride() {
  try {
    const k = new URLSearchParams(location.search).get("wx");
    return k && OVERRIDES[k] ? { name: k, value: OVERRIDES[k] } : null;
  } catch {
    return null;
  }
}

// ---- minimal PNG reader (8-bit RGBA, non-interlaced, as written by Pillow) --
async function inflate(bytes) {
  const ds = new DecompressionStream("deflate");
  const stream = new Blob([bytes]).stream().pipeThrough(ds);
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

export async function decodePng(buf) {
  const u8 = new Uint8Array(buf);
  const dv = new DataView(u8.buffer, u8.byteOffset, u8.byteLength);
  let p = 8;
  let w = 0, h = 0;
  const parts = [];
  let total = 0;
  while (p + 8 <= u8.length) {
    const len = dv.getUint32(p);
    const type = String.fromCharCode(u8[p + 4], u8[p + 5], u8[p + 6], u8[p + 7]);
    const body = u8.subarray(p + 8, p + 8 + len);
    if (type === "IHDR") {
      w = dv.getUint32(p + 8);
      h = dv.getUint32(p + 12);
      if (u8[p + 16] !== 8 || u8[p + 17] !== 6 || u8[p + 20] !== 0) throw new Error("unsupported PNG (need 8-bit RGBA, no interlace)");
    } else if (type === "IDAT") {
      parts.push(body);
      total += len;
    } else if (type === "IEND") break;
    p += 12 + len;
  }
  const z = new Uint8Array(total);
  let o = 0;
  for (const b of parts) { z.set(b, o); o += b.length; }
  const raw = await inflate(z);
  const stride = w * 4;
  const out = new Uint8Array(stride * h);
  for (let y = 0; y < h; y++) {
    const f = raw[y * (stride + 1)];
    const src = y * (stride + 1) + 1;
    const dst = y * stride;
    const up = dst - stride;
    for (let i = 0; i < stride; i++) {
      const x = raw[src + i];
      const a = i >= 4 ? out[dst + i - 4] : 0;
      const b = y > 0 ? out[up + i] : 0;
      let v;
      switch (f) {
        case 0: v = x; break;
        case 1: v = x + a; break;
        case 2: v = x + b; break;
        case 3: v = x + ((a + b) >> 1); break;
        default: {
          const c = i >= 4 && y > 0 ? out[up + i - 4] : 0;
          const pa = Math.abs(b - c), pb = Math.abs(a - c), pc = Math.abs(a + b - 2 * c);
          v = x + (pa <= pb && pa <= pc ? a : pb <= pc ? b : c);
        }
      }
      out[dst + i] = v & 255;
    }
  }
  return { w, h, data: out };
}

const stepMs = (s) => Date.parse(s.replace(/Z$/, ":00:00Z")); // "2026-12-09T18Z"

export function createWeather({ base = "/world/wx" } = {}) {
  const override = readOverride();
  const listeners = new Set();
  let manifest = null;
  let manifestAt = 0;
  const frames = new Map(); // "cycle/valid" -> { a, b, t } | Promise
  let pair = null; // { f0, f1, t0, t1 } the bracketing frames in use
  let version = 0;
  let loading = false;
  let error = "";

  const emit = () => { version++; for (const cb of listeners) cb(); };

  async function fetchBuf(url) {
    const r = await fetch(url);
    if (!r.ok) throw new Error(`${url}: ${r.status}`);
    return r.arrayBuffer();
  }

  function frameFor(i) {
    const valid = manifest.steps[i];
    const key = `${manifest.cycle}/${valid}`;
    let f = frames.get(key);
    if (!f) {
      f = Promise.all([fetchBuf(`${base}/${key}/a.png`), fetchBuf(`${base}/${key}/b.png`)])
        .then(async ([ab, bb]) => {
          const a = await decodePng(ab);
          const b = await decodePng(bb);
          const rec = { a: a.data, b: b.data, t: stepMs(valid), key };
          frames.set(key, rec);
          return rec;
        })
        .catch((e) => { frames.delete(key); throw e; });
      frames.set(key, f);
    }
    return f;
  }

  async function loadManifest() {
    manifestAt = Date.now();
    try {
      const r = await fetch(`${base}/latest.json`);
      if (!r.ok) throw new Error(`manifest ${r.status}`);
      const m = await r.json();
      if (!manifest || m.cycle !== manifest.cycle || m.generated !== manifest.generated) {
        manifest = m;
        pair = null; // re-pick the frames from the new cycle
      }
      error = "";
    } catch (e) {
      error = e.message;
    }
  }

  // Newest step not in the future, plus the one after it. Past the last step
  // the last one is used alone: weather is never missing, only older.
  function pickIndices(now) {
    const s = manifest.steps;
    let i = 0;
    while (i + 1 < s.length && stepMs(s[i + 1]) <= now) i++;
    return [i, Math.min(i + 1, s.length - 1)];
  }

  async function refresh() {
    if (loading) return;
    loading = true;
    try {
      const now = clock.liveNow();
      if (!manifest || Date.now() - manifestAt > MANIFEST_POLL_MS) await loadManifest();
      if (!manifest || !manifest.steps?.length) return;
      const [i0, i1] = pickIndices(now);
      const [f0, f1] = await Promise.all([frameFor(i0), frameFor(i1)]);
      if (!pair || pair.f0 !== f0 || pair.f1 !== f1) {
        pair = { f0, f1, t0: f0.t, t1: f1.t };
        const keep = new Set([f0.key, f1.key]);
        for (const k of [...frames.keys()]) if (!keep.has(k)) frames.delete(k);
        emit();
      }
    } catch (e) {
      error = e.message;
    } finally {
      loading = false;
    }
  }

  // Real frames load even when ?wx= forces the point sample: the zoomed-out
  // overlay always shows real data. Check at the hour boundary (a one-minute
  // timer is cheap: it only works when the bracket changed or the manifest is stale).
  refresh();
  setInterval(refresh, 60e3);

  const out = { cloud: 0, precip: 0, type: 0, tempC: 0, wind: { u: 0, v: 0 }, vis: 20000, thunder: 0 };

  function sample(lon, lat, tMs = clock.liveNow()) {
    if (override) return { ...override.value, wind: { ...override.value.wind } };
    if (!pair) return null;
    const { f0, f1 } = pair;
    const tt = f1.t > f0.t ? Math.min(1, Math.max(0, (tMs - f0.t) / (f1.t - f0.t))) : 0;
    let x = (((lon - GRID.lon0) / GRID.res) % GRID.w + GRID.w) % GRID.w;
    const y = Math.min(GRID.h - 1, Math.max(0, (GRID.lat0 - lat) / GRID.res));
    const x0 = Math.floor(x), y0 = Math.floor(y);
    const fx = x - x0, fy = y - y0;
    const x1 = (x0 + 1) % GRID.w, y1 = Math.min(GRID.h - 1, y0 + 1);
    const idx = [(y0 * GRID.w + x0) * 4, (y0 * GRID.w + x1) * 4, (y1 * GRID.w + x0) * 4, (y1 * GRID.w + x1) * 4];
    const wgt = [(1 - fx) * (1 - fy), fx * (1 - fy), (1 - fx) * fy, fx * fy];
    // decode first, then blend: log/linear encodings are not linear in the byte
    const acc = { cloud: 0, precip: 0, tempC: 0, u: 0, v: 0, vis: 0, thunder: 0 };
    const votes = [0, 0, 0, 0];
    for (const [f, wt] of [[f0, 1 - tt], [f1, tt]]) {
      if (wt <= 0) continue;
      for (let k = 0; k < 4; k++) {
        const w = wt * wgt[k];
        if (w <= 0) continue;
        const i = idx[k];
        const pr = decodePrecip(f.a[i + 1]);
        acc.cloud += w * decodeCloud(f.a[i]);
        acc.precip += w * pr;
        acc.tempC += w * decodeTemp(f.a[i + 2]);
        acc.vis += w * decodeVis(f.a[i + 3]);
        acc.u += w * decodeWind(f.b[i]);
        acc.v += w * decodeWind(f.b[i + 1]);
        acc.thunder += w * decodeThunder(f.b[i + 3]);
        votes[f.b[i + 2]] += w * (0.05 + pr); // type: wettest neighbours decide
      }
    }
    let type = 0;
    for (let k = 1; k < 4; k++) if (votes[k] > votes[type]) type = k;
    if (acc.precip < 0.02) type = 0;
    out.cloud = acc.cloud; out.precip = acc.precip; out.type = type; out.tempC = acc.tempC;
    out.wind = { u: acc.u, v: acc.v }; out.vis = acc.vis; out.thunder = acc.thunder;
    return { ...out };
  }

  return {
    override: override?.name || "",
    sample,
    describe,
    onChange: (cb) => { listeners.add(cb); return () => listeners.delete(cb); },
    get version() { return version; },
    get ready() { return !!pair; },
    // frames for the GPU overlay: raw RGBA a-frames of the bracketing hours
    gpuFrames() {
      if (!pair) return null;
      return { a0: pair.f0.a, a1: pair.f1.a, t0: pair.f0.t, t1: pair.f1.t, id: `${pair.f0.key}|${pair.f1.key}` };
    },
    info: () => ({ cycle: manifest?.cycle || null, steps: manifest?.steps.length || 0, error, override: override?.name || "" }),
  };
}

/** Condition for the HUD: { kind: icon name, key: i18n key }. */
export function describe(s) {
  if (!s) return { kind: "wx-cloud", key: "wx.unknown" };
  const wet = s.precip >= 0.05;
  if (wet && s.thunder > 0.3) return { kind: "wx-storm", key: "wx.storm" };
  if (wet && s.type === TYPE.SNOW) return { kind: "wx-snow", key: "wx.snow" };
  if (wet && s.type === TYPE.FREEZING) return { kind: "wx-snow", key: "wx.sleet" };
  if (wet) return { kind: "wx-rain", key: s.precip < 0.5 ? "wx.drizzle" : "wx.rain" };
  if (s.vis < 1000) return { kind: "wx-fog", key: "wx.fog" };
  if (s.cloud > 0.75) return { kind: "wx-cloud", key: "wx.cloudy" };
  if (s.cloud > 0.3) return { kind: "wx-partly", key: "wx.partly" };
  return { kind: "wx-sun", key: "wx.clear" };
}

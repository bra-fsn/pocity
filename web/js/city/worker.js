// Module worker: fetches a vector tile and its elevation tile, meshes them.
//   in:  { type: 'build', key, z, x, y, detail }   (z = tile zoom: 14 chunk or a tier)   { type: 'cancel', key }
//   out: { type: 'chunk', key, x, y, layers, trees, plots, plotRings, labels,
//          boundaries, stats }  |  { type: 'error', key, message }

import { buildChunk } from "./build.js";
import { decodeTile } from "./mvt.js";
import { CHUNK_Z } from "./rules.js";
import { LAYERS_FOR, buildTier, tierById } from "./tiers.js";

const cancelled = new Set();

async function fetchBytes(url, allow404) {
  const res = await fetch(url);
  if (res.status === 404 || res.status === 204) {
    if (allow404) return null;
    throw new Error(`${url} -> ${res.status}`);
  }
  if (!res.ok) throw new Error(`${url} -> ${res.status}`);
  let buf = new Uint8Array(await res.arrayBuffer());
  // The browser inflates Content-Encoding: gzip itself. A tile that still
  // starts with the gzip magic was served without the header.
  if (buf.length > 2 && buf[0] === 0x1f && buf[1] === 0x8b && typeof DecompressionStream === "function") {
    const stream = new Blob([buf]).stream().pipeThrough(new DecompressionStream("gzip"));
    buf = new Uint8Array(await new Response(stream).arrayBuffer());
  }
  return buf;
}

async function fetchHeights(z, x, y) {
  const res = await fetch(`/tiles/${z}/${x}/${y}.png`);
  if (!res.ok) throw new Error(`elevation ${x}/${y} -> ${res.status}`);
  const bitmap = await createImageBitmap(await res.blob());
  const w = bitmap.width;
  const h = bitmap.height;
  const canvas = new OffscreenCanvas(w, h);
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  ctx.drawImage(bitmap, 0, 0);
  bitmap.close();
  const px = ctx.getImageData(0, 0, w, h).data;
  const data = new Float32Array(w * h);
  for (let i = 0; i < w * h; i++) {
    const m = px[i * 4] * 256 + px[i * 4 + 1] + px[i * 4 + 2] / 256 - 32768;
    data[i] = Number.isFinite(m) ? Math.max(-12000, Math.min(9000, m)) : 0;
  }
  return { w, data };
}

function transferList(obj, list = []) {
  for (const v of Object.values(obj)) {
    if (ArrayBuffer.isView(v)) list.push(v.buffer);
    else if (v && typeof v === "object" && !Array.isArray(v)) transferList(v, list);
  }
  return list;
}

async function build(msg) {
  const { key, x, y } = msg;
  const z = msg.z || CHUNK_Z;
  cancelled.delete(key);
  const t0 = performance.now();
  if (z !== CHUNK_Z) return buildTierJob(msg, z, t0);
  const [vt, heights] = await Promise.all([
    fetchBytes(`/vt/${CHUNK_Z}/${x}/${y}.pbf`, true),
    fetchHeights(CHUNK_Z, x, y).catch(() => null),
  ]);
  if (cancelled.delete(key)) return;
  const tFetch = performance.now() - t0;
  const t1 = performance.now();
  const tile = vt ? decodeTile(vt) : {};
  const tDecode = performance.now() - t1;
  const out = buildChunk(x, y, tile, heights, { detail: msg.detail !== false });
  out.detail = msg.detail !== false;
  out.stats.fetchMs = Math.round(tFetch);
  out.stats.decodeMs = Math.round(tDecode * 10) / 10;
  out.stats.tileBytes = vt ? vt.length : 0;
  const transfer = [out.trees.buffer, out.plotRings.buffer, ...transferList(out.layers), ...transferList(out.ribbons)];
  self.postMessage({ type: "chunk", key, z, x, y, ...out }, transfer);
}

async function buildTierJob(msg, z, t0) {
  const { key, x, y } = msg;
  const tier = tierById(z);
  const only = new Set(LAYERS_FOR[z]);
  // The z10 tier borrows municipality borders (admin 7/8) from its four z11
  // children: the z10 tile itself stops at admin_level 6.
  const kids = z === 10 ? [[0, 0], [1, 0], [0, 1], [1, 1]] : [];
  const [vt, heights, extraBytes] = await Promise.all([
    fetchBytes(`/vt/${z}/${x}/${y}.pbf`, true),
    fetchHeights(z, x, y).catch(() => null),
    Promise.all(kids.map(([ox, oy]) => fetchBytes(`/vt/${z + 1}/${x * 2 + ox}/${y * 2 + oy}.pbf`, true).catch(() => null))),
  ]);
  if (cancelled.delete(key)) return;
  const tFetch = performance.now() - t0;
  const t1 = performance.now();
  const tile = vt ? decodeTile(vt, only) : {};
  const extra = kids.map(([ox, oy], i) => ({ ox, oy, tile: extraBytes[i] ? decodeTile(extraBytes[i], new Set(["boundary"])) : {} }));
  const tDecode = performance.now() - t1;
  const out = buildTier(tier, x, y, tile, heights, { extra });
  out.stats.fetchMs = Math.round(tFetch);
  out.stats.decodeMs = Math.round(tDecode * 10) / 10;
  out.stats.tileBytes = vt ? vt.length : 0;
  self.postMessage({ type: "chunk", key, z, x, y, tier: true, ...out }, transferList(out.layers).concat(transferList(out.ribbons)));
}

self.onmessage = (e) => {
  const msg = e.data;
  if (msg.type === "cancel") {
    cancelled.add(msg.key);
    return;
  }
  if (msg.type !== "build") return;
  build(msg).catch((err) => {
    cancelled.delete(msg.key);
    self.postMessage({ type: "error", key: msg.key, message: String(err && err.message ? err.message : err) });
  });
};

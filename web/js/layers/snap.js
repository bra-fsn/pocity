// Public snapshot files. These are static /world objects, not /api, so fetch
// is allowed here (docs/reference/contracts/client.md). 404 means an empty tile.

import { SNAP_TTL_MS } from "./logic.js";

export function createSnapCache(fetchImpl) {
  const fetcher = fetchImpl || globalThis.fetch;
  const tiles = new Map();
  const cities = new Map();
  const inflight = new Map();

  async function load(url, bucket, key, force) {
    const hit = bucket.get(key);
    const now = Date.now();
    if (hit && !force && now - hit.at < SNAP_TTL_MS) return hit;
    if (!force && inflight.has(url)) return inflight.get(url);
    const job = (async () => {
      try {
        const res = await fetcher(url, { credentials: "same-origin" });
        if (res && (res.status === 404 || res.status === 204)) {
          const rec = { at: Date.now(), empty: true, data: null, status: res.status };
          bucket.set(key, rec);
          return rec;
        }
        if (!res || !res.ok) {
          if (hit) return hit;
          return { at: Date.now(), empty: true, data: null, status: res ? res.status : 0, error: true };
        }
        const data = await res.json();
        const rec = { at: Date.now(), empty: false, data, status: res.status };
        bucket.set(key, rec);
        return rec;
      } catch {
        if (hit) return hit;
        return { at: Date.now(), empty: true, data: null, status: 0, error: true };
      } finally {
        inflight.delete(url);
      }
    })();
    inflight.set(url, job);
    return job;
  }

  return {
    tile(x, y, opts) {
      const key = `14/${x}/${y}`;
      return load(`/world/snap/tiles/14/${x}/${y}.json`, tiles, key, !!(opts && opts.force));
    },
    city(id, opts) {
      const key = String(id);
      return load(`/world/snap/city/${encodeURIComponent(key)}.json`, cities, key, !!(opts && opts.force));
    },
    invalidateTile(x, y) {
      tiles.delete(`14/${x}/${y}`);
    },
    peekTile(x, y) {
      return tiles.get(`14/${x}/${y}`) || null;
    },
  };
}

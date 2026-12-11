// The one client clock for everything that follows the real Earth: the sun,
// the window lights, the weather frames and the HUD local time.
//   ?time=2026-12-10T18:30Z   freezes it at that UTC instant (no ?timescale)
//   ?timescale=600            debug: runs it 600x from page load (from ?time if given)
// The server's TICK_ACCELERATION only drives the economy; the world is real.
import { clockFromSearch } from "./city/sun.js";

export function timescaleFromSearch(search) {
  if (!search) return 1;
  const q = new URLSearchParams(search.startsWith("?") ? search.slice(1) : search).get("timescale");
  const n = q == null ? NaN : Number(q);
  return Number.isFinite(n) && n > 0 && n <= 1e6 ? n : 1;
}

export function createClock(search, realNow = Date.now) {
  const at = clockFromSearch(search);
  const scale = timescaleFromSearch(search);
  const t0 = realNow();
  const start = at ?? t0;
  const run = (ms) => start + (ms - t0) * scale;
  return {
    scale,
    frozen: at != null && scale === 1,
    /** Clock for the sun and lights: frozen by ?time=. */
    now: () => (at != null && scale === 1 ? at : run(realNow())),
    /** Clock for forecast frames: follows ?timescale, ignores a frozen ?time=. */
    liveNow: () => (scale === 1 ? realNow() : run(realNow())),
  };
}

export const clock = createClock(typeof location !== "undefined" ? location.search : "");

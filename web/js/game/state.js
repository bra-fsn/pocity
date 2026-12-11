// Session state lives in store.js. This module stays so older imports keep resolving.
export { store } from "./store.js";

/**
 * Stub for the pre-T20 map client, which still constructs a game object.
 * It does not touch localStorage. T20 drops this import.
 */
export function createGameState() {
  return {
    get player() {
      return { name: "", coins: 0, available: 0, escrow: 0, level: 1, xp: 0, xpNext: 100, owned: 0 };
    },
    clock() {
      return { day: 1, hour: 0, minute: 0 };
    },
    async getPlot(plot) {
      const id = typeof plot === "string" ? plot : plot?.id;
      return { id, status: "free", owner: null, minBid: 0, topBid: null, myBid: null, built: null, buildCost: 0, descriptor: plot };
    },
    async bid() {
      return { ok: false, error: "err.not_implemented" };
    },
    async build() {
      return { ok: false, error: "err.not_implemented" };
    },
    subscribe() {
      return () => {};
    },
    reset() {},
  };
}

// Bookkeeping for realtime notify frames: which ids were delivered and the
// newest server timestamp seen. Pure, so node can test it. The browser clock
// is never used: a skewed clock would skip or repeat notifications on replay.

/** Server time of a frame: live frames carry `ts`, replayed API rows `created_at`. */
export function frameTs(frame) {
  const v = frame && (frame.ts || frame.created_at);
  return typeof v === "string" && Number.isFinite(Date.parse(v)) ? v : null;
}

export function createSeen(cap = 500) {
  const ids = new Set();
  let lastSeen = null;

  function advance(ts) {
    if (ts && (!lastSeen || Date.parse(ts) > Date.parse(lastSeen))) lastSeen = ts;
  }

  return {
    get lastSeen() { return lastSeen; },
    /** Record a notify frame. Returns false when this id was already delivered. */
    accept(frame) {
      const id = frame?.id;
      if (id != null) {
        const key = String(id);
        if (ids.has(key)) return false;
        ids.add(key);
        if (ids.size > cap) ids.delete(ids.values().next().value);
      }
      advance(frameTs(frame));
      return true;
    },
    /** Mark rows as seen without delivering them (the first fetch after connect). */
    prime(rows) {
      for (const row of Array.isArray(rows) ? rows : []) {
        if (row?.id != null) ids.add(String(row.id));
        advance(frameTs(row));
      }
    },
  };
}

/** Reconnect delay: exponential base with +-50% jitter, so a restart does not stampede. */
export function jitter(ms, rand = Math.random) {
  return Math.round(ms * (0.5 + rand()));
}

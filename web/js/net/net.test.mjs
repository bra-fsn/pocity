// Run with: node --test web/js/net/net.test.mjs
// The modules under test are plain browser modules without imports; they are
// loaded as .mjs copies, like gate.test.mjs does.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, writeFileSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tmp = mkdtempSync(join(tmpdir(), "net-test-"));
function load(rel, name) {
  writeFileSync(join(tmp, name), readFileSync(join(here, rel)));
  return import(join(tmp, name));
}
const { isDevHost, mockAllowed, probeDelay } = await load("backend.js", "backend.mjs");
const { createSeen, frameTs, jitter } = await load("seen.js", "seen.mjs");
const { createLru } = await load("../layers/lru.js", "lru.mjs");

test("mock needs ?mock and a dev host", () => {
  assert.equal(mockAllowed("?mock", "localhost"), true);
  assert.equal(mockAllowed("?mock=1", "127.0.0.1"), true);
  assert.equal(mockAllowed("?mock", "app.localhost"), true);
  assert.equal(mockAllowed("?mock", "terrastead.world"), false);
  assert.equal(mockAllowed("", "localhost"), false); // an outage alone never mocks
  assert.equal(mockAllowed("?live", "localhost"), false);
  assert.equal(mockAllowed(undefined, undefined), false);
  assert.equal(isDevHost("[::1]"), true);
  assert.equal(isDevHost("localhost.evil.example"), false);
});

test("probe delay backs off with jitter and a cap", () => {
  assert.equal(probeDelay(0, () => 0.5), 2000);
  assert.equal(probeDelay(3, () => 0.5), 16000);
  assert.equal(probeDelay(20, () => 0.5), 60000);
  assert.equal(probeDelay(0, () => 0), 1000);
  assert.equal(probeDelay(0, () => 1), 3000);
});

test("lastSeen follows the server ts, never the browser clock", () => {
  const seen = createSeen();
  assert.equal(seen.lastSeen, null);
  assert.equal(seen.accept({ id: 1 }), true); // no server time: nothing to advance
  assert.equal(seen.lastSeen, null);
  seen.accept({ id: 2, ts: "2026-01-02T00:00:00Z" });
  assert.equal(seen.lastSeen, "2026-01-02T00:00:00Z");
  seen.accept({ id: 3, ts: "2026-01-01T00:00:00Z" }); // older frames do not move it back
  assert.equal(seen.lastSeen, "2026-01-02T00:00:00Z");
  assert.equal(frameTs({ created_at: "2026-02-01T00:00:00Z" }), "2026-02-01T00:00:00Z");
  assert.equal(frameTs({ ts: "junk" }), null);
});

test("duplicate ids are dropped and priming marks rows seen", () => {
  const seen = createSeen();
  seen.prime([{ id: "a", created_at: "2026-03-01T00:00:00Z" }, { id: "b" }]);
  assert.equal(seen.lastSeen, "2026-03-01T00:00:00Z");
  assert.equal(seen.accept({ id: "a" }), false);
  assert.equal(seen.accept({ id: "c" }), true);
  assert.equal(seen.accept({ id: "c" }), false);
});

test("the seen set is bounded", () => {
  const seen = createSeen(3);
  for (const id of [1, 2, 3, 4]) seen.accept({ id });
  assert.equal(seen.accept({ id: 1 }), true); // evicted, so it counts as new again
  assert.equal(seen.accept({ id: 4 }), false);
});

test("reconnect jitter stays within +-50%", () => {
  assert.equal(jitter(1000, () => 0), 500);
  assert.equal(jitter(1000, () => 1), 1500);
});

test("LRU evicts the least recently used entry and disposes it", () => {
  const gone = [];
  const lru = createLru(2, (v, k) => gone.push(k));
  lru.set("a", 1);
  lru.set("b", 2);
  assert.equal(lru.get("a"), 1); // a is now the freshest
  lru.set("c", 3);
  assert.deepEqual(gone, ["b"]);
  assert.equal(lru.has("b"), false);
  assert.equal(lru.size, 2);
  lru.clear();
  assert.deepEqual(gone, ["b", "a", "c"]);
});

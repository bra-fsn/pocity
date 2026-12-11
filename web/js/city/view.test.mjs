import test from "node:test";
import assert from "node:assert/strict";
import { cpSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

// view.js is a plain browser module, so the test copies it into a temp ESM tree.
const here = dirname(fileURLToPath(import.meta.url));
const tmp = mkdtempSync(join(tmpdir(), "view-test-"));
writeFileSync(join(tmp, "package.json"), '{"type":"module"}');
cpSync(join(here, "view.js"), join(tmp, "view.js"));
const {
  DEFAULT_PITCH, MAX_PITCH, MIN_PITCH, clampPitch, pitchRange, groundStretch, eyeOffset, parseHash, formatHash,
} = await import(join(tmp, "view.js"));

const deg = (r) => (r * 180) / Math.PI;

test("default pitch is the isometric one", () => {
  assert.ok(Math.abs(deg(DEFAULT_PITCH) - 35.264) < 1e-3);
  assert.ok(Math.abs(groundStretch(DEFAULT_PITCH) - Math.sqrt(3)) < 1e-9);
  const [x, y, z] = eyeOffset(DEFAULT_PITCH, 0);
  assert.ok(Math.abs(y - 120 / Math.sqrt(3)) < 1e-9);
  assert.ok(Math.abs(z - 120 * Math.sqrt(2 / 3)) < 1e-9 && x === 0);
});

test("clampPitch limits by zoom", () => {
  assert.equal(clampPitch(0.1, 15), MIN_PITCH);
  assert.equal(clampPitch(3, 15), MAX_PITCH);
  assert.equal(clampPitch(MIN_PITCH, 3), DEFAULT_PITCH); // globe: no flatter than isometric
  assert.equal(clampPitch(NaN, 15), DEFAULT_PITCH);
  assert.ok(pitchRange(9).min < DEFAULT_PITCH && pitchRange(9).min > MIN_PITCH);
});

test("hash parses old and new forms", () => {
  assert.deepEqual(parseHash("#@19.03,47.51,16.5"), { lon: 19.03, lat: 47.51, zoom: 16.5, pitch: null, azimuth: null });
  assert.equal(parseHash("#@19.03,47.51").zoom, 15.5);
  assert.equal(parseHash("#@200,47"), null);
  const v = parseHash("#@19.03,47.51,16.5,60,90");
  assert.ok(Math.abs(deg(v.pitch) - 60) < 1e-9 && Math.abs(deg(v.azimuth) - 90) < 1e-9);
  assert.equal(deg(parseHash("#@19,47,16,5,0").pitch).toFixed(1), "25.0"); // clamped
});

test("hash round trip, default view stays short", () => {
  assert.equal(formatHash({ lon: 19, lat: 47.5, zoom: 16, pitch: DEFAULT_PITCH, azimuth: Math.PI / 4 }), "#@19.00000,47.50000,16.00");
  const s = formatHash({ lon: 19, lat: 47.5, zoom: 16, pitch: 1, azimuth: 0.5 });
  const v = parseHash(s);
  assert.ok(Math.abs(v.pitch - 1) < 0.002 && Math.abs(v.azimuth - 0.5) < 0.002);
});

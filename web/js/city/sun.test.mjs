// Run with: node --test web/js/city/sun.test.mjs
// sun.js is a plain browser module, so the test copies it into a temp tree.
import test from "node:test";
import assert from "node:assert/strict";
import { cpSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tmp = mkdtempSync(join(tmpdir(), "sun-test-"));
writeFileSync(join(tmp, "package.json"), '{"type":"module"}');
cpSync(join(here, "sun.js"), join(tmp, "sun.js"));
const { subsolarPoint, solarElevation, solarPosition, nightAmount, lightLook } = await import(join(tmp, "sun.js"));

const JUNE = Date.UTC(2026, 5, 21, 10, 0, 0);

test("subsolar latitude is about +23.4 near the June solstice and -23.4 in December", () => {
  assert.ok(Math.abs(subsolarPoint(JUNE).latDeg - 23.44) < 0.1);
  assert.ok(Math.abs(subsolarPoint(Date.UTC(2026, 11, 21, 12)).latDeg + 23.44) < 0.1);
});

test("subsolar longitude follows UTC: 12:00 UTC is near 0 (within the equation of time)", () => {
  const p = subsolarPoint(Date.UTC(2026, 2, 20, 12, 0, 0));
  assert.ok(Math.abs(p.lonDeg) < 4.2);
  // six hours later the sun is a quarter turn west
  const q = subsolarPoint(Date.UTC(2026, 2, 20, 18, 0, 0));
  assert.ok(Math.abs(q.lonDeg + 90) < 4.2);
});

test("Budapest: sun up near local noon, down at local midnight (June)", () => {
  // Solar noon in Budapest (19.04E) is ~10:45 UTC in late June (CEST 12:45).
  assert.ok(solarElevation(47.5, 19.04, Date.UTC(2026, 5, 21, 10, 45)) > 60);
  assert.ok(solarElevation(47.5, 19.04, Date.UTC(2026, 5, 20, 22, 45)) < -10);
});

test("terminator: sunrise and sunset meridians at an equinox", () => {
  const t = Date.UTC(2026, 2, 20, 12, 0, 0); // subsolar ~0E, ~0N
  assert.ok(solarElevation(0, 0, t) > 85);
  assert.ok(Math.abs(solarElevation(0, 90, t)) < 4.5);
  assert.ok(Math.abs(solarElevation(0, -90, t)) < 4.5);
  assert.ok(solarElevation(0, 180, t) < -85);
  assert.ok(solarElevation(0, 45, t) > 0 && solarElevation(0, -45, t) > 0);
  assert.ok(solarElevation(0, 135, t) < 0 && solarElevation(0, -135, t) < 0);
});

test("9 am Budapest instant: Europe lit, California dark", () => {
  const t = Date.UTC(2026, 11, 10, 8, 0, 0); // 09:00 CET
  assert.ok(solarElevation(47.5, 19.04, t) > 0);
  assert.ok(solarElevation(37.0, -120.0, t) < -12);
});

test("solarElevation agrees with solarPosition and accepts a Date", () => {
  const t = Date.UTC(2026, 8, 3, 7, 30);
  const a = solarElevation(35, 139, new Date(t));
  const b = solarPosition(t, 139, 35).elevationDeg;
  assert.ok(Math.abs(a - b) < 0.05);
});

test("night amount: 0 by day, 1 deep below the horizon, soft band between", () => {
  assert.equal(nightAmount(30), 0);
  assert.equal(nightAmount(-20), 1);
  assert.ok(nightAmount(-6) > 0.3 && nightAmount(-6) < 0.8);
  assert.ok(nightAmount(-3) < nightAmount(-9));
});

test("night look keeps a readable floor (about 40% of day, blue cast)", () => {
  const day = lightLook(45);
  const night = lightLook(-30);
  const dayLum = day.hemiIntensity + day.fillIntensity + day.sunIntensity;
  const nightLum = night.hemiIntensity + night.fillIntensity + night.sunIntensity;
  assert.ok(nightLum / dayLum > 0.2 && nightLum / dayLum < 0.5);
  assert.ok((night.hemiSky & 255) > ((night.hemiSky >> 16) & 255));
});

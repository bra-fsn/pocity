// Run with: node --test web/js/city/occupancy.test.mjs
// occupancy.js is a plain browser module (no imports), so the test copies it into a temp tree.
import test from "node:test";
import assert from "node:assert/strict";
import { cpSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tmp = mkdtempSync(join(tmpdir(), "occ-test-"));
writeFileSync(join(tmp, "package.json"), '{"type":"module"}');
cpSync(join(here, "occupancy.js"), join(tmp, "occupancy.js"));
const O = await import(join(tmp, "occupancy.js"));
const { CLASS, CLASS_COUNT, CURVES, CLASS_KEYS, occupancy, localMs, darkness, occupancyAll, packLit } = O;

const H = 3600000;
// Local instants as plain UTC-based ms: 2026-12-07 is a Monday, 12-11 a Friday, 12-12 Saturday.
const at = (day, hour) => Date.UTC(2026, 11, day) + hour * H;
const MON = 7;
const FRI = 11;
const SAT = 12;
const SUN = 13;

test("residential is higher at 21h than at 02h", () => {
  assert.ok(occupancy(CLASS.RESIDENTIAL, at(MON, 21)) > occupancy(CLASS.RESIDENTIAL, at(MON + 1, 2)) * 5);
});

test("office is high at 10h and low at 23h on a weekday", () => {
  assert.ok(occupancy(CLASS.OFFICE, at(MON, 10)) >= 0.8);
  assert.ok(occupancy(CLASS.OFFICE, at(MON, 23)) <= 0.05);
});

test("weekend shifts the curve later", () => {
  // Friday night is later than Monday night after midnight
  assert.ok(occupancy(CLASS.RESIDENTIAL, at(FRI + 1, 0)) > occupancy(CLASS.RESIDENTIAL, at(MON + 1, 0)) + 0.1);
  assert.ok(occupancy(CLASS.RESIDENTIAL, at(FRI + 1, 1)) > occupancy(CLASS.RESIDENTIAL, at(MON + 1, 1)));
  // Saturday morning wakes later than a weekday morning
  assert.ok(occupancy(CLASS.RESIDENTIAL, at(SAT, 7)) < occupancy(CLASS.RESIDENTIAL, at(MON, 7)));
  // offices are nearly empty at the weekend
  assert.ok(occupancy(CLASS.OFFICE, at(SAT, 11)) < 0.1);
});

test("weekday residential is at most 0.2 at midnight and at least 0.6 at 20-21h", () => {
  assert.ok(occupancy(CLASS.RESIDENTIAL, at(MON + 1, 0)) <= 0.2);
  assert.ok(occupancy(CLASS.RESIDENTIAL, at(MON, 20)) >= 0.6);
  assert.ok(occupancy(CLASS.RESIDENTIAL, at(MON, 21)) >= 0.6);
});

test("every curve is continuous, within [0,1], and closes its day cycle", () => {
  for (let c = 0; c < CLASS_COUNT; c++) {
    for (let d = MON; d < MON + 14; d++) {
      let prev = occupancy(c, at(d, 0));
      for (let m = 1; m <= 24 * 60; m++) {
        const p = occupancy(c, at(d, m / 60));
        assert.ok(p >= 0 && p <= 1, `class ${c} out of range`);
        assert.ok(Math.abs(p - prev) < 0.03, `class ${c} jumps ${prev} -> ${p} at day ${d} minute ${m}`);
        prev = p;
      }
    }
  }
  for (const [name, curve] of Object.entries(CURVES)) {
    for (const [type, t] of Object.entries(curve)) {
      assert.equal(t[0][0], 4, `${name}.${type} starts at 4h`);
      assert.equal(t[t.length - 1][0], 28, `${name}.${type} ends at 28h`);
      assert.equal(t[0][1], t[t.length - 1][1], `${name}.${type} start and end values differ`);
      for (const [, p] of t) assert.ok(p >= 0 && p <= 1);
    }
  }
  assert.equal(CLASS_KEYS.length, CLASS_COUNT);
});

test("interpolation hits the table values at the hour points", () => {
  assert.ok(Math.abs(occupancy(CLASS.RESIDENTIAL, at(MON, 19)) - 0.7) < 1e-9);
  const mid = occupancy(CLASS.RESIDENTIAL, at(MON, 18));
  assert.ok(mid > 0.45 && mid < 0.7);
});

test("hotels and hospitals keep a high night floor, schools do not", () => {
  const n = at(MON + 1, 3);
  assert.ok(occupancy(CLASS.CARE, n) >= 0.4);
  assert.ok(occupancy(CLASS.HOTEL, n) >= 0.25);
  assert.ok(occupancy(CLASS.SCHOOL, n) <= 0.05);
});

test("local time follows longitude, with a DST guess by hemisphere", () => {
  const utc = Date.UTC(2026, 11, 10, 8, 0); // winter
  assert.equal(new Date(localMs(utc, -118.24, 34.05)).getUTCHours(), 0); // Los Angeles about 00:07 solar
  assert.equal(new Date(localMs(utc, 19.04, 47.5)).getUTCHours(), 9); // Budapest
  const jul = Date.UTC(2026, 6, 10, 8, 0);
  assert.equal(new Date(localMs(jul, 19.04, 47.5)).getUTCHours(), 10); // CEST
  assert.equal(new Date(localMs(jul, 151.2, -33.9)).getUTCHours(), 18); // Sydney winter: standard time, no DST
  assert.equal(new Date(localMs(utc, 151.2, -33.9)).getUTCHours(), 19); // Sydney summer: DST
  assert.equal(new Date(localMs(jul, 116.4, 39.9)).getUTCHours(), 15); // Beijing: none (7.8 h solar)
});

test("darkness is 0 by day and 1 well after sunset, so lights follow the sun", () => {
  assert.equal(darkness(30), 0);
  assert.equal(darkness(-10), 1);
  assert.ok(darkness(-1) > 0 && darkness(-1) < 1);
  // winter dusk in Budapest (17h) is dark, a summer 17h is not: P x darkness differs
  const out = occupancyAll(at(MON, 17), 0, 0, 30);
  assert.ok(out.every((v) => v === 0));
  assert.ok(occupancyAll(at(MON, 20), 0, 0, -20)[CLASS.RESIDENTIAL] > 0.6);
});

test("packLit keeps class in the integer part", () => {
  for (let c = 0; c < CLASS_COUNT; c++) for (const r of [0, 0.5, 1]) assert.equal(Math.floor(packLit(c, r)), c);
});

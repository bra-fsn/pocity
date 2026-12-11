// Run with: node --test web/js/game/localtime.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { cpSync, mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tmp = mkdtempSync(join(tmpdir(), "localtime-test-"));
mkdirSync(join(tmp, "game"));
mkdirSync(join(tmp, "city"));
writeFileSync(join(tmp, "package.json"), '{"type":"module"}');
cpSync(join(here, "localtime.js"), join(tmp, "game", "localtime.js"));
cpSync(join(here, "..", "city", "occupancy.js"), join(tmp, "city", "occupancy.js"));
const { clockText } = await import(join(tmp, "game", "localtime.js"));

const winter = Date.UTC(2026, 0, 15, 12, 0); // 12:00 UTC
const summer = Date.UTC(2026, 6, 15, 12, 0);

test("a city tz is exact and not marked approximate", () => {
  const r = clockText(winter, { tz: "Europe/Budapest", lon: 19, lat: 47, locale: "en-GB" });
  assert.deepEqual(r, { text: "13:00", approx: false });
});

test("without a tz the time is mean solar time at the view centre, marked approximate", () => {
  const r = clockText(winter, { lon: 0, lat: 0, locale: "en-GB" });
  assert.deepEqual(r, { text: "12:00", approx: true });
  assert.equal(clockText(winter, { lon: 90, lat: 0, locale: "en-GB" }).text, "18:00");
  assert.equal(clockText(winter, { lon: -120, lat: 34, locale: "en-GB" }).text, "04:00");
});

test("northern summer gets the one hour DST guess", () => {
  assert.equal(clockText(summer, { lon: 19, lat: 47, locale: "en-GB" }).text, "14:16");
});

test("a bad tz falls back to the estimate; nothing to go on gives null", () => {
  assert.equal(clockText(winter, { tz: "Not/AZone", lon: 0, lat: 0, locale: "en-GB" }).approx, true);
  assert.equal(clockText(winter, { locale: "en-GB" }), null);
  assert.equal(clockText(NaN, { lon: 0, lat: 0 }), null);
});

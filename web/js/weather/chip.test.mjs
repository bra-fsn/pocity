// Run with: node --test web/js/weather/chip.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { cpSync, mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tmp = mkdtempSync(join(tmpdir(), "chip-test-"));
mkdirSync(join(tmp, "weather"));
mkdirSync(join(tmp, "city"));
writeFileSync(join(tmp, "package.json"), '{"type":"module"}');
cpSync(join(here, "chip.js"), join(tmp, "weather", "chip.js"));
cpSync(join(here, "..", "city", "sun.js"), join(tmp, "city", "sun.js"));
const { defaultUnit, localeRegion, chipIcon, chipIconAt, formatTemp } = await import(join(tmp, "weather", "chip.js"));

test("unit default by GeoIP country", () => {
  for (const c of ["US", "LR", "MM", "BS", "BZ", "KY", "PW", "us"]) assert.equal(defaultUnit(c, "hu-HU"), "F", c);
  for (const c of ["HU", "GB", "DE", "JP", "CA"]) assert.equal(defaultUnit(c, "en-US"), "C", c);
});

test("unit falls back to the locale region, then Celsius", () => {
  assert.equal(defaultUnit("", "en-US"), "F");
  assert.equal(defaultUnit(null, "en-GB"), "C");
  assert.equal(defaultUnit(undefined, "en"), "C");
  assert.equal(defaultUnit("", ""), "C");
  assert.equal(localeRegion("zh-Hant-TW"), "TW");
});

test("temperature formatting", () => {
  assert.equal(formatTemp(21, "F"), "70 °F");
  assert.equal(formatTemp(21, "C"), "21 °C");
});

test("night icons replace the sun, leave rain and cloud alone", () => {
  assert.equal(chipIcon("wx-sun", -20), "wx-moon");
  assert.equal(chipIcon("wx-partly", -20), "wx-moon-partly");
  assert.equal(chipIcon("wx-sun", 30), "wx-sun");
  assert.equal(chipIcon("wx-partly", 30), "wx-partly");
  assert.equal(chipIcon("wx-rain", -20), "wx-rain");
  assert.equal(chipIcon("wx-cloud", -20), "wx-cloud");
});

test("icon choice from the real sun: 08:00 UTC Dec 10, Budapest day, San Francisco night", () => {
  const t = Date.UTC(2026, 11, 10, 8, 0);
  assert.equal(chipIconAt("wx-sun", 47.5, 19.04, t), "wx-sun");
  assert.equal(chipIconAt("wx-sun", 37.77, -122.42, t), "wx-moon");
  assert.equal(chipIconAt("wx-partly", 37.77, -122.42, t), "wx-moon-partly");
});

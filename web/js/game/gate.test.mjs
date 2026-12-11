// Run with: node --test web/js/game/gate.test.mjs
// gate.js is a plain browser module (no "type": "module" package), so the test
// loads a copy of it under a .mjs name.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, writeFileSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tmp = mkdtempSync(join(tmpdir(), "gate-test-"));
writeFileSync(join(tmp, "gate.mjs"), readFileSync(join(here, "gate.js")));
const { shouldShowGate, isDeepLink, safeBusinessUrl, countsFromIndex, businessHref } = await import(join(tmp, "gate.mjs"));

const base = "https://terrastead.world/";
const show = (over = {}) => shouldShowGate({ me: null, stored: null, url: base, ...over });

test("fresh signed-out visitor sees the gate", () => {
  assert.equal(show(), true);
  assert.equal(shouldShowGate(), true);
});

test("signed-in player never sees it", () => {
  assert.equal(show({ me: { account_id: "a" } }), false);
});

test("stored player choice skips it", () => {
  assert.equal(show({ stored: "player" }), false);
  assert.equal(show({ stored: "junk" }), true);
});

test("deep links skip it", () => {
  for (const q of ["?plot=abc", "?city=12", "?admin_pick=1", "?gate=0", "#@19.04,47.5,15", "#@-73.9,40.7,15.5"]) {
    assert.equal(show({ url: base + q }), false, q);
    assert.equal(isDeepLink(base + q), true, q);
  }
  assert.equal(show({ url: base + "?plot=" }), true);
  assert.equal(show({ url: base + "?admin_pick=0" }), true);
  assert.equal(show({ url: base + "#about" }), true);
  assert.equal(show({ url: base + "?lang=hu" }), true);
});

test("?gate=1 forces the gate over everything", () => {
  assert.equal(show({ url: base + "?gate=1", me: { account_id: "a" }, stored: "player" }), true);
  assert.equal(show({ url: base + "?gate=1&plot=abc" }), true);
});

test("business URL accepts only relative paths and https", () => {
  assert.equal(safeBusinessUrl("https://business.terrastead.world/"), "https://business.terrastead.world/");
  assert.equal(safeBusinessUrl("/business/"), "/business/");
  assert.equal(safeBusinessUrl("//evil.example/"), "/business/");
  assert.equal(safeBusinessUrl("javascript:alert(1)"), "/business/");
  assert.equal(safeBusinessUrl("http://x.example/"), "/business/");
  assert.equal(safeBusinessUrl(undefined), "/business/");
});

test("counts are summed from the snapshot index", () => {
  assert.deepEqual(countsFromIndex({ cities: [{ members: 3 }, { members: 4 }, {}] }), { cities: 3, members: 7 });
  assert.equal(countsFromIndex({ cities: [] }), null);
  assert.equal(countsFromIndex(null), null);
});

test("the business link carries the current language", () => {
  assert.equal(businessHref("/business/", "hu"), "/business/?lang=hu");
  assert.equal(businessHref("https://business.terrastead.world/", "de"), "https://business.terrastead.world/?lang=de");
  assert.equal(businessHref("//evil.example/", "en"), "/business/?lang=en");
  assert.equal(businessHref(undefined), "/business/");
});

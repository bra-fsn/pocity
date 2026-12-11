// Run with: node --test web/js/city/ground.test.mjs
// Plain browser modules: the test copies them into a temp ESM tree.
import test from "node:test";
import assert from "node:assert/strict";
import { cpSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tmp = mkdtempSync(join(tmpdir(), "ground-test-"));
writeFileSync(join(tmp, "package.json"), '{"type":"module"}');
for (const f of ["ground", "build", "earcut", "label", "tiers", "rules", "occupancy", "poi-categories"]) {
  cpSync(join(here, `${f}.js`), join(tmp, `${f}.js`));
}
const { groundY, gridCrossings, GROUND_GRID } = await import(join(tmp, "ground.js"));
const { buildChunk } = await import(join(tmp, "build.js"));

const NG = GROUND_GRID + 1;
function rough(seed = 1) {
  const gh = new Float32Array(NG * NG);
  let s = seed;
  for (let i = 0; i < gh.length; i++) {
    s = (s * 1103515245 + 12345) & 0x7fffffff;
    gh[i] = 100 + (s / 0x7fffffff) * 30;
  }
  return gh;
}

test("groundY is exact on nodes and linear inside a triangle", () => {
  const gh = rough();
  const n = GROUND_GRID;
  assert.equal(groundY(gh, 3 / n, 5 / n), gh[5 * NG + 3]);
  const a = gh[5 * NG + 3];
  const b = gh[5 * NG + 4];
  const c = gh[6 * NG + 3];
  assert.ok(Math.abs(groundY(gh, 3.25 / n, 5.5 / n) - (a + (b - a) * 0.25 + (c - a) * 0.5)) < 1e-4);
});

test("gridCrossings makes a polyline lie exactly on the surface", () => {
  const gh = rough(7);
  const [x0, z0, x1, z1] = [0.1234, 0.2, 0.7, 0.55];
  const ts = [0, ...gridCrossings(x0, z0, x1, z1), 1];
  for (let k = 0; k + 1 < ts.length; k++) {
    const p = (t) => groundY(gh, x0 + (x1 - x0) * t, z0 + (z1 - z0) * t);
    const mid = (ts[k] + ts[k + 1]) / 2;
    assert.ok(Math.abs(p(mid) - (p(ts[k]) + p(ts[k + 1])) / 2) < 1e-3, `segment ${k}`);
  }
});

test("buildings on a slope: base under the lowest ground, roof above the highest", () => {
  const side = 0.03; // tile units (about 40 m)
  const x0 = 0.5;
  const z0 = 0.5;
  const ring = [x0, z0, x0 + side, z0, x0 + side, z0 + side, x0, z0 + side, x0, z0];
  const W = 256;
  const data = new Float32Array(W * W);
  for (let j = 0; j < W; j++) for (let i = 0; i < W; i++) data[j * W + i] = 100 + 300 * (i / (W - 1)) + 100 * (j / (W - 1));
  const tile = { building: { features: [{ type: 3, geom: [[ring]], props: { render_height: 6 } }] } };
  const out = buildChunk(9057, 5729, tile, { w: W, data }, { detail: true });
  assert.equal(out.plots.length, 1);
  const p = out.plots[0];
  assert.equal(out.gh.length, NG * NG);
  // dense true extremes over the footprint on the drawn ground
  let lo = Infinity;
  let hi = -Infinity;
  for (let a = 0; a <= 20; a++) {
    for (let b = 0; b <= 20; b++) {
      const h = groundY(out.gh, x0 + (side * a) / 20, z0 + (side * b) / 20);
      lo = Math.min(lo, h);
      hi = Math.max(hi, h);
    }
  }
  assert.ok(hi - lo > 4, `test slope too gentle: ${hi - lo}`);
  const ys = out.layers.buildings.position.filter((_, i) => i % 3 === 1);
  const minY = Math.min(...ys);
  assert.ok(minY <= lo - 0.5, `wall base ${minY} not under lowest ground ${lo}`);
  assert.ok(p.base_m <= lo + 0.06, `base_m ${p.base_m} vs ${lo}`);
  assert.ok(p.top_m >= hi + p.height_m - 0.06, `roof ${p.top_m} below highest ground ${hi} + ${p.height_m}`);
});

// Run with: node --test web/js/layers/shapes.test.mjs
// shapes.js is a plain browser module (no "type": "module" package): copy it into a temp tree.
import test from "node:test";
import assert from "node:assert/strict";
import { cpSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tmp = mkdtempSync(join(tmpdir(), "shapes-test-"));
writeFileSync(join(tmp, "package.json"), '{"type":"module"}');
cpSync(join(here, "shapes.js"), join(tmp, "shapes.js"));
const S = await import(join(tmp, "shapes.js"));
test.after(() => rmSync(tmp, { recursive: true, force: true }));

function bounds(s) {
  const mn = [Infinity, Infinity, Infinity];
  const mx = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < s.count; i++) {
    for (let a = 0; a < 3; a++) {
      mn[a] = Math.min(mn[a], s.position[i * 3 + a]);
      mx[a] = Math.max(mx[a], s.position[i * 3 + a]);
    }
  }
  return { mn, mx };
}

test("every model has matching attributes and stays under its triangle budget", () => {
  const budget = { car: 150, van: 150, moto: 150, bike: 150 };
  for (const [name, build] of Object.entries(S.VEHICLE_SHAPES)) {
    const s = build();
    assert.equal(s.count % 3, 0, name);
    assert.equal(s.position.length, s.count * 3);
    assert.equal(s.normal.length, s.count * 3);
    assert.equal(s.part.length, s.count);
    assert.equal(s.swing.length, s.count * 2);
    assert.ok(s.count / 3 <= budget[name], `${name} has ${s.count / 3} triangles`);
  }
  const p = S.personShape();
  assert.ok(p.count / 3 <= 120 && p.count / 3 >= 40);
});

test("a car is car sized, long along z, with the right parts", () => {
  const s = S.carShape();
  const { mn, mx } = bounds(s);
  assert.ok(Math.abs(mx[2] - mn[2] - 4.2) < 0.12);
  assert.ok(mx[0] - mn[0] > 1.7 && mx[0] - mn[0] < 2.1);
  assert.ok(mx[1] > 1.3 && mx[1] < 1.6);
  const parts = new Set(s.part);
  for (const id of [S.PART.body, S.PART.glass, S.PART.roof, S.PART.tyre, S.PART.headlight, S.PART.taillight]) assert.ok(parts.has(id), `part ${id}`);
  // The cabin sits behind the middle of the car, not on the nose.
  let sum = 0;
  let cnt = 0;
  for (let i = 0; i < s.count; i++) if (s.part[i] === S.PART.glass) { sum += s.position[i * 3 + 2]; cnt++; }
  assert.ok(sum / cnt < 0.2);
});

test("headlights are on the +z (travel) end and tail lights on the -z end of every vehicle", () => {
  for (const [name, build] of Object.entries(S.VEHICLE_SHAPES)) {
    const s = build();
    for (let i = 0; i < s.count; i++) {
      const z = s.position[i * 3 + 2];
      if (s.part[i] === S.PART.headlight) assert.ok(z > 0.5, `${name} headlight z ${z}`);
      if (s.part[i] === S.PART.taillight) assert.ok(z < -0.5, `${name} tail light z ${z}`);
    }
    const parts = new Set(s.part);
    assert.ok(parts.has(S.PART.headlight) && parts.has(S.PART.taillight), name);
  }
});

test("normals are unit length and agree with the winding, for every shape", () => {
  const all = { ...S.VEHICLE_SHAPES, person: S.personShape };
  for (const [name, build] of Object.entries(all)) {
    const s = build();
    for (let i = 0; i < s.count; i += 3) {
      const n = [s.normal[i * 3], s.normal[i * 3 + 1], s.normal[i * 3 + 2]];
      assert.ok(Math.abs(Math.hypot(...n) - 1) < 1e-4, name);
      const p = (k) => [s.position[(i + k) * 3], s.position[(i + k) * 3 + 1], s.position[(i + k) * 3 + 2]];
      const a = p(0), b = p(1), c = p(2);
      const u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
      const v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
      const cr = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
      assert.ok(cr[0] * n[0] + cr[1] * n[1] + cr[2] * n[2] > 0, `${name} triangle ${i / 3} winding`);
    }
  }
});

test("lamps stand at least 3 cm off the body (no z-fighting)", () => {
  const s = S.carShape();
  let maxZ = -Infinity;
  for (let i = 0; i < s.count; i++) if (s.part[i] !== S.PART.headlight) maxZ = Math.max(maxZ, s.position[i * 3 + 2]);
  for (let i = 0; i < s.count; i++) if (s.part[i] === S.PART.headlight) assert.ok(s.position[i * 3 + 2] - maxZ >= 0.03);
});

test("vehicle classes get distinct, class-appropriate sizes", () => {
  const h = (b) => b.mx[1];
  const len = (b) => b.mx[2] - b.mn[2];
  const car = bounds(S.carShape());
  const van = bounds(S.vanShape());
  const moto = bounds(S.motoShape());
  const bike = bounds(S.bikeShape());
  assert.ok(h(van) > h(car) + 0.7 && len(van) > len(car));
  assert.ok(moto.mx[0] - moto.mn[0] < 0.8 && bike.mx[0] - bike.mn[0] < 0.8);
  assert.ok(len(bike) < len(moto) && len(moto) < len(car));
  assert.ok(new Set(S.motoShape().part).has(S.PART.jacket), "motorbike has a rider");
  assert.ok(new Set(S.bikeShape().part).has(S.PART.jacket), "bike has a rider");
});

test("a person is about 1.7 m tall with swinging legs and arms about hip and shoulder", () => {
  const s = S.personShape();
  const { mn, mx } = bounds(s);
  assert.ok(Math.abs(mn[1]) < 1e-5 && Math.abs(mx[1] - S.PERSON_HEIGHT) < 1e-5);
  assert.ok(mx[0] - mn[0] < 0.7);
  const swingers = { hip: 0, shoulder: 0 };
  const signs = new Set();
  for (let i = 0; i < s.count; i++) {
    const w = s.swing[i * 2];
    if (w === 0) continue;
    signs.add(w);
    const pivot = s.swing[i * 2 + 1];
    if (s.part[i] === S.PART.trousers) { assert.ok(Math.abs(pivot - S.PERSON_HIP_Y) < 1e-5); swingers.hip++; }
    else if (s.part[i] === S.PART.sleeve) { assert.ok(pivot > 1.2 && pivot <= S.PERSON_SHOULDER_Y); swingers.shoulder++; }
    else assert.fail("only legs and arms swing");
  }
  assert.ok(swingers.hip > 0 && swingers.shoulder > 0);
  assert.deepEqual([...signs].sort(), [-1, 1]);
  // torso and head are rigid
  for (let i = 0; i < s.count; i++) if (s.part[i] === S.PART.shirt || s.part[i] === S.PART.head) assert.equal(s.swing[i * 2], 0);
  const parts = new Set(s.part);
  for (const id of [S.PART.shirt, S.PART.head, S.PART.hair, S.PART.trousers, S.PART.sleeve]) assert.ok(parts.has(id));
});

test("a left leg swings against its own arm: opposite signs on the same side", () => {
  const s = S.personShape();
  const sign = (part, left) => {
    for (let i = 0; i < s.count; i++) if (s.part[i] === part && (s.position[i * 3] < 0) === left) return s.swing[i * 2];
    return 0;
  };
  assert.equal(sign(S.PART.trousers, true), -sign(S.PART.sleeve, true));
  assert.equal(sign(S.PART.trousers, true), -sign(S.PART.trousers, false));
});

test("personTraits is seeded: same itinerary, same look; palettes are used", () => {
  const a = S.personTraits({ phase: 12.5, hue: 0.3 });
  assert.deepEqual(a, S.personTraits({ phase: 12.5, hue: 0.3 }));
  assert.ok(a.phase >= 0 && a.phase < Math.PI * 2);
  const skins = new Set();
  const hairs = new Set();
  for (let i = 0; i < 200; i++) {
    const t = S.personTraits({ phase: i * 7.31, hue: (i % 10) / 10 });
    skins.add(S.SKIN_TONES.indexOf(t.skin));
    hairs.add(S.HAIR_TONES.indexOf(t.hair));
    assert.ok(S.SKIN_TONES.includes(t.skin) && S.HAIR_TONES.includes(t.hair));
  }
  assert.ok(skins.size >= 4 && hairs.size >= 4);
});

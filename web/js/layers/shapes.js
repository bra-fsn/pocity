// Pure low-poly shape builders for the crowd (no THREE import, so they run under node --test).
// Everything is in metres. z is the direction of travel / facing (the front is +z), y is up, x is
// the traveller's left. Each builder returns flat arrays: position, normal (flat shaded), part (one
// float per vertex, the PART id the shader colours by) and swing (x = swing weight/sign, y = the
// pivot height) used by the walking people. Faces that cannot be seen from above (bottoms) are skipped.

/** Part ids shared with the crowd shaders. */
export const PART = {
  body: 0, glass: 1, roof: 2, tyre: 3, headlight: 4, taillight: 5, trim: 6,
  jacket: 7, skin: 8, helmet: 9,
  // people
  shirt: 10, head: 11, hair: 12, trousers: 13, sleeve: 14,
};

function newMesh() {
  return { position: [], normal: [], part: [], swing: [] };
}

function sub(a, b) { return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]; }
function cross(a, b) { return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]; }
function dot(a, b) { return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]; }

// A convex polygon (fan from the first point) facing away from `ref`.
function poly(m, pts, ref, part, sw) {
  const c = [0, 0, 0];
  for (const p of pts) { c[0] += p[0] / pts.length; c[1] += p[1] / pts.length; c[2] += p[2] / pts.length; }
  let n = cross(sub(pts[1], pts[0]), sub(pts[2], pts[0]));
  const flip = dot(n, sub(c, ref)) < 0;
  const len = Math.hypot(n[0], n[1], n[2]) || 1;
  n = n.map((v) => (flip ? -v : v) / len);
  const order = flip ? pts.slice().reverse() : pts;
  for (let i = 1; i + 1 < order.length; i++) {
    for (const p of [order[0], order[i], order[i + 1]]) {
      m.position.push(p[0], p[1], p[2]);
      m.normal.push(n[0], n[1], n[2]);
      m.part.push(part);
      m.swing.push(sw[0], sw[1]);
    }
  }
}

const NOSW = [0, 0];

/**
 * A hexahedron from 8 corners: 0..3 the bottom (-x-z, +x-z, +x+z, -x+z), 4..7 the top in the same
 * order. `parts` is a number for every face or {top, front, back, left, right}. The bottom is skipped.
 */
function hex(m, c, parts, sw = NOSW) {
  const ref = [0, 0, 0];
  for (const p of c) { ref[0] += p[0] / 8; ref[1] += p[1] / 8; ref[2] += p[2] / 8; }
  const pick = (k) => (typeof parts === "number" ? parts : (parts[k] ?? parts.side ?? 0));
  poly(m, [c[4], c[5], c[6], c[7]], ref, pick("top"), sw);
  poly(m, [c[3], c[2], c[6], c[7]], ref, pick("front"), sw);
  poly(m, [c[0], c[1], c[5], c[4]], ref, pick("back"), sw);
  poly(m, [c[1], c[2], c[6], c[5]], ref, pick("right"), sw);
  poly(m, [c[0], c[3], c[7], c[4]], ref, pick("left"), sw);
}

function box(m, x0, x1, y0, y1, z0, z1, parts, sw) {
  hex(m, [
    [x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1],
    [x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1],
  ], parts, sw);
}

/** A tapering block: bottom ring (hw0, z0..z1 at y0) to top ring (hw1, z2..z3 at y1). */
function frustum(m, y0, hw0, za, zb, y1, hw1, zc, zd, parts, sw) {
  hex(m, [
    [-hw0, y0, za], [hw0, y0, za], [hw0, y0, zb], [-hw0, y0, zb],
    [-hw1, y1, zc], [hw1, y1, zc], [hw1, y1, zd], [-hw1, y1, zd],
  ], parts, sw);
}

/** A small flat lamp on a vertical face, `dirz` = +1 front / -1 back. */
function lamp(m, x, y, z, w, h, dirz, part) {
  const pts = [[x - w / 2, y - h / 2, z], [x + w / 2, y - h / 2, z], [x + w / 2, y + h / 2, z], [x - w / 2, y + h / 2, z]];
  poly(m, pts, [x, y, z - dirz], part, NOSW);
}

/** A six sided wheel whose axis is x. Outer cap only unless `both`. */
function wheel(m, cx, cy, cz, r, w, part, both) {
  const n = 6;
  const ring = [];
  for (let i = 0; i < n; i++) {
    const a = (i / n) * Math.PI * 2 + Math.PI / 6;
    ring.push([Math.sin(a) * r, Math.cos(a) * r]);
  }
  const ref = [cx, cy, cz];
  const xl = cx - w / 2;
  const xr = cx + w / 2;
  for (let i = 0; i < n; i++) {
    const a = ring[i];
    const b = ring[(i + 1) % n];
    poly(m, [[xl, cy + a[1], cz + a[0]], [xr, cy + a[1], cz + a[0]], [xr, cy + b[1], cz + b[0]], [xl, cy + b[1], cz + b[0]]], ref, part, NOSW);
  }
  const cap = (x) => poly(m, ring.map((p) => [x, cy + p[1], cz + p[0]]), ref, part, NOSW);
  if (both || cx <= 0) cap(xl);
  if (both || cx >= 0) cap(xr);
}

function finish(m) {
  return {
    position: new Float32Array(m.position),
    normal: new Float32Array(m.normal),
    part: new Float32Array(m.part),
    swing: new Float32Array(m.swing),
    count: m.position.length / 3,
  };
}

/** Passenger car, 1.8 x ~1.45 x 4.2 m: body, tapered glasshouse with a darker roof, wheels, lamps. */
export function carShape() {
  const m = newMesh();
  box(m, -0.9, 0.9, 0.28, 0.86, -2.1, 2.1, PART.body);
  frustum(m, 0.86, 0.8, -1.3, 0.95, 1.42, 0.68, -0.98, 0.42, { top: PART.roof, side: PART.glass });
  for (const sx of [-1, 1]) for (const z of [-1.32, 1.32]) wheel(m, sx * 0.84, 0.34, z, 0.34, 0.24, PART.tyre);
  for (const sx of [-1, 1]) {
    lamp(m, sx * 0.62, 0.62, 2.14, 0.34, 0.2, 1, PART.headlight);
    lamp(m, sx * 0.62, 0.66, -2.14, 0.34, 0.18, -1, PART.taillight);
  }
  return finish(m);
}

/** Delivery van, 2.0 x 2.4 x 5.0 m: tall cargo box, glazed cab at the front, big wheels. */
export function vanShape() {
  const m = newMesh();
  box(m, -1.0, 1.0, 0.3, 1.25, -2.5, 2.5, PART.body);
  box(m, -0.98, 0.98, 1.25, 2.4, -2.5, 0.75, { top: PART.roof, side: PART.body });
  frustum(m, 1.25, 0.92, 0.75, 1.95, 2.05, 0.86, 0.75, 1.45, { top: PART.roof, side: PART.glass });
  for (const sx of [-1, 1]) for (const z of [-1.7, 1.65]) wheel(m, sx * 0.92, 0.38, z, 0.38, 0.26, PART.tyre);
  for (const sx of [-1, 1]) {
    lamp(m, sx * 0.72, 0.85, 2.545, 0.36, 0.22, 1, PART.headlight);
    lamp(m, sx * 0.8, 0.95, -2.545, 0.22, 0.4, -1, PART.taillight);
  }
  return finish(m);
}

// A seated rider shared by the bike and the motorbike.
function rider(m, seatY, seatZ, lean, helmet) {
  const ty = seatY + 0.55;
  // leaning torso: the top sits further forward
  frustum(m, seatY + 0.05, 0.2, seatZ - 0.12, seatZ + 0.1, ty, 0.2, seatZ - 0.12 + lean, seatZ + 0.1 + lean, PART.jacket);
  const hy = ty + 0.02;
  box(m, -0.11, 0.11, hy, hy + 0.24, seatZ + lean - 0.1, seatZ + lean + 0.12, helmet ? PART.helmet : PART.skin);
  for (const sx of [-1, 1]) {
    // arm from the shoulder to the bars; thigh from the hip to the pedal/peg
    hex(m, [
      [sx * 0.19, ty - 0.35, seatZ + lean + 0.3], [sx * 0.27, ty - 0.35, seatZ + lean + 0.3], [sx * 0.27, ty - 0.35, seatZ + lean + 0.38], [sx * 0.19, ty - 0.35, seatZ + lean + 0.38],
      [sx * 0.19, ty - 0.02, seatZ + lean - 0.05], [sx * 0.27, ty - 0.02, seatZ + lean - 0.05], [sx * 0.27, ty - 0.02, seatZ + lean + 0.05], [sx * 0.19, ty - 0.02, seatZ + lean + 0.05],
    ], PART.jacket);
    hex(m, [
      [sx * 0.1, seatY - 0.4, seatZ + 0.28], [sx * 0.24, seatY - 0.4, seatZ + 0.28], [sx * 0.24, seatY - 0.4, seatZ + 0.4], [sx * 0.1, seatY - 0.4, seatZ + 0.4],
      [sx * 0.1, seatY + 0.1, seatZ - 0.1], [sx * 0.24, seatY + 0.1, seatZ - 0.1], [sx * 0.24, seatY + 0.1, seatZ + 0.1], [sx * 0.1, seatY + 0.1, seatZ + 0.1],
    ], PART.trim);
  }
}

/** Motorbike with a rider, 0.6 x 1.8 x 2.1 m. */
export function motoShape() {
  const m = newMesh();
  wheel(m, 0, 0.32, 0.78, 0.32, 0.14, PART.tyre, true);
  wheel(m, 0, 0.32, -0.78, 0.32, 0.16, PART.tyre, true);
  box(m, -0.14, 0.14, 0.4, 0.82, -0.55, 0.45, PART.body); // tank and engine
  box(m, -0.13, 0.13, 0.72, 0.86, -0.95, -0.35, PART.body); // tail
  box(m, -0.05, 0.05, 0.3, 1.0, 0.65, 0.78, PART.trim); // fork
  lamp(m, 0, 0.88, 0.82, 0.2, 0.14, 1, PART.headlight);
  lamp(m, 0, 0.8, -0.99, 0.2, 0.1, -1, PART.taillight);
  rider(m, 0.86, -0.35, 0.25, true);
  return finish(m);
}

/** Bicycle with a cyclist, 0.5 x 1.75 x 1.8 m. */
export function bikeShape() {
  const m = newMesh();
  wheel(m, 0, 0.34, 0.62, 0.34, 0.06, PART.tyre, true);
  wheel(m, 0, 0.34, -0.62, 0.34, 0.06, PART.tyre, true);
  box(m, -0.03, 0.03, 0.42, 0.72, -0.5, 0.45, PART.body); // frame
  box(m, -0.03, 0.03, 0.5, 1.0, 0.5, 0.58, PART.trim); // fork and stem
  lamp(m, 0, 0.9, 0.62, 0.12, 0.1, 1, PART.headlight);
  lamp(m, 0, 0.74, -0.545, 0.1, 0.08, -1, PART.taillight);
  rider(m, 0.82, -0.32, 0.22, true);
  return finish(m);
}

/** The vehicle classes the crowd knows, each with its own model. */
export const VEHICLE_SHAPES = { car: carShape, van: vanShape, moto: motoShape, bike: bikeShape };

export const PERSON_HIP_Y = 0.86;
export const PERSON_SHOULDER_Y = 1.4;
export const PERSON_HEIGHT = 1.72;

/**
 * A walking person, 1.72 m tall, facing +z. Legs swing about the hips and the arms about the
 * shoulders (swing.x = +-1, swing.y = the pivot height); the shader applies the walk cycle.
 */
export function personShape() {
  const m = newMesh();
  for (const sx of [-1, 1]) {
    // legs: sx on the left swings with the right arm
    box(m, sx > 0 ? 0.02 : -0.18, sx > 0 ? 0.18 : -0.02, 0, PERSON_HIP_Y, -0.09, 0.09, PART.trousers, [sx, PERSON_HIP_Y]);
    box(m, sx > 0 ? 0.21 : -0.31, sx > 0 ? 0.31 : -0.21, 0.78, PERSON_SHOULDER_Y, -0.05, 0.05, PART.sleeve, [-sx, PERSON_SHOULDER_Y - 0.04]);
  }
  box(m, -0.21, 0.21, PERSON_HIP_Y - 0.02, PERSON_SHOULDER_Y + 0.02, -0.11, 0.11, PART.shirt);
  box(m, -0.1, 0.1, 1.46, 1.66, -0.1, 0.1, PART.head);
  box(m, -0.11, 0.11, 1.6, PERSON_HEIGHT, -0.11, 0.11, PART.hair);
  box(m, -0.11, 0.11, 1.5, 1.6, -0.115, -0.06, PART.hair);
  return finish(m);
}

const SKIN = [[0.96, 0.8, 0.69], [0.89, 0.69, 0.55], [0.78, 0.57, 0.42], [0.62, 0.43, 0.3], [0.45, 0.3, 0.2], [0.33, 0.22, 0.15]];
const HAIR = [[0.1, 0.08, 0.07], [0.25, 0.16, 0.1], [0.45, 0.3, 0.16], [0.78, 0.6, 0.28], [0.55, 0.55, 0.56], [0.55, 0.2, 0.12]];
export const SKIN_TONES = SKIN;
export const HAIR_TONES = HAIR;

function frac(x) { return x - Math.floor(x); }

/** Seeded per-person look and walk phase from an itinerary (same for every viewer). */
export function personTraits(it) {
  const s = (Number(it && it.phase) || 0) + (Number(it && it.hue) || 0) * 101.7;
  const a = frac(Math.sin(s * 12.9898 + 78.233) * 43758.5453);
  const b = frac(Math.sin(s * 39.3468 + 11.135) * 24634.6345);
  const c = frac(Math.sin(s * 73.156 + 5.531) * 9301.7311);
  return {
    skin: SKIN[Math.min(SKIN.length - 1, Math.floor(a * SKIN.length))],
    hair: HAIR[Math.min(HAIR.length - 1, Math.floor(b * HAIR.length))],
    phase: c * Math.PI * 2,
  };
}

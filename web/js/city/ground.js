// The chunk ground surface: one pure sampler shared by the worker (buildings, roads,
// trees) and the main thread (crowd, picking). No imports, runs under Node.

export const GROUND_GRID = 64; // ground cells per tile side
const GRID = GROUND_GRID;
const NG = GRID + 1;


/**
 * Height (metres) of the drawn ground mesh at tile-unit position (x, z) in [0, 1]:
 * the exact interpolation of the two triangles per cell the ground layer is made
 * of. `gh` is the (GRID+1)^2 node grid in `buildChunk(...).gh`. Buildings, roads,
 * trees and the crowd must all use this one surface, never a different sampler.
 */
export function groundY(gh, x, z) {
  let fx = x * GRID;
  let fz = z * GRID;
  fx = fx < 0 ? 0 : fx > GRID - 1e-6 ? GRID - 1e-6 : fx;
  fz = fz < 0 ? 0 : fz > GRID - 1e-6 ? GRID - 1e-6 : fz;
  const i = fx | 0;
  const j = fz | 0;
  const tx = fx - i;
  const tz = fz - j;
  const a = gh[j * NG + i];
  const b = gh[j * NG + i + 1];
  const c = gh[(j + 1) * NG + i];
  const d = gh[(j + 1) * NG + i + 1];
  if (tx + tz <= 1) return a + (b - a) * tx + (c - a) * tz;
  return d + (c - d) * (1 - tx) + (b - d) * (1 - tz);
}

/**
 * Parameters t in (0, 1) where the segment (x0,z0)-(x1,z1) (tile units) crosses a
 * ground grid line or a cell diagonal: the ground is linear between them.
 */
export function gridCrossings(x0, z0, x1, z1) {
  const u0 = x0 * GRID;
  const v0 = z0 * GRID;
  const du = (x1 - x0) * GRID;
  const dv = (z1 - z0) * GRID;
  const ts = [];
  const add = (a, da) => {
    if (Math.abs(da) < 1e-12) return;
    const lo = Math.min(a, a + da);
    const hi = Math.max(a, a + da);
    for (let k = Math.floor(lo) + 1; k <= hi; k++) {
      const t = (k - a) / da;
      if (t > 1e-6 && t < 1 - 1e-6) ts.push(t);
    }
  };
  add(u0, du);
  add(v0, dv);
  add(u0 + v0, du + dv); // diagonals: u + v integer
  ts.sort((p, q) => p - q);
  return ts;
}

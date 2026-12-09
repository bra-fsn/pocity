// Game rules and chunk constants shared by the mesh worker, the main thread
// and (later) the server. Keep this file dependency free.

export const CHUNK_Z = 14;
export const MAX_BUILD_SLOPE_DEG = 8;
// Buildings are drawn a bit taller than OSM says so the skyline reads.
export const HEIGHT_EXAGGERATION = 1.4;
export const MIN_BUILDING_M = 4;
export const TREE_STRIDE = 5;
export const EQUATOR_M = 40075016.686;

export function chunkKey(x, y) {
  return `${CHUNK_Z}/${x}/${y}`;
}

export function wrapChunkX(x) {
  const n = 2 ** CHUNK_Z;
  return ((x % n) + n) % n;
}

// Metres per chunk-local x/z unit for a chunk row (tile y at CHUNK_Z).
export function metersPerUnit(y) {
  const n = 2 ** CHUNK_Z;
  const lat = chunkLat(y, 0.5);
  return (EQUATOR_M * Math.cos((lat * Math.PI) / 180)) / n;
}

export function chunkLon(x, fx) {
  return ((x + fx) / 2 ** CHUNK_Z) * 360 - 180;
}

export function chunkLat(y, fz) {
  const t = Math.PI - (2 * Math.PI * (y + fz)) / 2 ** CHUNK_Z;
  return (Math.atan(Math.sinh(t)) * 180) / Math.PI;
}

// OpenMapTiles drops OSM way ids, so a plot is named after its centroid.
export function plotId(lon, lat) {
  return `p:${lon.toFixed(6)},${lat.toFixed(6)}`;
}

export function slopeDeg(minH, maxH, diameterM) {
  return (Math.atan2(Math.max(0, maxH - minH), Math.max(1, diameterM)) * 180) / Math.PI;
}

export function isBuildable(slope, inWater) {
  return !inWater && slope <= MAX_BUILD_SLOPE_DEG;
}

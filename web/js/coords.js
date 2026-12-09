// Web-mercator helpers and the vertical scale of the raised relief.
// One tile at `dataZoom` is one world unit in XZ. Y is meters/9000, then
// multiplied by `verticalScale` so the tallest peaks stay legible.

export const MIN_ZOOM = 1.7;
export const MAX_ZOOM = 17.6;
export const MIN_DATA_Z = 2;
export const MAX_DATA_Z = 15;
export const BASE_TILES = 2.05;
export const MAX_LAT = 85.05112878;
const EQUATOR_M = 40075016.686;
// Relief blends from the world scale to true metres over this zoom range.
// City mode starts at 13.5, so the blend is mostly done by then.
export const STREET_BLEND_START = 12.9;
export const STREET_BLEND_LEN = 1.2;


export function dataZoomFor(zoom) {
  const z = Math.round(zoom);
  return Math.min(MAX_DATA_Z, Math.max(MIN_DATA_Z, z));
}

export function orthoSizeFor(zoom) {
  const dz = dataZoomFor(zoom);
  return BASE_TILES * 2 ** (dz - zoom);
}

// Fraction of the viewport height occupied by 9000 m of relief.
// Low zooms stay map-like; closer zooms let canyons and ranges stand up.
export function reliefFraction(zoom) {
  const t = Math.min(1, Math.max(0, (zoom - 1.8) / 9.2));
  return 0.11 + t * t * 0.48;
}

function fade(t) {
  const x = Math.min(1, Math.max(0, t));
  return x * x * (3 - 2 * x);
}

// Relief exaggeration is a single monotone curve: the old globe relief at
// low zoom, easing into 1.35x true height (street scale) and staying there.
// A smooth maximum of the two replaces the old blend, which dipped to ~0.5x
// around zoom 13 before climbing back to 1.35x.
export const STREET_EXAGGERATION = 1.35;
const SOFT = 0.35;
function metersPerTile(zoom, latDeg) {
  return (EQUATOR_M * Math.cos((latDeg * Math.PI) / 180)) / 2 ** dataZoomFor(zoom);
}

export function exaggeration(zoom, latDeg = 45) {
  const mpt = metersPerTile(zoom, latDeg);
  const baseEx = (orthoSizeFor(zoom) * reliefFraction(zoom) * mpt) / 9000;
  const d = baseEx - STREET_EXAGGERATION;
  return 0.5 * (baseEx + STREET_EXAGGERATION + Math.sqrt(d * d + SOFT * SOFT));
}

export function verticalScale(zoom, latDeg = 45) {
  return (exaggeration(zoom, latDeg) * 9000) / metersPerTile(zoom, latDeg);
}

export function mercatorY(latDeg) {
  const lat = Math.max(-MAX_LAT, Math.min(MAX_LAT, latDeg)) * (Math.PI / 180);
  const s = Math.sin(lat);
  return (1 - Math.log((1 + s) / (1 - s)) / (2 * Math.PI)) / 2;
}

export function latFromMercatorY(y) {
  const n = Math.PI - 2 * Math.PI * y;
  return (Math.atan(Math.sinh(n)) * 180) / Math.PI;
}

export function lonToTileX(lon, z) {
  return ((lon + 180) / 360) * 2 ** z;
}

export function latToTileY(lat, z) {
  return mercatorY(lat) * 2 ** z;
}

export function tileXToLon(x, z) {
  return (x / 2 ** z) * 360 - 180;
}

export function wrapLon(lon) {
  return ((((lon + 180) % 360) + 360) % 360) - 180;
}

export function clampLat(lat) {
  return Math.max(-MAX_LAT + 0.05, Math.min(MAX_LAT - 0.05, lat));
}

export function decodeTerrarium(r, g, b) {
  const meters = r * 256 + g + b / 256 - 32768;
  if (!Number.isFinite(meters)) return 0;
  return Math.max(-12000, Math.min(9000, meters));
}

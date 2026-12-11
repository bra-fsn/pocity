// Camera pitch and deep-link helpers shared by main.js, chunks.js and the
// screen-space overlays. Pure maths, no DOM, so it runs under Node tests.

const DEG = Math.PI / 180;

/** Elevation of the camera above the horizon: the classic isometric view. */
export const DEFAULT_PITCH = Math.atan(1 / Math.SQRT2); // 35.264 deg
/** Flattest allowed view (oblique) and steepest (near top-down). */
export const MIN_PITCH = 25 * DEG;
export const MAX_PITCH = 80 * DEG;
export const CAMERA_DIST = 120;

function smooth(x) {
  const t = Math.min(1, Math.max(0, x));
  return t * t * (3 - 2 * t);
}

/**
 * Allowed pitch range at a zoom. A flatter view shows more ground towards the
 * horizon, which the globe terrain and the tile budget cannot afford, so the
 * lower bound eases from the default pitch (zoom <= 7) to MIN_PITCH (>= 11).
 */
export function pitchRange(zoom) {
  const k = smooth((zoom - 7) / 4);
  return { min: DEFAULT_PITCH + (MIN_PITCH - DEFAULT_PITCH) * k, max: MAX_PITCH };
}

export function clampPitch(pitch, zoom = 99) {
  const r = pitchRange(zoom);
  const p = Number.isFinite(pitch) ? pitch : DEFAULT_PITCH;
  return Math.min(r.max, Math.max(r.min, p));
}

/** Ground distance (in screen-height units) covered by one unit of screen height. */
export function groundStretch(pitch) {
  return 1 / Math.sin(pitch);
}

/** Height of the camera above the ground plane it looks at. */
export function cameraHeight(pitch) {
  return CAMERA_DIST * Math.sin(pitch);
}

/** Camera offset from its target for a pitch and azimuth (y up, +z south). */
export function eyeOffset(pitch, azimuth, dist = CAMERA_DIST) {
  const c = Math.cos(pitch);
  return [c * Math.sin(azimuth) * dist, Math.sin(pitch) * dist, c * Math.cos(azimuth) * dist];
}

const HASH_RE = /^#@(-?\d+(?:\.\d+)?),(-?\d+(?:\.\d+)?)(?:,(\d+(?:\.\d+)?))?(?:,(-?\d+(?:\.\d+)?),(-?\d+(?:\.\d+)?))?/;

/**
 * Parse `#@lon,lat[,zoom[,tiltDeg,bearingDeg]]`. Tilt is the pitch above the
 * horizon in degrees, bearing the azimuth in degrees. Older links without the
 * last two fields still parse. `tilt`/`bearing` are null when absent.
 */
export function parseHash(hash, defaultZoom = 15.5, zoomMin = 1.7, zoomMax = 17.6) {
  const m = HASH_RE.exec(hash || "");
  if (!m) return null;
  const lon = Number(m[1]);
  const lat = Number(m[2]);
  if (Math.abs(lon) > 180 || Math.abs(lat) > 85) return null;
  const zoom = Math.min(zoomMax, Math.max(zoomMin, m[3] ? Number(m[3]) : defaultZoom));
  const out = { lon, lat, zoom, pitch: null, azimuth: null };
  if (m[4] !== undefined) {
    out.pitch = clampPitch(Number(m[4]) * DEG, zoom);
    out.azimuth = Number(m[5]) * DEG;
  }
  return out;
}

/** Inverse of parseHash; tilt and bearing are written only when not the default view. */
export function formatHash(v) {
  const base = `#@${v.lon.toFixed(5)},${v.lat.toFixed(5)},${v.zoom.toFixed(2)}`;
  const dPitch = Math.abs((v.pitch ?? DEFAULT_PITCH) - DEFAULT_PITCH) > 0.2 * DEG;
  const defAz = Math.PI / 4;
  const dAz = Math.abs((((v.azimuth ?? defAz) - defAz + Math.PI) % (2 * Math.PI) + 2 * Math.PI) % (2 * Math.PI) - Math.PI) > 0.2 * DEG;
  if (!dPitch && !dAz) return base;
  const tilt = ((v.pitch ?? DEFAULT_PITCH) / DEG).toFixed(1);
  const az = ((((v.azimuth ?? defAz) / DEG) % 360) + 360) % 360;
  return `${base},${tilt},${az.toFixed(1)}`;
}

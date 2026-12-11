// Solar position and the day/night light look.
//
// NOAA solar calculator equations (Jean Meeus / NOAA ESRL), evaluated in UTC.
// Azimuth is degrees clockwise from north. Elevation is degrees above the horizon.
// The scene is X east, Y up, Z south, so the light vector points toward the sun.

const RAD = Math.PI / 180;

function wrap360(deg) {
  return ((deg % 360) + 360) % 360;
}

function julianDay(year, month, day) {
  let y = year;
  let m = month;
  if (m <= 2) {
    y -= 1;
    m += 12;
  }
  const A = Math.floor(y / 100);
  const B = 2 - A + Math.floor(A / 4);
  return Math.floor(365.25 * (y + 4716)) + Math.floor(30.6001 * (m + 1)) + day + B - 1524.5;
}

function geomMeanLongSun(t) {
  return wrap360(280.46646 + t * (36000.76983 + t * 0.0003032));
}

function geomMeanAnomalySun(t) {
  return 357.52911 + t * (35999.05029 - 0.0001537 * t);
}

function eccentEarthOrbit(t) {
  return 0.016708634 - t * (0.000042037 + 0.0000001267 * t);
}

function sunEqOfCenter(t) {
  const m = geomMeanAnomalySun(t) * RAD;
  return (
    Math.sin(m) * (1.914602 - t * (0.004817 + 0.000014 * t)) +
    Math.sin(m * 2) * (0.019993 - 0.000101 * t) +
    Math.sin(m * 3) * 0.000289
  );
}

function sunApparentLong(t) {
  const omega = 125.04 - 1934.136 * t;
  return geomMeanLongSun(t) + sunEqOfCenter(t) - 0.00569 - 0.00478 * Math.sin(omega * RAD);
}

function meanObliquity(t) {
  const seconds = 21.448 - t * (46.815 + t * (0.00059 - t * 0.001813));
  return 23 + (26 + seconds / 60) / 60;
}

function obliquityCorrection(t) {
  const omega = 125.04 - 1934.136 * t;
  return meanObliquity(t) + 0.00256 * Math.cos(omega * RAD);
}

function sunDeclination(t) {
  const e = obliquityCorrection(t) * RAD;
  const lambda = sunApparentLong(t) * RAD;
  return Math.asin(Math.sin(e) * Math.sin(lambda));
}

function equationOfTime(t) {
  const epsilon = obliquityCorrection(t) * RAD;
  const l0 = geomMeanLongSun(t) * RAD;
  const e = eccentEarthOrbit(t);
  const m = geomMeanAnomalySun(t) * RAD;
  const y = Math.tan(epsilon / 2) ** 2;
  const eq =
    y * Math.sin(2 * l0) -
    2 * e * Math.sin(m) +
    4 * e * y * Math.sin(m) * Math.cos(2 * l0) -
    0.5 * y * y * Math.sin(4 * l0) -
    1.25 * e * e * Math.sin(2 * m);
  return (4 * eq * 180) / Math.PI;
}

// Twilight band: full day above TWILIGHT_TOP_DEG, full night below
// TWILIGHT_BOTTOM_DEG (nautical twilight), smooth in between. The GPU overlay
// (daynight.js) and the city lights both use this curve so they agree.
export const TWILIGHT_TOP_DEG = 2;
export const TWILIGHT_BOTTOM_DEG = -12;

// 0 in daylight, 1 after dark.
export function nightAmount(elevationDeg) {
  const t = Math.min(1, Math.max(0, (TWILIGHT_TOP_DEG - elevationDeg) / (TWILIGHT_TOP_DEG - TWILIGHT_BOTTOM_DEG)));
  return t * t * (3 - 2 * t);
}

function toMs(when) {
  return when instanceof Date ? when.getTime() : when;
}

// Declination (rad) and equation of time (minutes) at an instant.
function solarTerms(timeMs) {
  const date = new Date(timeMs);
  const day =
    date.getUTCDate() +
    date.getUTCHours() / 24 +
    date.getUTCMinutes() / 1440 +
    (date.getUTCSeconds() + date.getUTCMilliseconds() / 1000) / 86400;
  const jd = julianDay(date.getUTCFullYear(), date.getUTCMonth() + 1, day);
  const t = (jd - 2451545) / 36525;
  const minutes =
    date.getUTCHours() * 60 +
    date.getUTCMinutes() +
    date.getUTCSeconds() / 60 +
    date.getUTCMilliseconds() / 60000;
  return { decl: sunDeclination(t), eqTime: equationOfTime(t), minutes };
}

// The point on Earth with the sun straight overhead. The GPU shader needs only
// sin/cos of the latitude and the longitude, so everything per-pixel follows.
export function subsolarPoint(when) {
  const { decl, eqTime, minutes } = solarTerms(toMs(when));
  let lonDeg = 180 - (minutes + eqTime) / 4;
  lonDeg = ((((lonDeg + 180) % 360) + 360) % 360) - 180;
  return { latDeg: decl / RAD, lonDeg };
}

// Sun elevation in degrees at a place and instant (ms or Date).
export function solarElevation(latDeg, lonDeg, when) {
  const { latDeg: sl, lonDeg: so } = subsolarPoint(when);
  const la = latDeg * RAD;
  const s = Math.sin(la) * Math.sin(sl * RAD) + Math.cos(la) * Math.cos(sl * RAD) * Math.cos((lonDeg - so) * RAD);
  return Math.asin(Math.min(1, Math.max(-1, s))) / RAD;
}

export function solarPosition(timeMs, lon, lat) {
  const { decl, eqTime, minutes } = solarTerms(timeMs);
  let solarTime = minutes + eqTime + 4 * lon;
  solarTime = ((solarTime % 1440) + 1440) % 1440;
  let ha = solarTime / 4 - 180;
  if (ha < -180) ha += 360;
  const latR = lat * RAD;
  const haR = ha * RAD;
  const cosZen = Math.sin(latR) * Math.sin(decl) + Math.cos(latR) * Math.cos(decl) * Math.cos(haR);
  const zen = Math.acos(Math.min(1, Math.max(-1, cosZen)));
  const elevationDeg = 90 - zen / RAD;
  // Clockwise from north. atan2(sin ha, …) points from south; shift by 180°.
  let azimuthDeg = Math.atan2(Math.sin(haR), Math.cos(haR) * Math.sin(latR) - Math.tan(decl) * Math.cos(latR)) / RAD;
  azimuthDeg = wrap360(azimuthDeg + 180);
  return { azimuthDeg, elevationDeg };
}

// Unit vector toward the sun in scene space (X east, Y up, Z south).
export function sunVector(azimuthDeg, elevationDeg) {
  const az = azimuthDeg * RAD;
  const el = elevationDeg * RAD;
  const c = Math.cos(el);
  return { x: Math.sin(az) * c, y: Math.sin(el), z: -Math.cos(az) * c };
}

function mixHex(a, b, t) {
  const ar = (a >> 16) & 255;
  const ag = (a >> 8) & 255;
  const ab = a & 255;
  const br = (b >> 16) & 255;
  const bg = (b >> 8) & 255;
  const bb = b & 255;
  const r = Math.round(ar + (br - ar) * t);
  const g = Math.round(ag + (bg - ag) * t);
  const bl = Math.round(ab + (bb - ab) * t);
  return (r << 16) | (g << 8) | bl;
}

// Moonlit night look (tuning constants). The floor is roughly 40% of day
// brightness with a cool blue cast; raise the intensities to brighten night.
export const NIGHT = {
  sun: 0.6,
  sunColor: 0x8fa8dc,
  hemi: 0.85,
  hemiSky: 0x7f98cc,
  hemiGround: 0x4a5878,
  fill: 0.22,
  fillColor: 0x6f86b8,
};

// Colours and intensities for the sun, hemisphere and fill at this elevation.
// `night` is the smooth twilight fade. `isNight` is the feature threshold (below −4°).
export function lightLook(elevationDeg) {
  const night = nightAmount(elevationDeg);
  const low = Math.min(1, Math.max(0, (12 - Math.max(elevationDeg, 0)) / 12));
  const golden = low * (1 - night);
  const sunColor = mixHex(mixHex(0xffe6bd, 0xff9a45, golden), NIGHT.sunColor, night);
  let sunIntensity = 2.5 + (1.7 - 2.5) * golden;
  sunIntensity += (NIGHT.sun - sunIntensity) * night;
  const hemiSky = mixHex(mixHex(0xbfdcff, 0xffc48a, golden), NIGHT.hemiSky, night);
  const hemiGround = mixHex(mixHex(0xf0e2cc, 0xe7b48a, golden), NIGHT.hemiGround, night);
  return {
    night,
    isNight: elevationDeg < -4,
    elevationDeg,
    sunColor,
    sunIntensity,
    hemiSky,
    hemiGround,
    hemiIntensity: 1.35 + (NIGHT.hemi - 1.35) * night,
    fillColor: mixHex(0xa9c4ff, NIGHT.fillColor, night),
    fillIntensity: 0.5 + (NIGHT.fill - 0.5) * night,
  };
}

// `?time=2026-12-10T18:30Z` freezes the clock at that UTC instant. Otherwise null (use Date.now).
export function clockFromSearch(search) {
  if (!search) return null;
  const q = new URLSearchParams(search.startsWith("?") ? search.slice(1) : search).get("time");
  if (!q) return null;
  const t = Date.parse(q);
  return Number.isFinite(t) ? t : null;
}

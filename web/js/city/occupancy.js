// When people have the lights on: the "occupancy x darkness" window model.
//
// A window is lit when   hash(window) < P(class, local time, day) x darkness x propensity.
// The hash (per window) and the propensity (per building) are fixed, so as P
// falls windows switch off one at a time and never flicker. This module is pure
// (no DOM, no three.js): the curves, the local-time guess and P. build.js picks
// each building's class once; chunks.js evaluates P for the 8 classes about
// once per game minute and uploads them as one uniform array (style.js).
//
// Sources the curves are shaped after (shapes, not fitted data):
//  - American Time Use Survey / HETUS "activity by time of day": share of people
//    awake and at home peaks about 21h (roughly 70%), halves by 23h, bottoms out
//    2-4h, with a small early-riser bump 6-7h. Weekends wake about 1.5 h later.
//  - Office occupancy (badge / Kastle back-to-work barometer style): ramp 7-9h,
//    plateau to 16h, tail off by 20h; weekends about 5% (cleaners, security).
//  - Retail and hospitality follow opening hours, with signage left on after.
//
// All tuning lives in CURVES, DARK, PROPENSITY and DST below.

export const CLASS = {
  RESIDENTIAL: 0,
  OFFICE: 1,
  RETAIL: 2, // shops, restaurants, bars, leisure
  INDUSTRIAL: 3,
  SCHOOL: 4, // schools, universities, worship
  CARE: 5, // hospitals, police, fire: staffed round the clock
  HOTEL: 6,
  INDUSTRIAL24: 7, // the few industrial sites that run all night
};
export const CLASS_COUNT = 8;

// Per-building propensity (some buildings are busier). Stable random in [0,1) maps here.
export const PROPENSITY = { min: 0.75, max: 1.25 };

// Darkness factor: 0 in daylight, 1 once the sun is below `full` degrees. Windows
// start lighting as the sun drops through `start` (the same twilight the sky uses).
export const DARK = { start: 2, full: -4 };

// Day cycles start at 4:00 (the quietest hour) so after-midnight hours belong to
// the evening before: hours are 4..28, where 24 is midnight and 28 is 4:00 next day.
export const CYCLE_START = 4;

// P(hour) tables: [hour, share of windows lit once dark], hours 4..28, linear
// points eased between. Each table must start and end on the same value so the
// cycle boundary at 4:00 is continuous. Day keys: `weekday` (Mon-Thu) is the
// base; `fri`, `sat`, `sun` fall back to `weekend`, then `weekday`.
export const CURVES = {
  residential: {
    weekday: [[4, 0.04], [5, 0.08], [6, 0.28], [7, 0.4], [8, 0.2], [10, 0.1], [16, 0.1], [17, 0.45], [19, 0.7], [21, 0.72], [22, 0.6], [23, 0.38], [24, 0.18], [25, 0.09], [26, 0.04], [28, 0.04]],
    // Friday and Saturday evenings run about an hour later.
    fri: [[4, 0.04], [5, 0.08], [6, 0.28], [7, 0.4], [8, 0.2], [10, 0.1], [16, 0.1], [17, 0.28], [18, 0.45], [20, 0.7], [22, 0.72], [23, 0.6], [24, 0.38], [25, 0.18], [26, 0.09], [27, 0.04], [28, 0.04]],
    sat: [[4, 0.04], [6, 0.05], [8, 0.12], [9, 0.38], [10, 0.4], [12, 0.2], [16, 0.12], [17, 0.28], [18, 0.45], [20, 0.7], [22, 0.72], [23, 0.6], [24, 0.38], [25, 0.18], [26, 0.09], [27, 0.04], [28, 0.04]],
    // Sunday: late wake-up, early-to-bed evening like a weekday.
    sun: [[4, 0.04], [6, 0.05], [8, 0.12], [9, 0.38], [10, 0.4], [12, 0.2], [16, 0.12], [17, 0.45], [19, 0.7], [21, 0.72], [22, 0.6], [23, 0.38], [24, 0.18], [25, 0.09], [26, 0.04], [28, 0.04]],
  },
  office: {
    weekday: [[4, 0.04], [6, 0.04], [7, 0.25], [9, 0.85], [16, 0.85], [17, 0.65], [18, 0.4], [19, 0.22], [20, 0.12], [22, 0.04], [28, 0.04]],
    weekend: [[4, 0.04], [9, 0.06], [17, 0.06], [20, 0.04], [28, 0.04]],
    // Friday empties a little sooner.
    fri: [[4, 0.04], [6, 0.04], [7, 0.25], [9, 0.8], [15, 0.8], [17, 0.5], [18, 0.28], [19, 0.15], [20, 0.08], [22, 0.04], [28, 0.04]],
  },
  retail: {
    weekday: [[4, 0.12], [8, 0.3], [10, 0.8], [21, 0.8], [22, 0.45], [23, 0.15], [28, 0.12]],
    // Bars and restaurants keep Friday and Saturday going.
    fri: [[4, 0.12], [8, 0.3], [10, 0.8], [22, 0.8], [24, 0.6], [25, 0.3], [26, 0.15], [28, 0.12]],
    sat: [[4, 0.12], [8, 0.2], [10, 0.7], [22, 0.8], [24, 0.6], [25, 0.3], [26, 0.15], [28, 0.12]],
    sun: [[4, 0.12], [8, 0.2], [11, 0.65], [20, 0.65], [22, 0.3], [23, 0.15], [28, 0.12]],
  },
  industrial: {
    weekday: [[4, 0.15], [6, 0.35], [8, 0.5], [16, 0.5], [18, 0.3], [22, 0.15], [28, 0.15]],
    weekend: [[4, 0.15], [8, 0.2], [16, 0.2], [20, 0.12], [24, 0.15], [28, 0.15]],
  },
  school: {
    weekday: [[4, 0.03], [7, 0.1], [8, 0.5], [15, 0.5], [17, 0.2], [19, 0.1], [21, 0.04], [28, 0.03]],
    weekend: [[4, 0.03], [28, 0.03]],
  },
  care: {
    weekday: [[4, 0.45], [8, 0.65], [18, 0.65], [22, 0.5], [28, 0.45]],
  },
  hotel: {
    weekday: [[4, 0.28], [7, 0.4], [11, 0.2], [17, 0.35], [21, 0.5], [24, 0.35], [28, 0.28]],
    fri: [[4, 0.28], [7, 0.4], [11, 0.2], [17, 0.4], [21, 0.55], [25, 0.38], [28, 0.28]],
    sat: [[4, 0.28], [7, 0.35], [11, 0.2], [17, 0.4], [21, 0.55], [25, 0.38], [28, 0.28]],
  },
  industrial24: {
    weekday: [[4, 0.5], [28, 0.5]],
  },
};

export const CLASS_KEYS = ["residential", "office", "retail", "industrial", "school", "care", "hotel", "industrial24"];

// Guess of where daylight saving time applies: the Americas and Europe (north,
// about 11 Mar - 28 Oct) and Australia/New Zealand (south, 5 Oct - 5 Apr).
// Everywhere else (Asia, Africa, the tropics) keeps standard time.
export const DST = {
  north: [
    { lon: [-130, -52], from: 70, to: 305 }, // US / Canada: 2nd Sun Mar - 1st Sun Nov
    { lon: [-12, 32], from: 84, to: 298 }, // Europe: last Sun Mar - last Sun Oct
  ],
  south: [{ lon: [138, 180], from: 96, to: 278 }], // AU/NZ: DST is outside this window
  minAbsLat: 23.5,
};

const HOUR = 3600000;
const DAY = 24 * HOUR;

function dayOfYear(ms) {
  const d = new Date(ms);
  return Math.floor((ms - Date.UTC(d.getUTCFullYear(), 0, 1)) / DAY) + 1;
}

function dstHours(ms, lon, lat) {
  if (Math.abs(lat) < DST.minAbsLat) return 0;
  const doy = dayOfYear(ms);
  if (lat > 0) {
    for (const r of DST.north) if (lon >= r.lon[0] && lon <= r.lon[1] && doy >= r.from && doy <= r.to) return 1;
    return 0;
  }
  for (const r of DST.south) if (lon >= r.lon[0] && lon <= r.lon[1] && (doy < r.from || doy > r.to)) return 1;
  return 0;
}

/**
 * Local wall-clock instant as a UTC-based ms value (read it with getUTC* or the
 * helpers here). Method: mean solar time (UTC + lon/15 h, continuous, so there
 * are no seams while panning) plus a one hour DST guess by region and
 * hemisphere. No timezone table is needed; it is off by up to about an hour
 * where a zone is much wider than 15 degrees (Spain, western China).
 */
export function localMs(utcMs, lonDeg, latDeg = 0) {
  return utcMs + (lonDeg / 15 + dstHours(utcMs, lonDeg, latDeg)) * HOUR;
}

/** Day-cycle position for a local ms: { h: 4..28, dow: 0 (Sun)..6, hourOfDay: 0..24 }. */
export function cycleOf(lms) {
  const idx = Math.floor((lms - CYCLE_START * HOUR) / DAY);
  const h = (lms - idx * DAY) / HOUR;
  return { h, dow: (((idx + 4) % 7) + 7) % 7, hourOfDay: h % 24 };
}

const DAY_KEYS = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

function tableFor(curve, dow) {
  const own = curve[DAY_KEYS[dow]];
  if (own) return own;
  return (dow === 0 || dow === 6) && curve.weekend ? curve.weekend : curve.weekday;
}

function sample(table, h) {
  if (h <= table[0][0]) return table[0][1];
  for (let i = 1; i < table.length; i++) {
    const [h1, p1] = table[i];
    if (h <= h1) {
      const [h0, p0] = table[i - 1];
      const t = (h - h0) / (h1 - h0);
      return p0 + (p1 - p0) * t * t * (3 - 2 * t); // eased, so the slope is zero at each table point
    }
  }
  return table[table.length - 1][1];
}

/** Share of windows lit (before darkness and propensity) for a class id at a local ms. */
export function occupancy(cls, lms) {
  const curve = CURVES[CLASS_KEYS[cls]];
  const { h, dow } = cycleOf(lms);
  return sample(tableFor(curve, dow), h);
}

/** Darkness factor from solar elevation in degrees: 0 by day, 1 below DARK.full. */
export function darkness(elevationDeg) {
  const t = Math.min(1, Math.max(0, (DARK.start - elevationDeg) / (DARK.start - DARK.full)));
  return t * t * (3 - 2 * t);
}

/**
 * Fill `out` (length CLASS_COUNT) with P x darkness for each class, the values
 * the window shader compares each window's hash against.
 */
export function occupancyAll(utcMs, lonDeg, latDeg, elevationDeg, out = new Array(CLASS_COUNT)) {
  const lms = localMs(utcMs, lonDeg, latDeg);
  const d = darkness(elevationDeg);
  for (let c = 0; c < CLASS_COUNT; c++) out[c] = occupancy(c, lms) * d;
  return out;
}

// ---- building class (used by build.js when meshing) ----

/** Pack class and a stable per-building random r (0..1) into the aLit vertex attribute. */
export function packLit(cls, r) {
  return cls + 0.02 + 0.96 * Math.min(1, Math.max(0, r));
}

/** Class from a landuse name ("residential", "commercial", "industrial", "institution", "") and height in metres. */
export function classFromContext(landuse, heightM, r) {
  if (landuse === "commercial") return heightM >= 15 ? CLASS.OFFICE : CLASS.RETAIL;
  if (landuse === "industrial") return CLASS.INDUSTRIAL;
  if (landuse === "institution") return CLASS.SCHOOL;
  if (landuse === "residential") return heightM >= 45 && r < 0.2 ? CLASS.OFFICE : CLASS.RESIDENTIAL;
  if (heightM >= 60) return CLASS.OFFICE;
  if (heightM >= 25) return r < 0.5 ? CLASS.OFFICE : CLASS.RESIDENTIAL;
  return CLASS.RESIDENTIAL;
}

const CARE_KINDS = new Set(["hospital", "police", "fire_station"]);
const SCHOOL_KINDS = new Set(["school", "university", "place_of_worship", "library", "museum"]);
const OFFICE_KINDS = new Set(["clinic", "bank", "townhall"]);

/**
 * Class from the POI-matched plot (category/kind from poi-categories.js).
 * Falls back to the landuse/height guess when the plot has no category.
 * `r` is a stable random 0..1 per building.
 */
export function classFromPlot(plot, landuse, heightM, r) {
  const cat = plot.category;
  let c;
  if (cat === "hotel") c = CLASS.HOTEL;
  else if (CARE_KINDS.has(cat)) c = CLASS.CARE;
  else if (SCHOOL_KINDS.has(cat)) c = CLASS.SCHOOL;
  else if (OFFICE_KINDS.has(cat)) c = CLASS.OFFICE;
  else if (cat && plot.kind === "mixed") c = CLASS.RESIDENTIAL; // shop below, flats above
  else if (cat) c = CLASS.RETAIL;
  else if (plot.kind === "civic") c = CLASS.SCHOOL;
  else c = classFromContext(landuse, heightM, r);
  return c === CLASS.INDUSTRIAL && r > 0.88 ? CLASS.INDUSTRIAL24 : c;
}

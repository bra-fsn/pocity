// Weather frame encodings, shared by the client (weather.js) and the bake job.
// MIRROR: services/weather/bake.py holds the same constants. Change both together.
//
// a.png  R cloud cover   0..100 %            -> 0..255
//        G precipitation log scale, 0..50 mm/h -> 0..255
//        B temperature   -50..+50 C          -> 0..255
//        A visibility    log scale, 0..25 km -> 0..255 (fine steps in fog)
// b.png  R wind u (east)  -40..+40 m/s       -> 0..255
//        G wind v (north) -40..+40 m/s       -> 0..255
//        B precipitation type enum (0 none, 1 rain, 2 snow, 3 freezing/ice pellets)
//        A thunder likelihood 0..1           -> 0..255
// Grid: 1440 x 721 (lat 90..-90, 0.25 deg), lon -180..179.75 (no duplicated wrap column).

export const GRID = { w: 1440, h: 721, lon0: -180, lat0: 90, res: 0.25 };

export const PRECIP_REF = 0.1; // mm/h, knee of the log scale
export const PRECIP_MAX = 50; // mm/h -> 255
const LOG_MAX = Math.log1p(PRECIP_MAX / PRECIP_REF);

export const TYPE = { NONE: 0, RAIN: 1, SNOW: 2, FREEZING: 3 };

// thunder = clamp(CAPE / CAPE_FULL) * clamp(precip / THUNDER_PRECIP_FULL)
export const CAPE_FULL = 1500; // J/kg
export const THUNDER_PRECIP_FULL = 1.0; // mm/h

export const decodeCloud = (v) => v / 255; // 0..1
export const decodePrecip = (v) => (v <= 0 ? 0 : PRECIP_REF * Math.expm1((v / 255) * LOG_MAX)); // mm/h
export const decodeTemp = (v) => (v / 255) * 100 - 50; // C
// visibility (m): log scale, so fog (< 1 km) keeps ~10 m steps; a linear 0..20 km
// ramp had 78 m steps and rounded every value under 39 m to exactly 0.
export const VIS_REF = 50; // m, knee of the log scale
export const VIS_MAX = 25000; // m -> 255 (GFS reports up to ~24 km)
const VIS_LOG_MAX = Math.log1p(VIS_MAX / VIS_REF);
export const decodeVis = (v) => VIS_REF * Math.expm1((v / 255) * VIS_LOG_MAX); // m
export const decodeWind = (v) => (v / 255) * 80 - 40; // m/s
export const decodeThunder = (v) => v / 255; // 0..1

export const encodePrecip = (mmh) => (mmh < 0.02 ? 0 : Math.round((Math.log1p(mmh / PRECIP_REF) / LOG_MAX) * 255));

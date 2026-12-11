// Pure helpers for the HUD weather chip: temperature unit default and the
// day or night icon. Kept free of the DOM so node tests can load it.

import { solarElevation } from "../city/sun.js";

export const UNIT_KEY = "terra.tempUnit"; // "C" | "F"

// Countries whose public weather is quoted in Fahrenheit.
const F_COUNTRIES = new Set(["US", "LR", "MM", "BS", "BZ", "KY", "PW"]);

/** Region of a BCP 47 tag ("en-US" -> "US"), or "". */
export function localeRegion(locale) {
  const m = /^[A-Za-z]{2,3}(?:-[A-Za-z]{4})?-([A-Za-z]{2}|\d{3})\b/.exec(locale || "");
  return m ? m[1].toUpperCase() : "";
}

/** "F" or "C": GeoIP country first, then the browser locale region, else Celsius. */
export function defaultUnit(country, locale) {
  const c = String(country || "").trim().toUpperCase() || localeRegion(locale);
  return F_COUNTRIES.has(c) ? "F" : "C";
}

export function readUnit(storage) {
  try {
    const v = storage?.getItem(UNIT_KEY);
    return v === "F" || v === "C" ? v : null;
  } catch {
    return null;
  }
}

export function writeUnit(storage, unit) {
  try {
    storage?.setItem(UNIT_KEY, unit);
  } catch {
    /* storage unavailable */
  }
}

export function formatTemp(tempC, unit) {
  const f = unit === "F";
  return `${Math.round(f ? (tempC * 9) / 5 + 32 : tempC)} °${f ? "F" : "C"}`;
}

// Sun below this (civil twilight begins at 0, dusk glow ends about -6) shows the night icon.
export const NIGHT_ICON_BELOW_DEG = -3;

/** Night variant for sky icons; precipitation and fog icons stay as they are. */
export function chipIcon(kind, elevationDeg) {
  if (!(elevationDeg < NIGHT_ICON_BELOW_DEG)) return kind;
  if (kind === "wx-sun") return "wx-moon";
  if (kind === "wx-partly") return "wx-moon-partly";
  return kind;
}

export function chipIconAt(kind, lat, lon, when) {
  return chipIcon(kind, solarElevation(lat, lon, when));
}

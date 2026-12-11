// HUD local-time text. A city with a tz gets its exact zone; anywhere else the
// time is estimated from the view centre (mean solar time + a DST guess,
// see city/occupancy.js), which can be off by up to about an hour.
import { localMs } from "../city/occupancy.js";

/** { text, approx } for UTC instant `ms`, or null when nothing can be shown. */
export function clockText(ms, { tz, lon, lat, locale } = {}) {
  const opts = { hour: "2-digit", minute: "2-digit" };
  if (tz) {
    try {
      return { text: new Intl.DateTimeFormat(locale, { ...opts, timeZone: tz }).format(ms), approx: false };
    } catch { /* unknown zone: fall through to the estimate */ }
  }
  if (!Number.isFinite(lon) || !Number.isFinite(lat) || !Number.isFinite(ms)) return null;
  const est = localMs(ms, lon, lat);
  return { text: new Intl.DateTimeFormat(locale, { ...opts, timeZone: "UTC" }).format(est), approx: true };
}

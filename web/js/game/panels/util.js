// Shared panel helpers. Money on the wire is centi-coins; the domain
// contract says the client shows whole coins, rounded down.

import { getLang } from "../../i18n.js";

export const CATEGORIES = [
  "groceries", "cafe", "restaurant", "bar", "clothing", "home", "pharmacy",
  "vehicles", "electronics", "leisure", "hobby", "personal_care", "hotel",
];

export const HOBBIES = [
  "sport", "reading", "cinema", "music", "food", "nature", "shopping", "nightlife", "culture",
];

export const PRICE_LEVELS = ["budget", "standard", "premium"];
export const HOUR_SETS = ["day", "evening", "late"];
export const STYLES = ["classic", "pastel", "modern", "brick", "timber", "mediterranean"];
export const MOODS = ["happy", "content", "hungry", "tired", "bored", "grumpy"];

const pendingOpen = new Map();

export function hash32(input) {
  const s = String(input);
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

export function esc(s) {
  return String(s ?? "").replace(/[&<>"']/g, (c) => ({
    "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;",
  }[c]));
}

export function localeTag(lang) {
  const l = lang || getLang();
  if (l === "hu") return "hu-HU";
  return "en-US";
}

/** Whole coins, rounded down, grouped for `locale`. `centi` is centi-coins. */
export function formatCoins(centi, locale) {
  const n = Number(centi);
  if (!Number.isFinite(n)) return "—";
  const coins = Math.floor(n / 100);
  return new Intl.NumberFormat(locale || localeTag(), { maximumFractionDigits: 0 }).format(coins);
}

/** Config values that are already whole coins (fees, passport reward). */
export function formatWhole(n, locale) {
  const x = Number(n);
  if (!Number.isFinite(x)) return "—";
  return new Intl.NumberFormat(locale || localeTag(), { maximumFractionDigits: 0 }).format(Math.floor(x));
}

export function formatPercent(fraction, locale) {
  const x = Number(fraction);
  if (!Number.isFinite(x)) return "—";
  return new Intl.NumberFormat(locale || localeTag(), { style: "percent", maximumFractionDigits: 2 }).format(x);
}

/**
 * Parse a whole-coin amount typed in the current locale.
 * Returns centi-coins, or null when the text isn't a whole number of coins.
 */
export function parseCoins(input, locale) {
  const raw = String(input ?? "").trim();
  if (!raw) return null;
  const sample = new Intl.NumberFormat(locale || localeTag()).formatToParts(1000.1);
  const group = sample.find((p) => p.type === "group")?.value || ",";
  const decimal = sample.find((p) => p.type === "decimal")?.value || ".";
  let t = raw.split(group).join("").replace(/[\s\u00a0\u202f]/g, "");
  if (t.includes(decimal)) {
    const [whole, frac = ""] = t.split(decimal);
    if (frac && /[1-9]/.test(frac)) return null;
    t = whole;
  }
  if (!/^\d+$/.test(t)) return null;
  const coins = Number(t);
  if (!Number.isSafeInteger(coins)) return null;
  return coins * 100;
}

export function formatTime(iso, timeZone, locale) {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  try {
    return new Intl.DateTimeFormat(locale || localeTag(), {
      hour: "2-digit", minute: "2-digit", hourCycle: "h23", timeZone: timeZone || "UTC",
    }).format(d);
  } catch {
    return new Intl.DateTimeFormat(locale || localeTag(), {
      hour: "2-digit", minute: "2-digit", hourCycle: "h23", timeZone: "UTC",
    }).format(d);
  }
}

export function formatWhen(iso, timeZone, locale) {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return String(iso);
  const opt = { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23" };
  try {
    return new Intl.DateTimeFormat(locale || localeTag(), { ...opt, timeZone: timeZone || "UTC" }).format(d);
  } catch {
    return new Intl.DateTimeFormat(locale || localeTag(), { ...opt, timeZone: "UTC" }).format(d);
  }
}

export function formatDay(day, timeZone, locale) {
  if (!day) return "";
  const d = new Date(`${String(day).slice(0, 10)}T12:00:00Z`);
  if (Number.isNaN(d.getTime())) return String(day);
  try {
    return new Intl.DateTimeFormat(locale || localeTag(), {
      weekday: "short", month: "short", day: "numeric", timeZone: timeZone || "UTC",
    }).format(d);
  } catch {
    return String(day);
  }
}

export function formatDuration(seconds) {
  const s = Math.max(0, Math.round(Number(seconds) || 0));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (h > 0) return { h, m };
  return { h: 0, m };
}

export function formatDistance(meters, t) {
  const n = Number(meters);
  if (!Number.isFinite(n)) return "";
  if (n >= 1000) {
    const km = Math.round(n / 100) / 10;
    return t("panel.dist.km", { n: km });
  }
  return t("panel.dist.m", { n: Math.round(n) });
}

export function pubConfig(store) {
  const c = store?.get?.()?.config;
  if (!c || typeof c !== "object") return {};
  if (c.bundle && typeof c.bundle === "object") return c.bundle;
  return c;
}

export function cityOf(store) {
  return store?.get?.()?.city || null;
}

export function isSpectator(store) {
  const s = store?.get?.();
  return !s || s.spectator === true || !s.me;
}

export function localHour(city) {
  if (!city?.local_time) return null;
  const d = new Date(city.local_time);
  if (Number.isNaN(d.getTime())) return null;
  if (city.tz) {
    try {
      const h = new Intl.DateTimeFormat("en-GB", {
        hour: "2-digit", hourCycle: "h23", timeZone: city.tz,
      }).format(d);
      const n = Number(h);
      return Number.isFinite(n) ? n : null;
    } catch { /* fall through */ }
  }
  return d.getHours();
}

export function errorText(err, t) {
  if (!err) return "";
  const params = { ...(err.params || {}) };
  for (const k of ["needed", "amount", "price", "balance", "rent_per_day"]) {
    if (params[k] != null && Number.isFinite(Number(params[k]))) params[k] = formatCoins(params[k]);
  }
  if (err.key) return t(err.key, params);
  return t("panel.err.generic");
}

/** Missing host methods reject with a translated key instead of throwing TypeError. */
export function callApi(api, method, args = []) {
  const fn = api?.[method];
  if (typeof fn !== "function") {
    const err = new Error("panel.err.unavailable");
    err.key = "panel.err.unavailable";
    return Promise.reject(err);
  }
  try {
    return Promise.resolve(fn.apply(api, args));
  } catch (err) {
    return Promise.reject(err);
  }
}

/**
 * openPanel's params are not part of the client contract's mount(el, ctx).
 * Remember them for a moment so the destination panel can read them even
 * when the host drops the argument.
 */
export function openPanel(ctx, id, params) {
  if (params && typeof params === "object") pendingOpen.set(id, { params, at: Date.now() });
  try { ctx?.openPanel?.(id, params); } catch { /* host optional */ }
}

function isParamBag(v) {
  return !!v && typeof v === "object" && !Array.isArray(v) && v.nodeType == null && typeof v.mount !== "function" && typeof v.get !== "function";
}

export function readParams(id, ctx, arg) {
  const row = pendingOpen.get(id);
  if (row) pendingOpen.delete(id);
  const remembered = row && Date.now() - row.at < 2000 ? row.params : {};
  const explicit = [arg, ctx?.params, ctx?.panelParams].find(isParamBag) || {};
  return { ...remembered, ...explicit };
}

export function wordLists(payload) {
  const empty = { adj: {}, noun: {}, category: {} };
  if (!payload || typeof payload !== "object") return empty;
  let w = payload.words || payload;
  if (w.en || w.hu) w = w[getLang()] || w.en || w.hu || empty;
  return {
    adj: w.adj || {},
    noun: w.noun || {},
    category: w.category || {},
  };
}

export function wordLabel(table, id, fallback) {
  if (id == null) return fallback || "";
  if (table && table[id] != null) return String(table[id]);
  const s = String(id);
  return s ? s.charAt(0).toUpperCase() + s.slice(1) : (fallback || "");
}

export function businessTitle(parts, category, lists, t) {
  const adj = wordLabel(lists?.adj, parts?.adj);
  const noun = wordLabel(lists?.noun, parts?.noun);
  const cat = wordLabel(lists?.category, category, t ? t("cat." + category) : category);
  return [adj, noun, cat].filter(Boolean).join(" ");
}

export function allowedCategories(zoning, plot) {
  if (!zoning || typeof zoning !== "object" || Array.isArray(zoning)) return CATEGORIES.slice();
  const keys = Object.keys(zoning);
  if (!keys.length) return CATEGORIES.slice();
  const zoneKey = plot?.zone || plot?.landuse || plot?.zoning;
  if (zoneKey && Array.isArray(zoning[zoneKey])) {
    const list = zoning[zoneKey].filter((c) => CATEGORIES.includes(c));
    return list.length ? list : CATEGORIES.slice();
  }
  const set = [];
  for (const v of Object.values(zoning)) {
    const arr = Array.isArray(v) ? v : (typeof v === "string" ? [v] : []);
    for (const c of arr) if (CATEGORIES.includes(c) && !set.includes(c)) set.push(c);
  }
  return set.length ? set : CATEGORIES.slice();
}

export function plotCanHostBusiness(plot) {
  if (!plot) return false;
  if (plot.kind === "civic" || plot.kind === "residential" || plot.civic_kind) return false;
  if (plot.status === "public" || plot.status === "bankrupt") return false;
  return true;
}

export function staffCap(areaM2, config) {
  const per = Number(config?.businesses?.staff_cap_per_m2 ?? 0.02);
  const area = Number(areaM2);
  if (!Number.isFinite(area) || area <= 0 || !Number.isFinite(per) || per <= 0) return null;
  return Math.max(1, Math.floor(area * per));
}

export function upgradeCost(holding, kind, economy) {
  const value = Number(holding?.value);
  if (!Number.isFinite(value)) return null;
  const up = economy?.upgrade || {};
  if (kind === "condition") {
    const ratio = Number(up.condition_cost_ratio ?? 0.3);
    return Math.round(value * ratio);
  }
  if (kind === "floor") {
    const mult = Number(up.floor_cost_mult ?? 1.2);
    return Math.max(0, Math.round(value * (mult - 1)));
  }
  const styleRatio = Number(up.style_cost_ratio);
  if (kind === "style" && Number.isFinite(styleRatio)) return Math.round(value * styleRatio);
  return null;
}

const FOCUSABLE = 'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])';

export function focusables(root) {
  return [...root.querySelectorAll(FOCUSABLE)].filter((n) => {
    if (n.disabled) return false;
    if (n.getAttribute("aria-hidden") === "true") return false;
    if (n.closest("[hidden]")) return false;
    return true;
  });
}

/** Keep Tab inside the open sheet. Returns an unlisten function. */
export function trapFocus(root) {
  const doc = root?.ownerDocument;
  if (!root || !doc) return () => {};
  function onKey(e) {
    if (e.key !== "Tab") return;
    const nodes = focusables(root);
    if (!nodes.length) {
      e.preventDefault();
      return;
    }
    const first = nodes[0];
    const last = nodes[nodes.length - 1];
    const active = doc.activeElement;
    const inside = active && root.contains(active);
    if (e.shiftKey && (!inside || active === first)) {
      e.preventDefault();
      last.focus?.();
    } else if (!e.shiftKey && (!inside || active === last)) {
      e.preventDefault();
      first.focus?.();
    }
  }
  root.addEventListener("keydown", onKey);
  return () => root.removeEventListener("keydown", onKey);
}

export function focusFirst(root) {
  const n = focusables(root)[0];
  n?.focus?.();
}

export function headerHTML(t, { titleKey, hotkey, titleId }) {
  const key = hotkey ? `<span class="p-key" aria-hidden="true">${esc(hotkey)}</span>` : "";
  return `<div class="p-handle" aria-hidden="true"></div><header class="p-head">${key}<h2 id="${esc(titleId)}">${esc(t(titleKey))}</h2></header>`;
}

export function errorHTML(msg) {
  if (!msg) return "";
  return `<p class="p-error" role="alert">${esc(msg)}</p>`;
}

export function loadingHTML(t) {
  return `<p class="p-loading" role="status"><span class="p-spin p-spin-ink" aria-hidden="true"></span>${esc(t("panel.loading"))}</p>`;
}

export function spinnerLabel(label, busy) {
  if (!busy) return label;
  return `<span class="p-spin" aria-hidden="true"></span><span>${label}</span>`;
}

/**
 * Mount helper. `setup` returns an unmount function.
 * The registry calls `unmount()` with no arguments.
 */
export function lifecycle(setup) {
  let stop = () => {};
  return {
    mount(el, ctx, params) {
      stop();
      const cleanup = setup(el, ctx, params);
      stop = typeof cleanup === "function" ? cleanup : () => {};
      return stop;
    },
    unmount() {
      stop();
      stop = () => {};
    },
  };
}

export function revenueChart(series, label) {
  const rows = (Array.isArray(series) ? series : []).slice(-30);
  const w = 320;
  const h = 112;
  const pad = 6;
  const max = Math.max(1, ...rows.map((r) => Math.max(Number(r.revenue) || 0, Number(r.costs) || 0)));
  const n = Math.max(rows.length, 1);
  const bw = (w - pad * 2) / n;
  const base = h - 14;
  const bars = rows.map((r, i) => {
    const rh = ((Number(r.revenue) || 0) / max) * (base - 6);
    const ch = ((Number(r.costs) || 0) / max) * (base - 6);
    const x = pad + i * bw;
    const rw = Math.max(0.8, bw * 0.38);
    return `<rect x="${x.toFixed(2)}" y="${(base - rh).toFixed(2)}" width="${rw.toFixed(2)}" height="${Math.max(0, rh).toFixed(2)}" rx="1.2" fill="#3bb273"/>`
      + `<rect x="${(x + rw + bw * 0.06).toFixed(2)}" y="${(base - ch).toFixed(2)}" width="${rw.toFixed(2)}" height="${Math.max(0, ch).toFixed(2)}" rx="1.2" fill="#e5534b"/>`;
  }).join("");
  const axis = `<line x1="${pad}" y1="${base}" x2="${w - pad}" y2="${base}" stroke="#d3deea" stroke-width="2"/>`;
  return `<svg class="p-chart" viewBox="0 0 ${w} ${h}" role="img" aria-label="${esc(label)}">${axis}${bars}</svg>`;
}

export function donutSVG(parts, label) {
  const r = 42;
  const c = 2 * Math.PI * r;
  const total = parts.reduce((s, p) => s + Math.max(0, Number(p.value) || 0), 0) || 1;
  let off = 0;
  const arcs = parts.map((p) => {
    const len = (Math.max(0, Number(p.value) || 0) / total) * c;
    const dash = `${len.toFixed(3)} ${(c - len).toFixed(3)}`;
    const el = `<circle cx="60" cy="60" r="${r}" fill="none" stroke="${p.color}" stroke-width="16" stroke-linecap="butt" stroke-dasharray="${dash}" stroke-dashoffset="${(-off).toFixed(3)}" transform="rotate(-90 60 60)"/>`;
    off += len;
    return el;
  }).join("");
  return `<svg class="p-donut" viewBox="0 0 120 120" role="img" aria-label="${esc(label)}"><circle cx="60" cy="60" r="${r}" fill="none" stroke="#e6eef6" stroke-width="16"/>${arcs}</svg>`;
}

export function clamp(n, lo, hi) {
  return Math.max(lo, Math.min(hi, n));
}

export function pct(n) {
  const x = Number(n);
  if (!Number.isFinite(x)) return 0;
  return clamp(x, 0, 100);
}

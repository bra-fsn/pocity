// Locale catalogues live in /locales/<locale>.json (flat key → ICU message).
// English is always loaded and is the fallback. t() is synchronous against
// whatever is already in memory; setLang() resolves once the catalogue arrives
// and dispatches "langchange" so the HUD and panels can redraw.
//
// registerMessages() still accepts { en, hu, … } from a module. Catalogue
// keys win. A module key is kept only when that locale file has no entry,
// so a messages.js written before the string pass still shows its text.

import { labelName } from "./city/label.js";

const LOCALES = Object.freeze([
  Object.freeze({ id: "en", native: "English" }),
  Object.freeze({ id: "hu", native: "Magyar" }),
  Object.freeze({ id: "de", native: "Deutsch" }),
  Object.freeze({ id: "es", native: "Español" }),
  Object.freeze({ id: "fr", native: "Français" }),
  Object.freeze({ id: "pt", native: "Português" }),
  Object.freeze({ id: "ja", native: "日本語" }),
]);

const KNOWN = new Set(LOCALES.map((l) => l.id));
const STORAGE_KEY = "pocity.lang";

/** Centi-coin parameter names. A numeric value is shown as whole coins. */
const CENTI_PARAMS = new Set([
  "needed", "amount", "top_bid", "price", "repair_cost", "fire_sale_price",
  "rent_per_day", "wage_per_hour", "to_escrow", "cost", "balance",
  "down_payment", "payment", "value", "ask",
]);

/** Timestamp parameter names (ISO string, epoch millis, or Date). */
const DATE_PARAMS = new Set([
  "grace_until", "until", "effective_from", "closes_at", "opens_at", "created_at",
]);

const dicts = Object.create(null);
const overlays = Object.create(null);
const inflight = new Map();
const listeners = new Set();

let lang = "en";
let readyResolve = () => {};
const ready = new Promise((resolve) => {
  readyResolve = resolve;
});

function baseTag(input) {
  return String(input || "").trim().toLowerCase().replace(/_/g, "-").split("-")[0];
}

function known(input) {
  const b = baseTag(input);
  return KNOWN.has(b) ? b : null;
}

function intlTag(id) {
  return known(id) || "en";
}

function storageGet() {
  try {
    return typeof localStorage !== "undefined" ? localStorage.getItem(STORAGE_KEY) : null;
  } catch {
    return null;
  }
}

function storageSet(id) {
  try {
    if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_KEY, id);
  } catch {
    /* private mode, or no storage */
  }
}

function pickInitial() {
  const nav = typeof navigator !== "undefined" ? (navigator.language || "") : "";
  return known(storageGet()) || known(nav) || "en";
}

function lookup(locale, key) {
  const dict = dicts[locale];
  if (dict && Object.prototype.hasOwnProperty.call(dict, key) && typeof dict[key] === "string") {
    return dict[key];
  }
  const over = overlays[locale];
  if (over && Object.prototype.hasOwnProperty.call(over, key) && typeof over[key] === "string") {
    return over[key];
  }
  return undefined;
}

function catalogueHas(locale, key) {
  const dict = dicts[locale];
  return !!(dict && Object.prototype.hasOwnProperty.call(dict, key));
}

export function loadLocale(id) {
  const loc = known(id);
  if (!loc) return Promise.reject(new Error("unknown locale"));
  if (dicts[loc]) return Promise.resolve(dicts[loc]);
  const pending = inflight.get(loc);
  if (pending) return pending;
  const job = fetch(`/locales/${loc}.json`, { credentials: "same-origin" })
    .then((res) => {
      if (!res.ok) throw new Error(`locale ${loc} http ${res.status}`);
      return res.json();
    })
    .then((data) => {
      if (!data || typeof data !== "object" || Array.isArray(data)) {
        throw new Error(`locale ${loc} is not an object`);
      }
      const flat = Object.create(null);
      for (const [k, v] of Object.entries(data)) {
        if (typeof v === "string") flat[k] = v;
      }
      dicts[loc] = flat;
      return flat;
    })
    .catch((err) => {
      inflight.delete(loc);
      throw err;
    });
  inflight.set(loc, job);
  return job;
}

function emit() {
  if (typeof document !== "undefined" && document.documentElement) {
    document.documentElement.lang = lang;
  }
  const detail = { lang };
  if (typeof window !== "undefined" && typeof window.dispatchEvent === "function" && typeof window.CustomEvent === "function") {
    window.dispatchEvent(new window.CustomEvent("langchange", { detail }));
  }
  for (const cb of listeners) {
    try {
      cb(lang);
    } catch {
      /* one subscriber must not stop the others */
    }
  }
  applyMarkedDom();
}

/** Subscribe to language changes. Also fires for the window "langchange" event. */
export function onLangChange(cb) {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Resolves when English (and the initial locale, if different) has loaded. */
export function whenReady() {
  return ready;
}

export function getLang() {
  return lang;
}

export function setLang(input, { persist = true } = {}) {
  const loc = known(input);
  if (!loc) return Promise.resolve(lang);
  const jobs = [loadLocale("en")];
  if (loc !== "en") jobs.push(loadLocale(loc));
  return Promise.all(jobs).then(() => {
    lang = loc;
    if (persist) storageSet(loc);
    emit();
    return lang;
  });
}

/**
 * Gap-fill from a module dictionary. Does not overwrite a key that the
 * locale file, or an earlier registration, already has.
 */
export function registerMessages(byLocale) {
  for (const [raw, msgs] of Object.entries(byLocale || {})) {
    if (!msgs || typeof msgs !== "object") continue;
    const loc = known(raw) || String(raw);
    const over = (overlays[loc] ??= Object.create(null));
    for (const [k, v] of Object.entries(msgs)) {
      if (typeof v !== "string") continue;
      if (catalogueHas(loc, k) || Object.prototype.hasOwnProperty.call(over, k)) continue;
      over[k] = v;
    }
  }
}

function wholeCoins(centi) {
  const n = Number(centi);
  if (!Number.isFinite(n)) return null;
  return Math.floor(n / 100);
}

export function formatNumber(value, options = {}, locale = getLang()) {
  const n = Number(value);
  if (!Number.isFinite(n)) return "";
  return new Intl.NumberFormat(intlTag(locale), options).format(n);
}

export function formatDate(value, options = {}, locale = getLang()) {
  const d = value instanceof Date ? value : new Date(value);
  if (Number.isNaN(d.getTime())) return "";
  const opts = options.dateStyle || options.timeStyle || options.year ? options : { dateStyle: "medium", ...options };
  return new Intl.DateTimeFormat(intlTag(locale), opts).format(d);
}

export function formatCurrency(value, currency = "USD", options = {}, locale = getLang()) {
  const n = Number(value);
  if (!Number.isFinite(n)) return "";
  return new Intl.NumberFormat(intlTag(locale), { style: "currency", currency, ...options }).format(n);
}

function isIsoDate(value) {
  return typeof value === "string" && /^\d{4}-\d{2}-\d{2}/.test(value) && !Number.isNaN(new Date(value).getTime());
}

function presentParams(params, locale) {
  if (!params) return {};
  const out = {};
  for (const [k, v] of Object.entries(params)) {
    if (CENTI_PARAMS.has(k) && typeof v === "number" && Number.isFinite(v)) {
      out[k] = formatCoins(v, locale);
    } else if (DATE_PARAMS.has(k) && (v instanceof Date || typeof v === "number" || isIsoDate(v))) {
      out[k] = formatDate(v, { dateStyle: "medium", timeStyle: "short" }, locale);
    } else {
      out[k] = v;
    }
  }
  return out;
}

/** Whole coins, rounded down, with the local word for "coin". `centi` is centi-coins. */
export function formatCoins(centi, locale = getLang()) {
  const coins = wholeCoins(centi);
  if (coins === null) return "";
  const formatted = formatNumber(coins, { maximumFractionDigits: 0 }, locale);
  return t("money.coins", { n: coins, formatted }, locale);
}

export function t(key, params, locale) {
  const loc = (locale && known(locale)) || getLang();
  const s = lookup(loc, key) ?? lookup("en", key) ?? String(key);
  if (!s.includes("{")) return s;
  return formatMessage(s, presentParams(params, loc), loc);
}

function matchBrace(s, openIdx) {
  let depth = 0;
  for (let i = openIdx; i < s.length; i++) {
    const c = s[i];
    if (c === "'") {
      if (s[i + 1] === "'") {
        i += 1;
        continue;
      }
      if (s[i + 1] === "{") {
        const end = s.indexOf("'", i + 1);
        if (end >= 0) {
          i = end;
          continue;
        }
      }
    }
    if (c === "{") depth += 1;
    else if (c === "}") {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function splitTop(s, sep) {
  const parts = [];
  let start = 0;
  let depth = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c === "'") {
      if (s[i + 1] === "'") {
        i += 1;
        continue;
      }
      if (s[i + 1] === "{") {
        const end = s.indexOf("'", i + 1);
        if (end >= 0) {
          i = end;
          continue;
        }
      }
    }
    if (c === "{") depth += 1;
    else if (c === "}") depth = Math.max(0, depth - 1);
    else if (c === sep && depth === 0) {
      parts.push(s.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(s.slice(start));
  return parts;
}

function parseCases(s) {
  const cases = [];
  let i = 0;
  while (i < s.length) {
    while (i < s.length && /\s/.test(s[i])) i += 1;
    if (i >= s.length) break;
    let j = i;
    while (j < s.length && s[j] !== "{" && !/\s/.test(s[j])) j += 1;
    const selector = s.slice(i, j).trim();
    while (j < s.length && /\s/.test(s[j])) j += 1;
    if (s[j] !== "{") break;
    const end = matchBrace(s, j);
    if (end < 0) break;
    cases.push([selector, s.slice(j + 1, end)]);
    i = end + 1;
  }
  return cases;
}

function expandHash(body, formatted) {
  let out = "";
  let depth = 0;
  for (let i = 0; i < body.length; i++) {
    const c = body[i];
    if (c === "{") depth += 1;
    else if (c === "}") depth = Math.max(0, depth - 1);
    else if (c === "#" && depth === 0) {
      out += formatted;
      continue;
    }
    out += c;
  }
  return out;
}

function render(message, params, locale) {
  let out = "";
  for (let i = 0; i < message.length; i++) {
    const c = message[i];
    if (c === "'") {
      if (message[i + 1] === "'") {
        out += "'";
        i += 1;
        continue;
      }
      if (message[i + 1] === "{") {
        const end = message.indexOf("'", i + 1);
        if (end >= 0) {
          out += message.slice(i + 1, end);
          i = end;
          continue;
        }
      }
      out += "'";
      continue;
    }
    if (c !== "{") {
      out += c;
      continue;
    }
    const end = matchBrace(message, i);
    if (end < 0) {
      out += c;
      continue;
    }
    out += evalArg(message.slice(i + 1, end), params, locale);
    i = end;
  }
  return out;
}

function evalArg(inner, params, locale) {
  const parts = splitTop(inner, ",");
  if (parts.length === 1) {
    const name = parts[0].trim();
    if (!Object.prototype.hasOwnProperty.call(params, name) || params[name] === undefined) {
      return `{${name}}`;
    }
    return String(params[name]);
  }
  const name = parts[0].trim();
  const type = parts[1].trim();
  const rest = parts.slice(2).join(",").trim();
  const value = params[name];
  if (type === "plural") return evalPlural(value, rest, params, locale, inner);
  if (type === "select") return evalSelect(value, rest, params, locale, inner);
  if (type === "number") return evalNumber(value, rest, locale, inner);
  if (type === "date" || type === "time") return evalDate(value, type, rest, locale, inner);
  if (type === "currency") return evalCurrency(value, rest, locale, inner);
  return `{${inner}}`;
}

function evalPlural(value, rest, params, locale, inner) {
  const num = Number(value);
  if (!Number.isFinite(num)) return `{${inner}}`;
  const cases = parseCases(rest);
  let body = "";
  const exact = cases.find(([sel]) => sel.startsWith("=") && Number(sel.slice(1)) === num);
  if (exact) body = exact[1];
  else {
    let cat = "other";
    try {
      cat = new Intl.PluralRules(intlTag(locale)).select(num);
    } catch {
      cat = "other";
    }
    const hit = cases.find(([sel]) => sel === cat) || cases.find(([sel]) => sel === "other");
    body = hit ? hit[1] : "";
  }
  const formatted = formatNumber(num, { maximumFractionDigits: 0 }, locale);
  return render(expandHash(body, formatted), params, locale);
}

function evalSelect(value, rest, params, locale, inner) {
  if (value === undefined) return `{${inner}}`;
  const sel = String(value);
  const cases = parseCases(rest);
  const hit = cases.find(([k]) => k === sel) || cases.find(([k]) => k === "other");
  if (!hit) return "";
  return render(hit[1], params, locale);
}

function evalNumber(value, style, locale, inner) {
  const n = Number(value);
  if (!Number.isFinite(n)) return `{${inner}}`;
  if (style === "integer") return formatNumber(n, { maximumFractionDigits: 0 }, locale);
  if (style === "percent") return formatNumber(n, { style: "percent" }, locale);
  return formatNumber(n, {}, locale);
}

function evalDate(value, type, style, locale, inner) {
  if (value === undefined) return `{${inner}}`;
  const named = style === "short" || style === "medium" || style === "long" || style === "full" ? style : "medium";
  const options = type === "time" ? { timeStyle: named } : { dateStyle: named };
  const formatted = formatDate(value, options, locale);
  return formatted || `{${inner}}`;
}

function evalCurrency(value, currency, locale, inner) {
  const n = Number(value);
  const code = (currency || "USD").trim() || "USD";
  if (!Number.isFinite(n)) return `{${inner}}`;
  try {
    return formatCurrency(n, code, {}, locale);
  } catch {
    return `{${inner}}`;
  }
}

/** ICU message: placeholders, plural, select, number, date, time, currency. */
export function formatMessage(message, params = {}, locale = getLang()) {
  if (typeof message !== "string") return "";
  return render(message, params, locale);
}

function hasText(value) {
  return value != null && String(value).trim() !== "";
}

/** Street, place and POI label: name:<lang>, then name_int, then name:latin, then name. */
export function mapLabel(props, locale = getLang()) {
  return labelName(props, known(locale) || getLang());
}

function applyMarkedDom() {
  if (typeof document === "undefined" || typeof document.querySelectorAll !== "function") return;
  for (const el of document.querySelectorAll("[data-i18n]")) {
    const key = el.getAttribute("data-i18n");
    if (key) el.textContent = t(key);
  }
  for (const el of document.querySelectorAll("[data-i18n-attr]")) {
    const spec = el.getAttribute("data-i18n-attr") || "";
    for (const pair of spec.split(",")) {
      const idx = pair.indexOf(":");
      if (idx < 1) continue;
      const attr = pair.slice(0, idx).trim();
      const key = pair.slice(idx + 1).trim();
      if (attr && key) el.setAttribute(attr, t(key));
    }
  }
}

export function bindLanguageSelect(select) {
  if (!select || typeof document === "undefined") return () => {};
  let syncing = false;
  const renderOptions = () => {
    syncing = true;
    select.replaceChildren();
    for (const { id, native } of LOCALES) {
      const opt = document.createElement("option");
      opt.value = id;
      opt.textContent = native;
      opt.selected = id === lang;
      select.append(opt);
    }
    select.value = lang;
    syncing = false;
  };
  const onChange = () => {
    if (syncing) return;
    void setLang(select.value);
  };
  renderOptions();
  select.addEventListener("change", onChange);
  const off = onLangChange(renderOptions);
  return () => {
    select.removeEventListener("change", onChange);
    off();
  };
}

function autobindLanguageSelect() {
  if (typeof document === "undefined" || typeof document.querySelector !== "function") return;
  const select = document.querySelector("#lang");
  if (!select || select.dataset.i18nBound === "1") return;
  select.dataset.i18nBound = "1";
  bindLanguageSelect(select);
}

function boot() {
  lang = pickInitial();
  if (typeof document !== "undefined" && document.documentElement) {
    document.documentElement.lang = lang;
  }
  if (typeof fetch !== "function") {
    readyResolve(lang);
    return;
  }
  const want = lang;
  const jobs = [loadLocale("en")];
  if (want !== "en") jobs.push(loadLocale(want).catch(() => null));
  Promise.all(jobs)
    .then(() => {
      if (want !== "en" && !dicts[want]) lang = "en";
      emit();
      autobindLanguageSelect();
      readyResolve(lang);
    })
    .catch(() => {
      lang = "en";
      readyResolve(lang);
    });
}

if (typeof document !== "undefined" && typeof document.addEventListener === "function") {
  document.addEventListener("DOMContentLoaded", autobindLanguageSelect);
}

boot();

export { LOCALES };

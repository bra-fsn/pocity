// Observable session state. main.js (T20) writes `view`; panels-registry writes `openPanels`.
import { api, ApiError } from "../net/api.js";
import { getLang } from "../i18n.js";

/** Used when the map has not published a view yet (before T20). Budapest centre. */
export const FALLBACK_CENTER = [19.040236, 47.497912];

const state = {
  me: null,
  spectator: true,
  config: null,
  city: null,
  selectedPlot: null,
  view: null,
  openPanels: new Set(),
};

const subs = new Set();
let configOnce = null;

function snapshot() {
  return {
    ...state,
    openPanels: new Set(state.openPanels),
    view: state.view
      ? { ...state.view, bbox: state.view.bbox?.slice(), center: state.view.center?.slice() }
      : null,
  };
}

function emit(prev) {
  for (const cb of [...subs]) {
    try { cb(state, prev); } catch { /* listener */ }
  }
}

export function localeTag() {
  return getLang() === "hu" ? "hu-HU" : "en-GB";
}

/** Centi-coins → locale coins. 1 coin = 100. */
export function formatCoins(centi) {
  const n = Number(centi);
  if (!Number.isFinite(n)) return "—";
  return new Intl.NumberFormat(localeTag(), {
    minimumFractionDigits: 0,
    maximumFractionDigits: 2,
  }).format(n / 100);
}

/** User-typed coins (locale decimal) → centi-coins, or null. */
export function coinsInputToCenti(raw) {
  let s = String(raw ?? "").trim().replace(/\s/g, "");
  if (!s) return null;
  const commas = (s.match(/,/g) || []).length;
  const dots = (s.match(/\./g) || []).length;
  if (commas && dots) {
    s = s.lastIndexOf(",") > s.lastIndexOf(".")
      ? s.replace(/\./g, "").replace(",", ".")
      : s.replace(/,/g, "");
  } else if (commas > 1) s = s.replace(/,/g, "");
  else if (dots > 1) s = s.replace(/\./g, "");
  else if (commas === 1) {
    const frac = s.split(",")[1] || "";
    s = frac.length === 3 ? s.replace(",", "") : s.replace(",", ".");
  }
  s = s.replace(/[^\d.]/g, "");
  const n = Number(s);
  if (!Number.isFinite(n) || n < 0) return null;
  return Math.round(n * 100);
}

/**
 * Wage hints are documented only as a number. Integers ≥ 100 are treated as
 * centi-coins; smaller values are treated as coins.
 */
export function formatWageHint(hint) {
  if (hint == null || hint === "") return "";
  const n = Number(hint);
  if (!Number.isFinite(n)) return String(hint);
  const centi = Number.isInteger(n) && Math.abs(n) >= 100 ? n : Math.round(n * 100);
  return formatCoins(centi);
}

export function esc(s) {
  return String(s ?? "").replace(/[&<>"']/g, (c) => ({
    "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;",
  }[c]));
}

export const store = {
  get() {
    return state;
  },
  set(patch) {
    const prev = snapshot();
    for (const [k, v] of Object.entries(patch || {})) {
      if (k === "openPanels") state.openPanels = new Set(v || []);
      else state[k] = v;
    }
    emit(prev);
  },
  subscribe(cb) {
    subs.add(cb);
    return () => subs.delete(cb);
  },
  async refreshMe() {
    try {
      const me = await api.me();
      store.set({ me, spectator: false });
      return me;
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) {
        store.set({ me: null, spectator: true });
        return null;
      }
      throw e;
    }
  },
};

/** Loads /config/public a single time. Failures leave config null. */
export function loadConfig() {
  if (!configOnce) {
    configOnce = (async () => {
      try {
        const config = await api.configPublic();
        store.set({ config });
        return config;
      } catch {
        store.set({ config: null });
        configOnce = null; // do not cache the failure: the HUD retries after an outage
        return null;
      }
    })();
  }
  return configOnce;
}

/** Test helper. Not part of the session contract. */
export function resetStoreForTests() {
  configOnce = null;
  state.me = null;
  state.spectator = true;
  state.config = null;
  state.city = null;
  state.selectedPlot = null;
  state.view = null;
  state.openPanels = new Set();
  subs.clear();
}

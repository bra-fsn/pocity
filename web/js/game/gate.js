// Landing gate (T26): a dimmed, slowly orbiting map with the motto and two
// choices. The skip rules are a pure function so node can test them; the
// DOM part is created only when the rules say so.
//
// This file keeps its top level free of imports so `node --test` can load it.
// i18n and the language picker are loaded when the gate is built.

const STORAGE_KEY = "terra.gate";
export const ME_WAIT_MS = 1500; // show nothing until /me answered, at most this long
const FADE_MS = 300;
const ORBIT_SECONDS = 240; // one turn in about 4 minutes
export const DEFAULT_BUSINESS_URL = "/business/";

function paramsOf(url) {
  try {
    return new URL(String(url || ""), "http://localhost").searchParams;
  } catch {
    return new URLSearchParams();
  }
}

function hashOf(url) {
  try {
    return new URL(String(url || ""), "http://localhost").hash;
  } catch {
    return "";
  }
}

/** True for ?plot=, ?city=, ?admin_pick=1, ?gate=0 and a #@lon,lat,z hash. */
export function isDeepLink(url) {
  const p = paramsOf(url);
  if (p.get("gate") === "0") return true;
  if (p.get("admin_pick") === "1") return true;
  if (p.get("plot")) return true;
  if (p.get("city")) return true;
  return /^#@-?\d/.test(hashOf(url));
}

/**
 * Whether the landing gate should be shown.
 * `me` is the account (null/undefined when signed out or not known yet),
 * `stored` is the value of localStorage `terra.gate`, `url` the page URL.
 * `?gate=1` forces the gate for testing and marketing links.
 */
export function shouldShowGate({ me, stored, url } = {}) {
  if (paramsOf(url).get("gate") === "1") return true;
  if (me) return false;
  if (stored === "player") return false;
  if (isDeepLink(url)) return false;
  return true;
}

export function readStored() {
  try {
    return localStorage.getItem(STORAGE_KEY);
  } catch {
    return null;
  }
}

function storePlayer() {
  try {
    localStorage.setItem(STORAGE_KEY, "player");
  } catch { /* private mode: the gate shows again next time */ }
}

export function reducedMotion() {
  try {
    return !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  } catch {
    return false;
  }
}

function isMobile() {
  try {
    return !!window.matchMedia?.("(max-width: 640px)").matches;
  } catch {
    return false;
  }
}

/** Camera azimuth speed in rad/s while the gate is up. Zero when motion is reduced. */
export function orbitRate() {
  if (reducedMotion()) return 0;
  const full = (Math.PI * 2) / ORBIT_SECONDS;
  return isMobile() ? full / 2 : full;
}

/** Only same-origin paths and https URLs are accepted from config. */
export function safeBusinessUrl(value) {
  const v = typeof value === "string" ? value.trim() : "";
  if (/^\/(?!\/)/.test(v)) return v;
  try {
    const u = new URL(v);
    if (u.protocol === "https:") return u.href;
  } catch { /* fall through */ }
  return DEFAULT_BUSINESS_URL;
}

/** The business page link, carrying the visitor's current language. */
export function businessHref(value, lang) {
  const base = safeBusinessUrl(value);
  if (!lang) return base;
  try {
    const u = new URL(base, "https://placeholder.invalid");
    u.searchParams.set("lang", lang);
    return /^https:/.test(base) ? u.href : u.pathname + u.search + u.hash;
  } catch {
    return base;
  }
}

const FOCUSABLE = "a[href], button:not([disabled]), select:not([disabled])";

/**
 * Builds and shows the gate.
 *  hooks.orbit(rate)  rad/s for the camera, 0 to stop
 *  hooks.openAuth()   opens the sign-in modal
 *  hooks.onClose()    the gate is gone, the game takes over
 * Returns { close, setCity, setCounts, setBusinessUrl, el }.
 */
export async function createGate({ root = document.body, hooks = {}, inertEls = [] } = {}) {
  const { t, bindLanguageSelect, onLangChange, getLang } = await import("../i18n.js");

  const el = document.createElement("div");
  el.id = "gate";
  el.className = "gate";
  el.setAttribute("role", "dialog");
  el.setAttribute("aria-modal", "true");
  el.setAttribute("aria-labelledby", "gate-title");
  el.setAttribute("aria-describedby", "gate-motto");
  el.innerHTML = `
    <div class="gate-lang"><label><span class="sr-only" data-g="langlabel"></span><select id="gate-lang" data-g="lang"></select></label></div>
    <div class="gate-card">
      <h1 class="gate-title" id="gate-title" data-g="title"></h1>
      <p class="gate-motto" id="gate-motto" data-g="motto"></p>
      <p class="gate-live" data-g="live"></p>
      <p class="gate-counts" data-g="counts" hidden></p>
      <div class="gate-actions">
        <button type="button" class="btn gate-btn gate-player" data-g="player"></button>
        <a class="btn gate-btn gate-business" data-g="business" href="${DEFAULT_BUSINESS_URL}"></a>
      </div>
      <p class="gate-signin"><span data-g="have"></span> <a href="#" data-g="signin"></a></p>
    </div>`;
  const q = (k) => el.querySelector(`[data-g="${k}"]`);

  const state = { city: "", counts: null, closed: false, businessUrl: DEFAULT_BUSINESS_URL };

  function paint() {
    q("langlabel").textContent = t("gate.language");
    q("title").textContent = t("gate.title");
    q("motto").textContent = t("gate.motto");
    q("live").textContent = state.city ? t("gate.live", { city: state.city }) : t("gate.liveGeneric");
    const counts = q("counts");
    if (state.counts) {
      counts.hidden = false;
      counts.textContent = t("gate.counts", state.counts);
    } else {
      counts.hidden = true;
    }
    q("player").textContent = t("gate.player");
    q("business").textContent = t("gate.business");
    q("business").href = businessHref(state.businessUrl, getLang());
    q("have").textContent = t("gate.haveAccount");
    q("signin").textContent = t("gate.signIn");
    el.setAttribute("aria-label", t("gate.aria"));
  }
  paint();
  const offLang = onLangChange(paint);
  const unbindSelect = bindLanguageSelect(q("lang"));

  const wasInert = inertEls.map((n) => !!n?.inert);
  for (const n of inertEls) if (n) n.inert = true;
  root.append(el);
  document.body.classList.add("gated");
  hooks.orbit?.(orbitRate());
  requestAnimationFrame(() => el.classList.add("on"));
  q("player").focus({ preventScroll: true });

  function close({ remember = false } = {}) {
    if (state.closed) return;
    state.closed = true;
    if (remember) storePlayer();
    hooks.orbit?.(0);
    inertEls.forEach((n, i) => { if (n) n.inert = wasInert[i]; });
    document.body.classList.remove("gated");
    // Focus would otherwise be lost with the removed gate: land on the first visible HUD control.
    const hud = inertEls[1];
    const next = [...(hud?.querySelectorAll?.("#search-q, button, select, a[href]") || [])].find((n) => n.offsetParent !== null && !n.disabled);
    (next || inertEls[0])?.focus?.({ preventScroll: true });
    el.classList.remove("on");
    el.classList.add("out");
    document.removeEventListener("keydown", onKey, true);
    offLang();
    const finish = () => {
      unbindSelect();
      el.remove();
      hooks.onClose?.();
    };
    if (reducedMotion()) finish();
    else setTimeout(finish, FADE_MS);
  }

  function onKey(e) {
    if (state.closed) return;
    if (e.key === "Escape") {
      e.preventDefault();
      close({ remember: true });
      return;
    }
    if (e.key === "Enter") {
      const tag = e.target instanceof Element ? e.target.closest("a, button, select") : null;
      if (tag && tag !== q("player")) return; // let links and buttons do their own thing
      e.preventDefault();
      close({ remember: true });
      return;
    }
    if (e.key === "Tab") {
      const items = [...el.querySelectorAll(FOCUSABLE)].filter((n) => n.offsetParent !== null);
      if (!items.length) return;
      const first = items[0];
      const last = items[items.length - 1];
      if (!el.contains(document.activeElement)) {
        e.preventDefault();
        first.focus();
      } else if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    }
  }
  document.addEventListener("keydown", onKey, true);

  q("player").addEventListener("click", () => close({ remember: true }));
  q("signin").addEventListener("click", (e) => {
    e.preventDefault();
    close();
    hooks.openAuth?.();
  });

  return {
    el,
    close,
    get closed() { return state.closed; },
    setCity(name) {
      state.city = String(name || "");
      paint();
    },
    setCounts(counts) {
      state.counts = counts;
      paint();
    },
    setBusinessUrl(url) {
      state.businessUrl = safeBusinessUrl(url);
      q("business").href = businessHref(state.businessUrl, getLang());
    },
  };
}

/** Sums the public snapshot index. Null when it is missing or malformed. */
export function countsFromIndex(index) {
  const cities = Array.isArray(index?.cities) ? index.cities : null;
  if (!cities || !cities.length) return null;
  let members = 0;
  for (const c of cities) members += Number(c?.members) || 0;
  return { cities: cities.length, members };
}

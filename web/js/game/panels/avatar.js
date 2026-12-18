// Avatar sheet: portrait, needs, routine, hobbies, budget, travel, training.

import "./messages.js";
import { t as fallbackT } from "../../i18n.js";
import { icon } from "../icons.js";
import { anchorOf, gameNowMs, realMsUntil, travelProgress } from "../../layers/logic.js";
import { requestMapPick } from "../mappick.js";
import { renderFace } from "./face.js";
import { panelIcon } from "./icons.js";
import {
  HOBBIES, callApi, cityOf, errorHTML, errorText, esc, focusFirst, formatCoins,
  formatDistance, formatDuration, formatTime, formatWhole, headerHTML, lifecycle, loadingHTML,
  pubConfig, readParams, spinnerLabel, trapFocus,
} from "./util.js";

// Travel destinations need no typing: the player picks a spot on the map
// (js/game/mappick.js), or taps a nearby active city from the public snapshot
// index (storage.md, /world/snap/index.json) or one of their own places.
const QUICK_MAX = 8;

function kmBetween(lon1, lat1, lon2, lat2) {
  const dlon = (lon2 - lon1) * Math.cos(((lat1 + lat2) / 2) * Math.PI / 180);
  return Math.hypot(dlon, lat2 - lat1) * 111.32;
}


const ACT = new Set(["work", "nudge", "sleep", "breakfast", "lunch", "dinner", "hobby", "shopping", "idle"]);

export function activityLine(avatar, t, tz) {
  if (!avatar) return "";
  if (avatar.travel) {
    const city = avatar.travel.city_name || avatar.travel.to_name || avatar.travel.destination
      || avatar.travel.to_city || "";
    const mode = t("panel.mode." + (avatar.travel.mode || "train"));
    const time = formatTime(avatar.travel.arrive || avatar.travel.until, tz);
    return t("panel.avatar.activity.travel", { city, mode, time });
  }
  if (avatar.training) {
    const place = t("panel.job." + (avatar.training.profession || "barista"));
    const time = formatTime(avatar.training.until, tz);
    return t("panel.avatar.activity.training", { place, time });
  }
  const a = avatar.activity;
  if (!a || !a.kind) return t("panel.avatar.activity.idle");
  const kind = ACT.has(a.kind) ? a.kind : "idle";
  const place = a.place_name || a.name || avatar.workplace?.name || "";
  const time = formatTime(a.until, tz);
  return t("panel.avatar.activity." + kind, { place, time });
}

function seniorityView(avatar, config) {
  const table = config?.professions?.seniority || {
    junior: { hours: 0 }, regular: { hours: 160 }, senior: { hours: 800 },
  };
  const order = ["junior", "regular", "senior"];
  const cur = order.includes(avatar?.seniority) ? avatar.seniority : "junior";
  const idx = order.indexOf(cur);
  const next = order[idx + 1] || null;
  const hours = Math.max(0, Math.round(Number(avatar?.hours_worked) || 0));
  const goal = next ? Number(table[next]?.hours ?? 0) : Number(table.senior?.hours ?? hours);
  const prev = Number(table[cur]?.hours ?? 0);
  const pct = !next || goal <= prev ? 100 : Math.max(0, Math.min(100, ((hours - prev) / (goal - prev)) * 100));
  return { cur, next, hours, goal, pct };
}

function budgetMaxCoins(avatar, config, hint) {
  const share = Number(config?.bond?.budget?.max_share_of_wage ?? 0.5);
  const current = Math.floor((Number(avatar?.daily_budget) || 0) / 100);
  let hourlyCoins = 0;
  const h = Number(hint);
  if (Number.isFinite(h) && h > 0) hourlyCoins = h >= 500 ? Math.floor(h / 100) : h;
  const cap = hourlyCoins > 0 ? Math.round(hourlyCoins * 8 * share) : 0;
  return Math.max(cap, current, current > 0 ? current : 100, 50);
}

function playerJob(avatar) {
  const w = avatar?.workplace;
  if (!w) return false;
  if (w.business_id) return true;
  if (w.npc === false) return true;
  return false;
}

function setup(el, ctx) {
  readParams("avatar", ctx);
  const tr = (k, p) => (ctx.t || fallbackT)(k, p);
  el.classList.add("p-root");
  el.dataset.panel = "avatar";
  el.setAttribute("role", "region");
  el.setAttribute("aria-labelledby", "p-avatar-title");
  const state = {
    view: "main",
    avatar: ctx.store?.get?.()?.me?.avatar || null,
    loading: true,
    error: "",
    busy: null,
    professions: [],
    quotes: [],
    dest: null,
    mode: null,
    picking: false,
    quick: null,
    trainId: null,
    notice: "",
  };
  const release = trapFocus(el);
  let dead = false;
  let timer = 0;
  let focused = false;

  function tz() {
    return cityOf(ctx.store)?.tz || "UTC";
  }
  function seed() {
    return ctx.store?.get?.()?.me?.account?.account_id || state.avatar?.account_id || "avatar";
  }
  // The server settles a trip at its own arrive time, so ask once it has passed.
  let arrivalTimer = 0;
  let arrivalFor = "";
  function armArrival() {
    const arrive = state.avatar?.travel?.arrive || "";
    if (arrive === arrivalFor) return;
    arrivalFor = arrive;
    clearTimeout(arrivalTimer);
    const ms = Date.parse(arrive);
    if (!Number.isFinite(ms)) return;
    arrivalTimer = setTimeout(async () => {
      arrivalFor = "";
      if (dead || state.busy) return;
      await load(false);
      // Clock skew: the trip may not be done yet; armArrival then waits again.
    }, Math.max(1500, realMsUntil(anchorOf(state.avatar), ms, Date.now()) + 600));
  }
  function render() {
    if (dead) return;
    armArrival();
    el.innerHTML = state.view === "travel" ? travelHTML() : state.view === "training" ? trainHTML() : mainHTML();
    if (!focused) {
      focusFirst(el);
      focused = true;
    }
  }
  function mainHTML() {
    if (state.loading && !state.avatar) {
      return headerHTML(tr, { titleKey: "panel.avatar.title", hotkey: "4", titleId: "p-avatar-title" }) + loadingHTML(tr);
    }
    const a = state.avatar;
    if (!a) {
      return headerHTML(tr, { titleKey: "panel.avatar.title", hotkey: "4", titleId: "p-avatar-title" })
        + errorHTML(state.error) + `<button type="button" class="p-btn" data-act="reload">${esc(tr("panel.retry"))}</button>`;
    }
    const cfg = pubConfig(ctx.store);
    const mood = ["happy", "content", "hungry", "tired", "bored", "grumpy"].includes(a.mood) ? a.mood : "content";
    const sen = seniorityView(a, cfg);
    const maxH = Number(cfg?.bond?.max_hobbies ?? 3);
    const hobbies = Array.isArray(a.hobbies) ? a.hobbies : [];
    const coins = state.budgetDrag != null ? state.budgetDrag : Math.floor((Number(a.daily_budget) || 0) / 100);
    const maxCoins = budgetMaxCoins(a, cfg, state.wageHint);
    const job = a.profession ? tr("panel.job." + a.profession) : tr("panel.avatar.noProfession");
    const needs = ["food", "rest", "fun"].map((id) => {
      const v = Math.round(Math.max(0, Math.min(100, Number(a.needs?.[id]) || 0)));
      return `<div class="p-need"><span>${esc(tr("panel.need." + id))}</span>
        <span class="p-bar${v < 25 ? " low" : ""}" data-need="${id}"><i style="width:${v}%"></i></span><b>${v}</b></div>`;
    }).join("");
    const hobbyBtns = HOBBIES.map((id) => {
      const on = hobbies.includes(id);
      const busy = state.busy === "hobby:" + id;
      return `<button type="button" class="p-chip${on ? " on" : ""}" data-act="hobby" data-id="${id}" aria-pressed="${on ? "true" : "false"}"${busy ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.hobby." + id)), busy)}</button>`;
    }).join("");
    const quit = playerJob(a)
      ? `<button type="button" class="p-btn p-btn-quiet" data-act="quit"${state.busy === "quit" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.avatar.quit")), state.busy === "quit")}</button>`
      : "";
    return `
      ${headerHTML(tr, { titleKey: "panel.avatar.title", hotkey: "4", titleId: "p-avatar-title" })}
      <article class="p-card p-portrait-card">
        <div class="p-portrait" role="img" aria-label="${esc(tr("panel.mood." + mood))}">${renderFace(seed(), mood)}</div>
        <p class="p-mood">${esc(tr("panel.mood." + mood))}</p>
        <div class="p-needs">${needs}</div>
        <p class="p-activity">${esc(activityLine(a, tr, tz()))}</p>
      </article>
      <article class="p-card">
        <p class="p-kicker">${esc(job)}</p>
        <p class="p-title-sm">${esc(tr("panel.seniority." + sen.cur))}${a.workplace?.name ? ` · ${esc(a.workplace.name)}` : ""}</p>
        <div class="p-bar p-sen" aria-hidden="true"><i style="width:${sen.pct.toFixed(0)}%"></i></div>
        <p class="p-meta">${esc(sen.next ? tr("panel.seniority.progress", { hours: sen.hours, goal: sen.goal }) : tr("panel.seniority.max"))}</p>
        ${quit}
      </article>
      <article class="p-card">
        <h3>${esc(tr("panel.avatar.hobbies"))}</h3>
        <p class="p-meta">${esc(tr("panel.avatar.hobbiesHint", { n: maxH }))}</p>
        <div class="p-chips">${hobbyBtns}</div>
      </article>
      <article class="p-card">
        <h3>${esc(tr("panel.avatar.budget"))}</h3>
        <p class="p-profit" data-budget-out>${esc(tr("panel.coins", { n: formatWhole(coins) }))}</p>
        <input class="p-slider" type="range" min="0" max="${maxCoins}" step="1" value="${coins}" data-field="budget" aria-label="${esc(tr("panel.avatar.budget"))}"${state.busy === "budget" ? " disabled" : ""} />
      </article>
      ${errorHTML(state.error)}
      ${state.notice ? `<p class="p-note" role="status">${esc(state.notice)}</p>` : ""}
      <div class="p-actions">
        <button type="button" class="p-btn" data-act="find">${icon("map", 18)}${esc(tr("panel.avatar.findMe"))}</button>
        <button type="button" class="p-btn" data-act="go-travel">${esc(tr(a.travel ? "panel.avatar.travelChange" : "panel.avatar.travel"))}</button>
        <button type="button" class="p-btn" data-act="go-train">${esc(tr("panel.avatar.training"))}</button>
      </div>`;
  }
  function travelHTML() {
    const quickBtn = (q, i) =>
      `<button type="button" class="p-choice${state.dest?.id === q.id ? " on" : ""}" data-act="quick" data-i="${i}" aria-pressed="${state.dest?.id === q.id}"${state.busy ? " disabled" : ""}>
        <span class="p-choice-name">${esc(q.name)}</span>
        ${q.km != null ? `<span class="p-meta">${esc(formatDistance(q.km * 1000, tr))}</span>` : ""}
      </button>`;
    const quick = state.quick || [];
    const results = `
      <button type="button" class="p-btn" data-act="pick-map"${state.busy || state.picking ? " disabled" : ""}>${icon("map", 18)}${esc(tr(state.picking ? "panel.avatar.pickingOnMap" : "panel.avatar.pickOnMap"))}</button>
      ${state.quick === null ? loadingHTML(tr) : quick.length ? `<p class="p-kicker">${esc(tr("panel.avatar.quickPlaces"))}</p>${quick.map(quickBtn).join("")}` : ""}`;
    const quotes = state.quotes.map((q) => {
      const on = state.mode === q.mode;
      const fare = Number(q.fare) > 0 ? formatCoins(q.fare) : tr("panel.avatar.fareFree");
      const d = formatDuration(q.duration_s);
      const dur = d.h ? tr("panel.duration.hm", d) : tr("panel.duration.m", d);
      return `<button type="button" class="p-choice${on ? " on" : ""}" data-act="mode" data-mode="${esc(q.mode)}" aria-pressed="${on}">
        <span class="p-choice-name">${esc(tr("panel.mode." + q.mode))}</span>
        <span class="p-meta">${esc(fare)} · ${esc(dur)}</span>
      </button>`;
    }).join("");
    return `
      ${headerHTML(tr, { titleKey: "panel.avatar.travelTitle", hotkey: "4", titleId: "p-avatar-title" })}
      <button type="button" class="p-back" data-act="back">${esc(tr("panel.back"))}</button>
      <p class="p-kicker">${esc(tr("panel.avatar.pickCity"))}</p>
      <div class="p-list">${results}</div>
      ${state.dest ? `<h3>${esc(state.dest.name || "")}</h3><p class="p-kicker">${esc(tr("panel.avatar.quotes"))}</p><div class="p-list">${quotes}</div>` : ""}
      ${errorHTML(state.error)}
      <button type="button" class="p-btn p-btn-go" data-act="travel-go"${!state.mode || state.busy === "travel" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.confirm")), state.busy === "travel")}</button>`;
  }
  function trainHTML() {
    const cur = state.avatar?.profession;
    const rows = state.professions.map((p) => {
      const on = state.trainId === p.id;
      const current = p.id === cur;
      const meta = p.days != null
        ? tr("panel.avatar.trainMeta", { days: p.days, fee: tr("panel.coins", { n: formatWhole(p.feeCoins) }) })
        : tr("panel.avatar.trainUnknown");
      return `<button type="button" class="p-choice${on ? " on" : ""}" data-act="prof" data-id="${esc(p.id)}" ${current ? "disabled" : ""} aria-pressed="${on}">
        <span class="p-choice-name">${esc(tr("panel.job." + p.id))}${current ? ` · ${esc(tr("panel.avatar.trainCurrent"))}` : ""}</span>
        <span class="p-meta">${esc(meta)}</span>
      </button>`;
    }).join("");
    return `
      ${headerHTML(tr, { titleKey: "panel.avatar.trainTitle", hotkey: "4", titleId: "p-avatar-title" })}
      <button type="button" class="p-back" data-act="back">${esc(tr("panel.back"))}</button>
      ${state.loading ? loadingHTML(tr) : `<div class="p-list">${rows}</div>`}
      ${errorHTML(state.error)}
      <button type="button" class="p-btn p-btn-go" data-act="train-go"${!state.trainId || state.busy === "train" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.avatar.trainStart")), state.busy === "train")}</button>`;
  }

  async function load(initial) {
    if (initial) state.loading = true;
    state.error = "";
    render();
    try {
      state.avatar = await callApi(ctx.api, "avatar", []);
      state.loading = false;
      state.budgetDrag = null;
    } catch (e) {
      state.loading = false;
      if (!state.avatar) state.error = errorText(e, tr);
    }
    if (!dead) render();
  }
  async function loadProfessions() {
    state.loading = true;
    state.error = "";
    render();
    try {
      const cityId = state.avatar?.city_id || cityOf(ctx.store)?.city_id;
      const list = await callApi(ctx.api, "professions", [cityId]);
      const cfg = pubConfig(ctx.store);
      const extra = new Map((cfg?.professions?.list || []).map((p) => [p.id, p]));
      const feeDay = Number(cfg?.professions?.training?.fee_coins_per_day ?? 8);
      state.professions = (Array.isArray(list) ? list : []).map((p) => {
        const days = p.training_days ?? extra.get(p.id)?.training_days ?? null;
        return { ...p, days, feeCoins: days == null ? null : days * feeDay };
      });
      const mine = state.professions.find((p) => p.id === state.avatar?.profession);
      state.wageHint = mine?.wage_per_hour_hint;
      state.loading = false;
    } catch (e) {
      state.loading = false;
      state.error = errorText(e, tr);
    }
    if (!dead) render();
  }

  let cancelPick = null;
  async function chooseCity(id, name) {
    state.busy = "dest"; state.error = ""; render();
    try {
      state.dest = { id, name };
      state.quotes = await callApi(ctx.api, "travelQuote", [id]);
      state.mode = null;
      state.busy = null;
    } catch (err) {
      state.busy = null;
      state.dest = null;
      state.quotes = [];
      state.error = errorText(err, tr);
    }
    if (!dead) render();
  }
  async function chooseAt(lon, lat) {
    state.busy = "dest"; state.error = ""; render();
    try {
      const city = await callApi(ctx.api, "cityAt", [lon, lat]);
      state.busy = null;
      await chooseCity(city.city_id, city.name || tr("panel.avatar.unnamedCity"));
    } catch (err) {
      state.busy = null;
      state.error = err?.status === 404 ? tr("panel.avatar.noCityThere") : errorText(err, tr);
      if (!dead) render();
    }
  }
  async function loadQuick() {
    const here = state.avatar;
    const hasPos = Number.isFinite(Number(here?.lon)) && Number.isFinite(Number(here?.lat));
    const list = [];
    try {
      const places = await callApi(ctx.api, "places", []);
      const top = (Array.isArray(places) ? places : [])
        .filter((p) => p && p.name && Number.isFinite(Number(p.lon)) && Number.isFinite(Number(p.lat)))
        .sort((a, b) => (Number(b.visits) || 0) - (Number(a.visits) || 0)).slice(0, 3);
      for (const p of top) list.push({ id: null, name: p.name, lon: Number(p.lon), lat: Number(p.lat), km: null });
    } catch { /* places are optional */ }
    try {
      const res = await fetch("/world/snap/index.json");
      if (res.ok) {
        const idx = await res.json();
        const own = state.avatar?.city_id || cityOf(ctx.store)?.city_id;
        const cities = (idx.cities || [])
          .filter((c) => c && c.name && c.city_id !== own && Number.isFinite(c.lon) && Number.isFinite(c.lat))
          .map((c) => ({ id: c.city_id, name: c.name, lon: c.lon, lat: c.lat, members: c.members || 0,
            km: hasPos ? kmBetween(Number(here.lon), Number(here.lat), c.lon, c.lat) : null }));
        cities.sort((a, b) => hasPos ? a.km - b.km : b.members - a.members);
        list.push(...cities.slice(0, QUICK_MAX - Math.min(list.length, 3)));
      }
    } catch { /* snapshot index is optional */ }
    state.quick = list;
    if (!dead && state.view === "travel") render();
  }

  async function onClick(e) {
    const btn = e.target.closest("[data-act]");
    if (!btn || !el.contains(btn)) return;
    const act = btn.dataset.act;
    if (act === "back") {
      cancelPick?.();
      state.view = "main"; state.error = ""; state.notice = ""; render(); return;
    }
    if (act === "reload") { load(true); return; }
    if (act === "go-travel") {
      state.view = "travel"; state.error = ""; state.quotes = []; state.dest = null; state.mode = null;
      state.picking = false; state.quick = null;
      render(); loadQuick(); return;
    }
    if (act === "go-train") {
      state.view = "training"; state.trainId = null; state.error = "";
      loadProfessions(); return;
    }
    if (act === "find") {
      const a = state.avatar;
      const spot = { lon: 0, lat: 0 };
      if (a?.travel && travelProgress(a.travel, gameNowMs(anchorOf(a), Date.now()), spot) >= 0) {
        // On a trip the avatar is on the line between the endpoints, not at its start.
        ctx.flyTo?.({ lon: spot.lon, lat: spot.lat, zoom: 17 });
      } else if (a && Number.isFinite(Number(a.lon)) && Number.isFinite(Number(a.lat))) {
        ctx.flyTo?.({ lon: Number(a.lon), lat: Number(a.lat), zoom: 17 });
      } else ctx.toast?.(tr("panel.avatar.where"), "warn");
      return;
    }
    if (act === "hobby") {
      if (state.busy) return;
      const id = btn.dataset.id;
      const cfg = pubConfig(ctx.store);
      const maxH = Number(cfg?.bond?.max_hobbies ?? 3);
      const cur = Array.isArray(state.avatar?.hobbies) ? state.avatar.hobbies.slice() : [];
      const next = cur.includes(id) ? cur.filter((h) => h !== id) : (cur.length >= maxH ? cur : cur.concat(id));
      if (next === cur || (next.length === cur.length && next.every((h, i) => h === cur[i]))) return;
      state.busy = "hobby:" + id;
      state.error = "";
      render();
      try {
        state.avatar = await callApi(ctx.api, "updateAvatar", [{ hobbies: next }]);
        state.busy = null;
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    if (act === "quit") {
      state.busy = "quit"; state.error = ""; render();
      try {
        await callApi(ctx.api, "quit", []);
        state.avatar = await callApi(ctx.api, "avatar", []);
        state.notice = tr("panel.avatar.quitDone");
        state.busy = null;
        ctx.toast?.(tr("panel.avatar.quitDone"), "success");
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    if (act === "pick-map") {
      if (state.busy || state.picking) return;
      state.picking = true; state.error = "";
      cancelPick = requestMapPick(
        (lon, lat) => { cancelPick = null; state.picking = false; chooseAt(lon, lat); },
        () => { cancelPick = null; state.picking = false; if (!dead) render(); },
      );
      render();
      return;
    }
    if (act === "quick") {
      const q = (state.quick || [])[Number(btn.dataset.i)];
      if (!q) return;
      if (q.id != null) chooseCity(q.id, q.name);
      else chooseAt(q.lon, q.lat);
      return;
    }
    if (act === "mode") { state.mode = btn.dataset.mode; render(); return; }
    if (act === "prof") { state.trainId = btn.dataset.id; render(); return; }
    if (act === "travel-go") {
      if (!state.dest || !state.mode || state.busy) return;
      state.busy = "travel"; state.error = ""; render();
      try {
        // The fare the player saw; the position moves while redirecting, so allow a little drift then.
        const quoted = state.quotes.find((q) => q.mode === state.mode);
        const drift = state.avatar?.travel ? 1.1 : 1;
        const maxFare = quoted && Number.isFinite(Number(quoted.fare)) ? Math.ceil(Number(quoted.fare) * drift) : undefined;
        state.avatar = await callApi(ctx.api, "travel", [state.dest.id, state.mode, maxFare]);
        if (state.avatar && state.dest.name && state.avatar.travel && !state.avatar.travel.city_name) {
          state.avatar = { ...state.avatar, travel: { ...state.avatar.travel, city_name: state.dest.name } };
        }
        try { await ctx.store?.refreshMe?.(); } catch { /* HUD best-effort */ }
        state.busy = null;
        state.view = "main";
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    if (act === "train-go") {
      if (!state.trainId || state.busy) return;
      state.busy = "train"; state.error = ""; render();
      try {
        state.avatar = await callApi(ctx.api, "training", [state.trainId]);
        try { await ctx.store?.refreshMe?.(); } catch { /* HUD best-effort */ }
        state.busy = null;
        state.view = "main";
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
    }
  }
  function onInput(e) {
    if (e.target?.dataset?.field !== "budget") return;
    state.budgetDrag = Number(e.target.value);
    const out = el.querySelector("[data-budget-out]");
    if (out) out.textContent = tr("panel.coins", { n: formatWhole(e.target.value) });
  }
  async function onChange(e) {
    if (e.target?.dataset?.field !== "budget") return;
    const coins = Number(e.target.value);
    if (!Number.isFinite(coins) || state.busy) return;
    state.busy = "budget";
    state.error = "";
    try {
      state.avatar = await callApi(ctx.api, "updateAvatar", [{ daily_budget: Math.round(coins) * 100 }]);
      state.budgetDrag = null;
      state.notice = tr("panel.avatar.budgetSaved");
      state.busy = null;
    } catch (err) {
      state.busy = null;
      state.budgetDrag = null;
      state.error = errorText(err, tr);
    }
    render();
  }
  el.addEventListener("click", onClick);
  el.addEventListener("input", onInput);
  el.addEventListener("change", onChange);
  const off = ctx.rt?.on?.("state", () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      if (!dead && !state.busy && state.view === "main") load(false);
    }, 350);
  });
  load(true);
  return () => {
    dead = true;
    cancelPick?.();
    clearTimeout(timer);
    clearTimeout(arrivalTimer);
    release();
    off?.();
  };
}

const life = lifecycle(setup);
export const avatarPanel = {
  id: "avatar",
  icon: panelIcon("avatar"),
  titleKey: "panel.avatar.title",
  toolbar: true,
  requiresAuth: true,
  hotkey: "4",
  mount: life.mount,
  unmount: life.unmount,
};

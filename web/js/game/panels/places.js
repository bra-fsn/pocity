// My places, the city passport, and friends.

import "./messages.js";
import { t as fallbackT } from "../../i18n.js";
import { catMark, panelIcon } from "./icons.js";
import {
  callApi, cityOf, errorHTML, errorText, esc, focusFirst, formatWhole,
  headerHTML, lifecycle, loadingHTML, pubConfig, readParams, trapFocus,
} from "./util.js";

const TABS = ["places", "passport", "friends"];
const FAM = ["new", "known", "regular", "favourite"];

function levelName(level, t) {
  const key = "panel.places.level." + level;
  const s = t(key);
  return s === key ? t("panel.places.level", { n: level }) : s;
}

function setup(el, ctx, params) {
  const incoming = readParams("places", ctx, params);
  const tr = (k, p) => (ctx.t || fallbackT)(k, p);
  el.classList.add("p-root");
  el.dataset.panel = "places";
  el.setAttribute("role", "region");
  el.setAttribute("aria-labelledby", "p-places-title");
  const state = {
    tab: TABS.includes(incoming.tab) ? incoming.tab : "places",
    loading: true,
    error: "",
    places: [],
    passport: null,
    friends: [],
  };
  const release = trapFocus(el);
  let dead = false;
  let focused = false;

  function render() {
    if (dead) return;
    const tabs = TABS.map((id) => {
      const on = state.tab === id;
      const key = id === "places" ? "panel.places.mine" : "panel.places." + id;
      return `<button type="button" class="p-seg${on ? " on" : ""}" role="tab" aria-selected="${on}" data-act="tab" data-tab="${id}">${esc(tr(key))}</button>`;
    }).join("");
    el.innerHTML = headerHTML(tr, { titleKey: "panel.places.title", titleId: "p-places-title" })
      + `<div class="p-segrow" role="tablist">${tabs}</div>`
      + (state.loading ? loadingHTML(tr) : body())
      + errorHTML(state.error);
    if (!focused) { focusFirst(el); focused = true; }
  }
  function body() {
    if (state.tab === "passport") return passportHTML();
    if (state.tab === "friends") return friendsHTML();
    return placesHTML();
  }
  function placesHTML() {
    if (!state.places.length) return `<p class="p-empty">${esc(tr("panel.places.empty"))}</p>`;
    return `<div class="p-list">${state.places.map((p, i) => {
      const fam = FAM.includes(p.familiarity) ? p.familiarity : (FAM[p.level] || "");
      const badge = fam ? `<span class="p-badge p-fam-${fam}">${esc(tr("panel.fam." + fam))}</span>` : "";
      return `<button type="button" class="p-choice" data-act="fly" data-i="${i}">
        ${catMark(p.category)}
        <span class="p-choice-copy"><span class="p-choice-name">${esc(p.name || "")}</span>
        <span class="p-meta">${esc(tr("panel.places.visits", { n: p.visits ?? 0 }))}</span></span>
        ${badge}
      </button>`;
    }).join("")}</div>`;
  }
  function passportHTML() {
    const cfg = pubConfig(ctx.store);
    const catalog = cfg?.bond?.passport?.stamps || [
      "groceries", "cafe", "restaurant", "bar", "clothing", "home", "pharmacy",
      "vehicles", "electronics", "leisure", "hobby", "personal_care", "hotel",
      "park", "museum", "library", "place_of_worship", "viewpoint",
    ];
    const have = new Set(state.passport?.stamps || []);
    const total = state.passport?.total || catalog.length;
    const reward = cfg?.bond?.passport?.city_complete_reward;
    const stickers = catalog.map((id) => {
      const on = have.has(id);
      const labelKey = "panel.stamp." + id;
      const label = tr(labelKey);
      return `<li class="p-sticker${on ? " on" : ""}">${catMark(id)}<span>${esc(label === labelKey ? id : label)}</span></li>`;
    }).join("");
    const done = state.passport?.completed
      ? `<p class="p-note">${esc(tr("panel.places.complete"))}${reward != null ? ` · ${esc(tr("panel.places.reward", { n: formatWhole(reward) }))}` : ""}</p>`
      : "";
    return `${done}<p class="p-meta">${esc(tr("panel.places.stamps", { have: have.size, total }))}</p><ul class="p-stickers">${stickers}</ul>`;
  }
  function friendsHTML() {
    if (!state.friends.length) return `<p class="p-empty">${esc(tr("panel.places.noFriends"))}</p>`;
    return `<ul class="p-list">${state.friends.map((f) => `<li class="p-row">
      <span class="p-choice-name">${esc(f.display_name || "")}</span>
      <span class="p-badge">${esc(levelName(f.level, tr))}</span>
      <span class="p-meta">${esc(tr("panel.places.meets", { n: f.meets ?? 0 }))}</span>
    </li>`).join("")}</ul>`;
  }

  async function load() {
    state.loading = true;
    state.error = "";
    render();
    const cityId = cityOf(ctx.store)?.city_id || ctx.store?.get?.()?.me?.avatar?.city_id;
    try {
      const [places, passport, friends] = await Promise.all([
        callApi(ctx.api, "places", []),
        callApi(ctx.api, "passport", [cityId]),
        callApi(ctx.api, "friends", []),
      ]);
      state.places = Array.isArray(places) ? places : [];
      state.passport = passport || { stamps: [], total: 0, completed: false };
      state.friends = Array.isArray(friends) ? friends : [];
      state.loading = false;
    } catch (e) {
      state.loading = false;
      state.error = errorText(e, tr);
    }
    if (!dead) render();
  }
  function onClick(e) {
    const btn = e.target.closest("[data-act]");
    if (!btn) return;
    if (btn.dataset.act === "tab") {
      state.tab = btn.dataset.tab;
      render();
      return;
    }
    if (btn.dataset.act === "fly") {
      const p = state.places[Number(btn.dataset.i)];
      if (p && p.lon != null && p.lat != null) ctx.flyTo?.({ lon: Number(p.lon), lat: Number(p.lat), zoom: 17 });
    }
  }
  el.addEventListener("click", onClick);
  load();
  return () => { dead = true; release(); };
}

const life = lifecycle(setup);
export const placesPanel = {
  id: "places",
  icon: panelIcon("places"),
  titleKey: "panel.places.title",
  toolbar: true,
  requiresAuth: true,
  mount: life.mount,
  unmount: life.unmount,
};

// Two daily choices. Familiarity is shown exactly as the API sends it.

import "./messages.js";
import { t as fallbackT } from "../../i18n.js";
import { catMark, panelIcon } from "./icons.js";
import {
  callApi, cityOf, errorHTML, errorText, esc, focusFirst, formatDistance,
  headerHTML, lifecycle, loadingHTML, localHour, pubConfig, readParams,
  spinnerLabel, trapFocus,
} from "./util.js";

const FAM = new Set(["new", "known", "regular", "favourite"]);

export function slotPassed(slot, hour) {
  if (!slot || slot.chosen) return false;
  if (slot.passed || slot.resolved || slot.did) return true;
  if (hour == null) return false;
  if (slot.slot === "morning") return hour >= 13;
  if (slot.slot === "evening") return hour >= 21;
  return false;
}

function placeOf(fact) {
  if (!fact) return "";
  return fact.name || fact.place_name || (typeof fact.place === "string" && !/^[nwr]\d+$/i.test(fact.place) ? fact.place : "") || "";
}

export function didInstead(slot, days) {
  if (slot?.resolved) return slot.resolved.name || slot.resolved.place || "";
  if (slot?.did) return typeof slot.did === "string" ? slot.did : (slot.did.name || "");
  const facts = (days || []).flatMap((d) => d.facts || []);
  const tagged = facts.find((f) => f.slot === slot?.slot && (f.k === "visit" || f.k === "choice"));
  const visit = tagged || facts.find((f) => f.k === "visit" || f.k === "choice");
  return placeOf(visit);
}

function traitFor(category, config) {
  const map = config?.bond?.trait_affinity || {
    cafe: "social", restaurant: "foodie", bar: "night_owl", leisure: "sporty",
    hobby: "bookworm", hotel: "explorer", groceries: "homebody",
  };
  return map[category] || null;
}

function setup(el, ctx) {
  readParams("today", ctx);
  const tr = (k, p) => (ctx.t || fallbackT)(k, p);
  el.classList.add("p-root");
  el.dataset.panel = "today";
  el.setAttribute("role", "region");
  el.setAttribute("aria-labelledby", "p-today-title");
  const state = { loading: true, error: "", slots: [], days: [], busy: null, nudge: null };
  const release = trapFocus(el);
  let dead = false;
  let focused = false;
  let nudgeTimer = 0;

  function render() {
    if (dead) return;
    const hour = localHour(cityOf(ctx.store));
    const body = state.loading && !state.slots.length
      ? loadingHTML(tr)
      : state.slots.map((slot) => slotHTML(slot, hour)).join("");
    el.innerHTML = headerHTML(tr, { titleKey: "panel.today.title", hotkey: "5", titleId: "p-today-title" })
      + body + errorHTML(state.error);
    if (!focused) { focusFirst(el); focused = true; }
  }
  function slotHTML(slot, hour) {
    const options = Array.isArray(slot.options) ? slot.options : [];
    const three = options.length === 3;
    const title = slot.slot === "evening"
      ? tr(three ? "panel.today.evening" : "panel.today.eveningAny")
      : tr(three ? "panel.today.lunch" : "panel.today.lunchAny");
    const chosen = slot.chosen ? options.find((o) => o.id === slot.chosen) || { id: slot.chosen, name: slot.chosen_name || slot.chosen } : null;
    if (chosen) {
      const nudge = state.nudge?.slot === slot.slot
        ? `<p class="p-nudge" aria-live="polite">${esc(tr("panel.today.nudge", { trait: tr("panel.trait." + state.nudge.trait) }))}</p>`
        : "";
      return `<section class="p-card"><h3>${esc(title)}</h3>${card(chosen, true)}${nudge}<p class="p-meta">${esc(tr("panel.today.chosen"))}</p></section>`;
    }
    if (slotPassed(slot, hour)) {
      const place = didInstead(slot, state.days);
      const line = place ? tr("panel.today.did", { place }) : tr("panel.today.passedUnknown");
      return `<section class="p-card"><h3>${esc(title)}</h3><p class="p-kicker">${esc(tr("panel.today.passed"))}</p><p>${esc(line)}</p></section>`;
    }
    const cards = options.map((o) => {
      const busy = state.busy === slot.slot + ":" + o.id;
      return `<button type="button" class="p-choice" data-act="choose" data-slot="${esc(slot.slot)}" data-id="${esc(o.id)}"${busy ? " disabled" : ""}>
        ${spinnerLabel("", busy)}${cardInner(o)}
      </button>`;
    }).join("");
    return `<section class="p-card"><h3>${esc(title)}</h3>${cards || `<p class="p-empty">${esc(tr("panel.today.empty"))}</p>`}</section>`;
  }
  function card(o, chosen) {
    return `<div class="p-choice${chosen ? " on" : ""}">${cardInner(o)}</div>`;
  }
  function cardInner(o) {
    const fam = FAM.has(o.familiarity) ? `<span class="p-badge p-fam-${o.familiarity}">${esc(tr("panel.fam." + o.familiarity))}</span>` : "";
    const dist = formatDistance(o.distance_m, tr);
    return `${catMark(o.category)}<span class="p-choice-copy"><span class="p-choice-name">${esc(o.name || "")}</span><span class="p-meta">${esc(dist)}</span></span>${fam}`;
  }

  async function load() {
    state.loading = true;
    state.error = "";
    render();
    try {
      const [choices, diary] = await Promise.all([
        callApi(ctx.api, "choices", []),
        callApi(ctx.api, "diary", [1]).catch(() => []),
      ]);
      const list = Array.isArray(choices) ? choices : [];
      const by = Object.fromEntries(list.map((s) => [s.slot, s]));
      const prev = Object.fromEntries(state.slots.map((s) => [s.slot, s.chosen]));
      state.slots = ["morning", "evening"].map((slot) => {
        const row = by[slot] || { slot, options: [], chosen: null };
        return { ...row, chosen: row.chosen || prev[slot] || null };
      });
      state.days = Array.isArray(diary) ? diary : [];
      state.loading = false;
    } catch (e) {
      state.loading = false;
      state.error = errorText(e, tr);
    }
    if (!dead) render();
  }
  async function onClick(e) {
    const btn = e.target.closest("[data-act=choose]");
    if (!btn || state.busy) return;
    const slot = btn.dataset.slot;
    const id = btn.dataset.id;
    const row = state.slots.find((s) => s.slot === slot);
    const option = row?.options?.find((o) => o.id === id);
    state.busy = slot + ":" + id;
    state.error = "";
    render();
    try {
      await callApi(ctx.api, "choose", [slot, id]);
      const trait = traitFor(option?.category, pubConfig(ctx.store));
      if (trait) state.nudge = { slot, trait };
      if (row) row.chosen = id;
      state.busy = null;
      render();
      clearTimeout(nudgeTimer);
      nudgeTimer = setTimeout(() => {
        if (state.nudge?.slot === slot) { state.nudge = null; if (!dead) render(); }
      }, 1300);
      load();
    } catch (err) {
      state.busy = null;
      state.error = errorText(err, tr);
      render();
    }
  }
  el.addEventListener("click", onClick);
  const off = ctx.rt?.on?.("notify", (msg) => {
    if (!dead && (msg?.kind === "choice_ready" || msg?.payload?.slot)) load();
  });
  load();
  return () => { dead = true; clearTimeout(nudgeTimer); release(); off?.(); };
}

const life = lifecycle(setup);
export const todayPanel = {
  id: "today",
  icon: panelIcon("today"),
  titleKey: "panel.today.title",
  toolbar: true,
  requiresAuth: true,
  hotkey: "5",
  mount: life.mount,
  unmount: life.unmount,
};

// One-screen business, or a name-builder when the player has none.

import "./messages.js";
import { t as fallbackT } from "../../i18n.js";
import { catMark, panelIcon } from "./icons.js";
import {
  HOUR_SETS, PRICE_LEVELS, allowedCategories, businessTitle, callApi,
  cityOf, errorHTML, errorText, esc, focusFirst, formatCoins, formatTime,
  headerHTML, lifecycle, loadingHTML, plotCanHostBusiness, pubConfig,
  readParams, revenueChart, spinnerLabel, staffCap, trapFocus, wordLists,
} from "./util.js";

function keysOf(table) {
  return Object.keys(table || {});
}

function setup(el, ctx, params) {
  const incoming = readParams("business", ctx, params);
  const tr = (k, p) => (ctx.t || fallbackT)(k, p);
  el.classList.add("p-root");
  el.dataset.panel = "business";
  el.setAttribute("role", "region");
  el.setAttribute("aria-labelledby", "p-business-title");
  const state = {
    loading: true,
    error: "",
    notice: "",
    busy: null,
    mode: "run",
    step: "plot",
    list: [],
    biz: null,
    plot: null,
    plots: [],
    plotId: incoming.plotId || null,
    category: null,
    words: { adj: {}, noun: {}, category: {} },
    parts: { adj: null, noun: null },
    closing: false,
    friends: [],
    hireId: null,
    employees: [],
  };
  const release = trapFocus(el);
  let dead = false;
  let focused = false;

  function render() {
    if (dead) return;
    const body = state.loading && !state.biz && state.mode !== "wizard"
      ? loadingHTML(tr)
      : (state.mode === "wizard" ? wizardHTML() : runHTML());
    el.innerHTML = headerHTML(tr, { titleKey: "panel.business.title", hotkey: "7", titleId: "p-business-title" }) + body;
    if (!focused) { focusFirst(el); focused = true; }
  }

  function wizardHTML() {
    if (state.blocked === "homeless") {
      return `<p class="p-empty">${esc(tr("panel.business.homeless"))}</p>`;
    }
    if (state.step === "plot") {
      const rows = state.plots.map((p) => `<button type="button" class="p-choice" data-act="plot" data-id="${esc(p.plot_id)}">
        <span class="p-choice-name">${esc(p.address || p.plot_id)}</span>
        <span class="p-meta">${esc(p.kind || "")}</span>
      </button>`).join("");
      return `<p class="p-kicker">${esc(tr("panel.business.none"))}</p>
        <h3>${esc(tr("panel.business.pickPlot"))}</h3>
        ${errorHTML(state.error)}
        <div class="p-list">${rows || `<p class="p-empty">${esc(tr("panel.business.noPlots"))}</p>`}</div>`;
    }
    if (state.step === "cat") {
      const plot = state.plots.find((p) => p.plot_id === state.plotId);
      const cats = allowedCategories(cityOf(ctx.store)?.rules?.zoning || pubConfig(ctx.store)?.civic?.zoning, plot);
      const rows = cats.map((c) => `<button type="button" class="p-choice" data-act="cat" data-id="${esc(c)}">${catMark(c)}<span class="p-choice-name">${esc(tr("cat." + c))}</span></button>`).join("");
      return `<button type="button" class="p-back" data-act="back">${esc(tr("panel.back"))}</button>
        <h3>${esc(tr("panel.business.pickCat"))}</h3><div class="p-list">${rows}</div>`;
    }
    const title = businessTitle(state.parts, state.category, state.words, tr);
    const wordRow = (part) => {
      const label = state.words[part]?.[state.parts[part]] || state.parts[part] || "—";
      return `<div class="p-word">
        <button type="button" class="p-btn p-btn-quiet" data-act="word" data-part="${part}" data-dir="-1" aria-label="${esc(tr("panel.business.prev"))}">‹</button>
        <span>${esc(label)}</span>
        <button type="button" class="p-btn p-btn-quiet" data-act="word" data-part="${part}" data-dir="1" aria-label="${esc(tr("panel.business.next"))}">›</button>
      </div>`;
    };
    return `<button type="button" class="p-back" data-act="back">${esc(tr("panel.back"))}</button>
      <article class="p-card p-namecard">
        <p class="p-kicker">${esc(tr("panel.business.name"))}</p>
        <h3 class="p-built">${esc(title)}</h3>
        ${wordRow("adj")}${wordRow("noun")}
        <p class="p-meta">${esc(state.words.category?.[state.category] || tr("cat." + state.category))}</p>
        <button type="button" class="p-btn" data-act="shuffle">${esc(tr("panel.business.shuffle"))}</button>
      </article>
      ${errorHTML(state.error)}
      <button type="button" class="p-btn p-btn-go" data-act="open"${state.busy === "open" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.business.open")), state.busy === "open")}</button>`;
  }

  function runHTML() {
    const b = state.biz;
    if (!b) return errorHTML(state.error) + `<button type="button" class="p-btn" data-act="reload">${esc(tr("panel.retry"))}</button>`;
    const cfg = pubConfig(ctx.store);
    const hours = cfg?.businesses?.hours || {};
    const cap = b.staff_cap || staffCap(state.plot?.area_m2, cfg);
    const title = businessTitle(b.name_parts, b.category, state.words, tr);
    const profit = Number(b.today?.profit) || 0;
    const segs = (label, items, current, act) => `<fieldset class="p-field"><legend>${esc(label)}</legend><div class="p-segrow">${items.map((id) => {
      const on = current === id;
      const busy = state.busy === act + ":" + id;
      return `<button type="button" class="p-seg${on ? " on" : ""}" data-act="${act}" data-id="${esc(id)}" aria-pressed="${on}"${busy || state.busy ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.business." + act + "." + id)), busy)}</button>`;
    }).join("")}</div></fieldset>`;
    const hourItems = HOUR_SETS.map((id) => {
      const range = hours[id];
      const name = tr("panel.business.hours." + id);
      return { id, label: range ? `${name} ${String(range[0]).padStart(2, "0")}–${String(range[1]).padStart(2, "0")}` : name };
    });
    const hourSeg = `<fieldset class="p-field"><legend>${esc(tr("panel.business.hours"))}</legend><div class="p-segrow">${hourItems.map((h) => {
      const on = b.hours === h.id;
      const busy = state.busy === "hours:" + h.id;
      return `<button type="button" class="p-seg${on ? " on" : ""}" data-act="hours" data-id="${h.id}" aria-pressed="${on}"${state.busy ? " disabled" : ""}>${spinnerLabel(esc(h.label), busy)}</button>`;
    }).join("")}</div></fieldset>`;
    const staffLabel = cap ? tr("panel.business.staffOf", { n: b.staff ?? 1, cap }) : String(b.staff ?? 1);
    const hired = b.employees || b.hired || b.staff_accounts || state.employees;
    const people = (Array.isArray(hired) ? hired : []).map((p) => `<li class="p-row"><span>${esc(p.display_name || p.account_id)}</span>
      <button type="button" class="p-btn p-btn-danger" data-act="fire" data-id="${esc(p.account_id)}"${state.busy ? " disabled" : ""}>${esc(tr("panel.business.fire"))}</button></li>`).join("");
    const switcher = state.list.length > 1
      ? `<div class="p-segrow">${state.list.map((row) => `<button type="button" class="p-seg${row.business_id === b.business_id ? " on" : ""}" data-act="switch" data-id="${esc(row.business_id)}">${esc(tr("cat." + row.category))}</button>`).join("")}</div>`
      : "";
    const hint = b.hint_key ? tr(b.hint_key, b.hint_params || {}) : tr("panel.business.hintEmpty");
    const series = b.series_30d || [];
    return `
      ${switcher}
      <article class="p-card">
        <p class="p-kicker">${esc(tr("cat." + b.category))}</p>
        <h3 class="p-built">${esc(title)}</h3>
        ${segs(tr("panel.business.price"), PRICE_LEVELS, b.price_level, "price")}
        ${hourSeg}
        <div class="p-staff">
          <span>${esc(tr("panel.business.staff"))}</span>
          <button type="button" class="p-btn p-btn-quiet" data-act="staff" data-dir="-1" aria-label="${esc(tr("panel.business.staffLess"))}"${state.busy ? " disabled" : ""}>−</button>
          <b>${esc(staffLabel)}</b>
          <button type="button" class="p-btn p-btn-quiet" data-act="staff" data-dir="1" aria-label="${esc(tr("panel.business.staffMore"))}"${state.busy ? " disabled" : ""}>+</button>
        </div>
      </article>
      <article class="p-card">
        <p class="p-kicker">${esc(tr("panel.business.profit"))}</p>
        <p class="p-profit ${profit < 0 ? "neg" : "pos"}">${esc(formatCoins(profit))}</p>
        ${b.today?.customers != null ? `<p class="p-meta">${esc(tr("panel.business.customers", { n: b.today.customers }))}</p>` : ""}
        ${b.effective_from ? `<p class="p-meta">${esc(tr("panel.business.effective", { time: formatTime(b.effective_from, cityOf(ctx.store)?.tz) }))}</p>` : ""}
      </article>
      <article class="p-card">
        ${revenueChart(series, tr("panel.business.chart"))}
        ${series.length ? `<p class="p-legend"><i class="rev"></i>${esc(tr("panel.business.revenue"))}<i class="cost"></i>${esc(tr("panel.business.costs"))}</p>` : `<p class="p-meta">${esc(tr("panel.business.emptyChart"))}</p>`}
      </article>
      <article class="p-card p-hint"><p>${esc(hint)}</p></article>
      <p class="p-regulars">${esc(tr("panel.business.regulars", { n: b.regulars ?? 0 }))}</p>
      ${people ? `<ul class="p-list">${people}</ul>` : ""}
      <article class="p-card">
        <h3>${esc(tr("panel.business.hire"))}</h3>
        ${hireHTML()}
      </article>
      ${errorHTML(state.error)}
      ${state.notice ? `<p class="p-note" role="status">${esc(state.notice)}</p>` : ""}
      ${state.closing
        ? `<button type="button" class="p-btn p-btn-danger" data-act="close-yes"${state.busy === "close" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.business.closeYes")), state.busy === "close")}</button>`
        : `<button type="button" class="p-btn p-btn-danger" data-act="close">${esc(tr("panel.business.close"))}</button>`}`;
  }

  function hireHTML() {
    if (!state.friends.length) return `<p class="p-meta">${esc(tr("panel.business.noFriends"))}</p>`;
    const picks = state.friends.map((f) => `<button type="button" class="p-chip${state.hireId === f.account_id ? " on" : ""}" data-act="hire-pick" data-id="${esc(f.account_id)}">${esc(f.display_name || "")}</button>`).join("");
    return `<div class="p-chips">${picks}</div>
      <label class="p-label">${esc(tr("panel.business.wage"))}
        <input class="p-input" inputmode="numeric" data-field="wage" value="${esc(state.wage ?? "")}" />
      </label>
      <button type="button" class="p-btn" data-act="hire"${state.busy === "hire" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.business.hireGo")), state.busy === "hire")}</button>`;
  }

  async function loadWords() {
    try {
      state.words = wordLists(await callApi(ctx.api, "names", [ctx.store?.get?.()?.me?.account?.locale]));
    } catch { state.words = { adj: {}, noun: {}, category: {} }; }
  }
  function ensureParts() {
    if (!state.parts.adj) state.parts.adj = keysOf(state.words.adj)[0] || null;
    if (!state.parts.noun) state.parts.noun = keysOf(state.words.noun)[0] || null;
  }
  async function loadBusiness(id) {
    state.biz = await callApi(ctx.api, "business", [id]);
    const fromServer = state.biz.employees || state.biz.hired || state.biz.staff_accounts;
    if (Array.isArray(fromServer)) state.employees = fromServer;
    try { state.plot = await callApi(ctx.api, "plot", [state.biz.plot_id]); } catch { state.plot = null; }
    try { state.friends = await callApi(ctx.api, "friends", []) || []; } catch { state.friends = []; }
  }
  async function boot() {
    state.loading = true;
    state.error = "";
    render();
    try {
      await loadWords();
      const me = ctx.store?.get?.()?.me;
      const avatar = me?.avatar;
      if (avatar?.housing === "homeless") {
        state.blocked = "homeless";
        state.mode = "wizard";
        state.loading = false;
        render();
        return;
      }
      state.list = me?.businesses || [];
      const id = incoming.businessId || state.list.find((b) => !incoming.plotId || b.plot_id === incoming.plotId)?.business_id || state.list[0]?.business_id;
      if (id && !incoming.forceNew) {
        state.mode = "run";
        await loadBusiness(id);
      } else {
        state.mode = "wizard";
        await loadPlots();
        if (state.plotId && state.plots.some((p) => p.plot_id === state.plotId)) state.step = "cat";
      }
      state.loading = false;
    } catch (e) {
      state.loading = false;
      state.error = errorText(e, tr);
    }
    if (!dead) render();
  }
  async function loadPlots() {
    const holdings = await callApi(ctx.api, "holdings", []);
    const ids = (Array.isArray(holdings) ? holdings : [])
      .filter((h) => !h.status || h.status === "owned")
      .map((h) => h.plot_id)
      .slice(0, 24);
    const plots = await Promise.all(ids.map((id) => callApi(ctx.api, "plot", [id]).catch(() => null)));
    const open = new Set((state.list || []).map((b) => b.plot_id));
    state.plots = plots.filter((p) => p && plotCanHostBusiness(p) && !open.has(p.plot_id));
  }
  function stepWord(part, dir) {
    const list = keysOf(state.words[part]);
    if (!list.length) return;
    const i = Math.max(0, list.indexOf(state.parts[part]));
    state.parts[part] = list[(i + dir + list.length) % list.length];
  }
  async function patch(body, key) {
    state.busy = key;
    state.error = "";
    render();
    try {
      state.biz = await callApi(ctx.api, "updateBusiness", [state.biz.business_id, body]);
      state.busy = null;
    } catch (e) {
      state.busy = null;
      state.error = errorText(e, tr);
    }
    if (!dead) render();
  }

  async function onClick(e) {
    const btn = e.target.closest("[data-act]");
    if (!btn || !el.contains(btn)) return;
    const act = btn.dataset.act;
    if (act === "back") {
      state.step = state.step === "name" ? "cat" : "plot";
      state.error = "";
      render();
      return;
    }
    if (act === "plot") { state.plotId = btn.dataset.id; state.step = "cat"; render(); return; }
    if (act === "cat") {
      state.category = btn.dataset.id;
      ensureParts();
      state.step = "name";
      render();
      return;
    }
    if (act === "word") { stepWord(btn.dataset.part, Number(btn.dataset.dir) || 1); render(); return; }
    if (act === "shuffle") {
      const adj = keysOf(state.words.adj);
      const noun = keysOf(state.words.noun);
      if (adj.length) state.parts.adj = adj[Math.floor(Math.random() * adj.length)];
      if (noun.length) state.parts.noun = noun[Math.floor(Math.random() * noun.length)];
      render();
      return;
    }
    if (act === "open") {
      if (state.busy || !state.plotId || !state.category) return;
      state.busy = "open"; state.error = ""; render();
      try {
        state.biz = await callApi(ctx.api, "openBusiness", [state.plotId, state.category, { adj: state.parts.adj, noun: state.parts.noun }]);
        state.mode = "run";
        state.list = [{ business_id: state.biz.business_id, plot_id: state.biz.plot_id, category: state.biz.category }];
        state.notice = tr("panel.business.opened");
        state.busy = null;
        try { await ctx.store?.refreshMe?.(); } catch { /* HUD */ }
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    if (act === "price" && btn.dataset.id !== state.biz?.price_level) { patch({ price_level: btn.dataset.id }, "price:" + btn.dataset.id); return; }
    if (act === "hours" && btn.dataset.id !== state.biz?.hours) { patch({ hours: btn.dataset.id }, "hours:" + btn.dataset.id); return; }
    if (act === "staff") {
      const dir = Number(btn.dataset.dir);
      const cap = state.biz.staff_cap || staffCap(state.plot?.area_m2, pubConfig(ctx.store)) || 99;
      const next = Math.max(1, Math.min(cap, (Number(state.biz.staff) || 1) + dir));
      if (next !== state.biz.staff) patch({ staff: next }, "staff");
      return;
    }
    if (act === "switch") {
      state.loading = true; render();
      try { await loadBusiness(btn.dataset.id); state.loading = false; } catch (err) { state.loading = false; state.error = errorText(err, tr); }
      render();
      return;
    }
    if (act === "close") { state.closing = true; render(); return; }
    if (act === "close-yes") {
      state.busy = "close"; render();
      try {
        await callApi(ctx.api, "closeBusiness", [state.biz.business_id]);
        state.biz = null;
        state.list = [];
        state.mode = "wizard";
        state.step = "plot";
        state.closing = false;
        state.notice = tr("panel.business.closed");
        state.busy = null;
        await loadPlots();
        try { await ctx.store?.refreshMe?.(); } catch { /* HUD */ }
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    if (act === "hire-pick") { state.hireId = btn.dataset.id; render(); return; }
    if (act === "hire") {
      const wageCoins = Number(String(el.querySelector("[data-field=wage]")?.value || "").replace(/[^\d]/g, ""));
      if (!state.hireId || !Number.isSafeInteger(wageCoins)) { state.error = tr("panel.err.amount"); render(); return; }
      state.busy = "hire"; state.error = ""; render();
      try {
        await callApi(ctx.api, "hire", [state.biz.business_id, state.hireId, wageCoins * 100]);
        const friend = state.friends.find((f) => f.account_id === state.hireId);
        state.employees = state.employees.concat([{ account_id: state.hireId, display_name: friend?.display_name }]);
        state.busy = null;
        await loadBusiness(state.biz.business_id);
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    if (act === "fire") {
      state.busy = "fire"; render();
      try {
        await callApi(ctx.api, "fire", [state.biz.business_id, btn.dataset.id]);
        state.employees = state.employees.filter((p) => p.account_id !== btn.dataset.id);
        state.busy = null;
        await loadBusiness(state.biz.business_id);
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    if (act === "reload") boot();
  }
  el.addEventListener("click", onClick);
  boot();
  return () => { dead = true; release(); };
}

const life = lifecycle(setup);
export const businessPanel = {
  id: "business",
  icon: panelIcon("business"),
  titleKey: "panel.business.title",
  toolbar: true,
  requiresAuth: true,
  hotkey: "7",
  mount: life.mount,
  unmount: life.unmount,
};

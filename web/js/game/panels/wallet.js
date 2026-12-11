// Wallet: balance, deposit, holdings, upgrades, mortgages.
// Money actions wait for the server, then render the response.

import "./messages.js";
import { t as fallbackT } from "../../i18n.js";
import { panelIcon } from "./icons.js";
import {
  STYLES, callApi, errorHTML, errorText, esc, focusFirst, formatCoins,
  headerHTML, lifecycle, loadingHTML, parseCoins, pct,
  pubConfig, readParams, spinnerLabel, trapFocus, upgradeCost,
} from "./util.js";

function walletKey(w) {
  if (!w) return "";
  return [w.balance, w.escrow, w.deposit].join(",");
}

function walletOf(res, prev) {
  if (!res) return prev;
  if (res.wallet) return res.wallet;
  if (res.balance != null || res.escrow != null || res.deposit != null) {
    return { balance: res.balance ?? prev?.balance, escrow: res.escrow ?? prev?.escrow, deposit: res.deposit ?? prev?.deposit };
  }
  return prev;
}

function setup(el, ctx) {
  readParams("wallet", ctx);
  const tr = (k, p) => (ctx.t || fallbackT)(k, p);
  el.classList.add("p-root");
  el.dataset.panel = "wallet";
  el.setAttribute("role", "region");
  el.setAttribute("aria-labelledby", "p-wallet-title");
  const me = ctx.store?.get?.()?.me;
  const state = {
    loading: true,
    error: "",
    notice: "",
    busy: null,
    wallet: me?.wallet || null,
    holdings: [],
    mortgages: [],
    open: null,
    style: null,
  };
  const release = trapFocus(el);
  let dead = false;
  let focused = false;

  function styles() {
    const list = pubConfig(ctx.store)?.economy?.styles;
    return Array.isArray(list) && list.length ? list : STYLES;
  }
  function render() {
    if (dead) return;
    el.innerHTML = headerHTML(tr, { titleKey: "panel.wallet.title", hotkey: "9", titleId: "p-wallet-title" })
      + (state.loading && !state.wallet ? loadingHTML(tr) : body())
      + errorHTML(state.error)
      + (state.notice ? `<p class="p-note" role="status">${esc(state.notice)}</p>` : "");
    if (!focused) { focusFirst(el); focused = true; }
  }
  function money(n) {
    return formatCoins(n);
  }
  function body() {
    const w = state.wallet || {};
    const piles = ["balance", "escrow", "deposit"].map((k) =>
      `<div class="p-pile"><span>${esc(tr("panel.wallet." + k))}</span><b>${esc(money(w[k] || 0))}</b></div>`).join("");
    const form = `<div class="p-card p-bank">
      ${piles}
      <label class="p-label">${esc(tr("panel.wallet.amount"))}
        <input class="p-input" inputmode="numeric" data-field="amount" autocomplete="off" />
      </label>
      <div class="p-actions">
        <button type="button" class="p-btn" data-act="deposit"${state.busy === "deposit" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.wallet.depositGo")), state.busy === "deposit")}</button>
        <button type="button" class="p-btn p-btn-quiet" data-act="withdraw"${state.busy === "withdraw" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.wallet.withdrawGo")), state.busy === "withdraw")}</button>
      </div>
    </div>`;
    const holdings = state.holdings.length
      ? state.holdings.map((h) => holdingHTML(h)).join("")
      : `<p class="p-empty">${esc(tr("panel.wallet.none"))}</p>`;
    const morts = state.mortgages.length
      ? state.mortgages.map((m) => `<li class="p-row">
          <span class="p-choice-name">${esc(m.plot_id)}</span>
          <span class="p-badge">${esc(tr("panel.wallet.status." + (m.status || "active")))}</span>
          <span class="p-meta">${esc(tr("panel.wallet.principal"))} ${esc(money(m.balance))}</span>
          <span class="p-meta">${esc(tr("panel.wallet.payment", { n: money(m.payment_per_day) }))}</span>
          ${m.missed_days ? `<span class="p-warn">${esc(tr("panel.wallet.missed", { n: m.missed_days }))}</span>` : ""}
        </li>`).join("")
      : `<p class="p-meta">${esc(tr("panel.wallet.noMortgage"))}</p>`;
    return form
      + `<h3>${esc(tr("panel.wallet.holdings"))}</h3><div class="p-list">${holdings}</div>`
      + `<h3>${esc(tr("panel.wallet.mortgages"))}</h3><ul class="p-list">${morts}</ul>`;
  }
  function holdingHTML(h) {
    const open = state.open === h.plot_id;
    const cond = Math.round(pct(Number(h.condition) * 100));
    const dmg = Math.round(pct(Number(h.damage) * 100));
    const econ = pubConfig(ctx.store)?.economy;
    const cap = Number(econ?.upgrade?.default_floor_cap ?? 3);
    const floors = Number(h.floors_added) || 0;
    const cost = (kind) => {
      const c = upgradeCost(h, kind, econ);
      return c == null ? tr("panel.wallet.costUnknown") : tr("panel.wallet.cost", { n: formatCoins(c) });
    };
    const detail = open ? `<div class="p-detail">
      <p class="p-meta">${esc(tr("panel.wallet.floors", { n: floors }))}</p>
      ${h.tax_arrears ? `<p class="p-warn">${esc(tr("panel.wallet.arrears", { n: formatCoins(h.tax_arrears) }))}</p>` : ""}
      <button type="button" class="p-btn" data-act="up-condition" data-id="${esc(h.plot_id)}"${state.busy ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.wallet.upgradeCondition")), state.busy === "condition:" + h.plot_id)} <span class="p-meta">${esc(cost("condition"))}</span></button>
      <p class="p-kicker">${esc(tr("panel.wallet.upgradeStyle"))}</p>
      <div class="p-chips">${styles().map((id) => `<button type="button" class="p-chip${state.style === id ? " on" : ""}" data-act="style" data-id="${esc(id)}">${esc(tr("panel.style." + id))}</button>`).join("")}</div>
      <button type="button" class="p-btn" data-act="up-style" data-id="${esc(h.plot_id)}"${state.busy || !state.style ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.wallet.upgradeStyle")), state.busy === "style:" + h.plot_id)} <span class="p-meta">${esc(cost("style"))}</span></button>
      <button type="button" class="p-btn" data-act="up-floor" data-id="${esc(h.plot_id)}"${state.busy || floors >= cap ? " disabled" : ""}>${floors >= cap ? esc(tr("panel.wallet.floorCap")) : spinnerLabel(esc(tr("panel.wallet.upgradeFloor")), state.busy === "floor:" + h.plot_id)} <span class="p-meta">${esc(cost("floor"))}</span></button>
      ${dmg > 0 ? `<button type="button" class="p-btn" data-act="repair" data-id="${esc(h.plot_id)}"${state.busy ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.wallet.repair")), state.busy === "repair:" + h.plot_id)}</button>` : ""}
      <button type="button" class="p-chip${h.insured ? " on" : ""}" data-act="insure" data-id="${esc(h.plot_id)}" aria-pressed="${h.insured ? "true" : "false"}"${state.busy === "insure:" + h.plot_id ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.wallet.insured")), state.busy === "insure:" + h.plot_id)}</button>
    </div>` : "";
    return `<article class="p-card">
      <button type="button" class="p-choice" data-act="open" data-id="${esc(h.plot_id)}">
        <span class="p-choice-name">${esc(h.plot_id)}</span>
        <span class="p-meta">${esc(tr("panel.wallet.value"))} ${esc(money(h.value))}</span>
      </button>
      <div class="p-meters">
        <span>${esc(tr("panel.wallet.condition"))}</span><span class="p-bar"><i style="width:${cond}%"></i></span><b>${cond}%</b>
        <span>${esc(tr("panel.wallet.damage"))}</span><span class="p-bar${dmg ? " low" : ""}"><i style="width:${dmg}%"></i></span><b>${dmg}%</b>
      </div>
      ${h.tax_arrears ? `<p class="p-warn">${esc(tr("panel.wallet.arrears", { n: formatCoins(h.tax_arrears) }))}</p>` : ""}
      ${detail}
    </article>`;
  }

  async function load() {
    state.loading = true;
    state.error = "";
    render();
    try {
      const [holdings, mortgages] = await Promise.all([
        callApi(ctx.api, "holdings", []),
        callApi(ctx.api, "mortgages", []),
      ]);
      state.holdings = Array.isArray(holdings) ? holdings : [];
      state.mortgages = Array.isArray(mortgages) ? mortgages : [];
      state.wallet = ctx.store?.get?.()?.me?.wallet || state.wallet;
      state.loading = false;
    } catch (e) {
      state.loading = false;
      state.error = errorText(e, tr);
    }
    if (!dead) render();
  }
  async function moneyAct(kind) {
    if (state.busy) return;
    const amount = parseCoins(el.querySelector("[data-field=amount]")?.value);
    if (amount == null || amount <= 0) { state.error = tr("panel.err.amount"); render(); return; }
    state.busy = kind;
    state.error = "";
    state.notice = "";
    render();
    try {
      const res = await callApi(ctx.api, kind, [amount]);
      const before = walletKey(ctx.store?.get?.()?.me?.wallet);
      state.wallet = walletOf(res, state.wallet);
      state.notice = tr("panel.wallet.done");
      state.busy = null;
      render();
      try { await ctx.store?.refreshMe?.(); } catch { /* HUD */ }
      const fresh = ctx.store?.get?.()?.me?.wallet;
      if (fresh && walletKey(fresh) !== before) state.wallet = fresh;
    } catch (err) {
      state.busy = null;
      state.error = errorText(err, tr);
    }
    if (!dead) render();
  }
  async function upgrade(plotId, kind, styleId) {
    const key = kind + ":" + plotId;
    if (state.busy) return;
    state.busy = key;
    state.error = "";
    render();
    try {
      await callApi(ctx.api, "upgrade", [plotId, kind, styleId]);
      state.busy = null;
      state.notice = tr("panel.wallet.done");
      try { await ctx.store?.refreshMe?.(); } catch { /* HUD */ }
      await load();
    } catch (err) {
      state.busy = null;
      state.error = errorText(err, tr);
      render();
    }
  }

  async function onClick(e) {
    const btn = e.target.closest("[data-act]");
    if (!btn) return;
    const act = btn.dataset.act;
    const id = btn.dataset.id;
    if (act === "deposit" || act === "withdraw") { moneyAct(act); return; }
    if (act === "open") { state.open = state.open === id ? null : id; render(); return; }
    if (act === "style") { state.style = btn.dataset.id; render(); return; }
    if (act === "up-condition") upgrade(id, "condition");
    if (act === "up-floor") upgrade(id, "floor");
    if (act === "up-style") { if (state.style) upgrade(id, "style", state.style); return; }
    if (act === "repair") {
      state.busy = "repair:" + id; state.error = ""; render();
      try {
        await callApi(ctx.api, "repair", [id]);
        state.busy = null;
        try { await ctx.store?.refreshMe?.(); } catch { /* HUD */ }
        await load();
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
        render();
      }
      return;
    }
    if (act === "insure") {
      const h = state.holdings.find((row) => row.plot_id === id);
      if (!h || state.busy) return;
      state.busy = "insure:" + id;
      state.error = "";
      render();
      try {
        await callApi(ctx.api, "insurance", [id, !h.insured]);
        state.busy = null;
        await load();
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
        render();
      }
    }
  }
  el.addEventListener("click", onClick);
  const off = ctx.rt?.on?.("state", () => {
    const w = ctx.store?.get?.()?.me?.wallet;
    if (w && !state.busy) { state.wallet = w; if (!dead) render(); }
  });
  load();
  return () => { dead = true; release(); off?.(); };
}

const life = lifecycle(setup);
export const walletPanel = {
  id: "wallet",
  icon: panelIcon("wallet"),
  titleKey: "panel.wallet.title",
  toolbar: true,
  requiresAuth: true,
  hotkey: "9",
  mount: life.mount,
  unmount: life.unmount,
};

// Rental search follows the map viewport. Landlord mode lists the caller's units.

import "./messages.js";
import { t as fallbackT } from "../../i18n.js";
import { panelIcon } from "./icons.js";
import {
  callApi, errorHTML, errorText, esc, focusFirst, formatCoins, headerHTML,
  lifecycle, loadingHTML, parseCoins, readParams, spinnerLabel, trapFocus,
} from "./util.js";

function bboxOf(view) {
  const b = view?.bbox;
  if (!Array.isArray(b) || b.length !== 4) return null;
  if (b.some((n) => !Number.isFinite(Number(n)))) return null;
  return b.map(Number).join(",");
}

export function rentalStatus(row) {
  if (!row) return "ended";
  if (row.status === "ended") return "ended";
  if (row.status === "occupied" || row.tenant || row.tenant_npc) {
    return row.tenant_npc ? "npc" : "player";
  }
  return "listed";
}

function setup(el, ctx, params) {
  const incoming = readParams("rentals", ctx, params);
  const tr = (k, p) => (ctx.t || fallbackT)(k, p);
  el.classList.add("p-root");
  el.dataset.panel = "rentals";
  el.setAttribute("role", "region");
  el.setAttribute("aria-labelledby", "p-rentals-title");
  const state = {
    mode: incoming.mode === "landlord" ? "landlord" : "search",
    loading: true,
    error: "",
    notice: "",
    busy: null,
    items: null,
    clusters: null,
    mine: { as_tenant: null, as_landlord: [] },
    holdings: [],
    near: false,
    max: "",
    minArea: "",
    listPlot: null,
    units: 1,
  };
  const release = trapFocus(el);
  let dead = false;
  let focused = false;
  let timer = 0;
  let lastBbox = null;

  function render() {
    if (dead) return;
    el.innerHTML = headerHTML(tr, { titleKey: "panel.rentals.title", hotkey: "8", titleId: "p-rentals-title" })
      + `<div class="p-segrow" role="tablist">
          <button type="button" class="p-seg${state.mode === "search" ? " on" : ""}" data-act="mode" data-mode="search" role="tab" aria-selected="${state.mode === "search"}">${esc(tr("panel.rentals.search"))}</button>
          <button type="button" class="p-seg${state.mode === "landlord" ? " on" : ""}" data-act="mode" data-mode="landlord" role="tab" aria-selected="${state.mode === "landlord"}">${esc(tr("panel.rentals.landlord"))}</button>
        </div>`
      + (state.mode === "search" ? searchHTML() : landlordHTML())
      + errorHTML(state.error)
      + (state.notice ? `<p class="p-note" role="status">${esc(state.notice)}</p>` : "");
    if (!focused) { focusFirst(el); focused = true; }
  }
  function searchHTML() {
    const filters = `<div class="p-filters">
      <label class="p-label">${esc(tr("panel.rentals.max"))}
        <input class="p-input" inputmode="numeric" data-field="max" value="${esc(state.max)}" />
      </label>
      <label class="p-label">${esc(tr("panel.rentals.minArea"))}
        <input class="p-input" inputmode="numeric" data-field="area" value="${esc(state.minArea)}" />
      </label>
      <label class="p-check"><input type="checkbox" data-field="near"${state.near ? " checked" : ""} />${esc(tr("panel.rentals.near"))}</label>
    </div>`;
    if (!bboxOf(ctx.store?.get?.()?.view)) {
      return filters + `<p class="p-empty">${esc(tr("panel.rentals.empty"))}</p>`;
    }
    if (state.loading) return filters + loadingHTML(tr);
    if (state.clusters?.length) {
      const rows = state.clusters.map((c, i) => `<button type="button" class="p-choice" data-act="cluster" data-i="${i}">
        <span class="p-choice-name">${esc(tr("panel.rentals.cluster", { n: c.count }))}</span>
        <span class="p-meta">${esc(tr("panel.rentals.rentRange", { min: formatCoins(c.min_rent), max: formatCoins(c.max_rent) }))}</span>
      </button>`).join("");
      return filters + `<div class="p-list">${rows}</div>`;
    }
    const items = state.items || [];
    if (!items.length) return filters + `<p class="p-empty">${esc(tr("panel.rentals.none"))}</p>`;
    const rows = items.map((it, i) => `<div class="p-choice p-split">
      <button type="button" class="p-choice-hit" data-act="select" data-i="${i}">
        <span class="p-choice-name">${esc(it.unit_no ? tr("panel.rentals.unit", { n: it.unit_no }) : it.plot_id)}</span>
        <span class="p-meta">${esc(tr("panel.rentals.perDay", { n: formatCoins(it.rent_per_day) }))}${it.area_m2 != null ? ` · ${esc(String(Math.round(it.area_m2)))} ${esc(tr("panel.rentals.areaUnit"))}` : ""}${it.npc ? ` · ${esc(tr("panel.rentals.npc"))}` : ""}</span>
      </button>
      <button type="button" class="p-btn" data-act="rent" data-i="${i}"${state.busy === "rent:" + i ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.rentals.rent")), state.busy === "rent:" + i)}</button>
    </div>`).join("");
    return filters + `<div class="p-list">${rows}</div>`;
  }
  function landlordHTML() {
    if (state.loading) return loadingHTML(tr);
    const tenant = state.mine?.as_tenant;
    const mine = tenant ? `<article class="p-card"><p>${esc(tr("panel.rentals.asTenant", { where: tenant.plot_id }))}</p>
      <button type="button" class="p-btn" data-act="vacate"${state.busy === "vacate" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.rentals.vacate")), state.busy === "vacate")}</button></article>` : "";
    const rows = (state.mine?.as_landlord || []).map((r) => {
      const st = rentalStatus(r);
      const who = st === "player" && r.tenant?.display_name ? ` · ${r.tenant.display_name}` : "";
      const fail = r.failed_days ? `<span class="p-warn">${esc(tr("panel.rentals.failed", { n: r.failed_days }))}</span>` : "";
      return `<li class="p-row">
        <span class="p-choice-name">${esc(r.plot_id)}${r.unit_no ? ` · ${esc(tr("panel.rentals.unit", { n: r.unit_no }))}` : ""}</span>
        <span class="p-badge">${esc(tr("panel.rentals.status." + st))}${esc(who)}</span>
        <span class="p-meta">${esc(tr("panel.rentals.perDay", { n: formatCoins(r.rent_per_day) }))}</span>
        ${fail}
        ${st === "listed" ? `<button type="button" class="p-btn p-btn-quiet" data-act="unlist" data-id="${esc(r.rental_id)}">${esc(tr("panel.rentals.unlist"))}</button>` : ""}
      </li>`;
    }).join("");
    const plots = state.holdings.map((h) => `<button type="button" class="p-chip${state.listPlot === h.plot_id ? " on" : ""}" data-act="list-plot" data-id="${esc(h.plot_id)}">${esc(h.plot_id)}</button>`).join("");
    const form = `<article class="p-card"><h3>${esc(tr("panel.rentals.list"))}</h3>
      <div class="p-chips">${plots}</div>
      <label class="p-label">${esc(tr("panel.rentals.rentAmount"))}
        <input class="p-input" inputmode="numeric" data-field="rent" />
      </label>
      <div class="p-staff"><span>${esc(tr("panel.rentals.units"))}</span>
        <button type="button" class="p-btn p-btn-quiet" data-act="units" data-dir="-1">−</button>
        <b>${state.units}</b>
        <button type="button" class="p-btn p-btn-quiet" data-act="units" data-dir="1">+</button>
      </div>
      <button type="button" class="p-btn" data-act="list"${state.busy === "list" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.rentals.listGo")), state.busy === "list")}</button>
    </article>`;
    return mine + (rows ? `<ul class="p-list">${rows}</ul>` : `<p class="p-empty">${esc(tr("panel.rentals.mineEmpty"))}</p>`) + form;
  }

  function query() {
    const view = ctx.store?.get?.()?.view;
    const bbox = bboxOf(view);
    const q = { bbox };
    const max = parseCoins(state.max);
    if (max != null) q.max_rent = max;
    const area = Number(String(state.minArea).replace(/[^\d.]/g, ""));
    if (Number.isFinite(area) && area > 0) q.min_area = area;
    if (state.near) q.near_work = true;
    return q;
  }
  async function search() {
    const bbox = bboxOf(ctx.store?.get?.()?.view);
    lastBbox = bbox;
    const visible = state.mode === "search";
    if (!bbox) {
      if (visible) { state.loading = false; state.items = []; state.clusters = null; render(); }
      return;
    }
    if (visible) { state.loading = true; state.error = ""; render(); }
    try {
      const res = await callApi(ctx.api, "rentalsSearch", [query()]);
      state.clusters = res?.clusters || null;
      state.items = res?.items || null;
      if (visible) state.loading = false;
    } catch (e) {
      if (visible) { state.loading = false; state.error = errorText(e, tr); }
    }
    if (!dead && visible) render();
  }
  async function loadMine() {
    state.loading = true;
    state.error = "";
    render();
    try {
      const [mine, holdings, avatar] = await Promise.all([
        callApi(ctx.api, "rentalsMine", []),
        callApi(ctx.api, "holdings", []),
        callApi(ctx.api, "avatar", []).catch(() => null),
      ]);
      state.mine = mine || { as_tenant: null, as_landlord: [] };
      const home = avatar?.home_plot_id;
      state.holdings = (Array.isArray(holdings) ? holdings : []).filter((h) => (!h.status || h.status === "owned") && h.plot_id !== home);
      state.loading = false;
    } catch (e) {
      state.loading = false;
      state.error = errorText(e, tr);
    }
    if (!dead) render();
  }
  function refresh() {
    if (state.mode === "landlord") loadMine();
    else search();
  }
  function schedule() {
    clearTimeout(timer);
    timer = setTimeout(() => { if (!dead) search(); }, 250);
  }

  async function onClick(e) {
    const btn = e.target.closest("[data-act]");
    if (!btn) return;
    const act = btn.dataset.act;
    if (act === "mode") {
      state.mode = btn.dataset.mode;
      state.notice = "";
      refresh();
      return;
    }
    if (act === "select") {
      const it = (state.items || [])[Number(btn.dataset.i)];
      if (it?.plot_id) ctx.selectPlotId?.(it.plot_id);
      return;
    }
    if (act === "cluster") {
      const c = (state.clusters || [])[Number(btn.dataset.i)];
      if (c) ctx.flyTo?.({ lon: c.lon, lat: c.lat, zoom: 16 });
      return;
    }
    if (act === "rent") {
      const i = Number(btn.dataset.i);
      const it = (state.items || [])[i];
      if (!it || state.busy) return;
      state.busy = "rent:" + i;
      state.error = "";
      render();
      try {
        await callApi(ctx.api, "rent", [it.plot_id, it.rental_id]);
        state.notice = tr("panel.rentals.rented");
        state.busy = null;
        try { await ctx.store?.refreshMe?.(); } catch { /* HUD */ }
        ctx.selectPlotId?.(it.plot_id);
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    if (act === "vacate") {
      state.busy = "vacate"; render();
      try {
        await callApi(ctx.api, "vacate", []);
        state.notice = tr("panel.rentals.vacated");
        state.busy = null;
        await loadMine();
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
        render();
      }
      return;
    }
    if (act === "unlist") {
      state.busy = "unlist";
      try {
        await callApi(ctx.api, "unlistRental", [btn.dataset.id]);
        state.busy = null;
        await loadMine();
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
        render();
      }
      return;
    }
    if (act === "list-plot") { state.listPlot = btn.dataset.id; render(); return; }
    if (act === "units") {
      state.units = Math.max(1, Math.min(50, state.units + (Number(btn.dataset.dir) || 1)));
      render();
      return;
    }
    if (act === "list") {
      const rent = parseCoins(el.querySelector("[data-field=rent]")?.value);
      if (!state.listPlot || rent == null) { state.error = tr("panel.err.amount"); render(); return; }
      state.busy = "list"; state.error = ""; render();
      try {
        await callApi(ctx.api, "listRental", [state.listPlot, rent, state.units]);
        state.notice = tr("panel.rentals.listed");
        state.busy = null;
        await loadMine();
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
        render();
      }
    }
  }
  function onChange(e) {
    const field = e.target?.dataset?.field;
    if (field === "max") { state.max = e.target.value; schedule(); }
    if (field === "area") { state.minArea = e.target.value; schedule(); }
    if (field === "near") { state.near = !!e.target.checked; schedule(); }
  }
  el.addEventListener("click", onClick);
  el.addEventListener("change", onChange);
  const unsub = ctx.store?.subscribe?.((next, prev) => {
    if (dead) return;
    const a = bboxOf(next?.view);
    const b = bboxOf(prev?.view);
    if (a !== b && a !== lastBbox) schedule();
  });
  refresh();
  return () => { dead = true; clearTimeout(timer); release(); unsub?.(); };
}

const life = lifecycle(setup);
export const rentalsPanel = {
  id: "rentals",
  icon: panelIcon("rentals"),
  titleKey: "panel.rentals.title",
  toolbar: true,
  requiresAuth: true,
  hotkey: "8",
  mount: life.mount,
  unmount: life.unmount,
};

// Notifications, newest first. A tap follows the kind to a plot or a panel.

import "./messages.js";
import { t as fallbackT } from "../../i18n.js";
import { panelIcon } from "./icons.js";
import { inboxAction, inboxLine } from "./inbox-text.js";
import {
  callApi, errorHTML, errorText, esc, focusFirst, formatWhen, headerHTML,
  lifecycle, loadingHTML, openPanel, readParams, spinnerLabel, trapFocus,
} from "./util.js";

function setup(el, ctx) {
  readParams("inbox", ctx);
  const tr = (k, p) => (ctx.t || fallbackT)(k, p);
  el.classList.add("p-root");
  el.dataset.panel = "inbox";
  el.setAttribute("role", "region");
  el.setAttribute("aria-labelledby", "p-inbox-title");
  const state = { loading: true, error: "", items: [], busy: null };
  const release = trapFocus(el);
  let dead = false;
  let focused = false;

  function sorted() {
    return state.items.slice().sort((a, b) => String(b.created_at || "").localeCompare(String(a.created_at || "")));
  }
  function render() {
    if (dead) return;
    const rows = sorted().map((n) => {
      const unread = !n.read_at;
      return `<button type="button" class="p-note-row${unread ? " unread" : ""}" data-act="open" data-id="${esc(n.id)}">
        ${unread ? `<span class="p-dot" aria-label="${esc(tr("panel.inbox.unread"))}"></span>` : ""}
        <span class="p-choice-name">${esc(inboxLine(n, tr))}</span>
        <span class="p-meta">${esc(formatWhen(n.created_at))}</span>
      </button>`;
    }).join("");
    const unread = state.items.some((n) => !n.read_at);
    const markDisabled = !unread || state.busy === "all";
    el.innerHTML = headerHTML(tr, { titleKey: "panel.inbox.title", titleId: "p-inbox-title" })
      + `<button type="button" class="p-btn p-btn-quiet" data-act="all"${markDisabled ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.inbox.markAll")), state.busy === "all")}</button>`
      + (state.loading ? loadingHTML(tr) : (rows ? `<div class="p-list">${rows}</div>` : `<p class="p-empty">${esc(tr("panel.inbox.empty"))}</p>`))
      + errorHTML(state.error);
    if (!focused) { focusFirst(el); focused = true; }
  }
  async function load() {
    state.loading = true;
    state.error = "";
    render();
    try {
      const rows = await callApi(ctx.api, "notifications", []);
      state.items = Array.isArray(rows) ? rows : [];
      state.loading = false;
    } catch (e) {
      state.loading = false;
      state.error = errorText(e, tr);
    }
    if (!dead) render();
  }
  function follow(note) {
    const action = inboxAction(note);
    if (action.type === "plot" && action.plotId) {
      if (action.lon != null && action.lat != null) ctx.flyTo?.({ lon: Number(action.lon), lat: Number(action.lat), zoom: 17 });
      ctx.selectPlotId?.(action.plotId);
      return;
    }
    if (action.type === "panel") openPanel(ctx, action.panel, action.params || {});
  }
  async function onClick(e) {
    const btn = e.target.closest("[data-act]");
    if (!btn) return;
    if (btn.dataset.act === "all") {
      const ids = state.items.filter((n) => !n.read_at).map((n) => n.id);
      if (!ids.length || state.busy) return;
      state.busy = "all"; render();
      try {
        await callApi(ctx.api, "markRead", [ids]);
        const now = new Date().toISOString();
        state.items = state.items.map((n) => ids.includes(n.id) ? { ...n, read_at: n.read_at || now } : n);
        state.busy = null;
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    const note = state.items.find((n) => n.id === btn.dataset.id);
    if (!note) return;
    if (!note.read_at) {
      try { await callApi(ctx.api, "markRead", [[note.id]]); } catch { /* still follow the tap */ }
      note.read_at = new Date().toISOString();
    }
    follow(note);
    render();
  }
  el.addEventListener("click", onClick);
  const off = ctx.rt?.on?.("notify", (msg) => {
    if (!msg || dead) return;
    const row = {
      id: msg.id || msg.payload?.id || `rt-${Date.now()}`,
      kind: msg.kind || msg.payload?.kind,
      payload: msg.payload?.payload || msg.payload || {},
      created_at: msg.created_at || new Date().toISOString(),
      read_at: null,
    };
    if (!row.kind) { load(); return; }
    if (!state.items.some((n) => n.id === row.id)) state.items.unshift(row);
    render();
  });
  load();
  return () => { dead = true; release(); off?.(); };
}

const life = lifecycle(setup);
export const inboxPanel = {
  id: "inbox",
  icon: panelIcon("inbox"),
  titleKey: "panel.inbox.title",
  toolbar: true,
  requiresAuth: true,
  mount: life.mount,
  unmount: life.unmount,
};

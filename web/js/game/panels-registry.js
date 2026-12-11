// Toolbar and the panel drawer. T21 registers panels; this file paints them.
import { esc, store } from "./store.js";
import { t } from "../i18n.js";
import "./messages.js";

const panels = new Map();
let host = null;
let inboxCount = 0;
let openId = null;
let releaseTrap = null;

export function hasPanel(id) {
  return panels.has(id);
}

export function registerPanel(def) {
  panels.set(def.id, def);
  renderToolbar();
  if (openId === def.id) openPanel(def.id);
}

export function panelForHotkey(key) {
  for (const def of panels.values()) {
    if (def.hotkey === key && def.toolbar) return def;
  }
  return null;
}

export function setInboxCount(n) {
  inboxCount = Math.max(0, n | 0);
  const badge = host?.toolbar?.querySelector('[data-panel="inbox"] .tool-badge');
  if (!badge) return;
  badge.hidden = inboxCount <= 0;
  badge.textContent = inboxCount > 9 ? "9+" : String(inboxCount);
}

export function bumpInbox() {
  setInboxCount(inboxCount + 1);
}

function ctx(params) {
  return {
    api: host.api,
    rt: host.rt,
    store,
    t,
    toast: host.toast,
    flyTo: host.flyTo,
    selectPlotId: host.selectPlotId,
    openPanel,
    params: params || {},
  };
}

function trap(container) {
  const sel = 'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])';
  function onKey(e) {
    if (e.key !== "Tab") return;
    const nodes = [...container.querySelectorAll(sel)].filter((el) => !el.disabled && !el.hidden);
    if (!nodes.length) return;
    const first = nodes[0];
    const last = nodes[nodes.length - 1];
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  }
  container.addEventListener("keydown", onKey);
  return () => container.removeEventListener("keydown", onKey);
}

export function closePanel() {
  const def = openId ? panels.get(openId) : null;
  if (def?.unmount) {
    try { def.unmount(); } catch { /* panel */ }
  }
  openId = null;
  store.set({ openPanels: [] });
  if (host?.drawer) host.drawer.hidden = true;
  if (host?.body) host.body.innerHTML = "";
  if (releaseTrap) releaseTrap();
  releaseTrap = null;
  markActive();
}

export function openPanel(id, params) {
  const def = panels.get(id);
  if (!def || !host) return;
  const spectator = store.get().spectator;
  if (spectator && def.requiresAuth !== false) {
    host.openAuth?.();
    return;
  }
  if (openId && openId !== id) {
    const prev = panels.get(openId);
    if (prev?.unmount) {
      try { prev.unmount(); } catch { /* panel */ }
    }
  }
  openId = id;
  store.set({ openPanels: [id] });
  if (id === "inbox") setInboxCount(0);
  host.title.textContent = t(def.titleKey);
  host.body.innerHTML = "";
  host.drawer.hidden = false;
  if (def.mount) def.mount(host.body, ctx(params));
  if (releaseTrap) releaseTrap();
  releaseTrap = trap(host.drawer);
  const focusable = host.drawer.querySelector("button, [href], input, select, textarea");
  focusable?.focus();
  markActive();
}

function markActive() {
  host?.toolbar?.querySelectorAll(".tool").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.panel === openId);
  });
}

export function renderToolbar() {
  if (!host?.toolbar) return;
  const spectator = store.get().spectator;
  const buttons = [...panels.values()].filter((def) => def.toolbar);
  host.toolbar.innerHTML = buttons.map((def) => {
    const locked = spectator;
    const key = def.hotkey ? `<span class="key">${def.hotkey}</span>` : "";
    const badge = def.id === "inbox"
      ? `<span class="tool-badge"${inboxCount > 0 ? "" : " hidden"}>${inboxCount > 9 ? "9+" : inboxCount}</span>`
      : "";
    return `<button type="button" class="tool${locked ? " soon" : ""}${def.id === openId ? " on" : ""}" data-panel="${def.id}" ${locked ? "disabled" : ""}>
      ${key}${def.icon || ""}<span class="tl">${esc(t(def.titleKey))}</span>${badge}
    </button>`;
  }).join("");
}

export function bindPanelHost(next) {
  host = next;
  host.toolbar.addEventListener("click", (e) => {
    const btn = e.target.closest(".tool");
    if (!btn || btn.disabled) return;
    const id = btn.dataset.panel;
    if (openId === id) closePanel();
    else openPanel(id);
  });
  host.close.addEventListener("click", closePanel);
  renderToolbar();
}

export function refreshOpenPanel() {
  if (!openId) return;
  const id = openId;
  const params = {};
  closePanel();
  openPanel(id, params);
}

store.subscribe((state, prev) => {
  if (!prev || state.spectator !== prev.spectator) renderToolbar();
});

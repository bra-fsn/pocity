// One-shot "pick a spot on the map" mode. A panel calls requestMapPick();
// main.js asks mapPickActive() on each map click and hands the coordinates to
// deliverMapPick() instead of selecting a plot. No text input is involved.
import { t } from "../i18n.js";
import "./messages.js";

let pending = null;
let banner = null;

function onKey(e) {
  if (e.key !== "Escape" || !pending) return;
  // Only cancel the pick: the HUD's own Escape handler would also close the panel.
  e.stopPropagation();
  e.preventDefault();
  cancelMapPick();
}

function clearUi() {
  document.body.classList.remove("map-picking");
  banner?.remove();
  banner = null;
  window.removeEventListener("keydown", onKey, true);
}

export function mapPickActive() {
  return !!pending;
}

/** Enter pick mode. Returns a cancel function. onPick(lon, lat) or onCancel(). */
export function requestMapPick(onPick, onCancel) {
  cancelMapPick();
  pending = { onPick, onCancel };
  document.body.classList.add("map-picking");
  banner = document.createElement("div");
  banner.className = "map-pick-banner";
  banner.setAttribute("role", "status");
  const text = document.createElement("span");
  text.textContent = t("panel.avatar.pickOnMapHint");
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "p-btn p-btn-quiet";
  btn.textContent = t("panel.cancel");
  btn.addEventListener("click", cancelMapPick);
  banner.append(text, btn);
  document.body.append(banner);
  window.addEventListener("keydown", onKey, true);
  const mine = pending;
  return () => { if (pending === mine) cancelMapPick(); };
}

export function cancelMapPick() {
  const p = pending;
  pending = null;
  clearUi();
  p?.onCancel?.();
}

export function deliverMapPick(lon, lat) {
  const p = pending;
  if (!p) return false;
  pending = null;
  clearUi();
  p.onPick(lon, lat);
  return true;
}

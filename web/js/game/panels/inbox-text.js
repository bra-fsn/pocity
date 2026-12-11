// Inbox rows are templates over notification kind + payload. The tap
// target is structured: a plot card, another panel, or nothing.

import { formatCoins, formatWhole } from "./util.js";

const PLOT_KINDS = new Set([
  "outbid", "auction_won", "auction_lost", "tax_arrears", "bankrupt",
  "fire_sale_sold", "demolished", "hazard_damage", "insurance_lapsed",
]);

const PANEL_KINDS = {
  tenant_found: ["rentals", { mode: "landlord" }],
  rent_due_failed: ["rentals", { mode: "landlord" }],
  evicted: ["rentals", { mode: "search" }],
  business_hint: ["business", null],
  hired: ["avatar", null],
  fired: ["avatar", null],
  wage_unpaid: ["business", null],
  training_done: ["avatar", null],
  arrived: ["avatar", null],
  level_up: ["avatar", null],
  choice_ready: ["today", null],
  stamp: ["places", { tab: "passport" }],
  friend: ["places", { tab: "friends" }],
  election_notice: ["civic", null],
  proposal_result: ["civic", null],
  council_removed: ["civic", null],
  mortgage_missed: ["wallet", null],
};

export function inboxAction(note) {
  const kind = note?.kind || "";
  const payload = note?.payload || {};
  if (PLOT_KINDS.has(kind) && payload.plot_id) {
    return { type: "plot", plotId: payload.plot_id, lon: payload.lon, lat: payload.lat };
  }
  const panel = PANEL_KINDS[kind];
  if (panel) {
    const params = { ...(panel[1] || {}) };
    if (payload.business_id) params.businessId = payload.business_id;
    if (payload.slot) params.slot = payload.slot;
    if (payload.city_id) params.cityId = payload.city_id;
    return { type: "panel", panel: panel[0], params };
  }
  return { type: "none" };
}

function money(n) {
  return n == null ? "" : formatCoins(n);
}

export function inboxLine(note, t) {
  const kind = note?.kind || "unknown";
  const p = note?.payload || {};
  if (kind === "system" && p.key) return t(p.key, p.params || {});
  if (kind === "business_hint" && p.hint_key) return t(p.hint_key, p.params || p.hint_params || {});
  const params = {
    amount: money(p.amount ?? p.top_bid ?? p.price ?? p.rent_per_day ?? p.repair_cost ?? p.fire_sale_price),
    price: money(p.price ?? p.fire_sale_price),
    top: money(p.top_bid),
    escrow: money(p.to_escrow),
    days: p.missed_days ?? p.grace_until ?? "",
    profession: p.profession ? t("panel.job." + p.profession) : "",
    seniority: p.seniority ? t("panel.seniority." + p.seniority) : "",
    slot: p.slot ? t("panel.today.slot." + p.slot) : "",
    stamp: p.stamp ? t("panel.stamp." + p.stamp) : "",
    level: p.level ?? "",
    phase: p.phase ? t("panel.civic.phase." + p.phase) : "",
    passed: p.passed ? t("panel.civic.passed") : t("panel.civic.rejected"),
    wage: p.wage_per_hour != null ? formatWhole(Number(p.wage_per_hour) >= 500 ? Math.floor(Number(p.wage_per_hour) / 100) : p.wage_per_hour) : "",
    name: p.display_name || "",
  };
  const key = `inbox.${kind}`;
  const line = t(key, params);
  return line === key ? t("inbox.unknown", { kind }) : line;
}

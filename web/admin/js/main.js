import { t } from "./i18n.js";
import { getJson, query } from "./api.js";
import { actionForm, el, field, jsonBlock, note, pager, table } from "./ui.js";

const NAV = [
  ["overview", "#/overview"],
  ["players", "#/players"],
  ["property", "#/property"],
  ["businesses", "#/businesses"],
  ["cities", "#/cities"],
  ["tick", "#/tick"],
  ["config", "#/config"],
  ["reality", "#/reality"],
  ["hazards", "#/hazards"],
  ["broadcast", "#/broadcast"],
  ["pipelines", "#/pipelines"],
  ["audit", "#/audit"],
  ["statistics", "#/statistics"],
];

const view = () => document.querySelector("#view");
let timer = 0;

function pageState() {
  return { q: "", sort: "", desc: true, limit: 50, offset: 0 };
}

function stopPoll() {
  if (timer) window.clearInterval(timer);
  timer = 0;
}

function drawNav(name) {
  const nav = document.querySelector("#nav");
  nav.replaceChildren(...NAV.map(([key, href]) => {
    const link = el("a", { href, class: key === name ? "active" : "" }, [t(key)]);
    return link;
  }));
  document.querySelector("#title").textContent = t(name);
}

// The map iframe reports picks by postMessage. Only the same-origin iframe of
// the current screen is trusted, and the listener goes away on route change.
let pickListener = null;
function stopPick() {
  if (pickListener) window.removeEventListener("message", pickListener);
  pickListener = null;
}

async function route() {
  stopPoll();
  stopPick();
  const hash = window.location.hash || "#/overview";
  const parts = hash.replace(/^#\//, "").split("/").filter(Boolean);
  const name = parts[0] || "overview";
  drawNav(NAV.some(([key]) => key === name) ? name : "overview");
  const root = view();
  root.replaceChildren(note(t("loading")));
  try {
    await screens[name]?.(root, parts.slice(1));
  } catch (error) {
    root.replaceChildren(note(error.message || t("error")));
  }
}

const screens = {
  async overview(root) {
    async function load() {
      const body = await getJson("/admin/api/overview");
      const cards = el("div", { class: "cards" });
      for (const [key, value] of Object.entries(body.services || {})) {
        cards.append(el("div", { class: "card stat" }, [key, el("strong", { class: value ? "ok" : "bad" }, [value ? "up" : "down"])]));
      }
      for (const key of ["coin_supply_centi", "minted_24h_centi", "burned_24h_centi", "active_players_24h", "open_auctions", "bankrupt_plots", "failed_tick_runs", "config_version"]) {
        cards.append(el("div", { class: "card stat" }, [key, el("strong", {}, [String(body[key] ?? "")])]));
      }
      root.replaceChildren(
        cards,
        el("p", {}, [body.tick_paused ? t("paused") : t("running"), ` · ${body.game_time || ""}`]),
        el("a", { href: body.grafana || "#/statistics" }, [t("statistics")]),
      );
    }
    await load();
    timer = window.setInterval(() => { load().catch(() => {}); }, 10000);
  },

  async players(root, parts) {
    if (parts[0]) return player(root, parts[0]);
    const state = pageState();
    state.sort = "created_at";
    const search = field("q", t("search"));
    const bar = el("div", { class: "filters" }, [search.wrap, el("button", { type: "button", onclick: () => { state.q = search.input.value; state.offset = 0; load(); }}, [t("search")])]);
    const slot = el("div");
    root.replaceChildren(bar, slot);
    async function load() {
      const body = await getJson(`/admin/api/players${query({ q: state.q, sort: state.sort, desc: state.desc, limit: state.limit, offset: state.offset })}`);
      const rows = body.items || [];
      const columns = rows[0] ? Object.keys(rows[0]) : ["account_id", "email", "display_name", "status"];
      slot.replaceChildren(table(columns, rows, state, load), pager(state, body.total, load));
    }
    await load();
  },

  async property(root, parts) {
    const picked = parts[0] ? decodeURIComponent(parts[0]) : "";
    const id = field("plot_id", "Plot", picked);
    const slot = el("div");
    const mapFrame = el("iframe", { class: "map", src: "/?admin_pick=1", title: "map" });
    root.replaceChildren(
      note(t("mapHint")),
      mapFrame,
      el("div", { class: "filters" }, [id.wrap, el("button", { type: "button", onclick: () => show(id.input.value.trim()) }, [t("search")])]),
      slot,
    );
    pickListener = (event) => {
      if (event.origin !== window.location.origin || event.source !== mapFrame.contentWindow) return;
      if (event.data?.type === "terra.pick" && typeof event.data.plot_id === "string" && event.data.plot_id) {
        id.input.value = event.data.plot_id;
        show(event.data.plot_id);
      }
    };
    window.addEventListener("message", pickListener);
    async function show(plotId) {
      if (!plotId) return;
      const body = await getJson(`/admin/api/plots/${encodeURIComponent(plotId)}`);
      slot.replaceChildren(jsonBlock(body));
      const short = plotId.slice(0, 8);
      actionForm(slot, { title: "Transfer", path: `/admin/api/plots/${encodeURIComponent(plotId)}/transfer`, fields: [{ name: "to_account", label: "New owner" }, { name: "payment_centi", label: "Payment (centi)", type: "number", value: "0" }], destructive: short });
      actionForm(slot, { title: "Return to pool", path: `/admin/api/plots/${encodeURIComponent(plotId)}/return`, destructive: short });
      actionForm(slot, { title: "Clear arrears", path: `/admin/api/plots/${encodeURIComponent(plotId)}/clear-arrears`, destructive: short });
      actionForm(slot, { title: "Cancel auction", path: `/admin/api/plots/${encodeURIComponent(plotId)}/cancel-auction`, destructive: short });
      actionForm(slot, { title: "Bankrupt", path: `/admin/api/plots/${encodeURIComponent(plotId)}/bankrupt`, fields: [{ name: "bankrupt", label: "Bankrupt", options: ["true", "false"] }], destructive: short });
      actionForm(slot, { title: "Damage", path: `/admin/api/plots/${encodeURIComponent(plotId)}/damage`, fields: [{ name: "damage", label: "Damage 0..1", type: "number", value: "0" }] });
      actionForm(slot, { title: "Freeze", path: `/admin/api/plots/${encodeURIComponent(plotId)}/freeze`, fields: [{ name: "frozen", label: "Frozen", options: ["true", "false"] }], destructive: short });
      actionForm(slot, { title: "Landmark", path: `/admin/api/plots/${encodeURIComponent(plotId)}/landmark`, fields: [{ name: "landmark", label: "Landmark", options: ["true", "false"] }] });
    }
    if (picked) await show(picked);
  },

  async businesses(root, parts) {
    if (parts[0]) return business(root, parts[0]);
    const state = pageState();
    const city = field("city_id", "City", "", "number");
    const category = field("category", "Category");
    const slot = el("div");
    root.replaceChildren(el("div", { class: "filters" }, [city.wrap, category.wrap, el("button", { type: "button", onclick: load }, [t("search")])]), slot);
    async function load() {
      const body = await getJson(`/admin/api/businesses${query({ city_id: city.input.value, category: category.input.value, limit: state.limit, offset: state.offset })}`);
      const rows = body.items || [];
      slot.replaceChildren(table(rows[0] ? Object.keys(rows[0]) : ["business_id"], rows, state, load), pager(state, body.total, load));
    }
    await load();
  },

  async cities(root, parts) {
    if (parts[0]) return city(root, parts[0]);
    const body = await getJson("/admin/api/cities");
    const rows = body.items || [];
    root.replaceChildren(table(rows[0] ? Object.keys(rows[0]) : ["city_id"], rows, pageState(), () => {}));
  },

  async tick(root) {
    const state = pageState();
    const status = field("status", "Status", "failed");
    const slot = el("div");
    root.replaceChildren(el("div", { class: "filters" }, [status.wrap]), slot);
    async function load() {
      const body = await getJson(`/admin/api/tick${query({ status: status.input.value, limit: state.limit, offset: state.offset })}`);
      const rows = body.items || [];
      slot.replaceChildren(
        el("p", {}, [body.paused ? t("paused") : t("running"), ` · queue ${body.queue_depth ?? "—"}`]),
        table(rows[0] ? Object.keys(rows[0]) : ["city_id", "hour", "status"], rows, state, load),
        pager(state, body.total, load),
      );
    }
    await load();
    timer = window.setInterval(() => { load().catch(() => {}); }, 5000);
    actionForm(root, { title: "Pause scheduler", path: "/admin/api/tick/pause", destructive: "pause" });
    actionForm(root, { title: "Resume scheduler", path: "/admin/api/tick/resume" });
    actionForm(root, { title: "Retry one hour", path: "/admin/api/tick/retry", fields: [{ name: "city_id", label: "City", type: "number" }, { name: "hour", label: "Hour (RFC3339)" }] });
    actionForm(root, { title: "Re-enqueue range (max 48h)", path: "/admin/api/tick/reenqueue", fields: [{ name: "city_id", label: "City", type: "number" }, { name: "from", label: "From" }, { name: "to", label: "To" }], destructive: "range" });
  },

  async config(root) {
    const body = await getJson("/admin/api/config");
    root.replaceChildren(
      note(body.edit || t("fullEdits")),
      el("p", {}, [`version ${body.version} · ${body.effective_at}`]),
      el("pre", { class: "pretty" }, [body.pretty || ""]),
    );
    actionForm(root, { title: "Rollback to version", path: "/admin/api/config/rollback", fields: [{ name: "version", label: "Version", type: "number" }], destructive: "rollback" });
    const flags = Object.keys(body.flags || {});
    actionForm(root, { title: "Feature flag", path: "/admin/api/config/flags", fields: [{ name: "name", label: "Flag", options: flags }, { name: "enabled", label: "Enabled", options: ["true", "false"] }] });
    actionForm(root, { title: "Simulate", path: "/admin/api/config/simulate", fields: [{ name: "city", label: "City", value: "sample" }, { name: "days", label: "Days", type: "number", value: "7" }, { name: "version", label: "Version (blank = live)" }] });
    const history = await getJson("/admin/api/config/history").catch(() => ({ items: [] }));
    root.append(el("h2", {}, ["History"]), jsonBlock(history));
    const diffA = field("a", "From version", "0", "number");
    const diffB = field("b", "To version", "0", "number");
    const diffOut = el("pre", { class: "pretty" });
    root.append(el("div", { class: "filters" }, [diffA.wrap, diffB.wrap, el("button", { type: "button", onclick: async () => {
      const diff = await getJson(`/admin/api/config/diff${query({ a: diffA.input.value, b: diffB.input.value })}`);
      diffOut.textContent = (diff.lines || []).join("\n") || "no differences";
    }}, ["Diff"])]), diffOut);
  },

  async reality(root, parts) {
    if (parts[0]) {
      const body = await getJson(`/admin/api/reality/${encodeURIComponent(parts[0])}`);
      root.replaceChildren(jsonBlock(body));
      actionForm(root, { title: "Manual override", path: `/admin/api/reality/${encodeURIComponent(parts[0])}/override`, fields: [{ name: "data", label: "JSON data" }], destructive: parts[0] });
      return;
    }
    const body = await getJson("/admin/api/reality");
    root.replaceChildren(jsonBlock(body));
    actionForm(root, { title: "Trigger refresh", path: "/admin/api/reality/refresh" });
  },

  async hazards(root) {
    const body = await getJson("/admin/api/hazards");
    const id = field("event_id", "Event id");
    const holder = el("div");
    const redraw = () => {
      holder.replaceChildren();
      const eventId = id.input.value.trim();
      if (!eventId) return;
      const short = eventId.slice(0, 8);
      actionForm(holder, { title: "Ignore", path: `/admin/api/hazards/${encodeURIComponent(eventId)}/ignore`, destructive: short });
      actionForm(holder, { title: "Re-process", path: `/admin/api/hazards/${encodeURIComponent(eventId)}/reprocess`, destructive: short });
    };
    id.input.addEventListener("change", redraw);
    root.replaceChildren(jsonBlock(body), el("div", { class: "filters" }, [id.wrap]), holder);
    if (body.test_hazards) {
      actionForm(root, {
        title: "Test hazard",
        path: "/admin/api/hazards/test",
        fields: [
          { name: "kind", label: "Kind", options: ["earthquake", "flood", "fire", "storm", "volcano", "drought"] },
          { name: "severity", label: "Severity", type: "number", value: "0.2" },
          { name: "lon", label: "Lon", type: "number" },
          { name: "lat", label: "Lat", type: "number" },
          { name: "radius_m", label: "Radius m", type: "number", value: "500" },
        ],
        destructive: "test",
      });
    } else {
      root.append(note("Test hazards are off (features.flags.admin_test_hazards)."));
    }
  },

  async broadcast(root) {
    const config = await getJson("/admin/api/config").catch(() => ({ system_messages: [] }));
    actionForm(root, {
      title: "System message",
      path: "/admin/api/broadcast",
      fields: [
        { name: "scope", label: "Scope", options: ["all", "city", "player"] },
        { name: "key", label: "Key", options: config.system_messages || ["maintenance_soon"] },
        { name: "city_id", label: "City", type: "number" },
        { name: "account_id", label: "Player" },
        { name: "params", label: "Params JSON", value: "{}" },
      ],
    });
  },

  async pipelines(root) {
    const body = await getJson("/admin/api/pipelines");
    root.replaceChildren(jsonBlock(body), note("Registry and map rebuilds are long jobs. Run them outside this console."));
    actionForm(root, { title: "Weather bake", path: "/admin/api/pipelines/weather" });
  },

  async audit(root, parts) {
    if (parts[0]) {
      const body = await getJson(`/admin/api/audit/${parts[0]}`);
      root.replaceChildren(jsonBlock(body));
      return;
    }
    const state = pageState();
    const admin = field("admin", "Admin");
    const action = field("action", "Action");
    const target = field("target", "Target");
    const slot = el("div");
    root.replaceChildren(el("div", { class: "filters" }, [
      admin.wrap, action.wrap, target.wrap,
      el("button", { type: "button", onclick: () => { state.offset = 0; load(); }}, [t("search")]),
      el("a", { href: "/admin/api/audit.csv" }, ["CSV"]),
    ]), slot);
    async function load() {
      const body = await getJson(`/admin/api/audit${query({ admin: admin.input.value, action: action.input.value, target: target.input.value, sort: state.sort || "at", desc: state.desc, limit: state.limit, offset: state.offset })}`);
      const rows = body.items || [];
      slot.replaceChildren(table(rows[0] ? Object.keys(rows[0]).filter((key) => key !== "request" && key !== "result") : ["id"], rows, state, load), pager(state, body.total, load));
    }
    await load();
  },

  async statistics(root) {
    root.replaceChildren(
      el("p", {}, [
        el("a", { href: "/admin/grafana/d/admin-overview/admin-overview" }, ["Admin overview"]),
        " · ",
        el("a", { href: "/admin/grafana/d/admin-logs/admin-logs" }, ["Logs"]),
        " · ",
        el("a", { href: "/admin/grafana/d/economy/economy" }, ["Economy"]),
        " · ",
        el("a", { href: "/admin/grafana/d/operations/operations" }, ["Operations"]),
      ]),
      el("iframe", { class: "board", title: "grafana", src: "/admin/grafana/d/admin-overview/admin-overview?kiosk" }),
    );
  },
};

async function player(root, id) {
  const body = await getJson(`/admin/api/players/${id}`);
  root.replaceChildren(jsonBlock(body));
  const short = id.slice(0, 8);
  actionForm(root, { title: "Suspend", path: `/admin/api/players/${id}/suspend`, destructive: short });
  actionForm(root, { title: "Unsuspend", path: `/admin/api/players/${id}/unsuspend` });
  actionForm(root, { title: "Force logout", path: `/admin/api/players/${id}/logout` });
  actionForm(root, { title: "Reset display name", path: `/admin/api/players/${id}/reset-name` });
  actionForm(root, { title: "Adjust balance", path: `/admin/api/players/${id}/adjust-balance`, fields: [{ name: "amount_centi", label: "Centi-coins (+/-)", type: "number" }], destructive: short });
  actionForm(root, { title: "Refund ledger tx", path: `/admin/api/players/${id}/refund`, fields: [{ name: "tx_id", label: "Transaction" }], destructive: short });
  actionForm(root, { title: "Move to city centre", path: `/admin/api/players/${id}/move`, fields: [{ name: "city_id", label: "City (blank = current)", type: "number" }] });
  actionForm(root, { title: "End travel", path: `/admin/api/players/${id}/end-travel` });
  actionForm(root, { title: "End training", path: `/admin/api/players/${id}/end-training` });
  actionForm(root, { title: "Reset onboarding", path: `/admin/api/players/${id}/reset-onboarding` });
  actionForm(root, { title: "Erase account", path: `/admin/api/players/${id}/erase`, destructive: short });
  const ledger = await getJson(`/admin/api/players/${id}/ledger`).catch(() => ({ items: [] }));
  root.append(el("h2", {}, ["Ledger"]), jsonBlock(ledger));
}

async function business(root, id) {
  const body = await getJson(`/admin/api/businesses/${id}`);
  root.replaceChildren(jsonBlock(body));
  const short = id.slice(0, 8);
  actionForm(root, { title: "Close", path: `/admin/api/businesses/${id}/close`, destructive: short });
  actionForm(root, { title: "Rename", path: `/admin/api/businesses/${id}/rename`, fields: [{ name: "category", label: "Category id" }] });
  actionForm(root, { title: "Settings", path: `/admin/api/businesses/${id}/settings`, fields: [
    { name: "price_level", label: "Price", options: ["budget", "standard", "premium"] },
    { name: "hours", label: "Hours", options: ["day", "evening", "late"] },
    { name: "staff", label: "Staff", type: "number", value: "1" },
  ]});
  actionForm(root, { title: "Transfer", path: `/admin/api/businesses/${id}/transfer`, fields: [{ name: "to_account", label: "New owner" }], destructive: short });
}

async function city(root, id) {
  const body = await getJson(`/admin/api/cities/${id}`);
  const hourly = await getJson(`/admin/api/cities/${id}/hourly`).catch(() => ({}));
  root.replaceChildren(
    el("a", { href: `/admin/grafana/d/city/city?var-city=${encodeURIComponent(id)}` }, ["City dashboard"]),
    jsonBlock(body),
    el("h2", {}, ["Hourly"]),
    jsonBlock(hourly),
  );
  actionForm(root, { title: "Lever", path: `/admin/api/cities/${id}/lever`, fields: [
    { name: "lever", label: "Lever", options: ["property_tax_rate", "sales_tax_rate", "inactivity_n", "zoning", "budget"] },
    { name: "value", label: "JSON value" },
  ]});
  actionForm(root, { title: "NPC council", path: `/admin/api/cities/${id}/npc-council`, destructive: String(id) });
  actionForm(root, { title: "Remove councillor", path: `/admin/api/cities/${id}/councillors/00000000-0000-0000-0000-000000000000/remove` });
  const account = field("account", "Councillor account");
  root.append(account.wrap);
  account.input.addEventListener("change", () => {
    const holder = el("div");
    root.append(holder);
    actionForm(holder, { title: "Remove this councillor", path: `/admin/api/cities/${id}/councillors/${account.input.value.trim()}/remove`, destructive: account.input.value.trim().slice(0, 8) });
  });
  actionForm(root, { title: "Recompute members", path: `/admin/api/cities/${id}/recompute-members` });
  actionForm(root, { title: "Active", path: `/admin/api/cities/${id}/active`, fields: [{ name: "active", label: "Active", options: ["true", "false"] }] });
}

window.addEventListener("hashchange", () => { route().catch(() => {}); });
route().catch(() => {});

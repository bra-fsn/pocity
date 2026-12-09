// Game HUD: top bar, tool bar, plot card, toasts. Pure DOM; no framework.
// Expects the markup in index.html (ids: hud-top, hud-tools, hud-toasts, hud-stats,
// plot*, place-pop, settings-pop, ...). Only touches the DOM it owns.

import { icon } from "./icons.js";
import { t as tr } from "../i18n.js";
import { colourOf, isCivicCat, jobsOf } from "../city/poi-categories.js";

const TOOLS = [
  { id: "inspect", label: "Inspect", key: "1", enabled: true },
  { id: "bid", label: "Bid", key: "2", enabled: true },
  { id: "build", label: "Build", key: "3", enabled: true },
  { id: "zones", label: "Zones", key: "4", enabled: false },
  { id: "nature", label: "Nature", key: "5", enabled: false },
  { id: "demolish", label: "Demolish", key: "6", enabled: false },
];

const STATUS_LABEL = {
  free: "For sale", bidding: "Bidding", owned: "Yours", built: "Built", rival: "Rival-owned", public: "Public",
};
const fmt = (n) => Math.round(n).toLocaleString("en-US");
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

/** Card text for a plot descriptor: { kicker, title, subtitle, business, jobs, primaryIdx }. */
export function describePlot(d) {
  const biz = d.businesses || [];
  const primaryIdx = d.category ? biz.findIndex((b) => b.cat === d.category) : -1;
  const prim = primaryIdx >= 0 ? biz[primaryIdx] : null;
  const addr = d.street && d.housenumber ? `${d.street} ${d.housenumber}` : d.housenumber ? `No. ${d.housenumber}` : "";
  const shapeLabel = d.shape === "house" ? tr("plot.house") : d.shape === "tower" ? tr("plot.tower") : tr("plot.apartment");
  const civicCat = d.category && isCivicCat(d.category);
  let title;
  let subtitle = "";
  let kicker = d.kind || "plot";
  if (prim) {
    const label = tr("cat." + prim.cat);
    title = prim.name || d.name || label;
    subtitle = civicCat ? `${label} · ${tr("plot.publicBuilding")}` : `${label} · ${tr("plot.npcRun")}`;
    kicker = civicCat ? tr("plot.civic") : tr("plot.business");
  } else if (d.kind === "civic") {
    title = d.name || tr("plot.publicBuilding");
    subtitle = addr;
    kicker = tr("plot.civic");
  } else {
    title = d.name || addr || (d.kind === "commercial" ? tr("plot.commercial") : d.kind === "mixed" ? tr("plot.shopsBelow") : shapeLabel);
    subtitle = d.name && addr ? addr : d.name ? shapeLabel : addr ? shapeLabel : "";
    kicker = String(d.kind || "plot");
  }
  return {
    kicker, title, subtitle,
    business: !!prim && !civicCat && d.kind !== "civic",
    jobs: d.kind === "civic" && d.category ? jobsOf(d.category) : [],
    primaryIdx,
  };
}

export function createHud({ game, root = document.body } = {}) {
  const $ = (sel) => root.querySelector(sel);
  const top = $("#hud-top");
  const toolsEl = $("#hud-tools");
  const toastsEl = $("#hud-toasts");
  const statsEl = $("#hud-stats");
  const card = $("#plot");
  const el = {
    kicker: $("#plot-kicker"), chip: $("#plot-chip"), close: $("#plot-close"), title: $("#plot-title"),
    where: $("#plot-where"), stats: $("#plot-stats"), meta: $("#plot-meta"), price: $("#plot-price"),
    bidbox: $("#plot-bidbox"), bid: $("#plot-bid"), b10: $("#bid-10"), b25: $("#bid-25"),
    biz: $("#plot-biz"), note: $("#plot-note"), take: $("#plot-take"), build: $("#plot-build"),
  };
  const placePop = $("#place-pop");
  const settingsPop = $("#settings-pop");

  let tool = "inspect";
  let mode = "globe";
  let city = "Earth";
  let cityFactor = 1;
  let current = null; // { desc, view }
  let busy = false;
  const toolCbs = new Set();
  const stateCbs = new Set();
  const lastStatus = new Map();

  // ---------- attribution text (shared by tiny line and settings popover) ----------
  const attr = "Elevation and bathymetry: AWS Terrain Tiles. Rivers, lakes, sea names: Natural Earth. Streets and buildings: © OpenStreetMap contributors. Vector tiles: OpenFreeMap / OpenMapTiles. Weather: NOAA GFS.";
  const full = settingsPop?.querySelector(".attr-full");
  if (full) full.textContent = attr;

  // ---------- top bar ----------
  top.innerHTML = `
    <div class="badge-wrap">
      <div class="level-badge" data-k="badge">
        <svg viewBox="0 0 64 64" width="56" height="56" aria-hidden="true">
          <path d="M32 3 57 17v30L32 61 7 47V17z" fill="#2a6fb5"/>
          <path d="M32 6 54.5 18.800v26.400L32 58 9.5 45.200V18.800z" fill="#3a8dde" stroke="#fff" stroke-width="3"/>
          <path d="M32 9 51 19.8 32 30 13 19.800z" fill="#fff" opacity=".22"/>
        </svg>
        <span class="lvl" data-k="level">1</span>
        <span class="lvl-cap">LV</span>
      </div>
      <div class="player-info panel">
        <span class="pname" data-k="name"></span>
        <span class="xpbar"><i data-k="xp"></i></span>
        <span class="xptxt" data-k="xptxt"></span>
      </div>
    </div>
    <div class="top-right">
      <div class="pill coin" title="Coins">${icon("coin", 26)}<b data-k="coins">0</b></div>
      <div class="pill" title="Plots owned">${icon("plot", 22)}<b data-k="owned">0</b></div>
      <div class="pill city" title="Current city">${icon("city", 22)}<b data-k="city">Earth</b></div>
      <div class="pill wx" data-k="wxpill" title="Weather" hidden><span data-k="wxicon"></span><b data-k="wxtemp"></b></div>
      <div class="pill clock" title="In-game time">${icon("clock", 22)}<b data-k="clock">Day 1</b></div>
      <button class="round-btn" type="button" data-k="mapbtn" title="Places" aria-label="Places">${icon("map", 24)}</button>
      <button class="round-btn" type="button" data-k="setbtn" title="Settings" aria-label="Settings">${icon("gear", 24)}</button>
    </div>`;
  const t = (k) => top.querySelector(`[data-k="${k}"]`);
  const badge = t("badge");

  function renderPlayer(p = game.player, bump = false) {
    t("level").textContent = p.level;
    t("name").textContent = p.name;
    t("xp").style.width = `${Math.min(100, (p.xp / p.xpNext) * 100)}%`;
    t("xptxt").textContent = `${p.xp}/${p.xpNext} XP`;
    t("coins").textContent = fmt(p.available);
    t("owned").textContent = p.owned;
    if (bump) {
      const c = t("coins").parentElement;
      c.classList.remove("bump"); void c.offsetWidth; c.classList.add("bump");
    }
  }
  function renderClock() {
    const c = game.clock();
    t("clock").textContent = `Day ${c.day} · ${String(c.hour).padStart(2, "0")}:${String(c.minute).padStart(2, "0")}`;
  }
  renderPlayer(); renderClock();
  const clockTimer = setInterval(renderClock, 5000);

  // popovers
  function togglePop(pop, other) {
    other.hidden = true;
    pop.hidden = !pop.hidden;
  }
  t("mapbtn").addEventListener("click", (e) => { e.stopPropagation(); togglePop(placePop, settingsPop); });
  t("setbtn").addEventListener("click", (e) => { e.stopPropagation(); togglePop(settingsPop, placePop); });
  placePop.addEventListener("change", () => { placePop.hidden = true; });
  document.addEventListener("pointerdown", (e) => {
    if (!placePop.hidden && !placePop.contains(e.target)) placePop.hidden = true;
    if (!settingsPop.hidden && !settingsPop.contains(e.target) && !t("setbtn").contains(e.target)) settingsPop.hidden = true;
  });
  $("#reset-game")?.addEventListener("click", () => {
    game.reset(); settingsPop.hidden = true; hidePlot(); toast("Progress reset", "info");
  });

  // ---------- tool bar ----------
  toolsEl.innerHTML = TOOLS.map((tl) => `
    <button type="button" class="tool${tl.enabled ? "" : " soon"}" data-tool="${tl.id}"
      ${tl.enabled ? "" : 'aria-disabled="true"'} data-tip="${tl.enabled ? "" : "Coming soon"}">
      <span class="key">${tl.key}</span>${icon(tl.id, 34)}<span class="tl">${tl.label}</span>
    </button>`).join("");
  function setTool(id, fromUser = false) {
    const def = TOOLS.find((x) => x.id === id);
    if (!def) return;
    if (!def.enabled) { if (fromUser) toast(`${def.label}: coming soon`, "info"); return; }
    tool = id;
    toolsEl.querySelectorAll(".tool").forEach((b) => b.classList.toggle("on", b.dataset.tool === id));
    for (const cb of toolCbs) cb(id);
    if (current) renderCard();
  }
  toolsEl.addEventListener("click", (e) => {
    const b = e.target.closest(".tool");
    if (b) setTool(b.dataset.tool, true);
  });
  document.addEventListener("keydown", (e) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const tag = e.target?.tagName;
    if (tag === "INPUT" || tag === "SELECT" || tag === "TEXTAREA") return;
    if (mode !== "city") return;
    const def = TOOLS.find((x) => x.key === e.key);
    if (def) setTool(def.id, true);
    else if (e.key === "Escape") hidePlot();
  });
  toolsEl.querySelector('[data-tool="inspect"]').classList.add("on");

  // ---------- plot card ----------
  el.close.innerHTML = icon("close", 14);
  const neededBid = (v) => Math.max(v.minBid, v.topBid != null ? v.topBid + 1 : 0);
  const parseBid = () => Number(String(el.bid.value).replace(/[^\d]/g, "")) || 0;
  const setBid = (n) => { el.bid.value = fmt(n); };
  const stat = (ico, label, value, extra = "") =>
    `<div class="stat">${icon(ico, 22)}<span class="sl">${label}</span><b>${value}</b>${extra}</div>`;

  function renderCard(keepBid = true) {
    if (!current) return;
    const { desc, view: v } = current;
    const buildable = desc.buildable !== false;
    const info = describePlot(desc);
    el.kicker.textContent = info.kicker;
    el.title.textContent = info.title;
    el.where.textContent = info.subtitle || (city && city !== "Earth" ? city : "");
    el.where.hidden = !el.where.textContent;
    const civic = desc.kind === "civic";
    const hasBiz = info.business;
    el.chip.className = `chip st-${v.status}`;
    el.chip.textContent = v.status === "public" ? tr("status.public") : STATUS_LABEL[v.status] ?? v.status;

    const slope = desc.slope_deg;
    const slopeBadge = buildable
      ? `<span class="badge ok">${icon("check", 14)}Flat — buildable</span>`
      : `<span class="badge bad">${icon("danger", 14)}Too steep</span>`;
    el.stats.innerHTML =
      stat("area", "Area", `${fmt(desc.area_m2 ?? 0)} m²`) +
      (desc.height_m != null ? stat("height", "Height", `${Math.round(desc.height_m)} m`) : "") +
      (slope != null ? stat("slope", "Slope", `${slope.toFixed(1)}°`) : "");
    el.meta.innerHTML = civic ? "" : slopeBadge;

    // other businesses in the same building
    const others = (desc.businesses || []).filter((b, i) => i !== info.primaryIdx);
    if (others.length) {
      el.biz.hidden = false;
      el.biz.innerHTML = `<h4>${esc(tr("plot.alsoHere"))}</h4><ul>` + others.map((b) =>
        `<li><i class="dot" style="background:#${colourOf(b.cat).toString(16).padStart(6, "0")}"></i><b>${esc(b.name || tr("cat." + b.cat))}</b><span>${esc(tr("cat." + b.cat))}</span></li>`).join("") + "</ul>";
    } else { el.biz.hidden = true; el.biz.innerHTML = ""; }

    const owner = v.owner ? `<div class="prow">${icon("user", 18)}<span>Owner</span><b>${esc(v.owner)}</b></div>` : "";
    const price = [];
    if (v.status === "public") {
      const jobs = info.jobs;
      if (jobs.length) price.push(`<div class="prow">${icon("user", 18)}<span>${esc(tr("plot.workplaceFor", { jobs: jobs.map((j) => tr("job." + j)).join(" / ") }))}</span></div>`);
    } else if (v.status === "free") {
      price.push(`<div class="prow">${icon("coin", 18)}<span>Min bid</span><b>${fmt(v.minBid)}</b></div>`);
      if (v.topBid != null) price.push(`<div class="prow warn">${icon("flag", 18)}<span>Top bid</span><b>${fmt(v.topBid)}</b></div>`);
    } else if (v.status === "bidding") {
      price.push(`<div class="prow">${icon("hammer", 18)}<span>Your bid</span><b>${fmt(v.myBid ?? 0)}</b></div>`);
    } else if (v.topBid != null) {
      price.push(`<div class="prow">${icon("coin", 18)}<span>${v.status === "rival" ? "Sold for" : "Paid"}</span><b>${fmt(v.topBid)}</b></div>`);
    }
    el.price.innerHTML = owner + price.join("");

    const canBid = v.status === "free";
    el.bidbox.hidden = !canBid;
    el.take.hidden = !(canBid || v.status === "bidding");
    if (canBid) {
      if (!keepBid || !parseBid() || parseBid() < neededBid(v)) setBid(neededBid(v));
      el.take.disabled = busy;
      el.take.textContent = hasBiz ? tr("plot.buyBusiness") : tr("plot.placeBid");
      el.take.classList.toggle("btn-attn", tool === "bid");
    } else if (v.status === "bidding") {
      el.take.disabled = true;
      el.take.innerHTML = `<span class="spin"></span>Auction running…`;
    }
    const showBuild = v.status === "owned" || v.status === "built";
    el.build.hidden = !showBuild;
    if (showBuild) {
      el.build.disabled = v.status === "built" || !buildable;
      el.build.textContent = v.status === "built" ? "Built ✓" : `Build · ${fmt(v.buildCost)}`;
      el.build.classList.toggle("btn-attn", tool === "build" && !el.build.disabled);
    }
    el.note.textContent =
      civic ? tr("plot.publicNote")
      : v.status === "bidding" ? "Your coins are held until the auction ends."
      : v.status === "rival" ? "Not for sale — owned by another mayor."
      : v.status === "owned" && !buildable ? "Too steep to build on."
      : "";
    el.note.hidden = !el.note.textContent;
  }

  async function showPlot(plot, opts = {}) {
    if (!plot) return hidePlot();
    const cf = opts.cityFactor ?? cityFactor;
    const prevId = current?.desc.id;
    current = { desc: plot, view: await game.getPlot(plot, { cityFactor: cf }) };
    if (opts.cityFactor != null) cityFactor = cf;
    card.hidden = false;
    renderCard(prevId === plot.id);
    noteStatus(current.view);
    if (tool === "bid" && current.view.status === "free" && prevId !== plot.id) {
      try { el.bid.focus({ preventScroll: true }); el.bid.select(); } catch { /* noop */ }
    }
  }
  function hidePlot() { current = null; card.hidden = true; }
  el.close.addEventListener("click", hidePlot);

  const bump = (pct) => { if (current) setBid(Math.round(neededBid(current.view) * (1 + pct))); };
  el.b10.addEventListener("click", () => bump(0.1));
  el.b25.addEventListener("click", () => bump(0.25));
  el.bid.addEventListener("input", () => {
    const n = parseBid();
    el.bid.value = n ? fmt(n) : "";
  });
  el.bid.addEventListener("keydown", (e) => { if (e.key === "Enter") el.take.click(); });

  // The legacy main.js also listens on #plot-take / #plot-build; the HUD's own handlers do the game work.
  el.take.addEventListener("click", async () => {
    if (!current || busy) return;
    busy = true; el.take.disabled = true;
    const res = await game.bid(current.desc, parseBid(), { cityFactor });
    busy = false;
    if (!res.ok) { toast(res.error, "danger"); renderCard(); return; }
    toast("Bid placed — waiting for the auction…", "info");
  });
  el.build.addEventListener("click", async () => {
    if (!current) return;
    const res = await game.build(current.desc, "house");
    if (!res.ok) toast(res.error, "danger");
  });

  // ---------- game events ----------
  function noteStatus(view) {
    if (lastStatus.get(view.id) === view.status) return;
    lastStatus.set(view.id, view.status);
    for (const cb of stateCbs) cb(view.id, view.status);
  }
  const titleOf = (d) => (d ? describePlot(d).title : "") || d?.name || (d?.housenumber ? `Building ${d.housenumber}` : "the plot");
  game.subscribe((e) => {
    if (e.type === "plot" || e.type === "won" || e.type === "outbid" || e.type === "built") {
      noteStatus(e.plot);
      if (current && current.desc.id === e.plot.id) { current.view = e.plot; renderCard(e.type !== "outbid"); }
      const d = e.plot.descriptor;
      if (e.type === "won") toast(`You won ${titleOf(d)} for ${fmt(e.amount)}!`, "success");
      if (e.type === "outbid") toast(`${e.rival} outbid you — now ${fmt(e.amount)}. Bid again?`, "warn");
      if (e.type === "built") toast(`Built on ${titleOf(d)}`, "success");
    } else if (e.type === "player") {
      renderPlayer(e.player, true);
    } else if (e.type === "levelup") {
      toast(`Level ${e.player.level}!`, "success");
      badge.classList.remove("pop"); void badge.offsetWidth; badge.classList.add("pop");
    } else if (e.type === "reset") {
      lastStatus.clear();
    }
  });

  // ---------- toasts / stats / mode ----------
  function toast(text, kind = "info") {
    const n = document.createElement("div");
    n.className = `toast ${kind}`;
    const ico = { success: "check", warn: "warn", danger: "danger", info: "info" }[kind] ?? "info";
    n.innerHTML = `${icon(ico, 22)}<span></span>`;
    n.lastChild.textContent = text;
    toastsEl.append(n);
    while (toastsEl.children.length > 4) toastsEl.firstChild.remove();
    const out = () => { n.classList.add("out"); setTimeout(() => n.remove(), 350); };
    setTimeout(out, kind === "danger" || kind === "warn" ? 5000 : 3500);
    n.addEventListener("click", out);
  }

  function setStats({ chunks = 0, loading = 0 } = {}) {
    statsEl.hidden = !loading;
    if (loading) statsEl.innerHTML = `<span class="spin"></span>Loading city… ${loading}`;
    statsEl.title = `${chunks} chunks loaded`;
  }
  let wxKind = "";
  /** Weather pill for the view centre: { kind: icon name, label, text }. Pass null to hide. */
  function setWeather(w) {
    const pill = t("wxpill");
    pill.hidden = !w;
    if (!w) return;
    if (w.kind !== wxKind) { wxKind = w.kind; t("wxicon").innerHTML = icon(w.kind, 26); }
    t("wxtemp").textContent = w.text;
    pill.title = w.label;
  }
  function setCity(name) { city = name || "Earth"; t("city").textContent = city; if (current) renderCard(); }
  function setMode(m) {
    mode = m === "city" ? "city" : "globe";
    document.body.dataset.mode = mode;
    if (mode === "globe") hidePlot();
  }
  setMode(document.body.dataset.mode);

  return {
    showPlot, hidePlot, setCity, setMode, setStats, toast, setWeather,
    onTool(cb) { toolCbs.add(cb); return () => toolCbs.delete(cb); },
    onPlotStateChange(cb) { stateCbs.add(cb); return () => stateCbs.delete(cb); },
    /** Resolve statuses for plots newly in view and fire onPlotStateChange for each. */
    async syncPlots(plots, opts = {}) {
      const cf = opts.cityFactor ?? cityFactor;
      for (const p of plots) noteStatus(await game.getPlot(p, { cityFactor: cf }));
    },
    setCityFactor(f) { cityFactor = f || 1; },
    get tool() { return tool; },
    setTool: (id) => setTool(id),
    destroy() { clearInterval(clockTimer); },
  };
}

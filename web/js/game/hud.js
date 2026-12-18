// Session HUD: spectator chrome, search, auth, plot card, panel toolbar.
import { icon } from "./icons.js";
import { clock } from "../clock.js";
import { clockText } from "./localtime.js";
import { onLangChange, t, getLang, setLang, bindLanguageSelect } from "../i18n.js";
import { api, probeApi } from "../net/api.js";
import { anchorOf, gameNowMs, travelProgress } from "../layers/logic.js";
import { isDevHost, probeDelay } from "../net/backend.js";
import { rt, setBackendMode } from "../net/rt.js";
import { isMocking, completeMockLogin } from "../net/mock.js";
import { formatCoins, loadConfig, localeTag, store } from "./store.js";
import { createPlotCard } from "./plotcard.js";
import { createOnboarding } from "./onboarding.js";
import {
  bindPanelHost, bumpInbox, closePanel, hasPanel, openPanel, panelForHotkey, registerPanel, renderToolbar,
} from "./panels-registry.js";
import "./panels/index.js";
import "./messages.js";
import "../net/messages.js";

const SHELLS = [
  ["avatar", "4", "user", "hud.tool.avatar", true],
  ["today", "5", "star", "hud.tool.today", true],
  ["diary", "6", "map", "hud.tool.diary", true],
  ["places", "", "flag", "hud.tool.places", true],
  ["business", "7", "build", "hud.tool.business", true],
  ["rentals", "8", "plot", "hud.tool.rentals", true],
  ["wallet", "9", "coin", "hud.tool.wallet", true],
  ["civic", "", "city", "hud.tool.civic", false],
  ["inbox", "", "info", "hud.tool.inbox", true],
];
for (const [id, hotkey, ico, titleKey, requiresAuth] of SHELLS) {
  if (hasPanel(id)) continue;
  registerPanel({
    id,
    icon: icon(ico, 34),
    titleKey,
    toolbar: true,
    requiresAuth,
    hotkey: hotkey || undefined,
    mount(el, ctx) {
      const p = document.createElement("p");
      p.className = "panel-placeholder";
      p.textContent = ctx.t("hud.panelSoon");
      el.replaceChildren(p);
    },
    unmount() {},
  });
}

const FIND = `<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><circle cx="12" cy="12" r="4" fill="none" stroke="#e5534b" stroke-width="2"/><path d="M12 2v4M12 18v4M2 12h4M18 12h4" stroke="#3a8dde" stroke-width="2" stroke-linecap="round"/></svg>`;
const BADGE = `<svg viewBox="0 0 64 64" width="56" height="56" aria-hidden="true"><path d="M32 3 57 17v30L32 61 7 47V17z" fill="#2a6fb5"/><path d="M32 6 54.5 18.8v26.4L32 58 9.5 45.2V18.8z" fill="#3a8dde" stroke="#fff" stroke-width="3"/><path d="M32 9 51 19.8 32 30 13 19.8z" fill="#fff" opacity=".22"/></svg>`;

const MONEY_FIELDS = ["top_bid", "price", "amount", "rent_per_day", "fire_sale_price", "repair_cost", "wage_per_hour"];

function isServerPlot(plot) {
  return !!(plot && typeof plot.plot_id === "string" && plot.status != null && !plot.plot_id.startsWith("p:"));
}

function legacyToPlot(d) {
  const addr = d.street && d.housenumber ? `${d.street} ${d.housenumber}` : (d.housenumber ? `No. ${d.housenumber}` : "");
  return {
    plot_id: d.id || "",
    kind: d.kind || "other",
    status: d.kind === "civic" ? "public" : "npc",
    area_m2: d.area_m2,
    height_m: d.height_m,
    slope_deg: d.slope_deg,
    buildable: d.buildable !== false,
    address: d.name || addr,
    category: d.category || null,
    civic_kind: d.kind === "civic" ? (d.category || null) : null,
    businesses: (d.businesses || []).map((b) => ({ name: b.name, category: b.cat || b.category, npc: true })),
    owner: null,
    value: null,
    quote: null,
  };
}

/** Kept so older imports still resolve. Mesh descriptors are not server plots. */
export function describePlot(d) {
  const biz = (d?.businesses || [])[0];
  return {
    kicker: d?.kind || "plot",
    title: biz?.name || d?.name || d?.kind || "plot",
    subtitle: "",
    business: !!biz,
    jobs: [],
    primaryIdx: biz ? 0 : -1,
  };
}

export function createHud({ root = document.body } = {}) {
  const $ = (sel) => root.querySelector(sel);
  const top = $("#hud-top");
  const toolsEl = $("#hud-tools");
  const toastsEl = $("#hud-toasts");
  const statsEl = $("#hud-stats");
  const plotEl = $("#plot");
  const searchForm = $("#hud-search");
  const searchInput = $("#search-q");
  const searchList = $("#search-list");
  const auth = $("#auth-modal");
  const away = $("#away-modal");
  const drawer = $("#panel-drawer");
  const placePop = $("#place-pop");
  const settingsPop = $("#settings-pop");

  let flyCb = null;
  let selectCb = null;
  let mode = "globe";
  let lastCoins = null;
  let wxKind = "";
  let searchGen = 0;
  let searchTimer = 0;

  top.innerHTML = `
    <div class="badge-wrap">
      <div class="level-badge" data-k="badge">
        ${BADGE}
        <span class="lvl" data-k="level">—</span>
        <span class="lvl-cap" data-k="lvlcap">${t("hud.levelShort")}</span>
      </div>
      <div class="player-info panel">
        <span class="pname" data-k="name"></span>
        <span class="xpbar" data-k="xpwrap"><i data-k="xp"></i></span>
        <span class="xptxt" data-k="xptxt"></span>
        <button type="button" class="btn btn-green hud-register" data-k="register"></button>
      </div>
    </div>
    <div class="top-right">
      <div class="pill coin" data-k="coinpill">${icon("coin", 26)}<b data-k="coins">—</b></div>
      <div class="pill" data-k="ownedpill">${icon("plot", 22)}<b data-k="owned">—</b></div>
      <div class="pill city">${icon("city", 22)}<b data-k="city"></b></div>
      <div class="pill wx" data-k="wxpill" hidden><span data-k="wxicon"></span><b data-k="wxtemp"></b></div>
      <div class="pill clock">${icon("clock", 22)}<b data-k="clock">—</b></div>
      <button class="round-btn" type="button" data-k="findme">${FIND}</button>
      <button class="round-btn" type="button" data-k="mapbtn">${icon("map", 24)}</button>
      <button class="round-btn" type="button" data-k="setbtn">${icon("gear", 24)}</button>
    </div>`;

  const node = (k) => top.querySelector(`[data-k="${k}"]`);

  function toast(textOrKey, kind = "info", params) {
    const text = t(textOrKey, params);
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

  function flyTo(target) {
    if (flyCb) flyCb(target);
    else if (target?.name) toast("hud.flewTo", "info", { name: target.name });
  }

  function selectPlotId(id) {
    if (selectCb) selectCb(id);
    else {
      api.plot(id).then((p) => showPlot(p)).catch((e) => toast(e.key || "err.network", "danger", e.params));
    }
  }

  const card = createPlotCard({
    el: plotEl,
    api,
    store,
    toast,
    openPanel,
    openAuth: () => { auth.hidden = false; auth.querySelector("input")?.focus(); },
  });
  const onboarding = createOnboarding({ root, api, store, flyTo, toast });
  onLangChange(() => {
    renderChrome();
    onboarding.refresh();
    card.redraw();
  });

  bindPanelHost({
    api,
    rt,
    toolbar: toolsEl,
    drawer,
    body: $("#drawer-body"),
    title: $("#drawer-title"),
    close: $("#drawer-close"),
    toast,
    flyTo,
    selectPlotId,
    openAuth: () => { auth.hidden = false; },
  });

  function hoursNext(seniority, hours) {
    const cfg = store.get().config?.professions?.seniority;
    const regular = cfg?.regular?.hours ?? 160;
    const senior = cfg?.senior?.hours ?? 800;
    if (seniority === "senior") return { pct: 100, label: t("hud.hours", { hours }) };
    if (seniority === "regular") {
      const span = Math.max(1, senior - regular);
      return { pct: Math.min(100, ((hours - regular) / span) * 100), label: `${hours}/${senior}` };
    }
    return { pct: Math.min(100, (hours / regular) * 100), label: `${hours}/${regular}` };
  }

  function renderPlayer() {
    const s = store.get();
    const spec = s.spectator || !s.me;
    document.body.classList.toggle("is-spectator", !!spec);
    const me = s.me;
    const avatar = me?.avatar;
    node("level").textContent = spec ? "—" : String({ junior: 1, regular: 2, senior: 3 }[avatar?.seniority] || 1);
    node("lvlcap").textContent = spec ? t("hud.levelShort") : t("hud.seniority." + (avatar?.seniority || "junior")).slice(0, 3).toUpperCase();
    node("name").textContent = spec ? t("hud.spectator") : (me.account?.display_name || "—");
    const xp = spec ? null : hoursNext(avatar?.seniority || "junior", avatar?.hours_worked || 0);
    node("xpwrap").hidden = spec;
    node("xptxt").hidden = spec;
    if (xp) {
      node("xp").style.width = `${xp.pct}%`;
      node("xptxt").textContent = xp.label;
    }
    const coins = spec ? null : me.wallet?.balance;
    node("coins").textContent = spec ? "—" : formatCoins(coins);
    const pill = node("coinpill");
    if (!spec && lastCoins != null && coins !== lastCoins) {
      pill.classList.remove("bump");
      void pill.offsetWidth;
      pill.classList.add("bump");
    }
    lastCoins = coins;
    const owned = me?.holdings?.length || 0;
    node("owned").textContent = spec ? "—" : String(owned);
    node("register").hidden = !spec;
    node("findme").disabled = spec || !Number.isFinite(avatar?.lon);
    const signOut = $("#sign-out");
    if (signOut) signOut.hidden = spec;
  }

  function renderCity() {
    const city = store.get().city;
    node("city").textContent = city?.name || "—";
    renderClock();
  }

  function renderClock() {
    const [lon, lat] = store.get().view?.center || [];
    const r = clockText(clock.now(), { tz: store.get().city?.tz, lon, lat, locale: localeTag() });
    node("clock").textContent = r ? r.text : "—";
    const pill = top.querySelector(".pill.clock");
    pill.title = r?.approx ? `${t("hud.clock")} (${t("hud.clockApprox")})` : t("hud.clock");
  }

  function renderChrome() {
    node("register").textContent = t("hud.register");
    node("findme").title = t("hud.findMe");
    node("findme").setAttribute("aria-label", t("hud.findMe"));
    node("mapbtn").title = t("hud.places");
    node("mapbtn").setAttribute("aria-label", t("hud.places"));
    node("setbtn").title = t("hud.settings");
    node("setbtn").setAttribute("aria-label", t("hud.settings"));
    node("coinpill").title = t("hud.coins");
    node("ownedpill").title = t("hud.owned");
    node("badge").title = t("hud.level");
    top.querySelector(".pill.city").title = t("hud.city");
    renderClock();
    if (searchInput) searchInput.placeholder = t("hud.search");
    if (searchInput) searchInput.setAttribute("aria-label", t("hud.search"));
    const full = root.querySelector(".attr-full");
    if (full) full.textContent = t("hud.attribution");
    const authTitle = auth?.querySelector("[data-auth='title']");
    if (authTitle) authTitle.textContent = t("hud.authTitle");
    const emailLabel = auth?.querySelector("[data-auth='email-label']");
    if (emailLabel) emailLabel.textContent = t("hud.email");
    const langLabel = auth?.querySelector("[data-auth='lang-label']");
    if (langLabel) langLabel.textContent = t("hud.language");
    const send = auth?.querySelector("[data-auth='send']");
    if (send) send.textContent = t("hud.sendLink");
    const dev = auth?.querySelector("[data-auth='dev']");
    if (dev) dev.textContent = t("hud.devLink");
    const mail = auth?.querySelector("[data-auth='mailpit']");
    if (mail) mail.textContent = t("net.mailpit");
    const sent = auth?.querySelector("[data-auth='sent']");
    if (sent && !sent.hidden) sent.textContent = t("net.checkInbox");
    const awayTitle = away?.querySelector("[data-away='title']");
    if (awayTitle) awayTitle.textContent = t("hud.awayTitle");
    const carry = away?.querySelector("[data-away='carry']");
    if (carry) carry.textContent = t("hud.carryOn");
    const fresh = away?.querySelector("[data-away='fresh']");
    if (fresh) fresh.textContent = t("hud.freshStart");
    const signOut = $("#sign-out");
    if (signOut) signOut.textContent = t("hud.signOut");
    const close = $("#drawer-close");
    if (close) {
      close.innerHTML = icon("close", 14);
      close.setAttribute("aria-label", t("hud.close"));
    }
    const authClose = auth?.querySelector("[data-auth='close']");
    if (authClose) {
      authClose.innerHTML = icon("close", 14);
      authClose.setAttribute("aria-label", t("hud.close"));
    }
    const lang = auth?.querySelector("[data-auth='lang']");
    if (lang) lang.value = getLang();
    renderPlayer();
    renderCity();
    renderToolbar();
  }

  function fillAway(summary) {
    const body = away.querySelector("[data-away='body']");
    if (!body || !summary) return;
    const since = summary.since ? new Intl.DateTimeFormat(localeTag(), { dateStyle: "medium" }).format(new Date(summary.since)) : "—";
    body.textContent = t("hud.awayBody", {
      since,
      sold: (summary.sold || []).length,
      demolished: (summary.demolished || []).length,
      escrow: formatCoins(summary.escrow || 0),
    });
  }

  node("register").addEventListener("click", () => { auth.hidden = false; auth.querySelector("input")?.focus(); });
  node("findme").addEventListener("click", () => {
    const avatar = store.get().me?.avatar;
    if (!avatar || !Number.isFinite(avatar.lon)) return;
    const spot = { lon: avatar.lon, lat: avatar.lat };
    // On a trip the avatar is on the route, not at its start.
    if (avatar.travel) travelProgress(avatar.travel, gameNowMs(anchorOf(avatar), Date.now()), spot);
    flyTo({ lon: spot.lon, lat: spot.lat, zoom: 17, name: store.get().me?.account?.display_name });
  });

  function togglePop(pop, other) {
    if (!pop || !other) return;
    other.hidden = true;
    pop.hidden = !pop.hidden;
  }
  node("mapbtn").addEventListener("click", (e) => { e.stopPropagation(); togglePop(placePop, settingsPop); });
  node("setbtn").addEventListener("click", (e) => { e.stopPropagation(); togglePop(settingsPop, placePop); });
  document.addEventListener("pointerdown", (e) => {
    if (placePop && !placePop.hidden && !placePop.contains(e.target) && !node("mapbtn").contains(e.target)) placePop.hidden = true;
    if (settingsPop && !settingsPop.hidden && !settingsPop.contains(e.target) && !node("setbtn").contains(e.target)) settingsPop.hidden = true;
    if (searchList && !searchForm?.contains(e.target)) searchList.hidden = true;
  });

  auth?.querySelector("[data-auth='close']")?.addEventListener("click", () => { auth.hidden = true; });
  bindLanguageSelect(auth?.querySelector("[data-auth='lang']"));
  auth?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const email = auth.querySelector("[data-auth='email']").value.trim();
    const locale = auth.querySelector("[data-auth='lang']").value;
    const err = auth.querySelector("[data-auth='error']");
    err.hidden = true;
    if (!email.includes("@")) {
      err.hidden = false;
      err.textContent = t("err.validation", { field: "email" });
      return;
    }
    try {
      await setLang(locale);
    } catch { /* keep the catalogue that is already loaded */ }
    try {
      await api.magicLink(email, locale);
    } catch (ex) {
      err.hidden = false;
      err.textContent = t(ex.key || "err.network", ex.params);
      return;
    }
    auth.querySelector("[data-auth='sent']").hidden = false;
    auth.querySelector("[data-auth='sent']").textContent = t("net.checkInbox");
    const mail = auth.querySelector("[data-auth='mailpit']");
    if (mail) mail.hidden = !(typeof location !== "undefined" && isDevHost(location.hostname));
    const dev = auth.querySelector("[data-auth='dev']");
    if (dev) dev.hidden = !isMocking();
  });
  auth?.querySelector("[data-auth='dev']")?.addEventListener("click", async () => {
    if (!completeMockLogin()) return;
    auth.hidden = true;
    try { await store.refreshMe(); } catch { /* stay */ }
  });

  away?.querySelector("[data-away='carry']")?.addEventListener("click", () => chooseReturn("carry_on"));
  away?.querySelector("[data-away='fresh']")?.addEventListener("click", () => chooseReturn("fresh_start"));
  async function chooseReturn(choice) {
    try {
      const me = await api.returnChoice(choice);
      store.set({ me, spectator: false });
      away.hidden = true;
    } catch (e) {
      toast(e.key || "err.network", "danger", e.params);
    }
  }

  $("#sign-out")?.addEventListener("click", async () => {
    try { await api.logout(); } catch { /* drop the local session anyway */ }
    settingsPop.hidden = true;
    try { await store.refreshMe(); } catch { store.set({ me: null, spectator: true }); }
  });

  if (searchForm && searchInput && searchList) {
    searchForm.addEventListener("submit", (e) => e.preventDefault());
    searchInput.addEventListener("input", () => {
      clearTimeout(searchTimer);
      const q = searchInput.value.trim();
      if (q.length < 2) { searchList.hidden = true; return; }
      searchTimer = setTimeout(async () => {
        const gen = ++searchGen;
        try {
          const rows = await api.search(q, getLang());
          if (gen !== searchGen) return;
          paintSearch(Array.isArray(rows) ? rows : []);
        } catch (e) {
          toast(e.key || "err.network", "danger", e.params);
        }
      }, 250);
    });
    searchInput.addEventListener("keydown", (e) => {
      if (e.key === "Escape") { searchList.hidden = true; return; }
      if (e.key === "Enter") {
        e.preventDefault();
        searchList.querySelector("button")?.click();
      }
    });
  }

  function paintSearch(rows) {
    searchList.replaceChildren();
    if (!rows.length) {
      const li = document.createElement("li");
      li.className = "search-empty";
      li.textContent = t("hud.searchEmpty");
      searchList.append(li);
    } else {
      for (const row of rows) {
        const li = document.createElement("li");
        const b = document.createElement("button");
        b.type = "button";
        b.textContent = row.city && row.city !== row.name ? `${row.name} · ${row.city}` : (row.name || "");
        b.addEventListener("click", () => {
          flyTo({
            lon: Number(row.lon),
            lat: Number(row.lat),
            zoom: row.kind === "city" ? 11 : 16,
            name: row.name,
          });
          searchList.hidden = true;
          searchInput.value = row.name || "";
        });
        li.append(b);
        searchList.append(li);
      }
    }
    searchList.hidden = false;
  }

  store.subscribe((state, prev) => {
    if (!prev || state.me !== prev.me || state.spectator !== prev.spectator) renderPlayer();
    if (!prev || state.city !== prev.city) renderCity();
    const me = state.me;
    if (me && me.onboarded === false && me !== prev?.me) onboarding.open();
    else if (me?.away_summary && !prev?.me?.away_summary && me.onboarded !== false) {
      fillAway(me.away_summary);
      away.hidden = false;
    }
  });

  rt.on("state", (frame) => {
    const me = store.get().me;
    if (!me) return;
    const next = { ...me };
    if (frame.wallet) next.wallet = { ...(me.wallet || {}), ...frame.wallet };
    if (frame.avatar) next.avatar = { ...(me.avatar || {}), ...frame.avatar };
    store.set({ me: next });
    if (frame.holdings_changed) store.refreshMe().catch(() => {});
  });
  rt.on("notify", (frame) => {
    if (!store.get().openPanels.has("inbox")) bumpInbox();
    const params = { ...(frame.payload || {}) };
    for (const key of MONEY_FIELDS) if (params[key] != null) params[key] = formatCoins(params[key]);
    const kind = frame.kind === "outbid" ? "warn" : "info";
    toast("net.notify." + (frame.kind || "system"), kind, params);
  });
  rt.on("hazard", (frame) => {
    const key = "net.hazard." + (frame.kind || "generic");
    toast(t(key) === key ? "net.hazard.generic" : key, "warn");
  });

  document.addEventListener("keydown", (e) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const tag = e.target?.tagName;
    if (tag === "INPUT" || tag === "SELECT" || tag === "TEXTAREA") return;
    if (e.key === "Escape") {
      if (auth && !auth.hidden) { auth.hidden = true; return; }
      if (onboarding.isOpen()) return;
      if (store.get().openPanels.size) { closePanel(); return; }
      card.hide();
      return;
    }
    if (store.get().spectator || onboarding.isOpen()) return;
    const def = panelForHotkey(e.key);
    if (def) { e.preventDefault(); openPanel(def.id); }
  });

  const clockTimer = setInterval(renderClock, 1000);

  async function showPlot(plot) {
    if (!plot) return card.hide();
    if (isServerPlot(plot)) return card.show(plot);
    if (!isMocking() && Number.isFinite(plot.lon) && Number.isFinite(plot.lat)) {
      try {
        const full = await api.plotAt(plot.lon, plot.lat);
        if (full?.plot_id) return card.show(full);
      } catch (e) {
        if (e?.status && e.status !== 404) toast(e.key || "err.network", "danger", e.params);
      }
    }
    return card.show(legacyToPlot(plot), { readOnly: true });
  }

  function setCity(city) {
    const next = typeof city === "string" ? { city_id: null, name: city } : (city || {});
    const prev = store.get().city;
    store.set({
      city: {
        ...(prev || {}),
        city_id: next.city_id ?? null,
        name: next.name || prev?.name || "",
        tz: next.tz || (next.city_id && next.city_id === prev?.city_id ? prev?.tz : null),
      },
    });
    renderCity();
    if (next.city_id == null) {
      rt.watch([]);
      return;
    }
    const neighbours = next.neighbours || next.neighbor_ids || [];
    rt.watch([next.city_id, ...neighbours]);
    if (!next.tz) {
      api.city(next.city_id).then((full) => {
        if (store.get().city?.city_id !== next.city_id && store.get().city?.city_id !== full.city_id) return;
        store.set({ city: full });
        rt.watch([full.city_id, ...(full.neighbours || full.neighbor_ids || [])]);
        renderCity();
      }).catch(() => {});
    }
  }

  function setMode(m) {
    mode = m === "city" ? "city" : "globe";
    document.body.dataset.mode = mode;
    if (mode === "globe") card.hide();
  }

  function setStats({ chunks = 0, loading = 0 } = {}) {
    if (!statsEl) return;
    statsEl.hidden = !loading;
    if (loading) statsEl.innerHTML = `<span class="spin"></span><span></span>`;
    if (loading) statsEl.lastChild.textContent = t("hud.loading", { n: loading });
    statsEl.title = String(chunks);
  }

  let wxCb = null;
  node("wxpill")?.addEventListener("click", () => wxCb?.());
  function setWeather(w) {
    const pill = node("wxpill");
    if (!pill) return;
    pill.hidden = !w;
    if (!w) return;
    if (w.kind !== wxKind) { wxKind = w.kind; top.querySelector("[data-k='wxicon']").innerHTML = icon(w.kind, 26); }
    top.querySelector("[data-k='wxtemp']").textContent = w.text;
    pill.title = w.label || "";
  }

  renderChrome();
  setMode(document.body.dataset.mode || "globe");

  // The API never falls back to a fake game. When it is unreachable the page
  // stays a spectator, shows a banner and probes /health with backoff.
  const netBanner = document.getElementById("net-banner");
  let probing = false;
  function setNetDown(down) {
    if (netBanner) netBanner.hidden = !down;
    if (down) void probeUntilUp();
  }
  async function probeUntilUp() {
    if (probing) return;
    probing = true;
    for (let attempt = 0; ; attempt++) {
      await new Promise((r) => setTimeout(r, probeDelay(attempt)));
      if (await probeApi()) break;
    }
    probing = false;
    await boot();
  }
  async function boot() {
    let down = false;
    try {
      if (!isMocking()) setBackendMode("live");
      rt.connect();
      const config = await loadConfig();
      if (!config && !isMocking()) down = true;
      try { await store.refreshMe(); } catch { store.set({ me: null, spectator: true }); down = true; }
      if (isMocking()) toast("net.preview", "info");
    } catch (e) {
      down = true;
      toast(e?.key || "err.internal", "danger", e?.params);
    }
    setNetDown(down);
  }
  void boot();

  return {
    showPlot,
    hidePlot: () => card.hide(),
    setCity,
    setMode,
    setStats,
    toast,
    setWeather,
    onWeatherClick(cb) { wxCb = cb; },
    onFlyTo(cb) { flyCb = cb; return () => { if (flyCb === cb) flyCb = null; }; },
    onSelectPlotId(cb) { selectCb = cb; return () => { if (selectCb === cb) selectCb = null; }; },
    selectPlotId,
    onPlotStateChange() { return () => {}; },
    async syncPlots() {},
    setCityFactor() {},
    onTool() { return () => {}; },
    setTool() {},
    get tool() { return "inspect"; },
    destroy() { clearInterval(clockTimer); },
  };
}

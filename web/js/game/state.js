// Client-side game state with a server-shaped async API.
// Today: localStorage + simulated auctions. Later: swap for a WebSocket client
// exposing the same surface (player, getPlot, bid, build, subscribe).
// This is the only module that touches storage.

import { t } from "../i18n.js";
import { priceMultiplier } from "../city/poi-categories.js";

const STORAGE_KEY = "pocity.game";
const VERSION = 1;
const RIVAL_SHARE = 0.07;
const RIVAL_NAMES = [
  "Mayor Kovács", "Mayor Nakamura", "Mayor Okafor", "Mayor Lindqvist", "Mayor Duarte",
  "Mayor Petrov", "Mayor Haddad", "Mayor Moreau", "Mayor Sato", "Mayor Brennan",
  "Mayor Silva", "Mayor Novak",
];
const GAME_DAY_MS = 24 * 60 * 1000; // one game day = 24 real minutes

function hash(str) {
  let h = 2166136261;
  for (let i = 0; i < str.length; i++) {
    h ^= str.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

const rivalFor = (id) => RIVAL_NAMES[hash(`owner:${id}`) % RIVAL_NAMES.length];
const isRivalPlot = (id) => (hash(`rival:${id}`) % 1000) / 1000 < RIVAL_SHARE;
const xpNeeded = (level) => 100 + (level - 1) * 80;

function load() {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return null;
    const data = JSON.parse(raw);
    return data && data.version === VERSION ? data : null;
  } catch {
    return null;
  }
}

function fresh() {
  return {
    version: VERSION,
    startedAt: Date.now(),
    player: { name: "Mayor Pocket", coins: 250000, escrow: 0, level: 1, xp: 0 },
    plots: {}, // id -> { status, owner, topBid, myBid, minBid, built, title }
  };
}

export function createGameState() {
  let data = load() ?? fresh();
  const descriptors = new Map();
  const listeners = new Set();
  const timers = new Map();

  const save = () => {
    try { localStorage.setItem(STORAGE_KEY, JSON.stringify(data)); } catch { /* storage unavailable */ }
  };
  const emit = (event) => { for (const cb of [...listeners]) { try { cb(event); } catch (e) { console.error(e); } } };

  const playerView = () => {
    const p = data.player;
    const owned = Object.values(data.plots).filter((r) => r.status === "owned" || r.status === "built").length;
    return {
      name: p.name, coins: p.coins, available: p.coins - p.escrow, escrow: p.escrow,
      level: p.level, xp: p.xp, xpNext: xpNeeded(p.level), owned,
    };
  };

  function addXp(n) {
    const p = data.player;
    p.xp += n;
    let leveled = false;
    while (p.xp >= xpNeeded(p.level)) { p.xp -= xpNeeded(p.level); p.level += 1; leveled = true; }
    return leveled;
  }

  function describe(input) {
    if (typeof input === "string") return descriptors.get(input) ?? { id: input, area_m2: 100 };
    descriptors.set(input.id, input);
    return input;
  }

  const minBidFor = (d, cityFactor) => Math.max(1000, Math.round((d.area_m2 ?? 100) * 12 * (cityFactor ?? 1) * priceMultiplier(d)));
  const buildCostFor = (d) => Math.max(5000, Math.round((d.area_m2 ?? 100) * 40));

  function view(d, cityFactor) {
    const rec = data.plots[d.id];
    let status = rec?.status ?? "free";
    let owner = rec?.owner ?? null;
    if (d.kind === "civic") status = "public"; // schools, hospitals ...: never for sale
    else if (!rec && isRivalPlot(d.id)) { status = "rival"; owner = rivalFor(d.id); }
    const minBid = rec?.minBid ?? minBidFor(d, cityFactor);
    const rivalTop = status === "rival" && !rec ? Math.round(minBid * 1.1) : null;
    return {
      id: d.id, status, owner, minBid,
      topBid: rec?.topBid ?? rivalTop,
      myBid: rec?.myBid ?? null,
      built: rec?.built ?? null,
      buildCost: buildCostFor(d),
      descriptor: d,
    };
  }

  function setRecord(id, patch) {
    data.plots[id] = { ...(data.plots[id] ?? {}), ...patch };
    return data.plots[id];
  }

  function emitPlot(id, extra = {}) {
    const d = descriptors.get(id) ?? { id, area_m2: 100 };
    emit({ type: "plot", plot: view(d), ...extra });
    emit({ type: "player", player: playerView() });
  }

  function scheduleResolve(id, delay = 4000 + Math.random() * 4000) {
    clearTimeout(timers.get(id));
    timers.set(id, setTimeout(() => resolve(id), delay));
  }

  function resolve(id) {
    timers.delete(id);
    const rec = data.plots[id];
    if (!rec || rec.status !== "bidding") return;
    const p = data.player;
    p.escrow = Math.max(0, p.escrow - rec.myBid);
    if (Math.random() < 0.25) {
      const rival = RIVAL_NAMES[Math.floor(Math.random() * RIVAL_NAMES.length)];
      const topBid = Math.round(rec.myBid * (1.1 + Math.random() * 0.2));
      setRecord(id, { status: "free", topBid, myBid: null, lastRival: rival });
      save();
      emitPlot(id, { type: "outbid", rival, amount: topBid });
      return;
    }
    p.coins -= rec.myBid;
    const paid = rec.myBid;
    setRecord(id, { status: "owned", owner: p.name, topBid: paid, paid });
    const leveled = addXp(40 + Math.min(60, Math.round((descriptors.get(id)?.area_m2 ?? 100) / 20)));
    save();
    emitPlot(id, { type: "won", amount: paid });
    if (leveled) emit({ type: "levelup", player: playerView() });
  }

  // Resume auctions that were pending when the page closed.
  for (const [id, rec] of Object.entries(data.plots)) {
    if (rec.status === "bidding") scheduleResolve(id, 2000 + Math.random() * 3000);
  }

  return {
    get player() { return playerView(); },

    /** In-game clock derived from real time: { day, hour, minute }. */
    clock() {
      const t = Math.max(0, Date.now() - data.startedAt);
      const frac = (t % GAME_DAY_MS) / GAME_DAY_MS;
      const mins = Math.floor(frac * 24 * 60);
      return { day: Math.floor(t / GAME_DAY_MS) + 1, hour: Math.floor(mins / 60), minute: mins % 60 };
    },

    /** plot: renderer descriptor object, or an id registered earlier. */
    async getPlot(plot, { cityFactor = 1 } = {}) {
      return view(describe(plot), cityFactor);
    },

    async bid(plot, amount, { cityFactor = 1 } = {}) {
      const d = describe(plot);
      const v = view(d, cityFactor);
      const fail = (error) => ({ ok: false, plot: v, error });
      amount = Math.round(Number(amount));
      if (!Number.isFinite(amount)) return fail("Enter a bid amount.");
      if (v.status === "public") return fail(t("plot.noBuyCivic"));
      if (v.status === "rival") return fail(`${v.owner} owns this plot.`);
      if (v.status === "owned" || v.status === "built") return fail("You already own this plot.");
      if (v.status === "bidding") return fail("Your bid is already pending.");
      if (amount < v.minBid) return fail(`Minimum bid is ${v.minBid.toLocaleString("en-US")}.`);
      if (v.topBid != null && amount <= v.topBid) return fail(`Beat the top bid of ${v.topBid.toLocaleString("en-US")}.`);
      const p = data.player;
      if (p.coins - p.escrow < amount) return fail("Not enough coins.");
      p.escrow += amount;
      setRecord(d.id, { status: "bidding", myBid: amount, minBid: v.minBid });
      save();
      scheduleResolve(d.id);
      emitPlot(d.id);
      return { ok: true, plot: view(d) };
    },

    async build(plot, kind = "house") {
      const d = describe(plot);
      const v = view(d);
      const fail = (error) => ({ ok: false, plot: v, error });
      if (v.status !== "owned") return fail("You can only build on plots you own.");
      if (d.buildable === false) return fail("This plot is too steep to build on.");
      const p = data.player;
      if (p.coins - p.escrow < v.buildCost) return fail("Not enough coins.");
      p.coins -= v.buildCost;
      setRecord(d.id, { status: "built", built: kind });
      const leveled = addXp(60);
      save();
      emitPlot(d.id, { type: "built", kind });
      if (leveled) emit({ type: "levelup", player: playerView() });
      return { ok: true, plot: view(d) };
    },

    /** cb({ type: 'plot'|'won'|'outbid'|'built'|'player'|'levelup', plot?, player?, ... }); returns unsubscribe. */
    subscribe(cb) { listeners.add(cb); return () => listeners.delete(cb); },

    reset() {
      for (const t of timers.values()) clearTimeout(t);
      timers.clear();
      data = fresh();
      save();
      emit({ type: "reset", player: playerView() });
      emit({ type: "player", player: playerView() });
    },
  };
}

// In-memory API and realtime stand-in until T11 and T17 are up.
// hud-demo installs it on purpose. The live page installs it when /health fails.
import { ApiError, setApiTransport } from "./api.js";
import { pushRtFrame, setBackendMode } from "./rt.js";

const GRANT = 100_000; // 1000 coins, in centi-coins
const CITY_ID = 1244004;

const NAMES = {
  en: {
    adj: { sunny: "Sunny", brave: "Brave", quiet: "Quiet", swift: "Swift", kind: "Kind" },
    noun: { bear: "Bear", river: "River", maple: "Maple", fox: "Fox", owl: "Owl" },
  },
  hu: {
    adj: { sunny: "Napos", brave: "Bátor", quiet: "Csendes", swift: "Gyors", kind: "Kedves" },
    noun: { bear: "Medve", river: "Folyó", maple: "Juhar", fox: "Róka", owl: "Bagoly" },
  },
};

const PROFESSIONS = [
  { id: "barista", isco: "5131", education: "none", wage_per_hour_hint: 1500, workplaces: ["cafe"] },
  { id: "cook", isco: "5120", education: "vocational", wage_per_hour_hint: 1800, workplaces: ["restaurant"] },
  { id: "shop_assistant", isco: "5223", education: "none", wage_per_hour_hint: 1400, workplaces: ["groceries"] },
  { id: "nurse", isco: "2221", education: "degree", wage_per_hour_hint: 3200, workplaces: ["hospital", "clinic"] },
  { id: "teacher", isco: "2341", education: "degree", wage_per_hour_hint: 2800, workplaces: ["school"] },
  { id: "librarian", isco: "2622", education: "degree", wage_per_hour_hint: 2200, workplaces: ["library"] },
];

const PLACES = [
  { name: "Budapest", lon: 19.040236, lat: 47.497912, kind: "city", city: "Budapest" },
  { name: "Vienna", lon: 16.373819, lat: 48.208174, kind: "city", city: "Vienna" },
  { name: "Paris", lon: 2.352222, lat: 48.856614, kind: "city", city: "Paris" },
  { name: "Váci utca", lon: 19.0535, lat: 47.493, kind: "street", city: "Budapest" },
  { name: "Andrássy út", lon: 19.062, lat: 47.505, kind: "street", city: "Budapest" },
  { name: "Heroes' Square", lon: 19.077, lat: 47.515, kind: "place", city: "Budapest" },
];

let installed = false;
let failBuyable = false;
let seq = 1;
let pending = null;
const accounts = new Map();
let sessionEmail = null;
const notifications = [];

function nid() {
  seq += 1;
  return `n${seq}`;
}

function nowIso() {
  return new Date().toISOString();
}

function freshAccount(email, locale) {
  return {
    email,
    account_id: `acc-${nid()}`,
    locale: locale || "en",
    created_at: nowIso(),
    onboarded: false,
    display_name: "",
    name_parts: null,
    wallet: { balance: 0, escrow: 0, deposit: 0 },
    avatar: null,
    holdings: [],
    businesses: [],
    away_summary: null,
    plots: new Map(),
  };
}

function current() {
  if (!sessionEmail) return null;
  return accounts.get(sessionEmail) || null;
}

function requireUser() {
  const acc = current();
  if (!acc) throw new ApiError(401, "unauthorized", "err.unauthorized", {});
  return acc;
}

function meOf(acc) {
  return {
    account: {
      account_id: acc.account_id,
      display_name: acc.display_name,
      locale: acc.locale,
      created_at: acc.created_at,
    },
    onboarded: acc.onboarded,
    wallet: { ...acc.wallet },
    avatar: acc.avatar ? { ...acc.avatar, needs: { ...acc.avatar.needs } } : null,
    holdings: acc.holdings.map((h) => ({ ...h })),
    businesses: acc.businesses.map((b) => ({ ...b })),
    away_summary: acc.away_summary,
  };
}

function pushState(acc) {
  pushRtFrame({ t: "state", wallet: { ...acc.wallet }, avatar: acc.avatar ? { ...acc.avatar } : undefined });
}

function seedWorldPlots() {
  const plots = new Map();
  const base = [
    { plot_id: "w100", kind: "residential", status: "npc", area_m2: 86, height_m: 12, address: "Kertész utca 4", value: 40_000, category: null, lon: 19.045, lat: 47.498 },
    { plot_id: "w101", kind: "commercial", status: "npc", area_m2: 140, height_m: 16, address: "Váci utca 12", value: 90_000, category: "cafe", lon: 19.053, lat: 47.493 },
    { plot_id: "w103", kind: "residential", status: "owned", area_m2: 70, height_m: 18, address: "Ráday utca 8", value: 60_000, category: null, lon: 19.062, lat: 47.486, owner: { account_id: "npc-other", display_name: "Quiet Fox" }, listing: { ask_price: 62_000 } },
    { plot_id: "w104", kind: "commercial", status: "owned", area_m2: 110, height_m: 14, address: "Király utca 22", value: 80_000, category: "pharmacy", lon: 19.06, lat: 47.501, auction: { auction_id: "a104", min_bid: 50_000, top_bid: 52_000, ends_at: new Date(Date.now() + 3600_000).toISOString() } },
    { plot_id: "w105", kind: "residential", status: "bankrupt", area_m2: 95, height_m: 20, address: "Nagymező utca 3", value: 30_000, category: null, lon: 19.058, lat: 47.504, bankrupt: { since: nowIso(), fire_sale_price: 12_000, auction_id: "a105" }, auction: { auction_id: "a105", min_bid: 12_000, top_bid: null, ends_at: new Date(Date.now() + 7200_000).toISOString() } },
    { plot_id: "w106", kind: "civic", status: "public", area_m2: 2400, height_m: 28, address: "Kossuth Lajos tér 1", value: 0, category: null, civic_kind: "townhall", lon: 19.045, lat: 47.507 },
  ];
  for (const row of base) plots.set(row.plot_id, decorate(row));
  return plots;
}

const worldPlots = seedWorldPlots();

function decorate(row) {
  const value = row.value ?? 40_000;
  const plot = {
    plot_id: row.plot_id,
    city_id: CITY_ID,
    kind: row.kind,
    status: row.status,
    area_m2: row.area_m2,
    height_m: row.height_m,
    levels: Math.max(1, Math.round((row.height_m || 6) / 3)),
    address: row.address || "",
    slope_deg: row.slope_deg ?? 2.4,
    buildable: row.buildable !== false,
    category: row.category ?? null,
    civic_kind: row.civic_kind ?? null,
    businesses: row.businesses || (row.category ? [{ poi_id: `n-${row.plot_id}`, name: row.address, category: row.category, npc: true }] : []),
    owner: row.owner ?? null,
    value,
    quote: row.kind === "civic" ? null : {
      buy: value,
      sell_back: Math.round(value * 0.85),
      rent_per_day: Math.max(100, Math.round(value * 0.055 / 365)),
    },
    condition: 0.92,
    damage: row.status === "bankrupt" ? 0.4 : 0,
    insured: !!row.insured,
    bankrupt: row.bankrupt ?? null,
    listing: row.listing ?? null,
    auction: row.auction ?? null,
    rental: row.rental ?? null,
    lon: row.lon,
    lat: row.lat,
  };
  return plot;
}

function clonePlot(plot) {
  return JSON.parse(JSON.stringify(plot));
}

function plotById(id) {
  const acc = current();
  if (acc?.plots.has(id)) return acc.plots.get(id);
  if (worldPlots.has(id)) return worldPlots.get(id);
  return null;
}

function homesAround(lon, lat) {
  const rentals = [];
  const buyable = [];
  for (let i = 0; i < 10; i++) {
    const plotLon = lon + (i - 4) * 0.004;
    const plotLat = lat + ((i % 3) - 1) * 0.003;
    rentals.push({
      rental_id: `rent-${i}`,
      plot_id: `w-rent-${i}`,
      unit_no: i + 1,
      lon: plotLon,
      lat: plotLat,
      rent_per_day: (80 + i * 12) * 100,
      area_m2: 36 + i * 6,
      npc: true,
    });
  }
  for (let i = 0; i < 5; i++) {
    const value = (400 + i * 80) * 100;
    buyable.push({
      plot_id: `w-buy-${i}`,
      lon: lon + i * 0.003,
      lat: lat - 0.002,
      value,
      buy: value,
      area_m2: 70 + i * 10,
      kind: "residential",
      address: `Home lane ${i + 1}`,
    });
  }
  return { rentals, buyable };
}

function ensureOwned(acc, plotId, patch) {
  const existing = worldPlots.get(plotId) || acc.plots.get(plotId);
  const plot = decorate({
    ...(existing || {}),
    plot_id: plotId,
    kind: existing?.kind || "residential",
    status: "owned",
    value: existing?.value || patch?.value || 40_000,
    address: existing?.address || patch?.address || plotId,
    lon: patch?.lon ?? existing?.lon,
    lat: patch?.lat ?? existing?.lat,
    owner: { account_id: acc.account_id, display_name: acc.display_name || "You" },
    listing: null,
    auction: null,
    bankrupt: null,
    ...patch,
    status: "owned",
  });
  plot.owner = { account_id: acc.account_id, display_name: acc.display_name || "You" };
  acc.plots.set(plotId, plot);
  if (!acc.holdings.some((h) => h.plot_id === plotId)) {
    acc.holdings.push({ plot_id: plotId, status: "owned", value: plot.value });
  }
  return plot;
}

function quoteOf(plot) {
  const buy = plot.quote?.buy ?? plot.value ?? 0;
  const sell = plot.quote?.sell_back ?? Math.round(buy * 0.85);
  return {
    buy,
    sell_back: sell,
    mortgage: {
      max_principal: Math.round(buy * 0.7),
      apr: 0.095,
      payment_per_day: Math.max(1, Math.round((buy * 0.7) / 3650)),
    },
  };
}

function notFound() {
  throw new ApiError(404, "not_found", "err.not_found", {});
}

function pay(acc, amount) {
  if (acc.wallet.balance < amount) {
    throw new ApiError(409, "insufficient_funds", "err.insufficient_funds", { needed: amount - acc.wallet.balance });
  }
  acc.wallet.balance -= amount;
}

function labelName(parts, locale) {
  const bag = NAMES[locale] || NAMES.en;
  const adj = bag.adj[parts.adj] || parts.adj;
  const noun = bag.noun[parts.noun] || parts.noun;
  return `${adj} ${noun}`;
}

async function mockTransport(method, path, opts = {}) {
  const body = opts.body || {};
  const query = opts.query || {};
  const acc = () => requireUser();

  if (method === "GET" && path === "/me") {
    const user = requireUser();
    return meOf(user);
  }
  if (method === "POST" && path === "/auth/magic-link") {
    pending = { email: String(body.email || "").trim(), locale: body.locale || "en" };
    if (!pending.email.includes("@")) throw new ApiError(400, "validation", "err.validation", { field: "email" });
    return null;
  }
  if (method === "POST" && path === "/auth/logout") {
    sessionEmail = null;
    return null;
  }
  if (method === "POST" && path === "/onboarding") {
    const user = acc();
    if (user.onboarded) throw new ApiError(409, "conflict", "err.conflict", {});
    const home = body.home || { type: "homeless" };
    user.name_parts = body.name_parts;
    user.display_name = labelName(body.name_parts || { adj: "sunny", noun: "bear" }, user.locale);
    user.wallet.balance += GRANT;
    user.onboarded = true;
    const center = [Number(body.lon) || 19.040236, Number(body.lat) || 47.497912];
    let housing = "homeless";
    let homePlot = null;
    let lon = center[0];
    let lat = center[1];
    if (home.type === "rent") {
      housing = "renter";
      homePlot = home.plot_id;
      lon = center[0] + 0.002;
      lat = center[1] + 0.001;
    } else if (home.type === "buy") {
      housing = "owner";
      const price = 40_000;
      pay(user, home.mortgage ? price - Math.round(price * 0.7) : price);
      homePlot = home.plot_id;
      const plot = ensureOwned(user, home.plot_id, { value: price, lon: center[0], lat: center[1], address: "Your home" });
      lon = plot.lon ?? center[0];
      lat = plot.lat ?? center[1];
    }
    user.avatar = {
      city_id: CITY_ID,
      lon,
      lat,
      housing,
      home_plot_id: homePlot,
      profession: body.profession || "barista",
      seniority: "junior",
      hours_worked: 0,
      training: null,
      workplace: { poi_id: "n77", name: "Café Mock", category: "cafe" },
      needs: { food: 80, rest: 75, fun: 70 },
      mood: "content",
      traits: {},
      hobbies: body.hobbies || [],
      daily_budget: 30_000,
      activity: { kind: "work", place_id: "n77", until: nowIso(), lon, lat },
      travel: null,
    };
    pushState(user);
    return meOf(user);
  }
  if (method === "GET" && path === "/me/away-summary") {
    const user = acc();
    return user.away_summary || { since: nowIso(), sold: [], demolished: [], escrow: 0, holdings: [], avatar_city: CITY_ID };
  }
  if (method === "POST" && path === "/me/return") {
    const user = acc();
    if (body.choice === "fresh_start") {
      user.wallet.balance = GRANT;
      user.holdings = [];
      user.plots = new Map();
      user.businesses = [];
      if (user.avatar) {
        user.avatar.housing = "homeless";
        user.avatar.home_plot_id = null;
      }
    }
    user.away_summary = null;
    pushState(user);
    return meOf(user);
  }
  if (method === "GET" && path === "/notifications") {
    acc();
    const since = query.since ? Date.parse(query.since) : 0;
    return notifications.filter((n) => !since || Date.parse(n.created_at) > since);
  }
  if (method === "POST" && path === "/notifications/read") {
    acc();
    return null;
  }
  if (method === "GET" && path === "/config/public") {
    return {
      economy: { starter_grant: 1000, styles: ["classic", "pastel", "modern", "brick", "timber", "mediterranean"] },
      professions: { seniority: { junior: { hours: 0 }, regular: { hours: 160 }, senior: { hours: 800 } } },
      bond: { max_hobbies: 3 },
    };
  }
  if (method === "GET" && path === "/professions") {
    return PROFESSIONS;
  }
  if (method === "GET" && path === "/names") {
    const loc = query.locale === "hu" ? "hu" : "en";
    return NAMES[loc];
  }
  if (method === "GET" && path === "/world/search") {
    const q = String(query.q || "").toLowerCase();
    return PLACES.filter((p) => p.name.toLowerCase().includes(q)).slice(0, 8);
  }
  if (method === "GET" && path === "/world/city-at") {
    return cityBody();
  }
  if (method === "GET" && path.startsWith("/world/city/")) {
    return cityBody();
  }
  if (method === "GET" && path === "/world/plot-at") {
    return clonePlot(worldPlots.get("w100"));
  }
  if (method === "GET" && path.startsWith("/world/plot/")) {
    const id = decodeURIComponent(path.slice("/world/plot/".length));
    const plot = plotById(id);
    if (!plot) notFound();
    return clonePlot(plot);
  }
  if (method === "GET" && path.startsWith("/market/quote/")) {
    const id = decodeURIComponent(path.slice("/market/quote/".length));
    const plot = plotById(id);
    if (!plot) notFound();
    return quoteOf(plot);
  }
  if (method === "GET" && path === "/market/buyable") {
    if (failBuyable) throw new ApiError(501, "not_implemented", "err.not_implemented", {});
    const [w, s] = String(query.bbox || "19,47,19.1,47.6").split(",").map(Number);
    const lon = Number.isFinite(w) ? (w + Number(String(query.bbox).split(",")[2] || w)) / 2 : 19.04;
    const lat = Number.isFinite(s) ? (s + Number(String(query.bbox).split(",")[3] || s)) / 2 : 47.5;
    return homesAround(lon, lat).buyable;
  }
  if (method === "POST" && path === "/market/buy") {
    const user = acc();
    const plot = plotById(body.plot_id) || decorate({ plot_id: body.plot_id, kind: "residential", status: "npc", value: 40_000, address: "NPC building" });
    if (plot.status !== "npc") throw new ApiError(409, "not_for_sale", "err.not_for_sale", {});
    if (plot.owner && plot.owner.account_id === user.account_id) throw new ApiError(409, "already_owned", "err.already_owned", {});
    const price = quoteOf(plot).buy;
    if (body.max_price != null && price > body.max_price) throw new ApiError(409, "price_changed", "err.price_changed", {});
    const due = body.mortgage ? price - quoteOf(plot).mortgage.max_principal : price;
    pay(user, due);
    const owned = ensureOwned(user, plot.plot_id, { value: price, address: plot.address, lon: plot.lon, lat: plot.lat, kind: plot.kind, category: plot.category });
    pushState(user);
    return clonePlot(owned);
  }
  if (method === "POST" && path === "/market/sell-back") {
    const user = acc();
    const plot = user.plots.get(body.plot_id);
    if (!plot || plot.owner?.account_id !== user.account_id) throw new ApiError(409, "not_owner", "err.not_owner", {});
    if (user.avatar?.home_plot_id === plot.plot_id && !body.confirm_homeless) {
      throw new ApiError(409, "would_be_homeless", "err.would_be_homeless", {});
    }
    const price = quoteOf(plot).sell_back;
    user.wallet.balance += price;
    user.holdings = user.holdings.filter((h) => h.plot_id !== plot.plot_id);
    user.plots.delete(plot.plot_id);
    if (user.avatar?.home_plot_id === plot.plot_id) {
      user.avatar.housing = "homeless";
      user.avatar.home_plot_id = null;
    }
    const sold = decorate({ ...plot, status: "npc", owner: null, listing: null, rental: null });
    worldPlots.set(plot.plot_id, sold);
    pushState(user);
    return clonePlot(sold);
  }
  if (method === "POST" && path === "/market/listings") {
    const user = acc();
    const plot = user.plots.get(body.plot_id);
    if (!plot) throw new ApiError(409, "not_owner", "err.not_owner", {});
    plot.listing = { ask_price: body.ask_price };
    return clonePlot(plot);
  }
  if (method === "DELETE" && path.startsWith("/market/listings/")) {
    const user = acc();
    const id = decodeURIComponent(path.slice("/market/listings/".length));
    const plot = user.plots.get(id);
    if (!plot) throw new ApiError(409, "not_owner", "err.not_owner", {});
    plot.listing = null;
    return null;
  }
  if (method === "POST" && /\/market\/listings\/.+\/buy$/.test(path)) {
    const user = acc();
    const id = decodeURIComponent(path.slice("/market/listings/".length).replace(/\/buy$/, ""));
    const plot = plotById(id);
    if (!plot?.listing) throw new ApiError(409, "not_for_sale", "err.not_for_sale", {});
    const price = plot.listing.ask_price;
    if (body.max_price != null && price > body.max_price) throw new ApiError(409, "price_changed", "err.price_changed", {});
    pay(user, price);
    const owned = ensureOwned(user, id, { value: price, address: plot.address, kind: plot.kind });
    pushState(user);
    return clonePlot(owned);
  }
  if (method === "POST" && /\/auctions\/.+\/bids$/.test(path)) {
    const user = acc();
    const id = decodeURIComponent(path.slice("/auctions/".length).replace(/\/bids$/, ""));
    let plot = null;
    for (const p of [...worldPlots.values(), ...user.plots.values()]) {
      if (p.auction?.auction_id === id) plot = p;
    }
    if (!plot?.auction) throw new ApiError(409, "auction_closed", "err.auction_closed", {});
    const min = Math.max(plot.auction.min_bid || 0, (plot.auction.top_bid || 0) + 1);
    if (body.amount < min) throw new ApiError(409, "bid_too_low", "err.bid_too_low", {});
    pay(user, body.amount);
    user.wallet.escrow += body.amount;
    plot.auction.top_bid = body.amount;
    pushState(user);
    return { auction_id: id, my_bid: body.amount, top_bid: body.amount, ends_at: plot.auction.ends_at };
  }
  if (method === "GET" && path === "/auctions") {
    return [...worldPlots.values()].filter((p) => p.auction).map((p) => ({
      auction_id: p.auction.auction_id,
      plot_id: p.plot_id,
      kind: p.status === "bankrupt" ? "fire_sale" : "city_auction",
      min_bid: p.auction.min_bid,
      top_bid: p.auction.top_bid,
      ends_at: p.auction.ends_at,
      lon: p.lon,
      lat: p.lat,
    }));
  }
  if (method === "GET" && path === "/rentals/search") {
    const parts = String(query.bbox || "").split(",").map(Number);
    const lon = parts.length === 4 ? (parts[0] + parts[2]) / 2 : 19.04;
    const lat = parts.length === 4 ? (parts[1] + parts[3]) / 2 : 47.5;
    return { clusters: null, items: homesAround(lon, lat).rentals };
  }
  if (method === "POST" && path === "/rentals/rent") {
    const user = acc();
    if (!user.avatar) throw new ApiError(409, "conflict", "err.conflict", {});
    user.avatar.housing = "renter";
    user.avatar.home_plot_id = body.plot_id;
    pushState(user);
    return meOf(user);
  }
  if (method === "POST" && path === "/rentals/vacate") {
    const user = acc();
    if (user.avatar) {
      user.avatar.housing = "homeless";
      user.avatar.home_plot_id = null;
    }
    return meOf(user);
  }
  if (method === "POST" && path === "/rentals/list") {
    const user = acc();
    const plot = user.plots.get(body.plot_id);
    if (!plot) throw new ApiError(409, "not_owner", "err.not_owner", {});
    const rental_id = `rent-${nid()}`;
    plot.rental = { rental_id, rent_per_day: body.rent_per_day, status: "listed" };
    return { rental_ids: [rental_id] };
  }
  if (method === "DELETE" && path.startsWith("/rentals/")) {
    const user = acc();
    const id = decodeURIComponent(path.slice("/rentals/".length));
    for (const plot of user.plots.values()) {
      if (plot.rental?.rental_id === id) plot.rental = null;
    }
    return null;
  }
  if (method === "POST" && /\/holdings\/.+\/upgrade$/.test(path)) {
    const user = acc();
    const id = decodeURIComponent(path.slice("/holdings/".length).replace(/\/upgrade$/, ""));
    const plot = user.plots.get(id);
    if (!plot) throw new ApiError(409, "not_owner", "err.not_owner", {});
    pay(user, 5_000);
    plot.condition = Math.min(1, (plot.condition || 0.9) + 0.05);
    pushState(user);
    return clonePlot(plot);
  }
  if (method === "POST" && /\/holdings\/.+\/repair$/.test(path)) {
    const user = acc();
    const id = decodeURIComponent(path.slice("/holdings/".length).replace(/\/repair$/, ""));
    const plot = user.plots.get(id);
    if (!plot) notFound();
    plot.damage = 0;
    return clonePlot(plot);
  }
  if (method === "POST" && /\/holdings\/.+\/insurance$/.test(path)) {
    const user = acc();
    const id = decodeURIComponent(path.slice("/holdings/".length).replace(/\/insurance$/, ""));
    const plot = user.plots.get(id);
    if (!plot) throw new ApiError(409, "not_owner", "err.not_owner", {});
    plot.insured = !!body.on;
    return clonePlot(plot);
  }
  if (method === "POST" && path === "/bank/deposit") {
    const user = acc();
    pay(user, body.amount);
    user.wallet.deposit += body.amount;
    pushState(user);
    return { ...user.wallet };
  }
  if (method === "POST" && path === "/bank/withdraw") {
    const user = acc();
    if (user.wallet.deposit < body.amount) throw new ApiError(409, "insufficient_funds", "err.insufficient_funds", { needed: body.amount });
    user.wallet.deposit -= body.amount;
    user.wallet.balance += body.amount;
    pushState(user);
    return { ...user.wallet };
  }
  if (method === "GET" && path === "/holdings") return acc().holdings.map((h) => ({ ...h, rentals: [] }));
  if (method === "GET" && path === "/rentals/mine") return { as_tenant: null, as_landlord: [] };
  if (method === "GET" && path === "/bank/mortgages") return [];
  if (method === "GET" && path === "/avatar") {
    const user = acc();
    if (!user.avatar) notFound();
    return { ...user.avatar };
  }
  if (method === "PATCH" && path === "/avatar") {
    const user = acc();
    user.avatar = { ...user.avatar, ...body };
    return { ...user.avatar };
  }
  if (method === "POST" && path === "/avatar/quit") return null;
  if (method === "POST" && path === "/business") {
    const user = acc();
    if (user.avatar?.housing === "homeless") throw new ApiError(409, "homeless_restriction", "err.homeless_restriction", {});
    const business_id = `biz-${nid()}`;
    const biz = { business_id, plot_id: body.plot_id, category: body.category };
    user.businesses.push(biz);
    return {
      ...biz,
      name_parts: body.name_parts,
      price_level: "standard",
      hours: "day",
      staff: 1,
      quality: 0.5,
      status: "open",
      today: { customers: 0, revenue: 0, costs: 0, profit: 0 },
      series_30d: [],
      hint_key: null,
      hint_params: {},
      regulars: 0,
    };
  }
  if (method === "GET" && path.startsWith("/business/")) notFound();
  if (method === "GET" && path.startsWith("/city/") && path.endsWith("/council")) {
    return { members: [], npc_council: true, inactivity_n: 5 };
  }
  if (method === "GET" && path.startsWith("/city/") && path.endsWith("/election")) return null;
  if (method === "GET" && path.includes("/proposals")) return [];
  if (method === "GET" && path === "/avatar/choices") return [];
  if (method === "GET" && path === "/avatar/diary") return [];
  if (method === "GET" && path === "/avatar/places") return [];
  if (method === "GET" && path === "/avatar/friends") return [];
  if (method === "GET" && path.startsWith("/avatar/passport")) return { city_id: CITY_ID, stamps: [], total: 18, completed: false };

  throw new ApiError(501, "not_implemented", "err.not_implemented", {});
}

function cityBody() {
  return {
    city_id: CITY_ID,
    name: "Budapest",
    names: { en: "Budapest", hu: "Budapest" },
    country: "HU",
    tz: "Europe/Budapest",
    population: 1_752_286,
    members: 1,
    rules: { property_tax_rate: 0.006, sales_tax_rate: 0.08, zoning: {}, inactivity_n: 5, budget: {} },
    council: [],
    npc_council: true,
    price_index: 1,
    local_time: nowIso(),
    neighbours: [],
  };
}

export function isMocking() {
  return installed;
}

export function installMock() {
  if (installed) return;
  installed = true;
  setApiTransport(mockTransport);
  setBackendMode("mock");
}

/** Dev-only: the magic-link screen calls this instead of a real inbox. */
export function completeMockLogin() {
  if (!pending) return false;
  if (!accounts.has(pending.email)) accounts.set(pending.email, freshAccount(pending.email, pending.locale));
  const acc = accounts.get(pending.email);
  acc.locale = pending.locale || acc.locale;
  sessionEmail = pending.email;
  pending = null;
  return true;
}

export const mockWorld = {
  completeLogin: completeMockLogin,
  failBuyable(on) { failBuyable = !!on; },
  payWage(centi = 1500) {
    const user = current();
    if (!user) return;
    user.wallet.balance += centi;
    if (user.avatar) user.avatar.hours_worked += 1;
    pushState(user);
  },
  outbid(plotId = "w104") {
    const created_at = nowIso();
    const row = {
      id: nid(),
      kind: "outbid",
      payload: { auction_id: "a104", plot_id: plotId, top_bid: 77_000 },
      created_at,
      read_at: null,
    };
    notifications.push(row);
    pushRtFrame({ t: "notify", id: row.id, kind: row.kind, payload: row.payload, created_at });
  },
  hazard() {
    pushRtFrame({ t: "hazard", event_id: "h1", kind: "storm", severity: 0.4, bbox: [18.9, 47.3, 19.3, 47.6] });
  },
  setAway() {
    const user = current();
    if (!user) return;
    user.away_summary = {
      since: new Date(Date.now() - 8 * 86400_000).toISOString(),
      sold: [{ plot_id: "w9", price: 10_000, kind: "residential" }],
      demolished: [],
      escrow: 10_000,
      holdings: user.holdings,
      avatar_city: CITY_ID,
    };
    pushRtFrame({ t: "state", wallet: { ...user.wallet } });
  },
  reset() {
    sessionEmail = null;
    pending = null;
    accounts.clear();
    notifications.length = 0;
    failBuyable = false;
  },
};

// All /api calls go through this module. Other code uses `api`, never fetch("/api").
import "./messages.js";
import { installMock } from "./mock.js";
import { mockAllowed } from "./backend.js";

const BASE = "/api/v1";

export class ApiError extends Error {
  constructor(status, code, key, params) {
    super(key || code || "err.internal");
    this.name = "ApiError";
    this.status = status ?? 0;
    this.code = code || "internal";
    this.key = key || "err.internal";
    this.params = params || {};
  }
}

function enc(value) {
  return encodeURIComponent(String(value));
}

function joinBbox(value) {
  if (value == null) return undefined;
  return Array.isArray(value) ? value.join(",") : String(value);
}

async function readBody(res) {
  if (res.status === 204 || res.status === 205) return null;
  const text = await res.text();
  if (!text) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

function errorFrom(res, data) {
  const err = data && data.error ? data.error : {};
  const params = { ...(err.params || {}) };
  const retry = res.headers?.get?.("Retry-After");
  if (retry) params.retry_after = retry;
  return new ApiError(res.status, err.code || "internal", err.key || "err.internal", params);
}

async function realTransport(method, path, opts = {}) {
  const url = new URL(BASE + path, typeof location !== "undefined" ? location.origin : "http://localhost");
  const query = opts.query || {};
  for (const [k, v] of Object.entries(query)) {
    if (v == null || v === "") continue;
    url.searchParams.set(k, String(v));
  }
  const mutating = method === "POST" || method === "PATCH" || method === "DELETE";
  const authPath = path.startsWith("/auth/");
  const idem = mutating && !authPath ? (opts.idempotencyKey || crypto.randomUUID()) : null;

  const send = async () => {
    const headers = { Accept: "application/json" };
    if (opts.body !== undefined) headers["Content-Type"] = "application/json";
    if (mutating) headers["X-Terra-CSRF"] = "1";
    if (idem) headers["Idempotency-Key"] = idem;
    return fetch(url.pathname + url.search, {
      method,
      headers,
      credentials: "same-origin",
      body: opts.body !== undefined ? JSON.stringify(opts.body) : undefined,
    });
  };

  let res;
  try {
    res = await send();
  } catch {
    if (!(mutating && !authPath)) throw new ApiError(0, "network", "err.network", {});
    try {
      res = await send();
    } catch {
      throw new ApiError(0, "network", "err.network", {});
    }
  }

  const data = await readBody(res);
  if (!res.ok) throw errorFrom(res, data);
  return data;
}

let transport = realTransport;

/** Tests and the mock backend replace the transport. The public `api` methods stay the same. */
export function setApiTransport(fn) {
  transport = fn || realTransport;
}

export function resetApiTransport() {
  transport = realTransport;
}

/**
 * Kept for callers that wait for the backend choice. The choice is now
 * synchronous: real API, or the mock when ?mock is set on a dev host.
 */
export const whenApiReady = Promise.resolve();

if (typeof location !== "undefined" && mockAllowed(location.search, location.hostname)) installMock();

function call(method, path, opts) {
  return transport(method, path, opts || {});
}

/** True when GET /health answers. The HUD probes this with backoff while the API is down. */
export async function probeApi() {
  try {
    const res = await fetch(BASE + "/health", {
      credentials: "same-origin",
      signal: typeof AbortSignal !== "undefined" && AbortSignal.timeout ? AbortSignal.timeout(5000) : undefined,
    });
    return res.ok;
  } catch {
    return false;
  }
}

export const api = {
  me: () => call("GET", "/me"),
  onboarding: (body) => call("POST", "/onboarding", { body }),
  awaySummary: () => call("GET", "/me/away-summary"),
  returnChoice: (choice) => call("POST", "/me/return", { body: { choice } }),
  magicLink: (email, locale, next) => call("POST", "/auth/magic-link", { body: next ? { email, locale, next } : { email, locale } }),
  /** IP location for the first camera position. Throws when the endpoint is missing; callers fall back silently. */
  geo: () => call("GET", "/geo"),
  logout: () => call("POST", "/auth/logout"),
  notifications: (since) => call("GET", "/notifications", { query: since ? { since } : {} }),
  markRead: (ids) => call("POST", "/notifications/read", { body: { ids } }),
  plotAt: (lon, lat) => call("GET", "/world/plot-at", { query: { lon, lat } }),
  plot: (plotId) => call("GET", `/world/plot/${enc(plotId)}`),
  cityAt: (lon, lat) => call("GET", "/world/city-at", { query: { lon, lat } }),
  city: (cityId) => call("GET", `/world/city/${enc(cityId)}`),
  search: (q, lang) => call("GET", "/world/search", { query: { q, lang } }),
  configPublic: () => call("GET", "/config/public"),
  professions: (cityId) => call("GET", "/professions", { query: { city_id: cityId } }),
  names: (locale) => call("GET", "/names", { query: { locale } }),
  quote: (plotId) => call("GET", `/market/quote/${enc(plotId)}`),
  buy: (plotId, maxPrice, mortgage) => call("POST", "/market/buy", { body: { plot_id: plotId, max_price: maxPrice, mortgage: !!mortgage } }),
  sellBack: (plotId, confirmHomeless) => call("POST", "/market/sell-back", { body: { plot_id: plotId, confirm_homeless: !!confirmHomeless } }),
  listForSale: (plotId, ask) => call("POST", "/market/listings", { body: { plot_id: plotId, ask_price: ask } }),
  unlist: (plotId) => call("DELETE", `/market/listings/${enc(plotId)}`),
  buyListing: (plotId, maxPrice) => call("POST", `/market/listings/${enc(plotId)}/buy`, { body: { max_price: maxPrice } }),
  auctions: (bbox) => call("GET", "/auctions", { query: { bbox: joinBbox(bbox) } }),
  bid: (auctionId, amount) => call("POST", `/auctions/${enc(auctionId)}/bids`, { body: { amount } }),
  rentalsSearch: (params = {}) => call("GET", "/rentals/search", {
    query: {
      bbox: joinBbox(params.bbox),
      max_rent: params.max_rent,
      min_area: params.min_area,
      near_work: params.near_work,
    },
  }),
  rent: (plotId, rentalId) => call("POST", "/rentals/rent", { body: { plot_id: plotId, rental_id: rentalId } }),
  vacate: () => call("POST", "/rentals/vacate"),
  listRental: (plotId, rentPerDay, units) => call("POST", "/rentals/list", {
    body: units != null ? { plot_id: plotId, rent_per_day: rentPerDay, units } : { plot_id: plotId, rent_per_day: rentPerDay },
  }),
  unlistRental: (rentalId) => call("DELETE", `/rentals/${enc(rentalId)}`),
  upgrade: (plotId, kind, styleId) => call("POST", `/holdings/${enc(plotId)}/upgrade`, {
    body: styleId ? { kind, style_id: styleId } : { kind },
  }),
  repair: (plotId) => call("POST", `/holdings/${enc(plotId)}/repair`),
  insurance: (plotId, on) => call("POST", `/holdings/${enc(plotId)}/insurance`, { body: { on: !!on } }),
  deposit: (amount) => call("POST", "/bank/deposit", { body: { amount } }),
  withdraw: (amount) => call("POST", "/bank/withdraw", { body: { amount } }),
  openBusiness: (plotId, category, nameParts) => call("POST", "/business", { body: { plot_id: plotId, category, name_parts: nameParts } }),
  business: (id) => call("GET", `/business/${enc(id)}`),
  updateBusiness: (id, patch) => call("PATCH", `/business/${enc(id)}`, { body: patch }),
  closeBusiness: (id) => call("POST", `/business/${enc(id)}/close`),
  hire: (id, accountId, wage) => call("POST", `/business/${enc(id)}/hire`, { body: { account_id: accountId, wage_per_hour: wage } }),
  avatar: () => call("GET", "/avatar"),
  nudge: (placeId) => call("POST", "/avatar/nudge", { body: { place_id: placeId } }),
  travelQuote: (toCityId) => call("POST", "/avatar/travel/quote", { body: { to_city_id: toCityId } }),
  travel: (toCityId, mode, maxFare) => call("POST", "/avatar/travel", {
    body: maxFare == null ? { to_city_id: toCityId, mode } : { to_city_id: toCityId, mode, max_fare: maxFare },
  }),
  training: (profession) => call("POST", "/avatar/training", { body: { profession } }),
  updateAvatar: (patch) => call("PATCH", "/avatar", { body: patch }),
  choices: () => call("GET", "/avatar/choices"),
  choose: (slot, optionId) => call("POST", `/avatar/choices/${enc(slot)}`, { body: { option_id: optionId } }),
  diary: (days) => call("GET", "/avatar/diary", { query: { days: days ?? 7 } }),
  places: () => call("GET", "/avatar/places"),
  passport: (cityId) => call("GET", "/avatar/passport", { query: { city_id: cityId } }),
  friends: () => call("GET", "/avatar/friends"),
  council: (cityId) => call("GET", `/city/${enc(cityId)}/council`),
  proposals: (cityId, status) => call("GET", `/city/${enc(cityId)}/proposals`, { query: status ? { status } : {} }),
  propose: (cityId, lever, value) => call("POST", `/city/${enc(cityId)}/proposals`, { body: { lever, value } }),
  vote: (proposalId, yes) => call("POST", `/proposals/${enc(proposalId)}/vote`, { body: { yes: !!yes } }),
  election: (cityId) => call("GET", `/city/${enc(cityId)}/election`),
  candidacy: (cityId) => call("POST", `/city/${enc(cityId)}/election/candidacy`),
  ballot: (cityId, candidate) => call("POST", `/city/${enc(cityId)}/election/ballot`, { body: { candidate } }),
  // Addition endpoints (api.md Additions). Not on the original client.md method list.
  holdings: () => call("GET", "/holdings"),
  rentalsMine: () => call("GET", "/rentals/mine"),
  mortgages: () => call("GET", "/bank/mortgages"),
  buyable: (bbox, maxPrice) => call("GET", "/market/buyable", { query: { bbox: joinBbox(bbox), max_price: maxPrice } }),
  fire: (id, accountId) => call("POST", `/business/${enc(id)}/fire`, { body: { account_id: accountId } }),
  quit: () => call("POST", "/avatar/quit"),
};

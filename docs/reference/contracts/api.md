# Contract: HTTP API (`terra-api`)

**Base path:** `/api/v1`. The nginx edge serves the client and the API
from the same origin.

## General rules

- **Format:** JSON (UTF-8). Field names are `snake_case`.
- **Money:** amounts are integers in **centi-coins**.
- **Time:** RFC 3339 UTC strings.
- **Auth:** an HttpOnly, Secure (off on localhost), SameSite=Lax cookie
  `terra_session`, holding a JWT (HS256, secret `JWT_SECRET`, 30-day
  expiry, refreshed when under 7 days remain).
  - Claims: `sub` (account_id) and `ver` (session version, for logout
    everywhere).
  - A mutating request also needs the header `X-Terra-CSRF: 1`. A
    same-origin client sends it; cross-site forms cannot.
- **Idempotency:** every `POST`, `PATCH` and `DELETE` requires
  `Idempotency-Key: <uuid>`, except under `/auth/*`, which needs no
  key and stores nothing.
  - The key belongs to the account: two accounts may use the same value.
  - It is bound to the request (endpoint, path, query and body). A repeat
    of the same request returns the stored response. The same key with
    another endpoint or body is `422 idempotency_mismatch`. The same key
    while the first request is still running is `409 request_in_progress`;
    retry after a moment. A response with status 500 or more is not stored,
    so the client may retry it.
  - The client key is never used as a ledger key. Ledger transactions
    caused by a request get `derive_key(derive_key(API_NS, account ‖ key),
    kind)`: one key per leg, per account, and in a different namespace from
    the tick's keys.
- **Errors:** an HTTP status plus a body:
  `{"error": {"code": "insufficient_funds", "key": "err.insufficient_funds", "params": {"needed": 120000}}}`.
  - `key` is an i18n key; the client translates it.
  - The codes are listed at the end of this file.
- **Rate limits:** per account and per IP, as token buckets in memory per
  API replica.
  - Defaults: 10 requests/s burst and 2/s sustained for mutations; 30/s
    for reads.
  - The limits come from config `features.rate_limits`.
  - Over the limit returns `429` with `Retry-After`.
- **Public endpoints**, needing no auth: everything under `/world/*`,
  plus `/config/public`, `/professions`, `/names`, `/auth/*` and
  `/health`. Everything else returns `401` without a session.

## Shared JSON shapes

```jsonc
// Plot — merged registry + game state (+ computed NPC state)
{
  "plot_id": "w24435121",
  "city_id": 1244004,
  "kind": "commercial",                       // PlotKind
  "status": "npc",                            // PlotStatus
  "area_m2": 1717.0, "height_m": 36.0, "levels": 9,
  "address": "Váci utca 12",
  "slope_deg": 4.1, "buildable": true,        // precomputed in registry.buildings by T05 from elevation data
  "category": "pharmacy",                     // primary business category or null
  "civic_kind": null,
  "businesses": [ { "poi_id": "n123", "name": "dm", "category": "pharmacy", "npc": true },
                  { "business_id": "…", "name_parts": {"adj":"sunny","noun":"bear"}, "category": "cafe", "npc": false, "owner": {"account_id":"…","display_name":"…"} } ],
  "owner": null,                              // {"account_id","display_name"} when owned
  "value": 4120800,                           // market value
  "quote": { "buy": 4120800, "sell_back": 3502680, "rent_per_day": 98000 },   // present when npc/owned as applicable
  "condition": 0.92, "damage": 0.0, "insured": false,
  "bankrupt": null,                           // {"since","fire_sale_price","auction_id"} when status=bankrupt
  "listing": null,                            // {"ask_price"} when listed P2P
  "auction": null,                            // {"auction_id","min_bid","top_bid","ends_at"} when open
  "rental": null                              // {"rental_id","rent_per_day","status"} if a rental exists/vacant
}

// Me
{
  "account": { "account_id": "…", "display_name": "Sunny Bear", "locale": "hu", "created_at": "…" },
  "onboarded": true,
  "wallet": { "balance": 2500000, "escrow": 0, "deposit": 0 },
  "avatar": Avatar,
  "holdings": [ { "plot_id": "w1", "status": "owned", "value": 1 } ],
  "businesses": [ { "business_id": "…", "plot_id": "w1", "category": "cafe" } ],
  "away_summary": null                        // object when the player returns after ≥ 7 days, see /me/away-summary
}

// Avatar
{
  "city_id": 1244004, "lon": 19.05, "lat": 47.5,
  "housing": "renter", "home_plot_id": "w9",
  "profession": "barista", "seniority": "junior", "hours_worked": 12,
  "training": null,
  "workplace": { "poi_id": "n77", "name": "Café X", "category": "cafe" },
  "needs": { "food": 72.5, "rest": 60.0, "fun": 41.0 },
  "mood": "content",                          // derived: happy | content | hungry | tired | bored | grumpy
  "traits": { "foodie": 0.4 }, "hobbies": ["reading"],
  "daily_budget": 300000,
  "activity": { "kind": "work", "place_id": "n77", "until": "…" },
  "travel": null
}
```

## Endpoints

### Auth and account

| Method and path | Body / query | Response | Notes |
|---|---|---|---|
| `POST /auth/magic-link` | `{email, locale}` | `204` | Sends a link `${PUBLIC_URL}/api/v1/auth/callback?token=…` via SMTP (Mailpit locally). The token expires in 15 min and works once. The response is the same whether or not the email exists |
| `GET /auth/callback?token=` | — | `302 /` + cookie | Creates the account on first use (`onboarded:false`) |
| `POST /auth/logout` | — | `204` | Bumps the session version |
| `GET /me` | — | `Me` | |
| `POST /onboarding` | `{name_parts, profession, hobbies[], lon, lat, home: {"type":"homeless"} \| {"type":"rent","rental_id"?: uuid, "plot_id": str} \| {"type":"buy","plot_id", "mortgage": bool}}` | `Me` | Only allowed while `onboarded=false`. Pays the starter grant, places the avatar at the home or (if homeless) at the city centre, and assigns the nearest workplace |
| `GET /me/away-summary` | — | `{since, sold:[{plot_id,price,kind}], demolished:[…], escrow, holdings:[…], avatar_city}` | |
| `POST /me/return` | `{choice:"carry_on"\|"fresh_start"}` | `Me` | `fresh_start` has a cooldown (config) |
| `GET /notifications?since=` | — | `[{id,kind,payload,created_at,read_at}]` | |
| `POST /notifications/read` | `{ids:[…]}` | `204` | |

### World (public)

| Method and path | Response |
|---|---|
| `GET /world/plot-at?lon=&lat=` | `Plot` or `404`. Point-in-polygon on the registry, then the game state |
| `GET /world/plot/{plot_id}` | `Plot` |
| `GET /world/city-at?lon=&lat=` | `City` |
| `GET /world/city/{city_id}` | `City`: `{city_id, name, names, country, tz, population, members, rules:{property_tax_rate, sales_tax_rate, zoning, inactivity_n, budget}, council:[…], npc_council, price_index, local_time}` |
| `GET /world/search?q=&lang=` | Passes through to Photon (`GEOCODER_URL`). Returns `[{name, lon, lat, kind, city}]` |
| `GET /config/public` | The public part of the config bundle (prices, levers, categories, professions, the needs model), for UI display, plus `business_url` (where the business portal lives, `BUSINESS_URL`, default `/business/`) |
| `GET /professions` | `[{id, isco, education, wage_per_hour_hint, workplaces:[…]}]` for a city, given `?city_id=` |
| `GET /names?locale=` | Name-builder word lists for that locale, for display names and business names |

### Market and property (T12)

| Method and path | Body | Response | Notes |
|---|---|---|---|
| `GET /market/quote/{plot_id}` | — | `{buy, sell_back, mortgage:{max_principal, apr, payment_per_day}}` | |
| `POST /market/buy` | `{plot_id, max_price, mortgage: bool}` | `Plot` | Buy from an NPC at the `buy` quote. Fails if the price is above `max_price` (`price_changed`) |
| `POST /market/sell-back` | `{plot_id, confirm_homeless?: bool}` | `Plot` | Sell to the NPC market at the `sell_back` price |
| `POST /market/listings` | `{plot_id, ask_price}` | `Plot` | P2P listing. The price must be within the band |
| `DELETE /market/listings/{plot_id}` | — | `204` | |
| `POST /market/listings/{plot_id}/buy` | `{max_price}` | `Plot` | Pays the transfer tax |
| `GET /auctions?bbox=w,s,e,n` | — | `[{auction_id, plot_id, kind, min_bid, top_bid, ends_at, lon, lat}]` | |
| `POST /auctions/{id}/bids` | `{amount}` | `{auction_id, my_bid, top_bid, ends_at}` | Escrows the amount and refunds the previous bid |
| `GET /rentals/search?bbox=&max_rent=&min_area=&near_work=bool` | — | `{clusters:[{lon,lat,count,min_rent,max_rent}] \| null, items:[{rental_id?, plot_id, lon, lat, rent_per_day, area_m2, npc:bool}] \| null}` | Clusters when the bbox is larger than about 3 km; items otherwise. NPC vacancies are computed |
| `POST /rentals/rent` | `{plot_id, rental_id?}` | `Me` | Moves the avatar's home (the avatar must be in the same city, or a travel error is returned). Ends the previous rental |
| `POST /rentals/vacate` | — | `Me` | |
| `POST /rentals/list` | `{plot_id, rent_per_day}` | `{rental_id}` | Landlord lists an owned plot they don't live in |
| `DELETE /rentals/{rental_id}` | — | `204` | Only while vacant |
| `POST /holdings/{plot_id}/upgrade` | `{kind:"condition"\|"style"\|"floor", style_id?}` | `Plot` | |
| `POST /holdings/{plot_id}/repair` | — | `Plot` | |
| `POST /holdings/{plot_id}/insurance` | `{on: bool}` | `Plot` | |
| `POST /bank/deposit` · `POST /bank/withdraw` | `{amount}` | `Me.wallet` | |

### Business (T13)

| Method and path | Body | Response |
|---|---|---|
| `POST /business` | `{plot_id, category, name_parts}` | `Business`: open on an owned plot. If the plot has an NPC POI of that category, it takes over (`origin_poi_id`) |
| `GET /business/{id}` | — | `Business`: `{business_id, plot_id, category, name_parts, price_level, hours, staff, quality, status, today:{customers, revenue, costs, profit}, series_30d:[{day, revenue, costs}], hint_key, hint_params, regulars}` |
| `PATCH /business/{id}` | `{price_level?, hours?, staff?}` | `Business` |
| `POST /business/{id}/close` | — | `204` |
| `POST /business/{id}/hire` | `{account_id, wage_per_hour}` | `204`. The target must accept through notifications; v1 auto-accepts if the target has no player employer |

### Avatar and bond (T13)

| Method and path | Body | Response |
|---|---|---|
| `GET /avatar` | — | `Avatar` |
| `POST /avatar/nudge` | `{place_id}` | `Avatar` (goes there now, once; allowed within the current city) |
| `POST /avatar/travel/quote` | `{to_city_id}` | `[{mode, fare, duration_s}]` |
| `POST /avatar/travel` | `{to_city_id, mode}` | `Avatar` |
| `POST /avatar/training` | `{profession}` | `Avatar` (picks the nearest matching school and pays the fee) |
| `PATCH /avatar` | `{hobbies?, daily_budget?}` | `Avatar` |
| `GET /avatar/choices` | — | `[{slot, options:[{id, kind, name, category, distance_m}], chosen}]` for today |
| `POST /avatar/choices/{slot}` | `{option_id}` | `{slot, chosen}` |
| `GET /avatar/diary?days=7` | — | `[{day, facts:[…]}]` (the client renders the text) |
| `GET /avatar/places` | — | `[{place_id, name, category, visits, level}]` |
| `GET /avatar/passport?city_id=` | — | `{city_id, stamps:[…], total, completed:bool}` |
| `GET /avatar/friends` | — | `[{account_id, display_name, level, meets}]` |

### Civic (T14)

| Method and path | Body | Response |
|---|---|---|
| `GET /city/{id}/council` | — | `{members:[{account_id, display_name, since, missed_votes}], npc_council, inactivity_n}` |
| `GET /city/{id}/proposals?status=` | — | `[Proposal]` |
| `POST /city/{id}/proposals` | `{lever, value}` | `Proposal` (council members only. The value is validated against the config bounds) |
| `POST /proposals/{id}/vote` | `{yes}` | `Proposal` (`409 phase` once the proposal is closed or past its `closes_at`) |
| `GET /city/{id}/election` | — | `{election_id, phase, notice_at, candidacy_at, voting_at, closes_at, candidates:[…], my_ballot}` or `null` |
| `POST /city/{id}/election/candidacy` | — | `204` (members only, during the candidacy phase). `404 no_election` when the city has no election row |
| `POST /city/{id}/election/ballot` | `{candidate}` | `204` (members with ≥ 30 days of residency, during voting). `404 no_election` when the city has no election row |

### Ops

`GET /health` returns `{status:"ok", db:"ok", nats:"ok", config_version, clock:{acceleration, epoch}}`.
`GET /metrics` serves Prometheus metrics on a separate port, `9100`.

## Error codes

| Code | HTTP status |
|---|---|
| `unauthorized` | 401 |
| `forbidden` | 403 |
| `not_found` | 404 |
| `validation` | 400, with `params.field` |
| `rate_limited` | 429 |
| `insufficient_funds` | 409 |
| `price_changed` | 409 |
| `not_for_sale` | 409 |
| `public_building` | 409 |
| `already_owned` | 409 |
| `not_owner` | 409 |
| `bid_too_low` | 409 |
| `auction_closed` | 409 |
| `not_in_city` | 409, travel needed |
| `homeless_restriction` | 409 |
| `zoning` | 409 |
| `cooldown` | 409 |
| `not_member` | 409 |
| `not_council` | 409 |
| `phase` | 409 |
| `no_election` | 404, the city has no election row (candidacy and ballot) |
| `own_fire_sale` | 409, a bankrupt owner bidding on their own fire sale |
| `idempotency_mismatch` | 422, the `Idempotency-Key` was used for another endpoint or body |
| `request_in_progress` | 409, a request with this `Idempotency-Key` is still running; retry |
| `conflict` | 409, concurrent update; retry |
| `internal` | 500 |

## Additions (after the cross-task review; binding)

### More endpoints (T12 unless noted)

| Method and path | Response |
|---|---|
| `GET /holdings` | `[{plot_id, status, value, condition, damage, insured, tax_arrears, arrears_since, floors_added, quality_level, style, listing, rentals:[{rental_id, unit_no, status, tenant_npc, rent_per_day}]}]` for the caller |
| `GET /rentals/mine` | `{as_tenant: Rental\|null, as_landlord: [Rental]}`, where `Rental = {rental_id, plot_id, unit_no, area_m2, rent_per_day, status, tenant_npc, tenant?:{display_name}, failed_days}` |
| `GET /bank/mortgages` | `[{mortgage_id, plot_id, principal, balance, apr, payment_per_day, missed_days, status}]` |
| `GET /market/buyable?bbox=&max_price=` | Up to 50 NPC-owned, non-civic buildings in the bbox with their `buy` quote and centroid, cheapest first. Used by onboarding's "Buy" step |
| `POST /business/{id}/fire` (T13) | `{account_id}` → `204` |
| `POST /avatar/quit` (T13) | `204`. Leaves the player employer and returns to the nearest NPC workplace |

### IP location (T26)

| Method and path | Response |
|---|---|
| `GET /geo` | `{lon, lat, city, country, source}`. `lon`/`lat` are rounded to 2 decimals. `source` is `"ip"` (DB-IP City Lite lookup) or `"featured"` (no database, no match, or a private/loopback address; the city comes from `features.yaml` → `featured_city`, default Budapest). `Cache-Control: private, max-age=3600`. No auth, no body |

The client address is the TCP peer, or `X-Real-IP` when the peer is inside
`API_TRUSTED_PROXIES` (default: loopback and the private ranges, as for
`ADMIN_TRUSTED_PROXIES`). The address is never logged or stored. The database
file is `GEOIP_DB` (default `/geoip/dbip-city-lite.mmdb`, written monthly by the
`geoip` compose job); the API re-reads it when its mtime changes (checked at
most once a minute). Attribution to DB-IP (CC BY 4.0) is required in the page
footer.

### Magic-link `next` (T26)

`POST /auth/magic-link` also takes an optional `next`: a relative path that
`GET /auth/callback` redirects to after sign-in (default `/`). Only `/`,
`/business/`, and paths starting with `/?` or `/business/?` are accepted, with
no whitespace, backslash or control character and at most 256 bytes. Anything
else is `400 validation` with `field: "next"`. The value is stored in
`game.login_tokens.next` and validated again at redirect time.

### Changes to existing endpoints

- **`POST /rentals/list`:** body `{plot_id, rent_per_day, units?: int}`.
  It lists that many vacant units (default: all except the owner's own),
  and returns `{rental_ids:[…]}`. The rent per unit must be within
  `housing.rental_band` of the computed unit rent.
- **`GET /rentals/search` items:** each item is a **unit**:
  `{rental_id?, plot_id, unit_no?, lon, lat, rent_per_day, area_m2,
  npc}`.
- **`POST /market/sell-back`:** if the plot is the caller's home and
  `confirm_homeless` isn't true, return `409 would_be_homeless`.
- **`POST /business/{id}/hire`:** auto-accepted; the target is notified
  with `hired`.
- **`PATCH /business/{id}`:** the response also has `effective_from`
  (the next tick hour).
- **`GET /avatar/choices`:** each option also has `familiarity`
  (`new|known|regular|favourite`), `lon` and `lat`.
- **`GET /avatar/places`:** each item also has `lon` and `lat`.
- **The Avatar `activity` object** includes `lon` and `lat` of the place.
- **`POST /onboarding` homeless:** the avatar is placed at the **centre of
  the city containing (`lon`, `lat`)**.

### Shapes

```jsonc
// Proposal
{ "proposal_id": "…", "city_id": 1, "proposer": {"account_id":"…","display_name":"…"},
  "lever": "property_tax_rate", "value": 0.004, "status": "open",
  "opens_at": "…", "closes_at": "…", "yes": 2, "no": 1, "council_size": 5, "my_vote": true }
// Election candidate
{ "account_id": "…", "display_name": "…", "votes": 12 }   // votes only after close
```

### More error codes

| Code | HTTP status |
|---|---|
| `not_implemented` | 501 |
| `would_be_homeless` | 409 |
| `not_buildable` | 409 |

### Admin additions (T25)

| Code | HTTP status |
|---|---|
| `account_suspended` | 403 |
| `plot_frozen` | 409 |

The admin API lives at `/admin/api/*`, served by `terra-admin` behind
Basic auth. It is not part of the player API; its endpoints are
specified in T25.

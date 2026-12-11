# 11 — `terra-api` foundation: server, auth, player, world

**Wave:** 3.
**Depends on:** T09 and T10 (and through them T02–T05).

**Owns:** `crates/api/**`, except these files, which you create as
**stubs** and later tasks fill:
- `src/routes/market.rs` and `src/market/mod.rs` (T12);
- `src/routes/business.rs`, `src/routes/avatar.rs`, `src/business/mod.rs`
  and `src/avatar/mod.rs` (T13);
- `src/routes/civic.rs` and `src/civic/mod.rs` (T14).

## Goal

The HTTP service skeleton, with everything shared:
- configuration and state;
- auth (email magic link plus a JWT cookie);
- CSRF, idempotency and rate limiting;
- error mapping, metrics, tracing and NATS publishing;
- the public world endpoints;
- account, onboarding, return-after-absence and notification endpoints.

Later tasks then add only route modules and their services.

## Read first

- [contracts/api.md](../../../reference/contracts/api.md), which is exact;
- [contracts/events.md](../../../reference/contracts/events.md);
- [contracts/domain.md](../../../reference/contracts/domain.md);
- the "First session", "Housing", "Spectator mode" and "Taxes,
  bankruptcy and abandoned property" sections of
  [docs/explanation/game-design.md](../../../explanation/game-design.md).

## Spec

**Crate:** `crates/api`, package `terra-api`, binary `terra-api`.
Structure:

```
src/main.rs            // parse env (clap + env), init tracing (JSON), build AppState, serve, graceful shutdown
src/lib.rs             // pub fn app(state) -> Router  (used by tests)
src/state.rs           // AppState { db: Db, nats: async_nats::Client, js: jetstream::Context, config: ConfigHandle, s3?: none, mailer: Mailer, http: reqwest::Client, limits: RateLimiter }
src/error.rs           // ApiError -> IntoResponse with the contract's error JSON; From<DbError>, From<EconomyError>
src/extract.rs         // Session (required auth) and MaybeSession extractors; IdempotencyKey extractor; Json with validation errors → ApiError::Validation
src/middleware/{csrf.rs, idempotency.rs, ratelimit.rs, metrics.rs}
src/auth/{mod.rs, jwt.rs, mail.rs, routes.rs}
src/events.rs          // publish helpers: notify(player, kind, payload) [writes game.notifications + NATS player.<id>.notify], player_state(...), city_event(...)
src/views.rs           // PlotView/CityView/MeView/AvatarView builders — merge registry + game rows + terra_core::economy::npc_plot_state; used by all route modules
src/onboarding.rs      // POST /onboarding, workplace assignment, starter grant
src/routes/{mod.rs, me.rs, world.rs, notifications.rs, config.rs, health.rs, market.rs*, business.rs*, avatar.rs*, civic.rs*}   (* = stub)
src/{market,business,avatar,civic}/mod.rs                                                   (stubs)
```

### Stub contract

Each stub route module exposes `pub fn router() -> Router<AppState>`, and
returns `501 {"error":{"code":"not_implemented",…}}` for its paths. The
paths are listed as comments copied from api.md.

`src/market/mod.rs` exposes these service functions, which onboarding
calls. The stub returns `ApiError::NotImplemented`; T12 implements them:

```rust
pub async fn rent_home(state: &AppState, tx: &mut Tx<'_>, account: AccountId, plot_id: &PlotId, rental_id: Option<RentalId>, idem: Uuid) -> Result<(), ApiError>;
pub async fn buy_plot(state: &AppState, tx: &mut Tx<'_>, account: AccountId, plot_id: &PlotId, max_price: Option<Coins>, mortgage: bool, idem: Uuid) -> Result<(), ApiError>;
```

`src/router` in `lib.rs` merges `routes::market::router()` and the
others, so filling a stub needs no change outside the owning task's
files.

### Behaviour

1. **Auth:**
   - **Magic link:** store a random 32-byte token's SHA-256 in
     `login_tokens` (15-minute expiry). The email is sent through
     `lettre` SMTP: a localised subject and plain body with the link, en
     and hu, keyed by the request's `locale`. A per-email limit allows 3
     links per hour.
   - **Callback:** consume the token, creating the account if it's new.
     - The display name is a random name-builder combination from
       `names.yaml`; the player can change it during onboarding.
     - Set the cookie and redirect to `/`.
   - **JWT:** HS256 with `sub` and `ver`. `ver` must equal
     `accounts.session_ver`. Logout increments `session_ver`, which
     invalidates every session of that account. Cache `session_ver` per
     account for 60 s.
2. **CSRF:** mutating methods require `X-Terra-CSRF: 1`, and return 403
   otherwise.
3. **Idempotency middleware:** for mutating requests with a session,
   look up `(key, account)`.
   - If found, replay the stored status and body.
   - Otherwise run the handler and store its response when the status is
     below 500.
   - The handler gets the key through the `IdempotencyKey` extractor,
     and uses it as the ledger `idem_key`.
4. **Rate limiting:** token buckets keyed by account (or IP when
   anonymous), with the limits from `features.rate_limits`, read live
   from `ConfigHandle`.
5. **`GET /me`** assembles `Me` per api.md. `away_summary` is non-null
   when `now − last_seen_at` is at least 7 days, **and** something
   happened while the player was away (bankruptcies, sales, demolitions,
   escrow above 0).
   - Every authenticated request updates `last_seen_at`, at most once
     every 5 minutes, *after* the away summary has been computed for that
     request.
6. **`POST /onboarding`:**
   - Validate `name_parts` against `names.yaml`, the profession and the
     hobbies.
   - Pay `starter_grant` from `system:mint`, with ledger kind
     `starter_grant` and the request's idempotency key.
   - Home:
     - `homeless`: place the avatar at the centre of the city at the
       body's `lon`/`lat` (the point the player was looking at).
     - `rent` / `buy`: call `market::rent_home` / `market::buy_plot`. If
       those return `NotImplemented`, return `501` until T12 lands.
   - Workplace: the nearest POI matching the profession's `workplaces`.
     For `office`, use `registry::nearest_office`. Set
     `workplace_poi_id`.
   - Needs start at 80/80/80. `daily_budget` defaults to 15% of the
     starting wage × 8.
   - Mark the city active, and publish `player.<id>.state`.
7. **`POST /me/return`:**
   - `carry_on`: transfer the escrow balance into the wallet.
   - `fresh_start`: needs `now − fresh_start_at ≥ cooldown`.
     - Delete the player's holdings, so they go back to the pool.
     - End their rentals and close their businesses.
     - Forfeit their cash and escrow to `system:burn`, with ledger kind
       `fresh_start_forfeit`.
     - Delete the avatar row and set `accounts.onboarded = false`.
     - Grant again on the next onboarding.
8. **World endpoints** (public):
   - `plot-at` / `plot` use `views::plot_view`, which merges:
     - the registry building and its POIs;
     - holdings, businesses, listing, open auction and rental if
       present;
     - otherwise `npc_plot_state` for value, rent and vacancy;
     - the quote.
   - `city` and `city-at` come from the registry plus `city_state`, with
     the local time computed from `tz`.
   - `search` proxies to Photon at `GEOCODER_URL`, with a 2-second
     timeout and results mapped to the contract shape, cached in memory
     for 10 minutes per `(q, lang)`.
9. **`/config/public`**, **`/professions?city_id=`** (with a
   `wage_per_hour_hint` computed by `economy::wages::hourly_wage` for a
   junior at productivity 1) and **`/names?locale=`**.
10. **Notifications:** list and mark read.
11. **Health:** checks the DB (`select 1`), NATS (connection state) and
    the config version.
12. **Metrics** on `:9100`: the HTTP metrics from events.md, plus
    `terra_players_active`, refreshed every 60 s by a background task.

### NATS

Connect with retry. If NATS is down, mutating endpoints still commit to
the database: notification rows are the source of truth, and the
real-time push is best effort. Log publish failures without failing the
request.

## Tests

- Router tests with `tower::ServiceExt::oneshot` for:
  - the error JSON shape;
  - CSRF rejection;
  - idempotent replay;
  - the rate limit returning 429;
  - auth-required routes returning 401.

  Use a test `AppState` with mocked mail (capture), plus the DB (`#[ignore]`).
- An integration test (`#[ignore]`) covering the whole flow:
  - magic link, then read the token from the captured mail;
  - callback;
  - `/me` shows `onboarded:false`;
  - onboarding as homeless;
  - `/me` shows the wallet equal to the starter grant, and a workplace.

## Acceptance

- With the compose stack running:
  - request a magic link;
  - open the link from Mailpit (`localhost:8025`);
  - the browser gets a cookie;
  - `curl` with that cookie on `/api/v1/me` works;
  - onboarding as homeless works;
  - `/api/v1/world/plot-at?lon=19.0473&lat=47.5072` returns the
    Parliament as a civic building.
- Clippy is clean, the tests pass, and `/metrics` exposes the contract
  metrics.

## Review amendments (binding; they override anything above)

- **Stub signatures change:** `market::rent_home(…, onboarding: bool)`
  and `market::buy_plot(…, onboarding: bool)`. When `onboarding` is true,
  T12 skips the same-city check. **Onboarding inserts the avatar row
  first** (homeless, at the city centre containing `lon`/`lat`), then
  calls them.
- **Idempotency:** `/auth/*` needs no key and stores nothing. Other
  mutations need a session, so `game.idempotency.account_id` is always
  set.
- **`/health`** includes `clock: {acceleration, epoch}` from `GameClock`.
- **Config:** take the budget defaults and the magic-link limits from
  config (`bond.budget`, `features.auth`).
- **`city_state`:** call `cities::ensure_state` whenever a city is first
  touched (onboarding, `world/city`).
- **Startup:** retry until the schema and the config bundle exist.

- Suspended accounts get `403 account_suspended` on every authenticated endpoint. Check it in the `Session` extractor, cached for 60 s.

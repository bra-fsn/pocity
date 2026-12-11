# 10 — `terra-db`: repositories and the ledger

**Wave:** 2.
**Depends on:** T02 (schema), T04 (domain types) and T05 (the registry
schema, for integration tests).
**Owns:** `crates/db/**`.

## Goal

**All SQL lives here.** It is a typed, async repository layer over the
`game` and `registry` schemas, used by the API, tick, snapshot and rt
crates. Money moves only through the ledger API, which calls
`game.post_tx`.

## Read first

- [contracts/db.md](../../../reference/contracts/db.md);
- [contracts/domain.md](../../../reference/contracts/domain.md);
- the README's Rust conventions (`sqlx` runtime queries, no macros).

## Spec

**Crate:** `crates/db`, package `terra-db`. It depends on `terra-core`.

- **Pool and transactions:**
  - `Db::connect(url, max_conns) -> Db` wraps `PgPool`.
  - `db.tx().await -> Tx<'_>`. Every repository method takes `&mut Tx`
    or `&Db`, never a bare pool inside a transaction.
  - Serialization or deadlock failures (SQLSTATE `40001`/`40P01`) map to
    `DbError::Conflict`.
  - `with_retry(n, || async { … })` retries a closure on `Conflict`.
- **Errors:** a `DbError` (`thiserror`) with variants `NotFound`,
  `Conflict`, `InsufficientFunds` (mapped from the `insufficient_funds`
  exception), `Unbalanced`, `Constraint(String)` and `Sql(#[source]
  sqlx::Error)`.
- **Repositories**, as modules with free functions or small structs.
  Every write method takes `&mut Tx`.

| Module | Must provide |
|---|---|
| `registry` | `building(plot_id)`, `building_at(lon, lat)` (point-in-polygon, smallest area wins), `buildings_in_bbox(bbox, limit)`, `pois_for_plot(plot_id)`, `pois_near(lon, lat, radius_m, filter: categories/civic kinds, limit)` (ordered by distance, using `ST_DWithin` on geography), `city(city_id)`, `city_at(lon, lat)`, `nearest_office(lon, lat, seed)`, `city_population_and_area(city_id)` |
| `accounts` | `create_login_token`, `consume_login_token` (atomic: marks it used, returns the email and account), `create_account`, `account(id)`, `touch_last_seen`, `set_fresh_start` |
| `idempotency` | `get(key, account)`, `put(key, account, endpoint, status, response)` |
| `avatars` | `get`, `insert`, `update_*` (focused updaters: location, needs, housing/home, profession and training, workplace, activity, travel, traits, hobbies, budget), `in_city(city_id)` (streaming), `count_by_housing()` |
| `ledger` | `post(tx, kind, idem, tick_hour, city, plot, meta, &[(LedgerAccount, Coins)]) -> TxId`. It calls `game.post_tx`, and returns `InsufficientFunds` cleanly. Also `balance(account)`, `balances(&[accounts])`, `coin_supply()`, `entries_for(account, since, limit)`, and a convenience `transfer(from, to, amount, kind, …)` for the two-line case |
| `holdings` | `get`, `get_for_update`, `insert_from_registry(plot_id, owner, price, now)` (copies the geometry into `geom_frozen`), `by_owner`, `in_city(city_id)`, `set_status`, `set_arrears`, `set_bankrupt`, `delete` (back to the pool), `apply_damage`, `set_insured`, `upgrade` |
| `market` | `listing` CRUD; `auctions`: `open_auction`, `get`, `open_in_bbox`, `ending_before(t)`, `settle`; `bids`: `upsert_bid` and `top_bids(auction)` |
| `rentals` | `get`, `by_tenant`, `listed_in_bbox` (with the area and rent filters), `cluster_in_bbox(bbox, grid)` (counts and min/max per grid cell, done in SQL with `ST_SnapToGrid`), `create`, `occupy`, `end`, `due_for_rent(city)` |
| `businesses` | `get`, `create`, `update_settings`, `close`, `in_city_by_category(city)`, `record_hour(business_hourly)`, `series_30d(id)`, `regulars_count(id)` |
| `bank` | `mortgages`: create, active in a city, record a payment or a missed one; `deposits` |
| `cities` | `state(city_id)`, `upsert_state`, `record_hourly(city, hour, metrics)`, `active_cities()`, `mark_active(city)`, `members(city)`, `recompute_members(city)` |
| `bond` | `familiarity`: upsert a visit and return the level change; `stamps`: insert if new; `friendships`: record a meet; `diary`: append facts and read N days; `choices`: get or create today's options, choose |
| `notifications` | `create(account, kind, payload) -> id`, `list(account, since)`, `mark_read` |
| `civic` | Council members, proposals, votes, elections, candidates, ballots: everything T14 needs (CRUD plus tallies) |
| `reality` | `latest_snapshot(country)`, `snapshot(country, version)`, `hazards_unprocessed_intersecting(city_geom)`, `mark_hazard_processed` |
| `ops` | `tick_run_start` (insert … on conflict do nothing, returns whether this worker owns the run), `tick_run_finish(status, error)`, `purge_old(now)` |

- **Row structs:** one per table, with `#[derive(sqlx::FromRow)]`, using
  the domain newtypes where possible. Implement `sqlx::Type` for the
  newtypes (transparent) in this crate.
- **Geometry** is exchanged as GeoJSON (`ST_AsGeoJSON`/`ST_GeomFromGeoJSON`)
  or as lon/lat pairs. Don't pull a PostGIS binary codec crate.
- **Performance:**
  - provide batch variants where the tick needs them (e.g.
    `avatars::update_needs_batch(&[(AccountId, Needs)])` using `UNNEST`);
  - no N+1 queries in the per-city loops;
  - the tick processes about 10k avatars per city in seconds.

## Tests

- **Integration tests** in `tests/`, `#[ignore]`, run with `make test-db`
  against the compose database. Each test runs inside a transaction that
  is rolled back. Cover:
  - a ledger transfer;
  - an overdraft error;
  - idempotent posting;
  - holdings insert from the registry, using a real `plot_id` from the
    imported registry; skip with a message if the registry is empty;
  - an auction bid upsert;
  - the rental cluster query;
  - `building_at` on a known Budapest coordinate.
- Unit tests for the error mapping.

## Acceptance

- `cargo clippy -p terra-db --all-targets -- -D warnings` is clean.
- `make test-db` passes.
- No SQL string exists outside this crate. Grep the workspace in your
  report to confirm.
- Every public function has a doc comment saying which tables it touches
  and whether it locks rows.

## Review amendments (binding; they override anything above)

- **More functions others need:**
  - `accounts::{bump_session_ver, session_ver, set_onboarded, set_display_name, display_names(&[AccountId])}`;
  - `avatars::delete`;
  - `avatars::reset_daily_if_new_day(local_date)`, plus updaters for
    `spent_today` and `nudges_today`;
  - `cities::ensure_state(city_id, defaults)`, which creates the
    `city_state` row from config defaults if missing;
  - `cities::set_budget_effects`;
  - `rentals::{mine_as_landlord, units_for_plot, inc_failed_days, reset_failed_days}`;
  - `bank::mortgages_for(account)`;
  - `holdings::detail_for_owner(account)` (the `GET /holdings` shape);
  - `market::buyable_in_bbox(bbox, max_price, limit)`, which returns NPC
    candidates: buildings in the bbox without holdings, not civic. The
    pricing is done by the caller.
- **For T18:**
  - `snapshot::game_plots_in_tile(z14 x, y)`: plots with holdings,
    businesses or rentals whose centroid is in the tile, with the
    centroid, the outer ring simplified by `ST_SimplifyPreserveTopology`
    (about 1 m, at most 64 points), the height, the owner's display name
    and the business category;
  - `snapshot::residential_buildings_in_tile(x, y, limit)`, for the NPC
    vacancy summary;
  - `snapshot::tiles_with_game_rows(city_id)`.
- **For T14:** `civic::{members_of, resident_since(account, city), council(city), add_council_member, remove_council_member, inc_missed_votes, reset_missed_votes, proposals_closing(before), tally(proposal), open_proposal_for_lever, election_for_year(city, year), set_election_phase, candidates_ranked(election), ballot_upsert, vote_upsert}`.
- **Ledger metrics:** `ledger::post` increments the minted and burned
  counters from events.md.
- **`LedgerAccount::Deposit`** is supported.

- Create the stub `src/admin.rs`, declared `pub mod admin;` with a doc comment saying "filled by T25". T25 adds its queries there.
- `holdings` functions expose `frozen`, and the write helpers return `DbError::Constraint("plot_frozen")` for frozen plots.

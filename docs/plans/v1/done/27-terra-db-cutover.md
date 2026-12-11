# 27 — All SQL in terra-db (cut-over)

**Status: done (2026-12-11).** `tools/check-no-sql.sh` (run by `make lint`)
finds no SQL outside `crates/db`, and the `terra_db::api` modules hold only
statements with no counterpart in the shared repositories. Left for later:
`tick_civic`, `tick_world` and `ticks` still repeat a few `civic`, `cities`
and `avatars` reads and writes inside `terra-db` itself (see
[`PROGRESS.md`](../PROGRESS.md)).

**Depends on:** 10, and the backend review fixes (round A) that added the
terra-db lifecycle routines.
**Owns:** `crates/db/**`, plus the store layers being replaced:
`crates/api/src/store/**`, `crates/api/src/market/live.rs`,
`crates/api/src/business/live.rs`, `crates/api/src/civic/` SQL,
`crates/tick/src/store.rs`, `crates/snapshot/src/queries.rs`,
`crates/rt/src/session.rs` SQL.

## Why

Plan 10 says all SQL lives in `terra-db`. The first implementation did
not do that: api, tick, admin, snapshot and rt each carry their own SQL.
`game.post_tx` keeps the ledger itself safe, but the state around money
diverged. "Return a plot to the pool" was written three times (admin,
api fresh start, tick bankruptcy) and the three disagreed on mortgages,
housing, auctions and listings. One implementation per operation is the
fix.

## Spec

1. **Money and lifecycle first.** Switch api, tick and admin to the
   terra-db functions for: plot release and transfer, bids and auction
   settlement, fresh start, the onboarding starter grant, rent and
   eviction, mortgage payments, business open/close. Delete the local
   copies.
2. **Then the rest of the writes**, function by function, keeping
   behaviour identical (the existing tests are the oracle; add one where
   a path has none).
3. **Then the read paths:** snapshot queries, the rt session check, the
   api views.
4. **Guard:** a CI check (`tools/check-no-sql.sh`, run by `make lint`)
   that fails on `sqlx::query` or `query_as` outside `crates/db`.
5. Remove the stale "terra-db does not yet export repositories" comments.

## Acceptance

- `make lint` passes, including the guard.
- All unit tests and the `#[ignore]` integration tests of every crate
  pass against a freshly migrated scratch database.
- The tick's 48-hour live test and the api market tests produce the same
  ledger totals as before the cut-over.

## Do together with

[28](../wip/28-review-fixes-api-tick.md) and the review findings in
[28b](28b-review-findings-api-tick.md): fix each finding in the terra-db
version of the function while cutting over.

# Progress

Status of the playable slice as of 2026-12-11. Plans: [README.md](README.md).

## Implemented and verified

Verified means: compiles, `cargo clippy --all-targets -- -D warnings` clean,
unit tests pass, and where relevant the DB, NATS and S3 integration tests pass
against the scratch database (see
[recreate-test-database](../../how-to-guides/recreate-test-database.md)),
plus edge checks.

- Local stack, DB schema and migrations, config bundle, `terra-core`
  (including economy), `terra-db` (plans 01-04, 09, 10).
- Registry import, map build, reality service, weather bake (05-08).
- API foundation, market, business and avatar routes (11-13); tick
  foundation (15); realtime gateway (17); snapshots (18).
- Client: net and onboarding, PMTiles world source, panels, layers, i18n and
  server texts (19-22, 24); admin dashboard (25).
- Landing gate and business page: unit and edge-check level only (26).
- All SQL in `terra-db` (27) and the review findings of 28b: the api, tick,
  snapshot, rt and admin crates hold no SQL (`tools/check-no-sql.sh`, run by
  `make lint`). The `terra_db::api` modules keep only statements the shared
  repositories do not have; accounts, registry, civic, ledger balances and
  most of the market, holdings, rentals, businesses, bank, bond and avatar
  reads and writes use one function each. The api tests, the tick's 48-hour
  live run and the db lifecycle tests pass against a scratch database.
- Re-review 28c: the tick's capping is gone. Every obligation is a ledger
  transaction of its own, posted after its domain row's compare-and-set, with
  a failure branch for a short wallet (plan 16, "Charge model"). Fire sales
  settle under a lock on the winner's bid. Idempotency claims carry an attempt
  token and are taken over only when their owner is gone; tick runs carry a
  run token. The race tests are in `crates/tick/tests/live_races.rs`.

## Plan 35: end-to-end run (2026-12-11, separate project `terrastead-e2e`)

Brought up from scratch with the BBBike Budapest extract (524 576 buildings,
39 municipalities): migrate, config-publish, geoip, registry import (about
12 min incl. slope), mapbuild (1.5 min), app, data and obs. Played in the
built-in browser: gate, spectator map, magic link, onboarding (Rent in the UI;
Homeless and Rent by API), live ticks (wages, diary, inbox, wallet), list and
rent a plot, snapshot tile, `/business/` and its magic-link return, admin
(players, ledger, audit rows) and Grafana. Bugs found and fixed are in the
change list below. Open: Buy-at-onboarding is unaffordable from the starter
grant; the bot simulator report is summarised in the run notes; the scripted
(Playwright) run and the "twice from `make reset`" acceptance are not done.

Fixed: registry `post.sql` (invalid `UPDATE ... FROM LATERAL`, no commercial
plots without a POI so desk-job workplaces never existed, city area computed
per row), `_tz` reload, login-token expiry on the game clock, onboarding
rental search bbox over the 3 km cluster limit, admin without the game clock
and with the wrong api health URL, mimir config, alloy project name, diary
text for the soup kitchen.

## Not yet verified end to end

- Civic (14): the API has never been tested against a database.
- Tick stages (16): tests are thin.
- Plans 29-36 (balance, legal, social login, sharing, payments, business
  portal, end-to-end slice, public transport) are not started.

## What remains of the cut-over (27, 28)

- `terra-db` still repeats a few queries internally: `tick_civic`
  (council, candidates, proposal status, NPC flag), `tick_world` and `ticks`
  overlap `civic`, `cities`, `avatars` and `holdings`. Merge them the way the
  api copies were merged (one function per operation, the tests as oracle).
- Plan 28 stays open for item 8 (`/geo` memory, deferred until more than one
  api replica). The tick has no residency check of its own, so
  `resident_long_enough` is used by the api ballot check only.
- `real_dbip_file_resolves_a_public_address` (api) needs the DB-IP file and
  fails without it; the other tests do not.

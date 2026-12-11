# 28 — Review fixes in the api and the tick

**Status: open, one item deferred.**

Left:

- **8 `/geo` memory:** deliberately deferred until there is more than one api
  replica.
- **5 (tick half):** the api ballot check uses `resident_long_enough`. The
  tick has no residency check of its own (ballots are validated when they are
  cast and the tally counts the stored ballots), so there was nothing to
  switch. Add a tally-time check only if plan 14 asks for one.

All other items are done. The SMTP and cookie variables (items 9, 12) are
passed to the api by `compose.yaml` and listed in `.env.example`, and the
client has a message for every error code in the api contract (item 7 added
`no_election`).

**Depends on:** 27 (do these in the terra-db version of each function).
**Owns:** `crates/api/**`, `crates/tick/**`, `crates/core/src/economy/civic.rs`.

Findings from the review of 2026-12-11 that land in the api and the tick.

1. **Onboarding with Rent or Buy always fails.** The rent or buy is
   posted before the starter grant, so `insufficient_funds`; and both
   legs reuse one idempotency key, so a replay returns the wrong
   transaction. Post the grant first. Derive one key per leg:
   `uuid_v5(request_key, kind)`. Key the starter grant per account,
   `uuid_v5(account_id, "starter_grant")`, so a reset onboarding can't
   mint a second grant. (`post_tx` now raises when a replayed key has a
   different kind.)
2. **Refuse the known dev JWT secret** in api and rt unless
   `TERRA_DEV=1`.
3. **Trusted proxies:** api (`/geo`) and rt use the shared
   `terra_core::net` helper instead of their own copies.
4. **Election dates:** plan 14 wins. The calendar date is the closing
   day of voting. Align `economy::civic::election_dates` with it, make
   the tick's `schedule_for` call it, and delete the duplicate.
5. **Residency check:** one function in terra-core
   (`resident_long_enough`), used by the api ballot check and the tick;
   delete the api copy (`crates/api/src/civic/mod.rs`).
6. **Hiring cap:** `POST /business/{id}/hire` checks the staff cap from
   the building's floor area, not only PATCH.
7. **Elections without an election row:** decide and document the
   response (`404 no_election` is suggested) in the api contract.
8. **`/geo` memory:** the DB-IP reader holds about 125 MB per api
   replica. Move the lookup to a small shared service or the edge
   (`ngx_http_geoip2_module`) once there is more than one replica.

9. **SMTP auth:** the mail sender supports `SMTP_USERNAME`,
   `SMTP_PASSWORD` and STARTTLS/TLS (production mail needs them; Mailpit
   doesn't), and compose passes them to the api.

10. **Supply after the ledger change:** `system:*` accounts no longer have
    `balances` rows. `tick/src/stages/bank.rs` `load_balances` still asks
    for `system:mint`/`system:burn`; switch it (and anything else reading
    supply) to `game.coin_supply()` or the terra-db helper.
11. **Starter grant key:** onboarding uses `terra_db::ledger::starter_grant_key`
    and `derive_key` (item 1).

## Acceptance

Each item has a test; the onboarding flows Homeless, Rent and Buy all
pass end to end against a migrated database with a registry fixture.

## Added after the client review (2026-12-11)

12. **Business host:** `business.terrastead.world` is served by the same
    edge from the same file tree (its `/` redirects to `/business/`).
    Add `COOKIE_DOMAIN` (e.g. `.terrastead.world`; unset locally) for the
    session cookie so sign-in carries across both hosts, and expose
    `business_url` in the public config (`GET /config`, contract
    `config.md`), default `/business/`.

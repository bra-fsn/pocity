# Implementation plans (v1)

Sequenced, self-contained work orders for Terrastead's playable slice (see
[`PROGRESS.md`](PROGRESS.md) for where things stand). Each plan is executed by
a coding agent in a fresh session; [`CONVENTIONS.md`](CONVENTIONS.md) carries
the shared rules (global conventions, review amendments, handing a plan to an
agent, world scope). The fixed contracts are in
[`../../reference/contracts/`](../../reference/contracts/).

Layout:

- [`done/`](done/) — completed plans
- [`wip/`](wip/) — plans in progress or not yet started

Execution protocol:

1. A coordinator session plans the work, writes or amends the plan file, and
   hands exactly one plan (plus CONVENTIONS.md) to an implementing agent.
2. A Sonnet agent implements that plan until its gates are green. It does
   NOT commit, and ends with a report (built, verified, incomplete,
   contract change requests).
3. An Opus agent reviews the diff against the plan and the contracts.
4. The coordinator re-runs the gates independently, resolves review findings,
   and commits.
5. Only then does the next plan start; plans assume all predecessors are
   committed.
6. When a plan is accepted, move it from `wip/` to `done/` and update the
   table below.

Plans were called T01-T26 before 2026-12-11; T07 = plan 07.

| # | file | status | area | depends on |
|---|---|---|---|---|
| 01 | `done/01-local-stack.md` | done | local stack and workspace bootstrap | — |
| 02 | `done/02-db-schema.md` | done | game DB schema and migrations | 01 |
| 03 | `done/03-config-bundle.md` | done | config bundle (rules as data) | — |
| 04 | `done/04-core-foundation.md` | done | `terra-core`: domain, config, CEL, configctl | 01 |
| 05 | `done/05-registry-import.md` | done | OSM plot registry import | 01 |
| 06 | `done/06-map-build.md` | done | basemap and terrain PMTiles | 01 |
| 07 | `done/07-reality-service.md` | done | reality service (economy data, hazards) | 01 |
| 08 | `done/08-weather-s3.md` | done | weather bake writes to S3 | 01 |
| 09 | `done/09-core-economy.md` | done | `terra-core` economy functions | 03, 04 |
| 10 | `done/10-db-crate.md` | done | `terra-db`: repositories and ledger | 02, 04, 05 |
| 11 | `done/11-api-foundation.md` | done | API: server, auth, player, world | 09, 10 |
| 12 | `done/12-api-market.md` | done | API: market, auctions, rentals, bank, holdings | 11 |
| 13 | `done/13-api-business-avatar.md` | done | API: business, avatar, bond | 11 |
| 14 | `wip/14-civic.md` | wip (API never tested against a DB) | civic: councils and elections (API and tick) | 11, 15 |
| 15 | `done/15-tick-foundation.md` | done | `terra-tick`: scheduler, runner, first stages | 09, 10 |
| 16 | `wip/16-tick-stages.md` | wip (stage tests thin) | tick stages: business, rent, tax, auctions, bankruptcy, hazards, bank, diary | 15 |
| 17 | `done/17-realtime.md` | done | `terra-rt` realtime gateway | 04, 10 |
| 18 | `done/18-snapshots.md` | done | `terra-snapshot`: public city snapshots | 09, 10 |
| 19 | `done/19-client-net-onboarding.md` | done | client: API, auth, spectator, onboarding, HUD | contracts (11, 17 for e2e) |
| 20 | `done/20-client-world-source.md` | done | client: PMTiles source, server picking, day and night | 06, 19 |
| 21 | `done/21-client-panels.md` | done | client: avatar, bond, business, rental, civic panels | 19 |
| 22 | `done/22-client-layers.md` | done | client: rental map, ownership, broken buildings, walkers | 18, 19, 20 |
| 23 | `wip/23-sim-and-dashboards.md` | wip (30-minute sim run never done) | bot simulator and economy dashboards | 11–18 |
| 24 | `done/24-i18n.md` | done | full i18n pass and locales | 19–22 |
| 24b | `done/24-i18n-server-texts.md` | done | server texts: magic-link mail in all 7 locales | 24 |
| 25 | `done/25-admin-dashboard.md` | done | admin dashboard, operations console, S3-backed observability | 01, 10–18 |
| 26 | `wip/26-landing-gate.md` | wip (needs end-to-end check) | landing gate, IP location, business page | 01, 11, 19 |
| 27 | `done/27-terra-db-cutover.md` | done | all SQL in `terra-db` (cut-over) | 10 |
| 28 | `wip/28-review-fixes-api-tick.md` | wip (item 8, `/geo` memory, deferred) | review fixes in the API and the tick | 27 |
| 28b | `done/28b-review-findings-api-tick.md` | done | review findings in the API and the tick (companion to 27, 28) | 27 |
| 28c | `done/28c-rereview-findings.md` | done | re-review findings after the cut-over: per-item charges, fire sale, idempotency claims, lock order | 27, 28b |
| 29 | `wip/29-business-capacity-balance.md` | wip | business capacity follows the building, with a cap | 09, 16 |
| 30 | `wip/30-legal-privacy.md` | wip | legal: privacy, consent, terms, attributions | 11, 19, 26 |
| 31 | `wip/31-social-login.md` | wip | sign in with Google, Facebook, Apple | 11, 30 |
| 32 | `wip/32-sharing-and-challenges.md` | wip | sharing, "challenge a friend", referrals | 19, 26, 31 |
| 33 | `wip/33-payments-and-monetization.md` | wip | payments and the first paid products | 30, 31 |
| 34 | `wip/34-business-portal.md` | wip | business portal (Landmarks) | 26, 30, 31, 33 |
| 35 | `wip/35-playable-slice-e2e.md` | wip | playable slice end to end: real city, scripted browser run | 01–26, 27, 28 |
| 36 | `wip/36-public-transport.md` | wip | public transport timetable simulation and live overlay | 06, 18, 20, 22, 30 |
| 37 | `wip/37-living-city.md` | wip | living city: place-aware street life, bikes and motorbikes, planes, visible avatar trips | 13, 16, 18, 20, 22, 36 |
| 38 | `wip/38-apartments-and-units.md` | wip | apartments: computed units, levels from height, single-flat ownership and rentals | 05, 09, 12, 21 |
| 39 | `wip/39-the-arc.md` | wip | the arc: daily agenda, life chapters, achievements and passport, city projects, leagues, riddle and forecast league | 13, 14, 16, 18, 21, 32, 38 |

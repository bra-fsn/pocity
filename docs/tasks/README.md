# Terrastead — implementation tasks

These tasks take the prototype (a client-only map plus a `localStorage` game
mock) to a **playable vertical slice**:
- real accounts;
- a server-authoritative economy with an hourly tick;
- NPC filler, careers, housing, businesses, auctions and bankruptcy;
- avatars with needs and a diary;
- real weather and real economic data;
- councils;
- a bot simulator to judge whether the dynamics work.

The whole thing runs on a laptop with `docker compose`, built from the same
images and config that will later run on Kubernetes.

Read the design docs first: [game-design.md](../game-design.md) for what,
and [architecture.md](../architecture.md) for how.

## How to use these files (for the coding agent)

1. **Read the contracts first.** Everything in [contracts/](contracts/) is
   **fixed**: IDs, tables, endpoints, JSON shapes, NATS subjects, S3 keys,
   config keys. Implement against them exactly.
   - If a contract is wrong or missing something, **do not silently
     change it**. Add a `## Contract change requests` section to your
     final report, and write the smallest compatible workaround.
2. **Only create or modify the files your task owns.** Each task lists
   them under *Owns*.
   - Other tasks may rely on stub files created by an earlier task. Fill
     them, but keep their public signatures.
   - If you need a change in a file you don't own, put it in your report.
3. **Respect the dependencies.** A task in wave N may assume every task
   in earlier waves is merged.
   - Tasks in the same wave are independent and can run in parallel.
   - If you need something from a same-wave task, code against the
     contract and mock it in tests.
4. **Done means:**
   - it builds;
   - tests pass;
   - it runs in the local compose stack (`make up`);
   - the acceptance checks in the task pass;
   - docs are updated where the task says so.
5. **Report back:**
   - what you built;
   - how you verified it (commands and output);
   - what is incomplete;
   - contract change requests, if any.

## Waves and ownership

| Wave | Task | Area | Owns (paths) |
|---|---|---|---|
| 0 | [T01](T01-local-stack.md) | Local stack and workspace bootstrap | `compose.yaml`, `Makefile`, `.env.example`, `deploy/**` except `deploy/local/grafana/dashboards/**`, root `Cargo.toml`, `rust-toolchain.toml`, `.dockerignore`, `.gitignore`. Removes `docker-compose.yml`, `Dockerfile`, `nginx.conf` |
| 1 | [T02](T02-db-schema.md) | Game DB schema and migrations | `db/**` |
| 1 | [T03](T03-config-bundle.md) | Config bundle (rules as data) | `config/**` except `config/sim/**` |
| 1 | [T04](T04-core-foundation.md) | `terra-core`: domain, config, CEL, configctl | `crates/core/**` except `src/economy/**` |
| 1 | [T05](T05-registry-import.md) | OSM plot registry import | `services/registry/**` |
| 1 | [T06](T06-map-build.md) | Basemap and terrain PMTiles | `services/mapbuild/**` |
| 1 | [T07](T07-reality-service.md) | Reality service (economy data, hazards) | `services/reality/**` |
| 1 | [T08](T08-weather-s3.md) | Weather bake writes to S3 | `services/weather/**`, `web/js/weather/weather.js` |
| 2 | [T09](T09-core-economy.md) | `terra-core` economy functions | `crates/core/src/economy/**`, `crates/core/tests/economy*`, `config/sim/**` |
| 2 | [T10](T10-db-crate.md) | `terra-db`: repositories and ledger | `crates/db/**` |
| 3 | [T11](T11-api-foundation.md) | `terra-api`: server, auth, player, world | `crates/api/**` except the files T12–T14 own |
| 4 | [T12](T12-api-market.md) | API: market, auctions, rentals, bank, holdings | `crates/api/src/routes/market.rs`, `crates/api/src/market/**` |
| 4 | [T13](T13-api-business-avatar.md) | API: business, avatar, bond | `crates/api/src/routes/{business,avatar}.rs`, `crates/api/src/{business,avatar}/**` |
| 4 | [T14](T14-civic.md) | Council and elections (API and tick) | `crates/api/src/routes/civic.rs`, `crates/api/src/civic/**`, `crates/tick/src/stages/civic.rs` |
| 3 | [T15](T15-tick-foundation.md) | `terra-tick`: scheduler, runner, first stages | `crates/tick/**` except the stage files T14 and T16 own |
| 4 | [T16](T16-tick-stages.md) | Tick stages: business, rent, tax, auctions, bankruptcy, hazards, bank, diary | `crates/tick/src/stages/{business,rent,tax,auctions,bankruptcy,hazards,bank,diary,npc_market}.rs`, `crates/tick/src/testutil.rs` |
| 3 | [T17](T17-realtime.md) | `terra-rt`: realtime gateway | `crates/rt/**` |
| 3 | [T18](T18-snapshots.md) | `terra-snapshot`: public city snapshots | `crates/snapshot/**` |
| 3 | [T19](T19-client-net-onboarding.md) | Client: API, auth, spectator, onboarding, HUD panels | `web/js/net/**`, `web/js/game/{store,state,hud,plotcard,onboarding,panels-registry,messages}.js`, `web/index.html`, `web/hud-demo.html`, `web/css/app.css` |
| 3 | [T20](T20-client-world-source.md) | Client: PMTiles source, server picking, day and night, layer hook | `web/js/city/**`, `web/js/main.js`, `web/js/terrain.js`, `web/js/coords.js`, `web/js/vendor/pmtiles*.js` |
| 4 | [T21](T21-client-panels.md) | Client: avatar, bond, business, rental and civic panels | `web/js/game/panels/**`, `web/css/panels.css` |
| 4 | [T22](T22-client-layers.md) | Client: rental map, ownership, broken buildings, walkers | `web/js/layers/**` |
| 5 | [T23](T23-sim-and-dashboards.md) | Bot simulator and economy dashboards | `tools/sim/**`, `deploy/local/grafana/dashboards/**` |
| 6 | [T24](T24-i18n.md) | Full i18n pass and locales | `web/js/i18n.js`, `web/locales/**`, `tools/i18n-check.mjs`, plus string-only edits anywhere under `web/` (runs alone) |

**Stubs:** several tasks create a stub file inside another task's
directory, so the code compiles and links before that task lands:
- T04 creates `economy/mod.rs`, which T09 fills;
- T11 creates the route and service stubs that T12–T14 fill;
- T15 creates the stage stubs that T14 and T16 fill;
- T19 creates `game/panels/index.js`, which T21 fills;
- T20 creates `layers/index.js`, which T22 fills.

The later task replaces the stub's body and keeps its exported
signature.

The order is: wave 0, then wave 1 in parallel, and so on. Waves 3 and 4
mix backend and client tasks; they don't touch the same files, so they
can run in parallel.

## Repository layout (target)

```
compose.yaml            local stack (T01)
Makefile                make up / down / logs / seed / sim … (T01)
Cargo.toml              Rust workspace, members = ["crates/*"] (T01)
crates/
  core/                 terra-core: domain types, config, CEL, economy (T04, T09)
  db/                   terra-db: sqlx repositories, ledger (T10)
  api/                  terra-api binary (T11–T14)
  tick/                 terra-tick binary (T15, T16, T14)
  rt/                   terra-rt binary (T17)
  snapshot/             terra-snapshot binary (T18)
config/                 rules-as-data YAML bundle + JSON Schemas (T03)
db/migrations/          SQL migrations for schema `game` (T02)
services/
  registry/             osm2pgsql flex import → schema `registry` (T05)
  mapbuild/             Planetiler + terrain → PMTiles in S3 (T06)
  reality/              economic data + hazard feeds (T07)
  weather/              GFS bake → S3 (T08)
web/                    static client (T19–T22, T24)
tools/sim/              bot simulator (T23)
deploy/
  docker/               Dockerfiles (T01)
  local/                nginx edge, init scripts, grafana provisioning (T01, T23)
docs/tasks/contracts/   the fixed contracts (do not edit in a task)
```

## Global conventions

### All code
- **Secrets** come from environment variables only (see `.env.example`).
  Never commit secrets.
- **Config:** anything a game designer might tune goes in `config/`, not
  in code. Code reads it through `terra-core` (Rust) or from the public
  config endpoint (client).
- **Time:** all timestamps are UTC (`timestamptz`). Local time comes from
  the city's IANA time zone (`registry.cities.tz`).
- **Money:** coins are integer **centi-coins** (`i64`; 1 coin = 100).
  Never use floats for balances.
- **User-facing text:** every string goes through i18n keys. Rust returns
  error *keys*, never prose; the client translates with `t()`.
- **No AI attribution** anywhere: commits, comments, PR texts.

### Rust (crates/*)
- **Toolchain:** edition 2024, the stable toolchain pinned in
  `rust-toolchain.toml`. `cargo fmt`, plus `cargo clippy --all-targets
  -- -D warnings`, must be clean. Workspace lints are set in the root
  `Cargo.toml` (T01).
- **Errors:**
  - library crates (`core`, `db`) use **`thiserror`** enums;
  - binaries use **`anyhow`** with `.context(...)`;
  - no `unwrap()` or `expect()` outside tests, except for invariant bugs,
    with a message;
  - error messages are lowercase, with no trailing period.
- **Async:**
  - `tokio`;
  - never hold a lock across `.await`;
  - CPU-heavy work goes in `spawn_blocking`;
  - graceful shutdown uses a `CancellationToken`.
- **Types:**
  - newtypes for IDs and money (`AccountId(Uuid)`, `PlotId(String)`,
    `Coins(i64)`);
  - enums for states;
  - parse at the boundary ("parse, don't validate").
- **Arithmetic:** checked or saturating for money; no `as` for narrowing
  casts.
- **Logging:**
  - `tracing` with structured fields;
  - JSON logs in containers;
  - never log emails, tokens or cookies.
- **Database:**
  - `sqlx` 0.8 with **runtime** queries (`sqlx::query_as::<_, T>(...)`);
    no compile-time macros, so builds never need a live database;
  - all SQL lives in `terra-db`.
- **Metrics:** a Prometheus `/metrics` endpoint on each binary
  (`metrics` + `metrics-exporter-prometheus`), using the names in
  [contracts/events.md](contracts/events.md#metrics).
- **Tests:**
  - unit tests in `#[cfg(test)]` modules;
  - integration tests in `tests/`;
  - DB tests use the compose Postgres via `DATABASE_URL`, are marked
    `#[ignore]`, and run with `make test-db`.
- **Dependencies:**
  - shared versions live in `[workspace.dependencies]` in the root
    `Cargo.toml` (T01 pins them);
  - crates use `dep.workspace = true`;
  - a task needing a new dependency adds it **only to its own crate's**
    `Cargo.toml`, with an explicit version.

### Python (services/*, tools/*)
- Python 3.12, `requirements.txt` with pinned versions, `ruff` clean, and
  type hints.
- Each service is a container with a `--once` flag for a single run, and
  loops on a schedule otherwise.
- Logs go to stdout as JSON lines.

### Client (web/*)
- Plain ES modules, no bundler, no framework. Three.js is already
  vendored.
- New user-facing strings use `t(key, params)` from `web/js/i18n.js`.
  - Each module directory you own gets its own `messages.js`, which
    exports `{ en: {...}, hu: {...} }` and calls `registerMessages(...)`
    from `i18n.js` on import.
  - Key prefixes follow the area: `net.`, `onb.`, `panel.avatar.`,
    `layer.rent.`, and so on.
  - Do not edit `i18n.js` itself. T24 consolidates everything into
    `web/locales/` at the end.
- All server calls go through `web/js/net/api.js` (T19). No other module
  calls `fetch` against `/api`.
- The client is never trusted. It shows server state and sends intents.

## Review amendments (binding; they override anything above)

- **Dependency lines:** tasks that live inside another task's crate (T12,
  T13 and T14 in `terra-api`; T14 and T16 in `terra-tick`; T09 in
  `terra-core`) may add **dependency lines only** to that crate's
  `Cargo.toml`, and nothing else in that file.
- **`.env.example`:** any task may **append** lines for its own new
  variables, with a comment naming the task. T01 owns the rest of the
  file.
- **Acceptance across waves:** where an acceptance check needs a task from
  the same or a later wave, satisfy it with SQL seed helpers or the
  mock API, and say so in your report. The full end-to-end check happens
  after the dependency lands.
- **Contract additions:** each contract file ends with an "Additions"
  section produced by a cross-task review. It is as binding as the rest
  of the contract.

## Handing a task to Cursor

Start each task in a fresh Cursor chat, ideally on its own git branch,
and merge the waves in order. Paste this prompt, replacing `TNN`:

> Implement task `docs/tasks/TNN-….md` in this repository. First read
> `docs/tasks/README.md`, every file in `docs/tasks/contracts/`
> (including their "Additions" sections), and the docs your task file
> lists under "Read first". Only create or modify the files your task
> owns. Follow the task's spec, the review amendments at the end of the
> task file (they override earlier text), and the global conventions.
> Verify every acceptance item and show me the commands and their
> output. Finish with a report: what you built, how you verified it,
> what is incomplete, and any contract change requests. Never add AI or
> Claude attribution to commits or comments.

**Suggested order:**
1. T01.
2. T02–T08 in parallel.
3. T09 and T10.
4. T11, T15, T17, T18, T19 and T20 in parallel.
5. T12, T13, T14, T16, T21 and T22 in parallel.
6. T23.
7. T24, alone.

Review each wave's reports for contract change requests before starting
the next wave.

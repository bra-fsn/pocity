# Conventions for plan-executing agents

These plans take the prototype (a client-only map plus a `localStorage` game
mock) to a **playable vertical slice**: real accounts, a server-authoritative
economy with an hourly tick, NPC filler, careers, housing, businesses,
auctions and bankruptcy, avatars with needs and a diary, real weather and
economic data, councils, and a bot simulator to judge whether the dynamics
work. The whole thing runs on a laptop with `docker compose`, built from the
same images and config that will later run on Kubernetes.

Read the design docs first: [game-design.md](../../explanation/game-design.md)
for what, and [architecture.md](../../explanation/architecture.md) for how.
Read this file fully before starting any plan; every plan file assumes you did.

Naming: plans were called T01-T26 before 2026-12-11; T07 = plan 07. Text
inside plans may still say "T10" for plan 10.

## How to use these files (for the coding agent)

1. **Read the contracts first.** Everything in [reference/contracts/](../../reference/contracts/) is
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

## Ground rules

- **Do not `git commit`, `git push` or rewrite history.** Leave all changes in
  the working tree; the coordinator reviews and commits.
- Do not start a plan on a dirty tree unless the plan says the in-tree changes
  are its subject. If `git status` shows unrelated changes, stop and report.
- Never weaken an existing test to make it pass. Fixing a test's bug is fine;
  loosening its assertion is not.

## Waves (parallelism)

Plans are executed one at a time (see the execution protocol in
[README.md](README.md)). The original plan set was designed in waves: plans in
the same wave touch disjoint files and could run in parallel, and a plan could
assume every plan of an earlier wave was merged. In order: 01; then 02-08;
then 09-10; then 11, 15, 17, 18, 19, 20; then 12, 13, 14, 16, 21, 22; then 23,
25, 26; then 24 alone. When running plans in parallel, give each its own
branch or worktree, and check the "Owns" lists do not overlap. The "depends
on" column of the plans table is authoritative.

**Stubs:** several plans create a stub file inside another plan's directory, so
the code compiles and links before that plan lands: 04 creates
`economy/mod.rs`, which 09 fills; 11 creates the route and service stubs that
12-14 fill; 15 creates the stage stubs that 14 and 16 fill; 19 creates
`game/panels/index.js`, which 21 fills; 20 creates `layers/index.js`, which 22
fills. The later plan replaces the stub's body and keeps its exported
signature.

## Repository layout (target)

```
compose.yaml            local stack (01)
Makefile                make up / down / logs / seed / sim … (01)
Cargo.toml              Rust workspace, members = ["crates/*"] (01)
crates/
  core/                 terra-core: domain types, config, CEL, economy (04, 09)
  db/                   terra-db: sqlx repositories, ledger (10)
  api/                  terra-api binary (11–14)
  tick/                 terra-tick binary (15, 16, 14)
  rt/                   terra-rt binary (17)
  snapshot/             terra-snapshot binary (18)
config/                 rules-as-data YAML bundle + JSON Schemas (03)
db/migrations/          SQL migrations for schema `game` (02)
services/
  registry/             osm2pgsql flex import → schema `registry` (05)
  mapbuild/             Planetiler + terrain → PMTiles in S3 (06)
  reality/              economic data + hazard feeds (07)
  weather/              GFS bake → S3 (08)
web/                    static client (19–22, 24)
tools/sim/              bot simulator (23)
deploy/
  docker/               Dockerfiles (01)
  local/                nginx edge, init scripts, grafana provisioning (01, 23)
docs/reference/contracts/  the fixed contracts (do not edit in a plan)
docs/plans/v1/          plans (done/, wip/), this file, PROGRESS.md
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
  [reference/contracts/events.md](../../reference/contracts/events.md#metrics).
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

## Handing a plan to a coding agent

Start each plan in a fresh session, ideally on its own git branch or
worktree, and merge in dependency order. Give the agent exactly one plan file
plus this file. A prompt that works, replacing `NN-name`:

> Implement plan `docs/plans/v1/wip/NN-name.md` in this repository. First
> read `docs/plans/v1/CONVENTIONS.md`, every file in
> `docs/reference/contracts/` (including their "Additions" sections), and the
> docs your plan lists under "Read first". Only create or modify the files
> your plan owns. Follow the plan's spec, the review amendments at the end
> of the plan file (they override earlier text), and the global
> conventions. Do not commit. Verify every acceptance item and show the
> commands and their output. Finish with a report: what you built, how you
> verified it, what is incomplete, and any contract change requests. Never
> add AI or Claude attribution to commits or comments.

Review the reports for contract change requests before starting the next
plan. When a plan is accepted, the coordinator moves it from `wip/` to
`done/` and updates the table in [README.md](README.md).

## World scope

The game is **global**. `OSM_EXTRACT_URL` (Hungary by default) only keeps
the laptop build small. Every pipeline must run unchanged on the planet
file in production, and no code may assume the extract's area. Elevation
is global from day one, through a read-through cache (see
[reference/contracts/storage.md](../../reference/contracts/storage.md)).

# 25 — Admin dashboard and operations console

**Wave:** 5, in parallel with T23.
**Depends on:** T10–T18 (backend) and T01 (edge, the obs stack slots).

**Owns:**
- `crates/admin/**` (binary `terra-admin`);
- `web/admin/**` (the static admin UI);
- `deploy/local/obs/**` (Alloy, Mimir and Loki configs);
- `deploy/local/grafana/provisioning/**`;
- `crates/db/src/admin.rs` (a stub from T10);
- a new migration file `db/migrations/*_admin.sql`.

T02 owns the other migrations; adding a new file is allowed.

## Goal

One place where an operator can see and do **everything an admin might
need at any time**, without shell or SQL access:
- inspect and fix players, property, businesses, cities and the economy;
- control the tick, the config, the data pipelines and hazards;
- see live statistics and logs.

Every admin action is authenticated, confirmed, reasoned and
**audit-logged**.

Statistics reuse standard tools, backed by **object storage**, so the
observability stack keeps no local state to replicate or back up:
- **Grafana**;
- **Grafana Alloy**, the scraper and log shipper;
- **Grafana Mimir**, metrics stored in S3;
- **Grafana Loki**, logs stored in S3.

## Read first

- [CONVENTIONS.md](../CONVENTIONS.md) and all of [contracts/](../../../reference/contracts/);
- [docs/explanation/architecture.md](../../../explanation/architecture.md): observability and
  security;
- [docs/explanation/game-design.md](../../../explanation/game-design.md): every system an admin might
  need to touch.

## Part A: authentication

- **Users** are defined in the environment/secret `ADMIN_USERS`:
  `name:<argon2id PHC string>`, separated by `;`.
  - They are deliberately **not** in the `config/` bundle, which is
    published to NATS and partly served publicly.
  - Locally it is in `.env`; in Kubernetes, a Secret.
  - `terra-admin hash-password` reads a password from stdin (no echo)
    and prints an argon2id hash: m = 64 MiB, t = 3, p = 1, 16-byte salt.
  - At startup, refuse any hash weaker than these parameters, and any
    non-argon2id hash.
- **HTTP Basic auth** on everything under `/admin/`:
  - The edge (nginx, T01) uses `auth_request /admin/_auth` to
    `terra-admin`. That one endpoint verifies the credentials with a
    constant-time argon2 check, caching a successful verification for 5
    minutes per (user, header hash) in memory, so every static file and
    Grafana request doesn't pay for argon2.
  - It returns the user in `X-Admin-User`.
  - On failure: `401` with `WWW-Authenticate: Basic realm="terrastead-admin"`.
- **Brute-force protection:**
  - per IP and per user, 5 failures, then an exponential lockout (in
    memory per replica, and in NATS KV bucket `locks`, key
    `admin.fail.<ip>`, with a TTL);
  - an nginx `limit_req` on `/admin/_auth`;
  - optional `ADMIN_IP_ALLOWLIST` (CIDR list).
- **Mutations** require the header `X-Terra-CSRF: 1`, plus an
  `Idempotency-Key`.
- **Production:** HTTPS only, enforced at the CDN or ingress. Document it.

## Part B: admin API (`crates/admin`, axum, at `/admin/api/*`)

- **Plumbing:** `terra-db`, `terra-core` (config, economy) and NATS.
- **Every mutation:**
  1. Requires a non-empty `reason` (free text, max 500 characters;
     admins are trusted users) and the dry-run preview flag (below).
  2. Runs in one transaction with an `admin_audit` row.
  3. Publishes the matching NATS events, so the game reacts: `rt` pushes
     and the snapshots update.
- **The `admin_audit` table** (your migration):
  `id, at, admin, action, target_kind, target_id, reason, request jsonb,
  result jsonb, ip`. It is append-only: the `terra_app` role may only
  insert. The audit is also mirrored daily to S3
  `terra-private/audit/YYYY/MM/DD.jsonl`.
- **Money changes** use only the ledger:
  - a new `LedgerKind` `admin_adjustment` (domain.md addition, below),
    from `system:mint` or to `system:burn`;
  - never by editing balances.
- **Preview first:** destructive or money actions support
  `?preview=true`, which returns the planned effects (ledger lines, rows
  changed) without committing. The UI always shows the preview first,
  then confirms.

### Capabilities

Each item is an endpoint group plus a UI screen.

| Area | View | Actions |
|---|---|---|
| **Overview** | Service health (`/health` of api/rt/tick/snapshot), config version, the clock, tick status (last hour done, lag, failures), coin supply and 24 h mint/burn, active players, open auctions, bankrupt plots, alerts from Grafana | — |
| **Players** | Search by email, display name, account ID or plot ID. Profile: account, avatar (needs, activity, travel, training), wallet/escrow/deposit, **ledger history** (paged, filter by kind), holdings, rentals, businesses, mortgages, notifications, familiarity and diary, sessions (`session_ver`), audit entries about them | Suspend/unsuspend (suspended accounts get 403 in the API: a contract change, see below); force logout (bump `session_ver`); reset display name (random name-builder name); **adjust balance** (± with a reason; ledger `admin_adjustment`); refund a specific ledger transaction (a reverse transaction); move the avatar (to a city centre); end travel or training; reset onboarding; **erase account** (GDPR: anonymise the email and name, return holdings to the pool through the fresh-start path, keep the ledger rows with the account ID only) |
| **Property** | Plot lookup (by ID, or click on a small map, reusing the game's map module read-only), registry data and game rows, its ledger history (`plot_id`), auction and bids, rentals | Transfer ownership (with or without payment); return to the pool; clear arrears; cancel an auction (refund all bids); force bankrupt or un-bankrupt; set or clear damage; **freeze** a plot (a new `holdings.frozen` flag: blocks all mutations; a contract change); mark/unmark landmark (reserved B2B) |
| **Businesses** | List by city or category, detail with its hourly series | Close; rename (name builder); change settings; transfer to another owner |
| **Cities** | List active cities; city detail: `city_state`, levers, council, elections, proposals, `city_hourly` charts (from Postgres), members | Override a lever (writes `city_state` + the KV overlay, audited); force an NPC council; remove a councillor; cancel or reschedule an election; recompute members; mark active/inactive |
| **Tick** | `tick_runs` (filter failed or running), per-city durations, queue depth (JetStream consumer info) | **Pause/resume the scheduler** (KV key `admin.tick_paused` in bucket `config`; T15 checks it before enqueueing: a contract change); retry a failed city-hour; re-enqueue a range of hours for a city |
| **Config** | The published bundle (pretty and searchable), version history from `terra-private/config/bundles/`, the diff between any two versions, the scheduled bundle (future `effective_at`) | **Rollback** to any archived version (re-publish it as a new version); **toggle feature flags**: produce a new bundle version with only `features.flags.*` changed, validated with `Bundle::validate`. **Run `simulate`** for the current or a candidate version: call `economy::sim::run` in-process, and show the report. Full config edits stay in git and `configctl`; the UI says so |
| **Reality** | Snapshots per country (latest and history, fallbacks highlighted), the diff between versions, the last fetch run and its errors | Trigger a refresh (NATS `admin.reality.refresh`; T07 listens: a contract change); add a **manual override** for one country (a new snapshot version with `sources.override = admin`) |
| **Hazards** | Events (map plus list), processed state per city, the buildings affected | Ignore an event (sets `processed_at`, with `source.ignored = true`); re-process; **create a test hazard** (only when `features.flags.admin_test_hazards` is true; never in production) |
| **Broadcast** | — | A system notification to all players, a city, or one player. Kind `system` with an i18n key from a fixed list in config `bond.system_messages` (a contract change), so there is still no free text towards players |
| **Data pipelines** | Registry `import_meta`, basemap `tiles/manifest.json`, weather `wx/latest.json` (age and cycle), reality last run, snapshot publisher lag | Trigger a weather bake run (NATS `admin.weather.run`, picked up by T08's loop: a contract change). Registry and map rebuilds are long jobs; the UI only shows the command or the Kubernetes Job to run |
| **Audit log** | Search and filter by admin, action and target; export CSV | — |
| **Statistics** | Embedded Grafana (Part C) through `/admin/grafana/`, with links into the right dashboard per screen (e.g. a city's dashboard from the city page) | — |

## Part C: statistics stack (S3-backed, no local state)

The configs live in `deploy/local/obs/`. T01 defines the compose
services in profile `obs`; the config paths are given in T01's
amendment.

- **Grafana Mimir**, monolithic mode:
  - blocks, ruler and alertmanager storage in S3, bucket
    **`terra-obs`**, prefix `mimir/`;
  - local disk is only a cache or WAL that can be lost.
  - Retention 400 days.
- **Grafana Loki**, single binary:
  - chunks and index (TSDB shipper) in S3, `terra-obs`, prefix `loki/`;
  - retention 30 days.
- **Grafana Alloy:**
  - scrapes `:9100/metrics` from `api`, `tick`, `rt`, `snapshot` and
    `admin`, plus the NATS exporter (`/varz` through
    `prometheus-nats-exporter`) and `postgres_exporter`
    (`terra_ro`);
  - remote-writes to Mimir;
  - tails the container logs (Docker discovery locally, Kubernetes
    discovery in production) and pushes them to Loki;
  - parses the JSON log lines into labels: `service`, `level`,
    `city_id` when present.
- **Grafana:**
  - **stateless**: all datasources and dashboards are provisioned from
    files, with no UI edits persisted. Grafana's own SQLite is
    throwaway;
  - auth: `auth.proxy` with header `X-Admin-User` from the edge, with
    `auto_sign_up` and the role Admin;
  - served under `/admin/grafana/` (`root_url` and
    `serve_from_sub_path`);
  - datasources: Mimir (Prometheus type), Loki, and Postgres (`terra_ro`)
    for game tables;
  - dashboards: T23's dashboards (Economy, Operations, City), plus
    yours: **Admin Overview** (service health, error rates, tick lag,
    config version) and **Logs** (Loki, filtered by service, level and
    city);
  - **alert rules** (Grafana-managed, provisioned):
    - a tick job failed;
    - tick lag above 2 game hours;
    - an API 5xx rate above 1%;
    - coin supply drift above `features.sim_bounds` per day;
    - weather manifest older than 12 h;
    - reality fetch failing for 2 days.

    The contact point is a webhook URL from env (empty means log only).
- **S3** bucket `terra-obs` is created by T01's `s3-init`; that is a
  contract addition below.

## Part D: admin UI (`web/admin/`)

- Plain ES modules, like the game client, with no framework.
- English only: it's internal. Still, use a tiny local `t()` so it can be
  translated later.
- **Layout:** a sidebar with the areas above. Every screen deep-links
  (`#/players/<id>`).
- **Tables:** sortable, filterable and paged on the server.
- **Every action:**
  1. a form, with `reason` required;
  2. a **preview** of the effects;
  3. confirm. Destructive actions need typing the target's short ID.
  4. The result, with a link to its audit row.
- **Live:** the Overview polls every 10 s; the tick screen every 5 s.
- **Map picking:** embed the game page in an `<iframe src="/?admin_pick=1">`.
  T20 supports this mode: no HUD, and a click posts
  `{type:"terra.pick", plot_id, lon, lat}` to `window.parent`
  (same-origin). Use it to pick plots and to centre on hazards. The plot
  ID input stays as an alternative.

## Contract additions (introduced by this task, binding)

They are already applied to the contracts' Additions sections.

- **Domain:** `LedgerKind::admin_adjustment`;
  `AccountStatus::suspended` makes the API return 403
  (`account_suspended`); a `holdings.frozen boolean` blocks every
  mutation on that plot (API 409 `plot_frozen`), and the tick skips its
  arrears and bankruptcy processing.
- **Events:** subjects `admin.reality.refresh` (T07 subscribes and runs
  economy immediately) and `admin.weather.run` (T08 runs a bake
  immediately). A `config` KV key `admin.tick_paused` (`"true"`/absent),
  which T15's scheduler checks.
- **Notifications:** kind `system` `{key, params}`. The keys are listed in
  config `bond.system_messages: [maintenance_soon, maintenance_done,
  welcome_event, …]`.
- **Storage:** bucket `terra-obs` (private) holds the Mimir and Loki data.
- **Config:** `features.flags.admin_test_hazards` (default false),
  `bond.system_messages`.
- **API:** error codes `account_suspended` (403) and `plot_frozen` (409).

## Tests

- **Unit:**
  - argon2 parameter enforcement (a weak hash is rejected at startup);
  - Basic header parsing;
  - lockout timing;
  - preview never commits: run inside a transaction that is rolled back,
    and assert that no rows changed.
- **Integration** (`#[ignore]`):
  - an adjust-balance preview, then commit: ledger lines and an audit
    row;
  - suspend, then the player API returns 403;
  - pause the tick, so no jobs are enqueued;
  - a config flag toggle creates a new version, and the services pick it
    up;
  - roll back to the previous version.
- **Obs:** with the `obs` profile up, objects appear under
  `terra-obs/mimir/` and `terra-obs/loki/` in Floci after a few minutes.
  Restarting the Mimir and Loki containers with their volumes deleted
  keeps the history visible in Grafana.

## Acceptance

- `/admin/` without credentials returns 401. With a valid user, the
  admin UI loads, and Grafana loads under `/admin/grafana/` with no
  second login.
- Six failed logins lock the IP out, with exponential back-off.
- These flows work end to end in the UI, each producing an audit row:
  - find a player by email, then preview +500 coins, then confirm: the
    player's HUD updates live;
  - suspend that player: their next API call fails with a translated
    error;
  - freeze a plot, so a buy attempt fails;
  - pause and resume the tick;
  - roll back the config one version;
  - toggle a feature flag;
  - trigger a reality refresh;
  - send a system broadcast to a city;
  - view a failed tick job, and retry it.
- The Grafana dashboards show data from Mimir and logs from Loki. With
  all observability volumes deleted, metric history is still there after
  a restart, read from S3.
- `services/README` or `crates/admin/README.md` documents:
  - how to create an admin user;
  - how to rotate passwords;
  - how the obs stack stores data in S3;
  - the production notes (HTTPS, IP allowlist, Kubernetes Secret).

# 01 — Local stack and workspace bootstrap

**Wave:** 0. Do this first; everything else builds on it.
**Depends on:** nothing.

**Owns:**
- `compose.yaml`, `Makefile`, `.env.example`, `.dockerignore`, `.gitignore`;
- `deploy/docker/**`;
- `deploy/local/**` except `deploy/local/grafana/dashboards/**`;
- the root `Cargo.toml` and `rust-toolchain.toml`;
- `README.md`: the "Run" section only.

**Removes:** `docker-compose.yml`, `Dockerfile` and `nginx.conf` at the
repo root. Their content moves into `deploy/`.

## Goal

One command, `make up`, starts the whole local platform on a laptop:
Postgres/PostGIS, NATS JetStream, the Floci S3 emulator, Mailpit, the
nginx edge, and (in profiles) the game services, data jobs and
observability. It uses the same images and environment variables that a
Kubernetes deployment will use later. It also creates the Rust workspace
skeleton that every crate task joins.

Read first:
- [CONVENTIONS.md](../CONVENTIONS.md);
- [contracts/storage.md](../../../reference/contracts/storage.md);
- [contracts/events.md](../../../reference/contracts/events.md);
- [contracts/db.md](../../../reference/contracts/db.md) (the roles);
- [docs/explanation/architecture.md](../../../explanation/architecture.md).

## Spec

### 1. Compose services (`compose.yaml`, Compose v2, `name: terrastead`)

| Service | Image / build | Profile | Notes |
|---|---|---|---|
| `postgres` | `postgis/postgis:17-3.5` | default | Volume `pgdata`. Init scripts from `deploy/local/postgres/init/`: create the roles from db.md with passwords from env; the extensions `postgis`, `citext`, `pgcrypto`; the schemas `game` (owned by `terra_migrate`) and `registry` (owned by `terra_registry`); grants. Healthcheck `pg_isready`. Port `127.0.0.1:5432` |
| `nats` | `nats:2.10-alpine`, `-js -sd /data -m 8222` | default | Volume `natsdata`. Port `127.0.0.1:4222`, monitoring `127.0.0.1:8222` |
| `nats-init` | `natsio/nats-box` | default, one-shot | Script `deploy/local/nats/init.sh`: creates the streams `TICK` (work queue) and `EVENTS` with the exact settings in events.md, and the KV buckets `config` (history 5) and `config_city` (history 3). Idempotent |
| `floci` | `floci/floci:latest` (pin a tag) | default | S3 on `4566`, volume `s3data`. Healthcheck |
| `s3-init` | `amazon/aws-cli` | default, one-shot | Creates the buckets `terra-world` and `terra-private` (path-style, endpoint `http://floci:4566`). Idempotent |
| `mailpit` | `axllent/mailpit` | default | SMTP `1025`, UI `127.0.0.1:8025` |
| `edge` | build `deploy/docker/edge.Dockerfile` | default | nginx serving `web/` (bind-mounted read-only) plus the routes below. Port `${PORT:-8091}:80` |
| `migrate` | build `deploy/docker/migrate.Dockerfile` (sqlx-cli) | `init` | `sqlx migrate run --source /db/migrations` as `terra_migrate`. Mounts `./db` |
| `config-publish` | build `deploy/docker/rust.Dockerfile`, `BIN=configctl` | `init` | `configctl publish /config`. Mounts `./config` |
| `registry-import` | build `services/registry` | `init` | Env `OSM_EXTRACT_URL` (default Geofabrik Hungary). Writes the `registry` schema |
| `mapbuild` | build `services/mapbuild` | `init` | Writes `tiles/*` to S3 |
| `api` | rust.Dockerfile, `BIN=terra-api` | `app` | Port 8080 internal, metrics 9100 |
| `tick` | rust.Dockerfile, `BIN=terra-tick`, `--role all` | `app` | Scheduler and worker in one process locally |
| `rt` | rust.Dockerfile, `BIN=terra-rt` | `app` | Port 8081 internal |
| `snapshot` | rust.Dockerfile, `BIN=terra-snapshot` | `app` | |
| `weather` | build `services/weather` | `data` | Loops; writes to S3 |
| `reality` | build `services/reality` | `data` | Loops; writes to the DB and NATS |
| `alloy`, `mimir`, `loki`, `nats-exporter`, `postgres-exporter`, `grafana` | see "Admin and observability (T25)" below | `obs` | S3-backed metrics and logs. T25 owns the configs; Grafana is served under `/admin/grafana/` |
| `photon` | `rtuszik/photon-docker` or similar, with a country index | `search` | Optional self-hosted geocoder. `GEOCODER_URL` defaults to it when the profile is on, otherwise to the public komoot instance (prototype stopgap; documented) |

- Every service reads its environment from `.env`, created from
  `.env.example` on first `make up`.
- A named volume `osmcache` is mounted at `/cache` in both
  `registry-import` and `mapbuild`, so the OSM extract is downloaded
  once. A volume `tilecache` is mounted at `/tilecache` in both,
  holding the Terrarium tiles that T05 uses for slope and T06 packs
  into PMTiles.
- Services in profiles `app` and `data` must `depends_on` with
  `condition: service_healthy` or `service_completed_successfully` as
  appropriate.

### 2. Edge nginx (`deploy/local/nginx/nginx.conf`, `deploy/docker/edge.Dockerfile`)

- `/` serves the static `web/` directory. Keep the existing behaviour of
  the root `nginx.conf` for `/js/vendor/` and `/data/`; the edge
  Dockerfile keeps the current downloads of three.js and the Natural
  Earth files.
- `/api/` proxies to `http://api:8080`. Pass through `X-Forwarded-*`. Body
  limit 64 KB.
- `/rt` proxies to `http://rt:8081`, with the WebSocket upgrade headers
  and a read timeout of 1 h.
- `/world/` proxies to `http://floci:4566/terra-world/`.
  - Pass `Range` and `If-None-Match` through.
  - Add `Cache-Control` per key prefix, exactly as in storage.md.
  - Use a proxy cache (`/var/cache/nginx/world`, 2 GB).
- `/world/terrain/{z}/{x}/{y}.png` (z0–14, whole planet) is a
  **read-through cache** of
  `https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png`.
  Use an nginx `proxy_cache` (20 GB, `inactive=365d`), serve stale on
  error, and send `Cache-Control: public, max-age=2592000`. It works
  globally, with no pre-build.
- Keep the legacy `/vt/` (OpenFreeMap) and `/tiles/` (Terrarium) proxy
  locations from the current root `nginx.conf` unchanged. The client
  still uses them until T20 switches to PMTiles.
- Remove `/wx/`. Weather moves to `/world/wx/` (T08).
- Security headers on HTML:
  - a CSP allowing self, Google Fonts and `blob:` workers;
  - `X-Content-Type-Options`;
  - `Referrer-Policy`.
- gzip on JSON, JS and CSS.

### 3. Rust workspace

- **Root `Cargo.toml`:** a virtual manifest.
  - `members = ["crates/*"]`, `resolver = "3"`.
  - `[workspace.package]`: `edition = "2024"`, `rust-version`, license,
    repository.
- **`[workspace.dependencies]`**, pinned to current stable versions:
  - `tokio` (full), `tokio-util`, `futures`;
  - `axum` 0.8, `tower`, `tower-http` (trace, compression, cors off),
    `http`;
  - `serde`, `serde_json`, `serde_yaml`;
  - `sqlx` 0.8 (`runtime-tokio`, `tls-rustls`, `postgres`, `uuid`,
    `chrono`, `json`);
  - `uuid` (`v7`, `serde`), `chrono` (`serde`);
  - `thiserror` 2, `anyhow`;
  - `tracing`, `tracing-subscriber` (`json`, `env-filter`);
  - `async-nats`, `cel-interpreter`, `blake3`;
  - `metrics`, `metrics-exporter-prometheus`;
  - `jsonwebtoken`, `lettre` (`tokio1-rustls-tls`, `smtp-transport`,
    `builder`);
  - `object_store` (`aws`), `reqwest` (`rustls-tls`, `json`);
  - `png`, `geo`, `rand`, `rand_chacha`;
  - `clap` (`derive`, `env`).
- **`[workspace.lints]`:**
  - `rust.unsafe_code = "forbid"`;
  - `rust.missing_docs = "warn"`;
  - `clippy.all = "warn"`;
  - `clippy.pedantic`: warn, with `module_name_repetitions` and
    `missing_errors_doc` allowed;
  - `clippy.unwrap_used = "warn"`.
- **Profiles:** `release` with `lto = "thin"`, `codegen-units = 1`,
  `strip = true`. `dev.package."*"` with `opt-level = 2`.
- **`rust-toolchain.toml`:** the current stable channel, with `rustfmt`
  and `clippy`.
- **`deploy/docker/rust.Dockerfile`:**
  - multi-stage with `cargo-chef` for dependency caching;
  - `ARG BIN`, built with `cargo build --release --bin $BIN`;
  - runtime image `gcr.io/distroless/cc-debian12` (non-root), with CA
    certificates;
  - `ENTRYPOINT ["/app/$BIN"]` via a fixed path.

### 4. Makefile targets

| Target | What it does |
|---|---|
| `up` | Copies `.env.example` to `.env` if missing; runs `docker compose --profile app --profile data up -d --build` |
| `init` | Runs `migrate`, `config-publish`, `registry-import` and `mapbuild`, in that order. The first run can take a while; print progress |
| `down` | Stops the stack. Volumes are kept |
| `reset` | Down and remove volumes, after confirmation |
| `logs s=<service>` | Follows the logs of a service |
| `psql` | Opens psql as `terra_app` |
| `nats` | Opens a nats-box shell |
| `fmt` | `cargo fmt --all` |
| `lint` | `cargo clippy --workspace --all-targets -- -D warnings`, plus `ruff` for `services/` and `tools/` |
| `test` | `cargo test --workspace` |
| `test-db` | `cargo test --workspace -- --ignored`, against the compose Postgres |
| `test-db-sql` | Runs every `db/tests/*.sql` with `psql -v ON_ERROR_STOP=1` as `terra_migrate`, inside a transaction that is rolled back |
| `obs` | Starts with the `obs` profile |
| `sim` | `docker compose run --rm sim …`. Leave a stub; T23 fills `tools/sim` |

### 5. `.env.example`

It covers every variable used anywhere, with comments:
- Postgres URLs per role;
- `NATS_URL`;
- the S3 variables (storage.md);
- `JWT_SECRET` (dev value);
- `PUBLIC_URL=http://localhost:8091`;
- SMTP to Mailpit;
- `GEOCODER_URL`;
- `OSM_EXTRACT_URL` (Hungary) and `OSM_EXTRACT_NAME=hungary`;
- `RUST_LOG`;
- `TICK_ACCELERATION=1` and `TICK_EPOCH` (an RFC 3339 time). Dev only:
  with acceleration N above 1, every service's game clock runs N times
  faster from the epoch, for the simulator. The API and the tick must
  share both values.

### 6. Docs

Rewrite the README's "Run" section:
- `make up`, then `make init` on the first run;
- the URLs: the game, Mailpit, Grafana;
- how to switch the extract.

## Acceptance

- After `make up` on a clean machine: `postgres`, `nats`, `floci`,
  `mailpit` and `edge` are healthy; `nats-init` and `s3-init` complete
  successfully.
- `curl localhost:8091/` serves the current client, and the map still
  works through the legacy `/vt` and `/tiles` routes.
- `aws --endpoint-url http://localhost:4566 s3 ls` (from `s3-init` or the
  host) lists both buckets.
  - An object uploaded to `terra-world/test.txt` is readable at
    `localhost:8091/world/test.txt`.
  - A `Range: bytes=0-3` request returns `206`.
- `nats stream ls` shows `TICK` and `EVENTS`, and `nats kv ls` shows
  `config` and `config_city`.
- `psql` as `terra_app` can `select postgis_version()`, but cannot create
  a table in `game`.
- The `docker compose config` profiles `app`, `data`, `init`, `obs` and
  `search` all render without errors. Their images may fail to build
  until the owning tasks land; that's expected.

## Out of scope

Kubernetes manifests. Add a short `deploy/k8s/README.md` listing how each
compose service maps to a Kubernetes object (Deployment, CronJob, Job,
StatefulSet, or an external service), so the later port is mechanical.

## Review amendments (binding; they override anything above)

- **NATS:** also create the KV bucket **`locks`** (TTL 60 s).
- **Postgres:** also create the role **`terra_ro`** (read-only); Grafana
  uses it.
- **Profiles and startup order:**
  - Profile `init` holds only the quick jobs: `migrate` and
    `config-publish`. `make up` runs them first, then starts `app` and
    `data`.
  - The heavy world jobs (`registry-import`, `mapbuild`) move to profile
    **`world`**, with a target `make world`. The old `make init` becomes
    an alias for `make up` plus `make world`.
  - App services use `depends_on: … required: false`, and **must retry**
    on start until the schema and the config bundle exist. Their tasks
    implement the retry.
- **`sim` service:** `build: tools/sim`, profile `sim`, on the compose
  network, with `make sim` running it. T23 provides
  `tools/sim/Dockerfile`; until then the build fails, which is expected.
- **`.env.example`:** also list `REALITY_COUNTRIES`,
  `HAZARD_RADIUS_EARTHQUAKE_KM`, `FIRMS_MAP_KEY` (empty),
  `WX_OUTPUT=s3`, `PLANETILER_ARGS`, `TICK_WORKER_CONCURRENCY=4`,
  `SMTP_FROM=noreply@terrastead.local`.
- **Config mount:** mount `./config` read-only into `registry-import` at
  `/config`. T05 reads `rules.yaml` and `businesses.yaml` from there.

### Admin and observability (T25)

- **The `obs` profile** replaces VictoriaMetrics with an S3-backed stack.
  The configs live in `deploy/local/obs/` and are owned by T25; you only
  reference the paths:
  - `alloy` (`grafana/alloy`; config `deploy/local/obs/alloy.river`; the
    Docker socket mounted read-only, for log discovery);
  - `mimir` (`grafana/mimir`, monolithic; `deploy/local/obs/mimir.yaml`);
  - `loki` (`grafana/loki`; `deploy/local/obs/loki.yaml`);
  - `nats-exporter` (`natsio/prometheus-nats-exporter`);
  - `postgres-exporter` (`prometheuscommunity/postgres-exporter`, role
    `terra_ro`);
  - `grafana`, with provisioning from `deploy/local/grafana/provisioning/`
    (T25) and dashboards from `deploy/local/grafana/dashboards/` (T23 and
    T25), served under `/admin/grafana/`.
- **Service `admin`:** rust.Dockerfile with `BIN=terra-admin`, in profile
  `app`, internal port 8082, metrics on 9100.
- **Edge:**
  - `location /admin/` uses `auth_request /admin/_auth`, which goes to
    `admin:8082`. A `401` from the auth endpoint is passed through with
    its `WWW-Authenticate` header.
  - The authenticated user is forwarded as `X-Admin-User`.
  - `/admin/api/` proxies to `admin:8082`.
  - `/admin/grafana/` proxies to `grafana:3000`.
  - `/admin/` otherwise serves `web/admin/`.
  - `limit_req` (10/min per IP) applies to the auth subrequests that
    fail.
- **`s3-init`** also creates the bucket `terra-obs`.
- **`.env.example`:** `ADMIN_USERS` (with an example dev user and a
  comment on `terra-admin hash-password`), `ADMIN_IP_ALLOWLIST` (empty),
  `ALERT_WEBHOOK_URL` (empty).
- **Remove** VictoriaMetrics, and the old `deploy/local/obs/scrape.yml`
  plan.

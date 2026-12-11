# Terrastead — system architecture

Goals:
- cheap to serve;
- scales up and down with demand;
- no single point of failure;
- secure;
- flexible: rules and data are configuration, hot-reloaded without
  deployments.

The core idea: **the game is two very different workloads**.

1. **The world:** map, terrain, weather, plots, city summaries. It is
   huge, read-only for clients, and changes on a schedule. **It is
   precomputed into static files** and served from object storage behind
   a CDN. There are no servers in the read path, and it is about 95% of
   all traffic.
2. **The game:** accounts, money, ownership, businesses, votes. It is
   small, transactional, and must be correct. **It is a compact stateful
   core**: a stateless API, PostgreSQL, a message bus, and workers.

```mermaid
flowchart LR
  subgraph Clients
    B[Browser client<br/>Three.js + HUD]
  end

  subgraph Edge["Cloudflare edge"]
    CDN[CDN + WAF + DDoS<br/>Turnstile]
  end

  subgraph Static["Object storage (R2)"]
    T[(Map PMTiles<br/>elevation · plots)]
    W[(Weather frames)]
    A[(City snapshots<br/>spectator data)]
    G[(Geocoder index<br/>backups / WAL)]
  end

  subgraph Core["Kubernetes, 3 locations"]
    API[Game API<br/>stateless, Rust]
    RT[Realtime gateway<br/>WebSocket / SSE]
    ID[Identity<br/>passkeys, magic link]
    GEO[Geocoder<br/>Photon]
    NATS[[NATS JetStream<br/>bus · queues · config KV]]
    TICK[Tick workers<br/>per-city economy]
    PG[(PostgreSQL + PostGIS<br/>primary + 2 sync replicas)]
  end

  subgraph Batch["Batch jobs (CronJobs)"]
    WX[Weather bake]
    RS[Reality service<br/>economy data · hazards]
    OSM[OSM import<br/>plot registry · tiles]
    SNAP[Snapshot publisher]
  end

  B --> CDN
  CDN --> T & W & A
  CDN --> API & RT & ID & GEO
  API --> PG
  API --> NATS
  RT --> NATS
  TICK --> NATS
  TICK --> PG
  SNAP --> PG
  SNAP --> A
  WX --> W
  RS --> NATS
  RS --> PG
  OSM --> T
  OSM --> PG
  PG -. WAL + backups .-> G
```

## Components

### Browser client

This is the only thing players run. It is the Three.js renderer, the HUD
and the i18n bundles, delivered as static files.
- It reads the world (tiles, terrain, weather, city snapshots) **directly
  from the CDN**, and talks to the game core only for the player's own
  actions and live updates.
- It is never trusted: it displays and requests, the server decides.
- It is cached at the edge with content-hashed file names, so a new
  release is one small HTML fetch.
- **Traffic:** large and bursty on first load (a few MB of code and data,
  then tiles as the player moves). Steady and tiny while playing (a few
  requests per minute plus a live-update socket).

### Cloudflare edge (CDN, WAF, DDoS, Turnstile)

The single public entry point: every request goes through it.
- It serves static content from cache, absorbs attacks, and applies
  firewall rules and per-IP rate limits.
- It puts a Turnstile bot check in front of registration and other
  abuse-prone endpoints.
- Dynamic API calls pass through to the core over a protected origin
  tunnel, so the cluster has no open public ports.
- **Traffic:** everything. Almost all of it ends here as a cache hit,
  which is why serving costs stay low.

### Object storage (Cloudflare R2)

The home of everything precomputed. R2 has **no egress fees**, which is
what makes serving maps and weather to millions of spectators cheap. It
holds:
- **Map tiles and plot geometry**, as **PMTiles** archives. Each archive
  is one large file that clients read with HTTP range requests, so there
  is no tile server.
- **Elevation tiles.**
- **Hourly weather frames.**
- **Per-city snapshots** for spectators and the rental map.
- **The geocoder index.**
- **Encrypted database backups and the WAL archive.**
- **Traffic:** read-heavy through the CDN, mostly cache hits. Writes come
  only from batch jobs: a few GB per day.

### Game API (stateless, Rust/axum)

Handles every player action: bid, buy, rent, set prices, choose lunch,
vote.
- It authenticates the request and checks the rules, which come from the
  hot-reloaded config.
- It writes to PostgreSQL in one transaction, with every coin movement as
  a ledger entry. Then it publishes an event to NATS.
- Every mutating request carries an **idempotency key**, so retries can
  never double-spend.
- It holds no state, so any replica can serve any request, and it scales
  horizontally on CPU and request rate.
- **Traffic:** small JSON requests. Roughly a few actions per active
  player per hour, which is a few hundred requests per second at a million
  players. It is latency-sensitive but light.

### Realtime gateway (WebSocket / SSE)

Keeps one long-lived connection per online player and pushes what
matters:
- your auction was outbid;
- your café got customers;
- the council passed a tax change;
- your avatar arrived.

It subscribes to NATS subjects for the player and the cities they are
watching, and holds no game state itself. Replicas scale on the number of
connections. It is separate from the API, so thousands of idle sockets
never compete with request handling.
- **Traffic:** many mostly idle connections, with occasional small
  messages.

### Identity service (Zitadel or Ory, self-hosted)

Registration and sign-in with **passkeys** and **email magic links**,
plus optional OAuth (Google, Apple). It issues short-lived tokens that the
API and gateway verify locally, without a call per request. Account
security (rate limits, device signals, one account per person) lives
here.
- **Traffic:** low and spiky around sign-ups and logins, and
  security-critical.

### Geocoder (Photon, self-hosted)

The search box: places and addresses in every language, with fast
autocomplete. The index is built from the OSM planet and shipped as a
file. It runs as a few read-only replicas, cached at the edge for
popular queries.
- **Traffic:** a keystroke-driven burst per search, short and read-only.
  Cheap to scale out.

### NATS JetStream (bus, queues, config KV)

One small, clustered, highly available component with three jobs:
- the **event bus** between services (*plot sold*, *event happened*);
- **durable work queues** for the hourly tick and batch follow-ups;
- a **key-value store** holding the live configuration, which services
  *watch* so changes apply without deployments.

It replicates across all three locations.
- **Traffic:** internal only, mostly small messages. Throughput is far
  below what one cluster handles.

### Tick workers (per-city economy)

Every hour the scheduler enqueues **one job per active city**. Workers
pull the jobs and compute that city's hour:
- wages paid;
- avatar routines and spending;
- business revenue against NPC competition;
- rent, taxes and upkeep;
- weather and disaster effects;
- NPC market adjustments.

Each city's results are written in **one transaction**. Cities without
players need only their aggregate numbers updated, which is cheap.
Workers scale on queue length (KEDA), from a couple of pods up to as many
as needed to finish the tick within minutes, then back down.
- **Traffic:** a burst of CPU work at the top of every hour, idle
  otherwise.

### PostgreSQL + PostGIS (CloudNativePG)

The **single source of truth** for game state. It holds:
- accounts and avatars;
- **only the plots players have touched** (untouched NPC plots are
  computed, never stored);
- businesses, rentals and council votes;
- the **coin ledger**: append-only double-entry, where every coin
  movement is a pair of rows and the balance is a derived sum. This makes
  cheating and bugs visible and auditable.

**High availability:** one primary and two synchronous replicas, one per
location, with automatic failover. WAL is archived continuously to R2
for point-in-time recovery.
- **Traffic:** a few hundred writes per second at a million players,
  plus the tick bursts. One well-tuned instance handles it.
- **Scaling:** read replicas take heavy reads. Sharding by region comes
  only if ever needed; the data splits naturally by city.

### Snapshot publisher

After each tick it exports the public, aggregate view of every changed
city to R2, served through the CDN:
- prices, vacancies and rental counts per tile;
- business counts;
- council rules and tax rates;
- a summary of recent events.

Spectators and the map layers read only these files. **Watching the game
never touches the database.**
- **Traffic:** an hourly batch write. Its readers are on the CDN.

### Weather bake

Downloads only the needed variables from NOAA GFS (and later DWD ICON-EU)
every 6 hours. It decodes them and writes hourly global weather frames to
R2. See [weather.md](weather.md).
- **Traffic:** about 140 MB in and about 70 MB out per run, four runs a
  day.

### Reality service

Brings the real world into the game:
- **On a schedule:** bulk downloads of economic data (World Bank, IMF,
  ILOSTAT, Eurostat), producing **versioned reality snapshots**: price
  levels, wage rates and PPP per country and city, each with an
  effective date.
- **Continuously:** polls hazard feeds (GDACS, USGS, EONET, FIRMS) and
  turns qualifying events into **game events**, with a footprint and a
  severity.
- The daily news agent feeds it candidate events and flavour text.

The game engine consumes only its outputs and never calls an external
source.
- **Traffic:** small and periodic: a few feed polls per minute, and bulk
  files monthly.

### OSM import (plot registry and tiles)

Periodically processes the OSM planet file:
- builds the **plot registry**: stable IDs, frozen geometry for
  player-owned plots, POI-to-building matching;
- runs **Planetiler** to produce the map and plot PMTiles;
- builds the Photon index.

Updates apply only to NPC-owned plots, and conflicts with player plots
are logged and skipped.
- **Traffic:** a heavy batch job, hours of CPU and disk, a few times a
  month. It runs on a temporary large node that is removed afterwards.

### Observability

**VictoriaMetrics** (metrics), **Loki** (logs), **Grafana** (dashboards and
alerts) and **OpenTelemetry** traces, all self-hosted in the cluster. Game
health metrics include coin supply, faucets against sinks, tick duration
and auction volume, so the economy is watched like infrastructure.
- **Traffic:** internal and steady.

## Rules and data as configuration (hot reload)

Anything a designer might tune lives in config, not code:
- prices, spreads, tax defaults;
- needs decay, business categories, POI mappings;
- disaster damage curves, the starter grant;
- feature flags and translations.

1. **Source:** versioned YAML in a `config/` git repository, one file per
   domain (`economy.yaml`, `businesses.yaml`, `hazards.yaml`, …).
2. **Validation:** CI checks every file against a JSON Schema, compiles
   every formula, and runs a short **economy simulation** on sample
   cities, failing if coin supply drifts beyond its bounds.
3. **Publish:** a merge writes the bundle to NATS KV with a version and an
   **`effective_at`** time.
4. **Apply:** services watch the KV and swap to the new bundle atomically.
   Economic changes apply at the **next tick boundary**, so the
   simulation stays deterministic and replayable.

**Formulas use CEL** (Common Expression Language). It is sandboxed,
cannot loop, and can only see the variables it is given, so a typo or
bad rule cannot crash or exploit the server:

```yaml
# economy.yaml
version: 42
effective_at: 2027-01-01T00:00:00Z
npc_market:
  sell_at: 1.00
  buy_back_at: 0.85
  quick_resale: { days: 30, buy_back_at: 0.75 }
business_demand: >
  city.population * city.spend_per_head_ppp * category.share
    * weather.factor(category.id) * hour.profile(category.id)
```

City council decisions use the same mechanism, scoped to one city, with
votes producing a config overlay. Feature flags are plain booleans in the
same store.

## Scaling

| Part | Scales on | Range |
|---|---|---|
| CDN and R2 | automatic | unlimited |
| Game API | CPU and request rate (HPA) | 2 → N pods |
| Realtime gateway | open connections | 2 → N pods |
| Tick workers | queue length (KEDA) | 1 → N pods, every hour |
| Geocoder | CPU | 2 → N pods |
| Nodes | pending pods (cluster autoscaler) | 3 → N |
| PostgreSQL | vertical, then read replicas, then shard by region | — |

## No single point of failure

- **Three locations** of one provider (for example Hetzner Falkenstein,
  Nuremberg and Helsinki). The Kubernetes control plane, NATS and
  PostgreSQL each have one member per location, so losing a whole
  location is survived.
- **The edge and storage are global** (Cloudflare), and spread across
  data centres by design.
- **Disaster recovery at a second provider:**
  - backups and WAL are copied continuously;
  - all infrastructure is defined in **OpenTofu** and deployed by
    **GitOps (Argo CD)**;
  - a full rebuild elsewhere takes hours, not weeks.
- **Why not one multi-cloud Kubernetes cluster:**
  - it pays egress between clouds;
  - it adds fragile cross-cloud networking;
  - it doesn't remove the database's single primary.

  Running in one provider with a cold standby elsewhere gives the same
  independence for a fraction of the cost.

## Security

- **Server-authoritative:** all rules run server-side; the client only
  displays and requests.
- **No public ports:** the cluster is reached only through the Cloudflare
  tunnel.
- **Edge protection:** WAF, DDoS protection, Turnstile on sign-up, and
  per-IP rate limits.
- **Per-account limits:** rate limits on every action, plus idempotency
  keys.
- **Short-lived tokens**, verified locally.
- **Least privilege:** each service has its own database role and NATS
  account.
- **Network:** default-deny network policies inside the cluster.
- **Supply chain:** signed images, dependency scanning in CI, and secrets
  kept with SOPS or External Secrets (never in git).
- **Data:** encrypted backups, and the **coin ledger** as a complete
  audit trail.
- **Content:** no user-generated content in the world (see Safety in
  [game-design.md](game-design.md)).

## Cost at launch (estimate)

| Item | Monthly |
|---|---|
| 3 dedicated or cloud servers, one per location | €100–250 |
| R2 storage, a few hundred GB | €5–15 (no egress fees) |
| Cloudflare | free, or Pro at about €25 |
| Temporary batch node for OSM imports | €10–30 |
| Off-site backup at the second provider | €5–10 |

Growth mostly adds API, gateway and worker pods, and CDN volume, which
stays cheap without egress fees. The database is the last thing that
needs to grow.

## From today's prototype

| Today | Target |
|---|---|
| nginx proxying OpenFreeMap and Terrarium | PMTiles built by Planetiler, on R2 |
| `localStorage` game state (`game/state.js`) | Game API + PostgreSQL. The client API is already shaped for this |
| Weather bake in docker compose | the same container as a CronJob, writing to R2 |
| Public Photon | self-hosted Photon |
| Hard-coded constants (`rules.js`, `poi-categories.js`, prices) | config bundles in NATS KV, with CEL formulas |

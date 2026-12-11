# 23 — Bot simulator and economy dashboards (viability check)

**Wave:** 5.
**Depends on:** all backend tasks (T11–T18).
**Owns:** `tools/sim/**` and `deploy/local/grafana/dashboards/**`.

## Goal

Answer the question **"is the game viable?"** with data:
- populate a city with **bot players** that play through the real API,
  with realistic archetypes;
- run the world accelerated;
- watch the economy on **Grafana dashboards**;
- produce a written **viability report** with charts.

## Spec

### 1. The simulator (`tools/sim/`)

Python 3.12, asyncio, `httpx`. It runs as a compose one-shot: `make sim
args="…"`, with T01's stub service.

- **Accounts:** sign in through the real magic-link flow. Read the
  tokens from the **Mailpit API** (`GET /api/v1/messages`, then the
  message body); no test backdoor in the API.
- **Archetypes** come from a YAML scenario (`tools/sim/scenarios/*.yaml`).
  Each archetype has a share, a profession mix and a policy:

| Archetype | Policy |
|---|---|
| `drifter` | Homeless, saves money, makes the daily choices at random, never buys |
| `renter` | Rents near work, makes the daily choices, upgrades to a better flat when the balance exceeds 60 days of rent |
| `landlord` | Saves, then buys a residential plot with a mortgage and lists it for rent; reinvests |
| `shopkeeper` | Buys a commercial plot in a busy area, opens a business in an under-served category (by the `business_count` metric), and adjusts price and staff weekly by profit (a simple hill-climb) |
| `flipper` | Bids on fire sales and auctions under 60% of value, then lists P2P at value |
| `politician` | Becomes a member, runs for council, proposes a tax cut or raise depending on the treasury |
| `absent` | Plays for 3 days, then disappears (tests the bankruptcy and abandonment flows) |

- **Scenario parameters:** city, number of bots, duration (game days),
  `TICK_ACCELERATION` and a seed. The simulator **checks** that the stack
  runs with the same acceleration (read it from `/health` or the config
  version), and refuses otherwise.
- **Pacing:** bots act at plausible local hours, with jitter, and
  respect the rate limits.
- **Output:** `tools/sim/out/<run>/`:
  - `events.jsonl`, with every bot action and result;
  - `snapshots.csv`, every game hour, with each bot's balance, housing
    and holdings; city metrics are pulled from `/world/city` and the
    snapshot JSON;
  - `report.md`, generated at the end (see 3).

### 2. Dashboards (`deploy/local/grafana/dashboards/*.json`)

Provisioned automatically through T01's Grafana setup.

**"Economy":**
- coin supply;
- minted against burned by kind (stacked);
- the minted/burned ratio;
- the median and p90 player balance, from Postgres (`balances` joined
  to `accounts`);
- housing split;
- a business profit histogram by category;
- open auctions, bankrupt plots;
- tax collected per city.

**"Operations":**
- request rate and latency by route;
- tick duration per city, and failures;
- rt connections;
- the config version.

**"City"** (variable: city): the `CityMetrics` time series from
`game.city_hourly`, through the Postgres datasource.

### 3. The viability report (`report.md`, auto-generated)

- **Charts** (matplotlib PNGs embedded in the report):
  - coin supply per player over time;
  - wealth distribution (Gini over time);
  - housing mobility (drifter → renter → owner transitions);
  - business survival curve;
  - the NPC share per category over time (does the filler shrink as
    players open businesses?);
  - time-to-first-home;
  - the bankruptcy funnel.
- **Health checks with thresholds**, each printed as PASS, WARN or FAIL
  with the number:
  - supply drift within `features.sim_bounds`;
  - median renter net-positive after 14 days;
  - at least 50% of shopkeepers profitable at day 30;
  - no archetype dominates: the top archetype's median wealth is at most
    5× the bottom's, excluding absent;
  - bankruptcies resolve (auction or demolish) within the timeline.
- **"Tuning suggestions":** for each WARN/FAIL, the config key(s)
  likely responsible and the direction to change them. Use a rule table
  in the simulator; no AI.

## Acceptance

- `make sim args="--scenario budapest-200 --days 30"` with
  `TICK_ACCELERATION=1800` (720 game hours at 2 real seconds each)
  completes in under 30 minutes of wall time. This requires the tick to
  finish a 200-bot city-hour in under 1.5 s. If it can't, report the
  measured time. It
  produces the report with every chart and check.
- The Grafana dashboards load with data during the run.
- The report's checks can be reproduced: the same seed and the same
  config give the same PASS/WARN/FAIL pattern.

## Review amendments (binding; they override anything above)

- Provide `tools/sim/Dockerfile`. The compose `sim` service comes from
  T01.
- Grafana's Postgres datasource uses the role `terra_ro`.
- **Check the acceleration** through `/health`'s
  `clock.acceleration`.

- **Grafana datasources** are provisioned by T25: Mimir (Prometheus type, uid `mimir`), Loki (uid `loki`) and Postgres (uid `pg`, role `terra_ro`). Reference them by those UIDs in your dashboard JSON. VictoriaMetrics is gone.

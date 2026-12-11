# 15 — `terra-tick` foundation: scheduler, runner, first stages

**Wave:** 3.
**Depends on:** T09 and T10.

**Owns:** `crates/tick/**`, except the stage files that T16 and T14 own.
Create those as stubs that implement the `Stage` trait as a no-op:
`stages/{business,rent,tax,auctions,bankruptcy,hazards,bank,diary,npc_market}.rs`
(T16) and `stages/civic.rs` (T14).

## Goal

The hourly heartbeat of the world:
- a **scheduler** enqueues one job per active city per game hour;
- **workers** run each job as an ordered pipeline of **stages** inside
  **one database transaction per city-hour**;
- the run is idempotent, retryable and observable.

This task also implements the core life stages: indices, travel and
training, needs, the daily routine and spending, wages, and the bond
updates.

## Read first

- [contracts/events.md](../../../reference/contracts/events.md): `TICK`, `world.tick.*`, the
  notifications and the metrics;
- [contracts/db.md](../../../reference/contracts/db.md);
- `terra-core::economy` (T09);
- `terra-core::clock` (T04);
- the "Adaptive NPCs", "Avatars", "Time" and "Careers" sections of
  [docs/explanation/game-design.md](../../../explanation/game-design.md).

## Spec

**Binary:** `terra-tick`, with `--role scheduler|worker|all`.

### Scheduler

- **Loop:** for game hour H, after `GameClock` passes `H + 1h + 30s`:
  - Enqueue `tick.city.<id>` with `{city_id, hour: H}` for every city in
    `game.active_cities`.
  - Use the header `Nats-Msg-Id: <city_id>:<H>` so JetStream
    de-duplicates.
  - **Catch-up:** for each active city, if `tick_runs` shows that hours
    H−k … H−1 are missing (k ≤ 24), enqueue them too, oldest first.
    Workers process a city's hours in order: a job for H waits (nak with
    a 30 s delay) while H−1 isn't done.
- **Hour done:** waits for `world.tick.done` for every enqueued city of
  H (timeout 50 min), then publishes `world.tick.hour_done {hour, cities,
  failed}`.
- **Gauges:** after each hour, refresh `terra_coin_supply_centi` (via
  `ledger::coin_supply`), `terra_avatars_by_housing`,
  `terra_bankrupt_plots` and `terra_auctions_open`.
- **Housekeeping:** once per real day, call `ops::purge_old`.
- **Leader election:** only one scheduler may be active. Use a NATS KV
  lock: bucket `locks` (bucket TTL 60 s, created by T01), key
  `scheduler`, created with `create` (fails if present), renewed every 20 s
  with `update` on the revision. Multiple replicas are then safe.

### Worker

- A durable pull consumer `tick-workers` on `TICK`.
  - Concurrency `TICK_WORKER_CONCURRENCY` (default 4).
  - Ack wait 10 min, with in-progress acks every 60 s during long jobs.
- **Per job:**
  1. `ops::tick_run_start(city, hour)`. If it is already done, ack and
     skip.
  2. Load a `CityCtx` (below).
  3. Run the stages in a fixed order.
  4. Commit.
  5. Publish the buffered events (notifications and city events), and
     `world.tick.done` with the metrics.
  6. `tick_run_finish(done)`, then ack.
- **On error:** roll back, `tick_run_finish(failed, error)`, and nak with
  an exponential delay. After the max deliveries, the job is left failed
  and alerted with an `error!` log and the metric
  `terra_tick_jobs_total{status="failed"}`.
- **Idempotency:** every ledger transaction a stage posts uses a
  deterministic key, `Uuid::new_v5(TICK_NS, "<stage>:<kind>:<city>:<hour>[:<extra>]")`.
  A retried city-hour can never double-pay, even across partial failures.
- **Aggregated ledger transactions:** stages post **one transaction per
  kind per city-hour** with many lines (e.g. all wages: `system:mint`
  −Σ, `player:a` +x, `player:b` +y …), never one transaction per avatar.

### `CityCtx` (`src/ctx.rs`), the shared stage context

- **Handles:** `tx: Tx` (the one transaction), `config:
  Arc<CompiledBundle>` (pinned for the whole job) and `city_levers`.
- **Time:** `hour: GameHour`, `local: LocalTime {hour, weekday, date,
  is_holiday}` from the city's time zone (`chrono-tz`).
- **Data:**
  - `city: CityFacts` (registry, plus `city_state`, plus the population);
  - `reality: Arc<RealitySnapshot>`;
  - `weather: WeatherSample` at the city centre;
  - `avatars: Vec<AvatarRow>` present in the city, loaded once and
    written back in batches by the stage that changes them;
  - `businesses: Vec<BusinessRow>` (open, in the city);
  - `npc_competitors: HashMap<BusinessCategory, Vec<Competitor>>`, built
    from the city's registry POIs by category, excluding taken-over
    POIs. Cache it per city in worker memory for 6 h.
- **Accumulators:**
  - `player_customers: HashMap<BusinessId, u32>`, filled by the
    spending stage and read by the business stage;
  - `metrics: CityMetrics`;
  - `ledger: LedgerBatch`, a helper collecting lines per (kind, extra
    key) and posting them at the end of each stage;
  - `diary: Vec<(AccountId, Fact)>`;
  - `notify: Vec<(AccountId, kind, payload)>`;
  - `events: Vec<CityEvent>`.
- **Clients:** `nats` and `s3` (`object_store`), for stages that need
  them (civic writes KV).
- **The `Stage` trait:**

```rust
pub trait Stage: Send + Sync {
    fn name(&self) -> &'static str;
    fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> futures::future::BoxFuture<'a, anyhow::Result<()>>;
}
```

The trait stays dyn-compatible: implementations write
`Box::pin(async move { … })`. Use a static stage list in
`src/pipeline.rs` (`&[&dyn Stage]`). T14 and T16 only fill
their files; the order is fixed here:

`indices → travel → training → needs → routine_spending → wages → business → rent → tax → bank → npc_market → auctions → bankruptcy → hazards → civic → diary → finalize`

### Shared loaders

- **Weather:** once per game hour per worker process, fetch
  `wx/latest.json` and the bracketing frames from S3 (`S3_BUCKET_WORLD`),
  decode them with `economy::weather`, and interpolate to the middle of
  the hour. Missing weather means a neutral sample, logged once.
- **Reality:** the latest snapshot per country is cached, and the cache
  is invalidated by a `world.reality.updated` subscription.

### Stages implemented in this task

| Stage | Behaviour |
|---|---|
| `indices` | `economy::indices::advance_indices` for one hour; write `city_state.price_index` and `wage_index` |
| `travel` | Avatars whose `travel.arrive ≤ hour end` arrive: set the city, lon/lat (the destination centre) and `travel = null`, notify `arrived`, and add a diary fact. **Remove them** from this city's avatar list and mark the target city active. Travellers in transit skip every other stage |
| `training` | When `training.until` passes: set the new profession, junior seniority and `hours_worked = 0`; find the new nearest workplace; notify `training_done` |
| `needs` | `economy::needs::decay` for one hour; asleep during the sleep window, with rest restored by housing |
| `routine_spending` | For each avatar, `activity_at(local hour)`. **Overrides:** an active nudge first; then the chosen option of today's slot at its hour; then the routine. For meal, hobby and shopping activities, pick a place with `economy::routine::pick_place` from the nearby candidates: registry POIs plus open player businesses of the matching categories, within 1.5 km of the current location. If the place is closed (business hours), skip it. **The visit:** price = `base_ticket × price_mult × city.price_index × regular perk`. It must fit `daily_budget − spent_today` and the wallet; otherwise the soup kitchen (food) or nothing. At an NPC place, the player pays `system:burn` (`npc_purchase`). At a player business, the player pays the owner (`purchase`), and `player_customers[business] += 1`. Restore needs per the category's `need`. Familiarity +1 (notify on a level up). A passport stamp if new (notify; reward on city completion via `stamp_reward` from mint). **Friendships:** avatars visiting the same place this hour record a meet, which may level up (notify). Diary facts: `visit` (place, category, price) and `met` |
| `wages` | Avatars whose activity is `work`, who are not travelling, and whose workplace is open (NPC workplaces follow the default work hours; player businesses their `hours`). Pay `hourly_wage × productivity` from `system:mint` (`wage`), or, when employed by a player business, `wage_override` from the business owner's wallet (`staff_wage`; if the owner can't pay, the employee gets nothing that hour and the owner is notified). `hours_worked += 1`, with a seniority up (`level_up`). **Training** avatars attend school during work hours, earning the part-time wage from mint |
| `finalize` | Write back the batched avatar updates. `city_hourly` gets the metrics. Recompute `active_cities`: remove a city when it has no members and no avatars present |

The other stages are no-op stubs, filled by T16 and T14.

## Tests

- **Unit:** stage ordering; `LedgerBatch` building balanced transactions;
  deterministic idempotency keys.
- **Integration** (`#[ignore]`; compose DB and NATS):
  - create 3 onboarded avatars in Budapest through `terra-db` helpers;
  - run the worker for 24 consecutive hours using a fake clock;
  - assert: wages paid only at work hours; needs stay in range; at least
    one meal visit per avatar per day; the coin supply grew by wages
    minus NPC purchases exactly (check the ledger sums);
  - re-running the same hour is a no-op.

## Acceptance

- With `TICK_ACCELERATION=60` (one game hour per real minute) and a few
  onboarded players, `docker compose logs tick` shows hourly city jobs,
  each under 2 s for Budapest with fewer than 100 avatars.
- The player's wallet grows during working hours, and drops at lunch
  and in the evening.
- The diary has facts.
- `world.tick.done` messages carry metrics.
- Prometheus shows `terra_tick_city_seconds` and the coin supply.

## Review amendments (binding; they override anything above)

- **Stub list:** also create `src/testutil.rs` (empty, with `#[cfg(test)]
  pub mod testutil;` declared in `lib.rs`). T14 and T16 may fill it.
- **`finalize`** appends `ctx.diary` to `game.diary_facts` **every
  hour**. T16's diary stage only selects and trims the day's facts at
  local 22.
- **Spending:** use `avatars.spent_today`, reset when `spent_day` differs
  from the local date. The place search radius is
  `bond.visit_radius_m`.
- **`city_state`:** `ensure_state` before loading `CityCtx`. Holidays
  come from `routine.holidays`.
- **Wages:** if the owner can't pay a hired employee, notify the employee
  with `wage_unpaid`, and the owner with
  `business_hint{hint_key:"biz.hint.wage_unpaid"}`.
- **Startup:** retry until the schema and the config bundle exist.
- **Acceptance** needs onboarded players (T11, same wave). Seed avatars
  with `terra-db` helpers or SQL.

- **The scheduler** skips enqueueing while the `config` KV key `admin.tick_paused` is `"true"`. On resume, catch-up covers the missed hours, up to 24.
- **Every stage** skips holdings with `frozen = true`.

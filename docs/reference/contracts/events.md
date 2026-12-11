# Contract: NATS (events, queues, config) and metrics

The server is NATS 2.10+ with JetStream enabled, at `NATS_URL`
(`nats://nats:4222` locally). Every payload is JSON. Every payload has an
`"ts"` (RFC 3339) field, plus the fields listed for it.

## Streams

| Stream | Subjects | Retention | Notes |
|---|---|---|---|
| `TICK` | `tick.city.*` | **WorkQueue**, max age 6 h | One message per city-hour job. Durable pull consumer `tick-workers`, ack wait 10 min, max deliver 5 |
| `EVENTS` | `city.>`, `player.>`, `world.>` | Limits: max age 7 days, max 1 GB | Fan-out to the realtime gateway and the snapshot publisher |

T01's `nats-init` job creates both streams with the `nats` CLI.

## Subjects and payloads

| Subject | Publisher | Payload | Consumers |
|---|---|---|---|
| `tick.city.<city_id>` | tick scheduler | `{city_id, hour}` | tick workers (queue) |
| `world.tick.done` | tick worker | `{city_id, hour, duration_ms, metrics: CityMetrics}` | snapshot publisher, rt (for city watchers) |
| `world.tick.hour_done` | tick scheduler | `{hour, cities, failed}`, once all of that hour's jobs are acked or failed | snapshot publisher (writes `snap/index.json`) |
| `player.<account_id>.notify` | api, tick | `{id, kind, payload}`: the `game.notifications` row's ID, kind and payload | rt → that player's sockets |
| `player.<account_id>.state` | api, tick | `{wallet?, avatar?, holdings_changed?: bool}`: partial updates | rt → that player's sockets |
| `city.<city_id>.event` | api, tick | `{kind, plot_id?, business_id?, proposal_id?, data}` | rt (city watchers), snapshot publisher (marks the city dirty) |
| `world.reality.updated` | reality service | `{country, version}` | tick (reloads the snapshot cache) |
| `world.hazard.new` | reality service | `{event_id, kind, severity, bbox:[w,s,e,n]}` | tick (applies damage on the next tick of the cities it touches), rt (broadcast toast) |

### Notification kinds (`kind`)

| Kind | Payload |
|---|---|
| `outbid` | `{auction_id, plot_id, top_bid}` |
| `auction_won` | `{auction_id, plot_id, price}` |
| `auction_lost` | `{auction_id, plot_id}` |
| `rent_due_failed` | `{rental_id, amount}` |
| `tax_arrears` | `{plot_id, amount, grace_until}` |
| `bankrupt` | `{plot_id, fire_sale_price}` |
| `fire_sale_sold` | `{plot_id, price, to_escrow}` |
| `demolished` | `{plot_id, price, to_escrow}` |
| `tenant_found` | `{rental_id, rent_per_day}` |
| `business_hint` | `{business_id, hint_key, params}` |
| `hazard_damage` | `{event_id, plot_id, damage, insured, repair_cost}` |
| `training_done` | `{profession}` |
| `arrived` | `{city_id}` |
| `level_up` | `{seniority}` |
| `choice_ready` | `{slot}` |
| `stamp` | `{city_id, stamp}` |
| `friend` | `{account_id, level}` |
| `election_notice` | `{city_id, election_id, phase}` |
| `proposal_result` | `{proposal_id, passed}` |
| `council_removed` | `{city_id}` |
| `mortgage_missed` | `{mortgage_id, missed_days}` |
| `rental_ended` | `{rental_id, plot_id, reason}` (the plot was returned or the tenant left; written by `terra_db::lifecycle`) |
| `plot_returned` | `{plot_id, reason}` (an operator returned the plot to the pool) |

### City metrics (`CityMetrics`, also stored in `game.city_hourly.metrics`)

```json
{ "members": 0, "avatars_present": 0, "price_index": 1.0, "wage_index": 1.0,
  "wages_paid": 0, "npc_spend_at_players": 0, "player_spend_at_npc": 0, "player_spend_at_players": 0,
  "rent_paid": 0, "taxes_collected": 0, "upkeep": 0, "repairs": 0,
  "business_count": 0, "business_profit_total": 0,
  "listings": 0, "auctions_open": 0, "vacancy_rate": 0.05,
  "bankrupt_plots": 0, "weather": {"cloud":0,"precip":0,"type":0,"temp_c":0} }
```

## Key-value buckets (configuration)

| Bucket | Key | Value | Writer | Readers |
|---|---|---|---|---|
| `config` | `bundle` | The full validated config bundle as JSON: `{"version":42,"effective_at":"…","bundle":{…}}` ([config.md](config.md)) | `configctl publish` (T04) | api, tick, rt, snapshot: watch and hot-swap |
| `config` | `bundle.prev` | The previous bundle, kept for rollback and for ticks still running on the old version | `configctl publish` | — |
| `config_city` | `<city_id>` | City overlay `{"version":n, "levers":{…}}` from passed council proposals | tick (civic stage) | api, tick |

**Rule:** a running tick job uses the bundle that was current when the
job started. The bundle's `effective_at` is respected: a bundle whose
`effective_at` is in the future is stored, but not used until then.

## Metrics

Every binary exposes `/metrics` on port `9100`, in Prometheus text format.
The names are fixed so that T23's dashboards work.

| Metric | Type | Labels |
|---|---|---|
| `terra_http_requests_total` | counter | `route`, `status` |
| `terra_http_request_seconds` | histogram | `route` |
| `terra_coin_supply_centi` | gauge, from `system:` balances, refreshed each tick hour | — |
| `terra_coins_minted_centi_total` | counter | `kind` |
| `terra_coins_burned_centi_total` | counter | `kind` |
| `terra_tick_city_seconds` | histogram | — |
| `terra_tick_jobs_total` | counter | `status` |
| `terra_players_active` | gauge: seen in the last 24 h | — |
| `terra_avatars_by_housing` | gauge | `housing` |
| `terra_business_profit_centi` | histogram, per business-hour | `category` |
| `terra_auctions_open` | gauge | — |
| `terra_bankrupt_plots` | gauge | — |
| `terra_rt_connections` | gauge | — |
| `terra_config_version` | gauge | — |

## Additions (after the cross-task review; binding)

**More notification kinds:**

| Kind | Payload |
|---|---|
| `hired` | `{business_id, wage_per_hour}`. Auto-accepted; no accept step |
| `fired` | `{business_id}` |
| `wage_unpaid` | `{business_id, hour}`, to the employee; the owner gets a `business_hint` |
| `insurance_lapsed` | `{plot_id}` |
| `evicted` | `{rental_id, plot_id}` |

**Ledger metrics:** `terra_coins_minted_centi_total{kind}` and
`terra_coins_burned_centi_total{kind}` are incremented in
`terra-db::ledger::post` (T10), from the `system:mint` and `system:burn`
lines of each posted transaction. The API and the tick get them for free.

**KV bucket `locks`** (TTL 60 s), created by T01. It holds the
`scheduler` key used by T15's leader election.

### Admin additions (T25)

| Subject or key | Publisher | Consumer |
|---|---|---|
| `admin.reality.refresh` `{requested_by}` | terra-admin | T07: runs the economy fetch immediately |
| `admin.weather.run` `{requested_by}` | terra-admin | T08: runs one bake immediately |
| KV `config` / `admin.tick_paused` = `"true"` or absent | terra-admin | T15 scheduler: enqueues nothing while it's set; catch-up runs after resume |

Notification kind `system`: `{key, params}`, where the key comes from
config `bond.system_messages`.

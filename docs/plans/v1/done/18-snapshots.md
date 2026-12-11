# 18 — `terra-snapshot`: public city snapshots for spectators and map layers

**Wave:** 3.
**Depends on:** T09 and T10.
**Owns:** `crates/snapshot/**`.

## Goal

After each tick, publish the **public, aggregated view** of every
changed city as static JSON in object storage:
- the city page data;
- per-tile ownership and rental layers.

Spectators and map layers then read only CDN-cached files, and **watching
the game never touches the database**.

## Read first

- [contracts/storage.md](../../../reference/contracts/storage.md): the keys and JSON shapes
  are exact;
- [contracts/events.md](../../../reference/contracts/events.md): `world.tick.done`,
  `world.tick.hour_done` and `city.*.event`;
- the "Snapshot publisher" component in
  [docs/explanation/architecture.md](../../../explanation/architecture.md).

## Spec

**Binary:** `terra-snapshot`.

1. **Subscribe** with a JetStream durable consumer on `EVENTS`, filtered
   to `world.tick.done`, `world.tick.hour_done` and `city.*.event`.
   - Keep a **dirty set** of cities and z14 tiles:
     - `world.tick.done` marks the city dirty;
     - a city event with a `plot_id` marks that plot's z14 tile dirty
       (from the registry centroid).
   - Also mark the tiles of every holding, rental and business that
     changed in that tick. Query by `updated`: use `tick_hour` from the
     ledger transactions, or simpler, re-export every tile that contains
     any game row in a dirty city. Measure it and pick one.
2. **Debounce:** flush every 30 s, or on `world.tick.hour_done`.
3. **City snapshot** `snap/city/<id>.json`:
   - rules (the levers);
   - members;
   - council display names;
   - `npc_council`;
   - the `CityMetrics` of the last hour;
   - `events_24h`: the last 50 public events (kind, plot, time), from
     NATS. Keep a ring buffer per city in memory, rebuilt on start from
     the `EVENTS` stream (7-day retention).
4. **Tile layer** `snap/tiles/14/<x>/<y>.json`:
   - **For each plot in the tile with a game row:**
     - status;
     - the owner's display name: public, from the name builder;
     - the business category, if an open player business exists;
     - rent and vacancy for player listings;
     - the fire-sale price when bankrupt.
   - **Plus `rentals: {count, min, max}`:** listed player rentals, plus
     computed NPC vacancies for residential and mixed buildings in the
     tile, via `economy::npc::npc_plot_state` with the city's current
     snapshot.
   - **Cost bound:** compute NPC vacancies only for tiles in active
     cities, at most once per game day per tile; cache them in memory.
   - If a tile no longer has any game row and no vacancies, delete its
     object.
5. **Index** `snap/index.json`: all active cities with name, members,
   centre and `updated_hour`.
6. **Writes:** `object_store` with the `Cache-Control` values from
   storage.md, `Content-Type: application/json`, gzip-compressed with
   `Content-Encoding: gzip`. Check that the edge serves them correctly
   to browsers. Write only when the content hash changed: keep the
   hashes in memory, and a `snap/.hashes.json` manifest on start.
7. **Backfill:** `terra-snapshot --backfill` exports every active city
   and its tiles once, then exits. It is used after a restore or a
   schema change.

## Tests

- **Unit:** tile math (lon/lat → z14 x/y, matching the client's
  `coords.js`); the JSON shapes against the contract, with a serde
  round-trip; hash-based skipping.
- **Integration** (`#[ignore]`):
  - publish a fake `world.tick.done` and a `city.<id>.event` with a
    `plot_id`;
  - assert the S3 objects exist with the right content and headers.

## Acceptance

- In the running stack, after a player buys a plot and lists a rental,
  `curl localhost:8091/world/snap/tiles/14/<x>/<y>.json` shows the plot
  as owned, and the rental within about 60 s of the next tick.
- The city JSON shows the members and the last hour's metrics.
- A tile with no game data returns 404, and the client treats that as
  empty.
- The process stays under 150 MB RSS for 10 active cities.

## Review amendments (binding; they override anything above)

- Use T10's `snapshot::*` queries listed in T10's amendments.
- NPC vacancy summaries count **units** (domain.md "Rental units").
- **Acceptance** before T12 lands: seed holdings and rentals with SQL.

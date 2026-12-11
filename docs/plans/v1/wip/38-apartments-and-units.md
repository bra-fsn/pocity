# 38 — Apartments: units inside buildings

**Depends on:** 05 (registry), 09 (economy), 12 (market and rentals),
21 (panels).
**Owns:**
- `services/registry/registry.lua` (levels);
- `crates/core/src/economy/units.rs` (new; replaces the two copies of
  `units_in_building`);
- a migration for `game.unit_holdings`;
- the unit routes in `crates/api/src/market/**`;
- `web/js/game/plotcard.js` and a new `web/js/game/unitlist.js`.

## Problem

A 6-storey condominium with a 1,420 m² footprint shows "Area 1,420 m²",
and the player can only buy or rent the whole building. In reality it
holds about 100 flats that are bought and rented one by one.

What exists already:
- Rentals have a `unit_no` and an `area_m2` (`game.rentals`, migration
  …005).
- The number of units is computed as
  `max(1, floor(area × max(1, levels) × 0.8 / unit_area_m2))`, with
  `unit_area_m2 = 60` in `config/housing.yaml`. It exists twice:
  `terra-core` `economy::value::units_in_building` and
  `terra-api` `market::rules::units_in_building`.

What is wrong:
1. **Levels are missing for most buildings.** `registry.lua` keeps
   `levels` only from `building:levels`. With only `height` (or neither),
   `levels` is NULL, the formula uses 1, and a 19 m block gets 18 units
   instead of about 100.
2. **The card shows the footprint as "Area".**
3. **You cannot buy a single flat.** Ownership is per plot only.
4. Two copies of the unit maths can drift apart.

## Design principle: units are computed, not stored

Like NPC plots ([game design, "The world is full from day one"](../../../explanation/game-design.md)),
a building's units are a **pure function** of the plot facts (footprint,
levels, kind) and the config:
- unit `n` of plot `p` has a deterministic size, floor and rent;
- no rows exist until a player touches a unit.

That keeps the planet at hundreds of millions of buildings with zero
per-unit storage: a 100-unit block costs nothing until someone buys or
rents one flat, and then it costs one row.

## Spec

### 1. Levels (registry)
- `levels = building:levels`, else `round(height / 3.2)`, else a
  default per building tag (`house` 2, `detached` 2, `apartments` 4,
  `residential` 3, `commercial` 2, other 1), clamped to 1–200. Store
  `levels_source` (tagged, height, default) for debugging.
- Re-import updates NPC plots only (the stable-plots rule).

### 2. Unit layout (`economy::units`, one implementation)
- `gross_floor_area = footprint × levels`,
  `net_floor_area = gross × efficiency` (0.8, config).
- Units per floor: `floor(footprint × efficiency / unit_area)`. Unit sizes
  vary deterministically per unit (seeded by `plot_id`, from 0.6× to
  1.8× of `unit_area`, rescaled so each floor sums exactly to its net
  area). Ground floors of mixed buildings are commercial units.
- Unit ids: `<plot_id>#<floor>-<index>`, stable as long as the plot's
  geometry is (stable plots), for example `w123#3-04`.
- Houses (`house`, `detached`, `semidetached_house`, or one unit by the
  maths) are a single unit: the whole plot, as today.
- `UnitFacts { id, floor, area_m2, rooms, view_bonus, rent_per_day,
  value }`. Rent and value come from the building's figures, shared by
  area with small factors (higher floors +1–3 %, a view bonus for
  waterfront or park frontage).
- Property-based tests: the units of a plot sum to the net floor area;
  the same plot always gives the same layout; the count matches the old
  formula when sizes are uniform.

### 3. Ownership: whole building or single flats
- **Whole building** (as today, `game.holdings`). The owner is landlord
  of every unit.
- **Single flat** (new `game.unit_holdings (unit_id pk, plot_id, owner,
  bought_at, price, mortgage_id, …)`).
  - Buying a flat is possible only while nobody owns the whole building.
  - Buying the whole building is possible only when no player owns a
    flat in it, or at most after a buy-out offer to the flat owners at
    market value (later).
  - NPC flats stay implicit.
- **Common charges:** flat owners pay a small daily building fee (a coin
  sink, config), and property tax is per unit.
- **Rentals:** listing and renting work per unit for both kinds of
  owner. `game.rentals` already has `unit_no`; switch it to `unit_id`
  in a migration (the data so far is test data).
- **Vacancy and NPC fill** run per unit with the existing probability
  model. The tick only processes units with rows, so the cost is
  unchanged.

### 4. Client
- The plot card for a multi-unit building shows: footprint, floors, gross
  floor area, number of flats, and the price range of flats for sale and
  for rent. Buttons: **Buy building**, **See flats**.
- `unitlist.js`: a compact list or floor picker (floor → flats with size,
  rooms, rent and status: NPC, for sale, rented, yours) with **Buy flat**
  and **Rent flat**. It is paged; at most about 20 rows are built at a
  time.
- The rental map counts flats, not buildings (the pins show "12 flats from
  …").
- The avatar's home is a flat (`home = unit_id`). The diary and the bond
  say "your flat on the 4th floor".

### 5. API
- `GET /plot/{id}/units?floor=&status=&page=` returns the computed units,
  merged with the rows that exist (holdings and rentals).
- `POST /unit/{id}/buy`, `POST /unit/{id}/rent`, `POST /unit/{id}/list`,
  and so on mirror the plot routes. They use the same idempotency, ledger
  keys and charge model (plan 28c).
- The snapshot tiles carry per-building aggregates only: units for sale
  or rent, and owners.

## Acceptance
- The condominium in the screenshot (Újpest, Lőwy Izsák utca) shows
  6 floors, about 8,500 m² gross and about 110 flats.
- A player buys one flat on the 3rd floor, lists it, and a second player
  rents it.
- The whole building can't be bought while that flat is player-owned.
- A detached house still behaves as one unit.
- Units are computed on demand: no rows exist for untouched buildings.
- One implementation of the unit maths, with property tests.

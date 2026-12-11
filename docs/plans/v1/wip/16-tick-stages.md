# 16 — Tick stages: business, rent, tax, bank, NPC market, auctions, bankruptcy, hazards, diary

**Wave:** 4.
**Depends on:** T15.
**Owns:** `crates/tick/src/stages/{business,rent,tax,auctions,bankruptcy,hazards,bank,diary,npc_market}.rs`.
They are stubs from T15. Keep each file's `Stage` implementation and
name.

## Goal

The economy's hourly consequences:
- businesses earn and pay;
- rent, taxes, upkeep, interest and mortgages are collected;
- NPC tenants fill vacancies;
- auctions settle;
- unpaid property goes through the bankruptcy lifecycle;
- real disasters damage buildings;
- diaries are written.

Each stage is **deterministic** and **idempotent per city-hour**, through
the `CityCtx` helpers from T15.

## Read first

- [plan 15](../done/15-tick-foundation.md): `CityCtx`,
  `LedgerBatch`, the idempotency keys and the stage order;
- `terra-core::economy` (T09);
- the "Coins", "Adaptive NPCs", "Running a business", "Housing", "Banks",
  "Taxes, bankruptcy and abandoned property", "Events" and "The bond"
  sections of [docs/explanation/game-design.md](../../../explanation/game-design.md);
- [contracts/events.md](../../../reference/contracts/events.md): notification kinds and
  `CityMetrics`.

## Spec

All money goes through `ctx.ledger` (aggregated per kind per city-hour),
with the kinds from domain.md.

| Stage | Runs | Behaviour |
|---|---|---|
| `business` | Every hour | **Demand:** for each category, `category_demand(...)` (citywide customers this hour) **minus the player-avatar visits already counted** by `routine_spending` (avatars are part of the population). That gives the NPC customers. **Competitors:** NPC POIs, with capacity from `npc_capacity(...)` (the filler shrinks as player capacity grows), plus open player businesses (capacity, quality and price from settings; skip the closed ones). Distance comes from the competitor to the demand-weighted centre: v1 uses each competitor's distance to the city centre. Document this simplification. **Allocate** with `economy::demand::allocate`. **Per player business:** customers = NPC allocation + `player_customers`. Then `hour_result(...)`: the NPC customers' revenue comes from `system:mint` (`npc_sale_revenue`); the player customers already paid in `routine_spending`. Costs: stock (`stock_cost`) and upkeep (`upkeep`) are burned, staff wages go to NPC staff (burned, `staff_wage`), and sales tax goes to the treasury (`sales_tax`). If the owner can't pay the costs, the business goes into negative cash handling: pay what's possible, and notify `business_hint {business_id, hint_key:"biz.hint.cash", params}`. Write `business_hourly`, update `quality`, emit hints (max one per business per local day). Metrics: `business_count`, `business_profit_total`, the `terra_business_profit_centi` histogram |
| `rent` | Local hour 00 | **Player tenants:** pay `rent_per_day` to the landlord (player) or to `system:burn` (NPC). On failure, notify `rent_due_failed`; after 3 consecutive failures, evict: end the rental, housing becomes homeless, and add a diary fact. **NPC tenants of player landlords:** they pay from `system:mint`. **Vacant player listings:** roll `housing.vacancy.npc_tenant_fill_expr` with a deterministic seed `(rental_id, date)`; on success set `tenant_npc = true`, `occupied`, and notify `tenant_found`. NPC tenants leave after a random 30–180 days (seeded) |
| `tax` | Local hour 00 | **Property tax** for every `owned` holding: `value × property_tax_rate / 365` (the rate from the city levers or the default), from the owner to the treasury (`property_tax`). On failure, add to `tax_arrears`, set `arrears_since` if null, and notify `tax_arrears {grace_until}`. **Upkeep:** `value × upkeep_per_year_of_value / 365`, burned. **Condition decay:** `−condition_decay_per_day`. **Insurance premiums** for insured holdings: `insurance_premium_per_day(value, hazard_rate)`, burned (`insurance_premium`); unpaid means insurance off, with a notification. **Treasury spending:** spend the treasury's balance above a 7-day reserve on the budget items (burned via `city_spend`), and record the effect: parks give a fun bonus to visits, roads lower the travel time inside the city, buses lower the bus fare. Store the multipliers in `city_state.budget_effects` (v1: just record them; the effects in `routine_spending` are a follow-up, listed in your report) |
| `bank` | Every hour (interest), local 00 (mortgages) | **Deposit interest:** `deposit_interest_per_hour`, from `system:mint` (`deposit_interest`), with the deposit principal updated. **Mortgages:** at local 00, pay `payment_per_day` from the owner (`mortgage_payment`, burned; split into interest and principal using the APR, and reduce the balance). On failure, `missed_days += 1` and notify `mortgage_missed`. At `default_after_missed_days`, the mortgage defaults: the holding goes into the bankruptcy flow (set `arrears_since` to now − grace, so it goes bankrupt on the next 00) |
| `npc_market` | Local 00 | Update `city_state.vacancy_rate` toward `housing.vacancy.base_rate`, adjusted by the player rental occupancy (simple exponential smoothing, α 0.1). Record the metric |
| `auctions` | Every hour | Settle auctions with `ends_at ≤ hour end`. **The winner** is the highest bid; ties go to the earliest `placed_at`. The escrowed amount goes from `escrow:winner` to its destination: for a `fire_sale`, to the bankrupt owner's escrow, minus their debts to the treasury; for a `city_auction`, to the treasury, minus debts. **Losers** are refunded (`bid_refund`). Ownership transfers (`holdings.owner`, status `owned`, arrears cleared, `geom_frozen` kept). Notify `auction_won`, `auction_lost` and `fire_sale_sold`. **No bids:** a `fire_sale` past 90 days goes to the bankruptcy demolish step; a `city_auction` is extended by 7 days, up to 3 times, then the NPC market buys it at the fire-sale price |
| `bankruptcy` | Local 00 | For holdings with `tax_arrears > 0`, run `economy::bankruptcy::next_state`. **`GoBankrupt`:** status bankrupt, `bankrupt_since`, the `fire_sale_price`; open a `fire_sale` auction (`min_bid` = the fire-sale price, ending in 90 days); end the owner's businesses there; notify `bankrupt`; publish a city event. **`Demolish`** (90 days without a buyer): the game buys at the fire-sale price from `system:mint`, into `escrow:<owner>` minus arrears to the treasury (`fire_sale`); delete the holding (back to the pool, the OSM geometry applies again); notify `demolished`. Arrears are **paid off automatically** whenever the owner's wallet allows, at the start of this stage |
| `hazards` | Every hour | Unprocessed `hazard_events` intersecting the city. For each holding **and** each player business plot in the footprint: `damage_roll`. On damage: `holdings.damage += d` (max 1). If insured, the insurer pays the repair: `system:mint` → `system:burn` (a no-op in the supply, but recorded) and the damage is reset; otherwise the owner gets `hazard_damage {repair_cost}`. Also reduce the NPC plot values in the footprint: they are computed with a `damage` factor read from a per-event table in memory (v1 may skip NPC plots; document it). Mark processed when all the cities it touches are done: use a per-city processed marker in `source.processed_cities`. Diary fact `hazard` for avatars in the footprint |
| `diary` | Local 22 | Turn `ctx.diary` (accumulated this hour and earlier: the stage reads today's facts from the DB plus the buffer) into the final daily facts. Ensure each avatar has 3–4 facts: always one `weather` fact (from `ctx.weather`) and one `mood` fact, and keep the most interesting visits (new places, favourites, friends, purchases). Write `diary_facts`. Create tomorrow's `daily_choices` lazily (the API does that); just notify `choice_ready` at the slot hours (this stage, at local 07 and 17) for avatars with notifications on |

**Ordering inside a stage:** iterate entities sorted by ID, so the effects
are deterministic.

## Tests

- **Unit**, with a fake `CityCtx` (provide an in-memory builder helper in
  `src/testutil.rs`, which you own): demand allocation integration,
  rent eviction after 3 failures, the bankruptcy timeline (day 0 arrears
  → day 30 bankrupt → day 120 demolish), auction settlement with ties,
  and determinism.
- **Integration** (`#[ignore]`): a 40-day accelerated run for one city
  with:
  - a player café owner (3 staff);
  - 2 renters;
  - 1 landlord;
  - 1 broke owner.

  Assert:
  - the café earns some NPC revenue;
  - the landlord gets an NPC tenant;
  - the broke owner's plot goes bankrupt, then is bought at auction by
    a bot (or demolished), and the escrow reflects it;
  - the coin supply delta equals the sum of minted minus burned, from
    the ledger.

## Acceptance

With the accelerated stack, a player can watch, within a day of real
time:
- their café earning, shown by the `business_hourly` and
  `/business/{id}` series;
- rent being charged;
- a tax bill;
- an NPC tenant moving into a listed flat;
- a test plot whose owner has no money going bankrupt, appearing as an
  open auction, and settling.

All money movements reconcile in the ledger.

## Review amendments (binding; they override anything above)

- **Rent:** use `rentals.failed_days`. Evict after
  `housing.max_failed_rent_days`, and notify `evicted`.
- **Hints:** at most one per business per local day, through
  `businesses.last_hint_day`. Drop "avatars with notifications on":
  `choice_ready` goes to everyone.
- **NPC staff** = `businesses.staff − count(avatars where
  workplace_business_id = this)`. Hired players are paid in T15's wages
  stage, so never pay them twice.
- **Insurance lapses** notify `insurance_lapsed`.
- **Auctions, v1:** only `fire_sale` auctions exist; `city_auction` is
  reserved and unused. A bankrupt plot's auction lasts
  `economy.auction.fire_sale_days`. With no bidder, `bankruptcy`
  demolishes it after `economy.bankruptcy.reset_after_days` in bankrupt
  status (the game buys it at the fire-sale price). Remove the
  `city_auction` extension logic.
- **The diary stage** reads the day's facts persisted hourly by T15's
  `finalize`.
- **Deposit interest** is minted into `deposit:<id>`.
- **Acceptance** needs T12 and T13 (same wave). Seed businesses,
  listings and arrears with SQL or `terra-db` helpers.

- Skip frozen holdings in `tax` (arrears), `bankruptcy`, `auctions` and `hazards`.

## Charge model (re-review 28c, binding)

Nothing is trimmed and nothing is forgiven. A **charge item** is one payer
obligation: a rent, a property tax, an upkeep, a premium, a mortgage payment, a
business cost line, a purchase, a staff wage, a bid refund, a fire-sale payment.
Each is its own ledger transaction with its own idempotency key
(`stage:kind:city:hour:extra`, `extra` naming the item), and the posting rule is
the same everywhere:

1. the rules decide from balances read **inside the hour's transaction**, so
   the outcome is a function of the database at that point;
2. the domain row the item hangs on is written first, by compare-and-set (the
   rental, mortgage or holding as loaded); a row that changed meanwhile skips
   the write **and the charge**;
3. the item is posted in a savepoint (`game.post_tx`). On `insufficient_funds`
   the savepoint is rolled back and the item takes its **failure branch**:
   rent `failed_days += 1` (eviction at `max_failed_rent_days`), mortgage
   `missed_days += 1` (default at `default_after_missed_days`), property tax
   into `tax_arrears`, insurance lapses, a purchase is not made, a staff wage
   goes to the unpaid-wage path (`wage_unpaid`, `biz.hint.wage_unpaid`), a
   business cost line is partly paid and the rest reported as a hint.

The `World` stages (rent, tax, bank, auctions, bankruptcy, business, hazards,
npc_market, diary) reach step 3 by running the stage again: when a post finds
the wallet short (the player spent between the read and the post), the stage is
rolled back to its savepoint and re-run from freshly read balances, so the
failure branch applies to that item and to nothing else. The player stages
(`routine_spending`, `wages`) call `CityCtx::charge` per item.

A lock timeout or deadlock on an item (`55P03`, `40P01`) skips a purchase for
the hour and retries the hour for everything else; both are counted
(`terra_tick_item_conflict_total`, `terra_tick_stage_replays_total`).

Fire sale: lock the winner's bid row `for update`, post the sale (arrears to the
treasury, the rest to the former owner's escrow), post the refunds, then
transfer the plot. A bid that is gone or no longer covered is voided and the
stage picks the next bid; with none left the sale stays open (the plot is never
handed over unpaid). Lock order everywhere: holding, then auction, then bid,
then balances.

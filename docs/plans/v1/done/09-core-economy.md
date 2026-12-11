# 09 — `terra-core::economy`: the game's rules as pure functions

**Wave:** 2.
**Depends on:** T04 (types, config, CEL) and T03 (config values).
**Owns:** `crates/core/src/economy/**`. Replace the stub `mod.rs`. Add
any dependencies this module needs to `crates/core/Cargo.toml`, and list
them in your report: that file belongs to T04, but adding dependency
lines is allowed.

## Goal

Every economic and simulation rule of the game is implemented once, here,
as **pure, deterministic functions**: no I/O, no clock, no global state.
The API, the tick and the snapshot publisher call them, so the same
inputs always give the same answer everywhere. Formulas come from the
config bundle (CEL). This module wires the inputs, handles units and
enforces invariants.

## Read first

- [contracts/config.md](../../../reference/contracts/config.md), every formula and its
  variables;
- [contracts/domain.md](../../../reference/contracts/domain.md), especially the coin scale
  and computed NPC plot state;
- [docs/explanation/game-design.md](../../../explanation/game-design.md): Coins, Adaptive NPCs,
  Careers, Housing, Avatars, Time/inflation, Events, Banks, Taxes and
  bankruptcy;
- `web/js/weather/codec.js` and `services/weather/bake.py`, for the
  weather frame encoding.

## Spec

Submodules and their public API (signatures may vary slightly, but every
function listed must exist):

| Module | Functions / types |
|---|---|
| `inputs` | Plain structs fed to the formulas: `PlotFacts` (from registry plus holdings), `CityFacts`, `AvatarFacts`, `BusinessFacts`, `WeatherSample`, `HourFacts`. Each has a `to_cel(&self, ctx)` builder |
| `value` | `plot_value(&PlotFacts, &CityFacts, &RealitySnapshot, &CompiledBundle) -> Result<Coins>`, `rent_per_day(value, cfg) -> Coins`, `quote(&PlotFacts, … , acquired_at: Option<DateTime>, now) -> Quote { buy, sell_back }` (applies the quick-resale rule), `p2p_band(value, cfg) -> (Coins, Coins)`, `transfer_tax(price, cfg) -> Coins` |
| `npc` | `npc_plot_state(&PlotFacts, &CityFacts, &RealitySnapshot, hour, &CompiledBundle) -> NpcPlotState { owner_type, value, rent_per_day, condition, vacant, npc_business }`. Deterministic per `plot_seed` + local date (vacancy changes daily, not hourly) |
| `indices` | `advance_indices(prev: Indices, reality: &RealitySnapshot, hours: u32) -> Indices`. It compounds `price_index` by `(1+cpi_rate)^(h/8760)`, and `wage_index` likewise. `glide(prev_rate, new_rate, hours_since_change) -> rate`: when a new snapshot changes a rate, any level gap is closed linearly over 8,760 h; levels never jump |
| `wages` | `hourly_wage(profession, seniority, &RealitySnapshot, wage_index, productivity, cfg) -> Coins` uses the ISCO major-group wage × seniority multiplier × wage index × productivity. Also `seniority_for_hours(hours, cfg)` and `min_wage(...)` |
| `needs` | `decay(needs, hours, asleep, housing, cfg) -> Needs`, `restore(needs, gains) -> Needs` (clamped 0..100), `productivity(&AvatarFacts, cfg) -> f64`, `mood(&AvatarFacts, cfg) -> Mood` |
| `routine` | `activity_at(local_hour, weekday, cfg) -> ActivityKind` (breakfast, work, lunch, hobby, dinner, shopping, sleep). `pick_place(candidates: &[PlaceOption], avatar: &AvatarFacts, weather, seed) -> Option<usize>` weighs distance, traits/hobbies, familiarity and the indoor rule, using a deterministic `ChaCha8Rng` seeded from `(account_id, local_date, slot)`. Also `daily_choice_options(...)`, which returns three distinct options |
| `demand` | `category_demand(category, &CityFacts, &RealitySnapshot, &HourFacts, &WeatherSample, cfg) -> f64` (customers per hour, citywide). `allocate(demand, competitors: &[Competitor], cfg) -> Vec<f64>` (customers per competitor, proportional to attractiveness and capped by capacity; overflow is redistributed once). `npc_capacity(demand, player_capacity, cfg) -> f64` (the filler rule). Competitors are NPC POIs (quality from `npc_filler.npc_quality`, price 1.0) plus player businesses |
| `business` | `capacity(area_m2, category, cfg)`, `quality(&BusinessFacts, &PlotFacts, cfg)`, `hour_result(customers, ticket, price_mult, stock_ratio, staff, staff_wage, upkeep, sales_tax_rate) -> BusinessHour { revenue, stock_cost, staff_cost, upkeep, sales_tax, profit }`, `is_open(hours_setting, local_hour, cfg)`, `hint(&BusinessFacts, &recent: &[BusinessHour], cfg) -> Option<(String, Params)>` |
| `tax` | `property_tax_per_hour(value, rate_per_year) -> Coins`, `sales_tax(revenue, rate) -> Coins` |
| `bank` | `mortgage_offer(value, &RealitySnapshot, cfg) -> MortgageOffer { max_principal, apr, payment_per_day }` (an annuity over `term_days`), `deposit_interest_per_hour(amount, apr) -> Coins` |
| `hazard` | `damage_roll(event: &HazardFacts, plot: &PlotFacts, cfg) -> Option<f32>` is deterministic: the RNG is seeded from `blake3(event_id + plot_id)`; probability and amount come from the CEL formulas. Also `insurance_premium_per_day(value, hazard_rate, cfg) -> Coins` and `repair_cost(value, damage, cfg) -> Coins` |
| `bankruptcy` | `next_state(state: PropertyFinance, now, cfg) -> Transition` (enum: `None`, `Warn{grace_until}`, `GoBankrupt{fire_sale_price}`, `Demolish{price}`). A pure state machine over arrears, `arrears_since` and `bankrupt_since` |
| `travel` | `quote(from: (lon,lat), to: (lon,lat), cfg) -> Vec<TravelQuote { mode, fare, duration_real_s }>` uses haversine distance, applies the speed-up, and drops `flight` under `min_km` |
| `bond` | `familiarity_level(visits, cfg)`, `friendship_level(meets, cfg)`, `passport_complete(stamps, cfg) -> bool` |
| `civic` | `council_size(members, cfg)`, `validate_lever(lever, value: &serde_json::Value, cfg) -> Result<()>`, `election_dates(country, year, cfg) -> ElectionDates` |
| `weather` | `WeatherFrame::decode(png_a: &[u8], png_b: &[u8]) -> Result<Self>`, using the exact channel encodings of `web/js/weather/codec.js` (log-scale visibility included). Also `frame.sample(lon, lat) -> WeatherSample` (bilinear) and `lerp(a, b, t)` |
| `sim` | `run(bundle, &RealitySnapshot, scenario: &SimScenario) -> SimReport`: an offline whole-city simulation used by `configctl simulate`. A synthetic population (N players with mixed professions, housing and business owners) runs D days through the functions above, with no database. It reports, per day: coin supply, minted and burned by kind, median player balance, business profit distribution, NPC share per category, homeless/renter/owner counts. The scenario is read from YAML (`config/sim/*.yaml`; write `budapest.yaml` as the first one, which is allowed as an exception to T03's ownership). It fails the bounds in `features.sim_bounds` |

## Rules and invariants

- **Money is `Coins`.** Every CEL result in coins is converted with
  `Coins::from_coins_f64`, and a non-finite or negative price is an
  error.
- **Determinism:** no `thread_rng`, no `SystemTime`. Every random choice
  takes an explicit seed derived from stable IDs and dates.
- **Units:** document every function's units (per hour, per day, per
  year).
- **No database or NATS types here.**
- **Errors:** an `EconomyError` (`thiserror`) wrapping `CelError`, with
  variants `NonFinite`, `NegativePrice` and `MissingReality(field)`.

## Tests

- **Golden tests:** with the repo `config/` and a fixed HU snapshot
  fixture, a Budapest 1,000 m² commercial plot has a value in a sane
  range. Assert the bounds, not exact values; put the exact snapshot in
  `insta` YAML snapshots.
- **Property tests (`proptest`):**
  - `allocate` never gives a competitor more than its capacity, and the
    total equals the demand when total capacity is enough;
  - `restore` and `decay` stay within 0..100;
  - `quote.sell_back <= quote.buy`;
  - an indices glide never jumps by more than one hour's growth.
- **Determinism tests:** the same inputs, twice, give the same outputs
  (routine picks, damage rolls, NPC state).
- **Weather decode:** decode a real frame fixture saved from
  `/world/wx/` into `tests/fixtures/` (keep it small, or crop it), and
  check the Budapest sample against a known value.
- **`sim`:** the 30-day Budapest scenario runs in under 5 s in release
  mode, and passes the bounds with the default config.

## Acceptance

- `cargo test -p terra-core` passes, and clippy is clean.
- `configctl simulate config --city budapest --days 30` prints a daily
  table and passes.
- **Balance check:** in the sim report, a junior barista renter ends 30
  days with a positive net balance change, and a homeless junior
  cleaner's balance grows faster than a renter's. If not, report which
  config numbers to change: you don't own `config/`, so propose the
  edits in your report.

## Review amendments (binding; they override anything above)

- **Rental units:** add `units_in_building(&PlotFacts, cfg)`,
  `unit_rent_per_day(building_rent, &PlotFacts, cfg)` and
  `npc_vacant_units(&PlotFacts, &CityFacts, date, cfg) -> u32`, following
  domain.md "Rental units". `npc_plot_state.vacant` becomes
  `vacant_units: u32`.
- **Fallbacks:** city size uses `area_km2 × 1000` when the population is
  missing (domain.md). A hazard radius of 0 means no damage.
- **Holidays:** `HourFacts.is_holiday` comes from `routine.holidays` for
  the city's country.
- **Your tests and fixtures** go under `crates/core/tests/economy*`
  (`economy_*.rs`, `economy_fixtures/`, `economy_snapshots/`); you own
  those paths.
- **`configctl simulate`:** replace T04's stub `economy/sim.rs`, keeping
  `run`'s signature. You don't need to touch `configctl.rs`.
- Use the shared types from T04's `domain`: `Needs`, `Activity`, `Mood`,
  and so on. Do not redefine them.

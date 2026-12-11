# 04 — `terra-core` foundation: domain, config, CEL, configctl

**Wave:** 1.
**Depends on:** T01 (the workspace).
**Owns:** `crates/core/**` except `crates/core/src/economy/**`. You create
`src/economy/mod.rs` as a stub that T09 fills.

## Goal

The shared Rust library every service uses:
- the domain types;
- the typed, validated config bundle;
- a safe CEL formula engine;
- a hot-reloading config watcher;
- the `configctl` CLI that validates, simulates and publishes config.

## Read first

- [CONVENTIONS.md](../CONVENTIONS.md) (Rust conventions);
- [contracts/domain.md](../../../reference/contracts/domain.md);
- [contracts/config.md](../../../reference/contracts/config.md);
- [contracts/events.md](../../../reference/contracts/events.md): the KV buckets.

## Spec

**Crate:** `crates/core`, package `terra-core`, lib name `terra_core`.
**Binary:** `configctl`, at `src/bin/configctl.rs`.

### Modules

1. **`domain`**: newtypes and enums from domain.md.
   - **ID newtypes:** `AccountId`, `PlotId`, `PoiId`, `CityId`,
     `BusinessId`, and so on.
     - `PlotId` and `PoiId` validate the `^[nwr]\d+$` format with
       `FromStr` / `TryFrom<String>`.
     - Serde is transparent.
   - **`Coins(i64)`:**
     - `checked_add`, `checked_sub`, `checked_mul_f64` (rounds half to
       even, errors on non-finite);
     - `from_coins_f64`;
     - `as_coins_f64`;
     - a `Display` that shows whole coins.
   - **Enums:** every enum in domain.md, with `serde(rename_all =
     "snake_case")`, `FromStr`, `Display`, `strum`-style `ALL` arrays,
     and `#[non_exhaustive]` where future values are likely.
   - **`LedgerAccount`:** an enum (`Player(AccountId)`,
     `Escrow(AccountId)`, `Treasury(CityId)`, `Mint`, `Burn`), with
     parse and format to the text form.
   - **`LedgerKind`:** an enum.
   - **`GameHour`:** a newtype over `DateTime<Utc>`, truncated to the
     hour on construction.
2. **`config`**: typed structs for every file in config.md.
   - `#[serde(deny_unknown_fields)]`.
   - Amounts are read as coins (f64), with `Coins` accessor methods.
   - `Bundle { version, effective_at, economy, professions, … }`.
   - `Bundle::load_dir(path)` merges the YAML files, the same way
     configctl does.
   - `Bundle::validate()` checks cross-references: every profession
     workplace exists as a category or civic kind; every category's
     COICOP code exists; every name pattern part exists in `words`; and
     so on. It also compiles all expressions.
   - `public_view()` returns the subset served by `/config/public`
     (everything except `features.rate_limits`).
3. **`cel`**: a wrapper over `cel-interpreter`.
   - `Formula::compile(src, vars: &[&str]) -> Result<Formula, CelError>`.
     It rejects any reference to an identifier not in `vars` (walk the
     AST), and registers the custom functions from config.md plus
     `floor`.
   - `formula.eval_f64(&ctx) -> Result<f64, CelError>` and `eval_bool`.
     The context is built with a small builder:
     `Ctx::new().obj("plot", |o| o.num("area_m2", 120.0)…)`.
   - **Safety:** evaluation has no I/O. Non-finite results are an
     error. Expressions longer than 2,000 characters are rejected.
   - Provide the **variable sets** for every `*_expr` key as constants,
     e.g. `pub const PLOT_VALUE_VARS: &[&str] = &["plot", "city",
     "reality", "plot_value_per_m2", "kind_mult"]`. `Bundle::validate`
     uses them. Document each set on its key in the config struct.
   - `CompiledBundle`: the bundle plus all formulas compiled once,
     cheap to `Arc`-share.
4. **`config_watch`**:
   - `ConfigHandle` wraps an `arc_swap::ArcSwap<CompiledBundle>` (add
     `arc-swap` to this crate).
   - `ConfigHandle::connect(nats, bucket="config")` loads `bundle`, then
     spawns a task watching the key.
     - It compiles and validates the new bundle and swaps it in.
     - A bad bundle is logged and ignored; the old one stays.
     - It respects `effective_at`: a future bundle is scheduled with a
       timer.
   - `handle.current() -> Arc<CompiledBundle>`, `handle.version()`.
   - A `config_city` overlay accessor:
     `handle.city_levers(city_id) -> Option<CityLevers>`, cached and
     watched.
   - It sets the `terra_config_version` gauge.
5. **`reality`**:
   - a typed `RealitySnapshot` struct, matching the JSON in config.md;
   - a `to_cel()` helper.
6. **`ids`**: a UUIDv7 generator helper (`Uuid::now_v7()`), and
   `plot_seed(plot_id) -> u64` (blake3, first 8 bytes, little-endian).
7. **`clock`**: `GameClock`, shared by the API and the tick so they agree
   on "now".
   - `GameClock::from_env()` reads `TICK_ACCELERATION` (default 1) and
     `TICK_EPOCH` (RFC 3339; required when acceleration is above 1).
   - `now()` returns the real time when acceleration is 1. Otherwise it
     returns `epoch + (real_now − epoch) × acceleration`.
   - `current_hour()` returns a `GameHour`.
   - `real_duration_until(game_time)` converts a game time back into a
     real wait, for the scheduler.
   - Every "now" in the API and the tick must come from this clock, never
     `Utc::now()`.
8. **`economy`**: only `mod.rs`, with this comment:
   `//! Filled by T09. Keep this module's public API as specified there.`
   Declare it in `lib.rs` as `pub mod economy;`.

### `configctl` (clap)

| Command | What it does |
|---|---|
| `configctl validate <dir>` | Loads the files, checks them against the JSON Schemas in `<dir>/schema` (use the `jsonschema` crate), runs `Bundle::validate`, and prints a summary |
| `configctl render <dir>` | Prints the merged bundle JSON |
| `configctl publish <dir> [--effective-at <rfc3339>]` | Validates; sets `version` = the current KV version + 1 (per-file versions are informational); puts the current `bundle` into `bundle.prev`, then puts the new one; archives it to S3 `terra-private/config/bundles/<version>.json` |
| `configctl simulate <dir> --city budapest --days 30` | Calls `terra_core::economy::sim::run` (T09). Until T09 lands, print "economy simulation not available" and exit 0. After T09 it fails (exit 2) if the coin supply drifts by more than the bounds in `features.sim_bounds` |
| `configctl diff <dir>` | Shows the differences between the local bundle and the published one |

## Tests

- Unit tests for:
  - `Coins` arithmetic (overflow, rounding);
  - ID parsing;
  - the `LedgerAccount` text round-trip;
  - CEL: custom functions, rejection of unknown variables, and
    non-finite results.
- A test that loads `config/` from the repo (`../../config`). It is
  skipped with a message if the directory is missing, so T03 and T04 can
  land in either order. It asserts that `validate()` passes.
- A config-watch test is `#[ignore]` and needs NATS: publish a bundle,
  observe the swap, publish an invalid one, and observe that it is
  ignored.

## Acceptance

- `cargo clippy -p terra-core --all-targets -- -D warnings` is clean, and
  the tests pass.
- `docker compose --profile init run --rm config-publish` publishes the
  bundle, and `nats kv get config bundle` shows it.
- Public items have doc comments, and the crate-level docs explain the
  coin scale and the CEL rules.

## Review amendments (binding; they override anything above)

- **Strict typing:** type every key in contracts/config.md, including
  "Additions", with `deny_unknown_fields`. `Bundle::validate` accepts the
  workplace kind `office`, and a hazard radius of 0.
- **Shared JSONB-mapped types**, in `domain`, used by T09, T10 and T15:
  - `Needs {food, rest, fun}`;
  - `Traits` (a map from `Trait` to f32);
  - `Training {profession, school_poi, until}`;
  - `TravelState {from, to, to_city, mode, depart, arrive}`;
  - `Activity {kind: ActivityKind, place_id, lon, lat, until}`;
  - the enums `ActivityKind` (breakfast, work, lunch, hobby, dinner,
    shopping, sleep, nudge, school, travel) and `Mood` (happy, content,
    hungry, tired, bored, grumpy).
- **`LedgerAccount`** also has `Deposit(AccountId)`, with the text form
  `deposit:<id>`.
- **`config_watch`** also provides
  `put_city_levers(nats, city_id, levers) -> version`, used by T14.
- **`economy` stub:** besides `mod.rs`, create
  `economy/sim.rs` with
  `pub fn run(bundle, reality, scenario: &SimScenario) -> Result<SimReport, EconomyStubError>`
  returning `Err(NotAvailable)`, plus placeholder `SimScenario` and
  `SimReport` structs. `configctl simulate` calls it and prints "economy
  simulation not available" on that error. T09 replaces the module and
  keeps the signature; T09 may change the two structs' fields.

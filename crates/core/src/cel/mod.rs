//! Safe CEL formulas.
//!
//! See the crate docs for the coin scale and the evaluation rules.
//! Variable sets for every `*_expr` key are the `*_VARS` constants below.
//! [`Bundle::validate`](crate::config::Bundle::validate) compiles each
//! expression against its set.

mod compiled;
mod context;
mod fns;
mod formula;

pub use compiled::{CompiledBundle, CompiledHint, CompiledMoodRule};
pub use context::{CelTree, Ctx, Obj, ValueMap};
pub use formula::{CelError, Formula};

/// Variables for `economy.plot_value_per_m2_expr`.
///
/// The expression may read `reality` and `city`. The result is coins per
/// square metre.
pub const PLOT_VALUE_PER_M2_VARS: &[&str] = &["reality", "city"];

/// Variables for `economy.plot_value_expr`.
///
/// `plot_value_per_m2` and `kind_mult` are scalars the caller binds after
/// evaluating the per-square-metre formula and looking up `kind_mult`.
/// `plot`, `city`, and `reality` are the objects from the config contract.
/// The result is the plot value in coins.
pub const PLOT_VALUE_VARS: &[&str] = &["plot", "city", "reality", "plot_value_per_m2", "kind_mult"];

/// Variables for `needs.productivity_expr`.
///
/// Reads `avatar`. The result is a dimensionless productivity multiplier.
pub const PRODUCTIVITY_VARS: &[&str] = &["avatar"];

/// Variables for each `needs.mood_rules[].when_expr`.
///
/// Reads `avatar`. The result is a bool. The first true rule wins.
pub const MOOD_WHEN_VARS: &[&str] = &["avatar"];

/// Variables for `businesses.demand_customers_per_hour_expr`.
///
/// `share`, `hour_profile`, and `weather_factor` are scalars the caller
/// binds. `weather_factor` is not itself a formula: code multiplies the
/// category's `weather_mult` entries. The result is city-wide customers
/// per hour.
pub const DEMAND_VARS: &[&str] = &[
    "city",
    "reality",
    "category",
    "share",
    "hour_profile",
    "weather_factor",
];

/// Variables for `businesses.attractiveness_expr`.
///
/// Reads `business`. The result is a dimensionless weight.
pub const ATTRACTIVENESS_VARS: &[&str] = &["business"];

/// Variables for `businesses.quality_expr`.
///
/// Reads `business` and `plot`. The result is a quality in 0..=1.
pub const QUALITY_VARS: &[&str] = &["business", "plot"];

/// Variables for each `businesses.hints[].when_expr`.
///
/// Reads `business`. The result is a bool.
pub const HINT_WHEN_VARS: &[&str] = &["business"];

/// Variables for `housing.vacancy.npc_tenant_fill_expr`.
///
/// `market_rent` and `asked_rent` are scalars in coins. The result is a
/// fill probability in 0..=1.
pub const NPC_TENANT_FILL_VARS: &[&str] = &["market_rent", "asked_rent"];

/// Variables for `bank.mortgage.apr_expr`.
///
/// Reads `reality`. The result is an annual percentage rate as a fraction.
pub const MORTGAGE_APR_VARS: &[&str] = &["reality"];

/// Variables for `bank.deposit.apr_expr`.
///
/// Reads `reality`. The result is an annual percentage rate as a fraction.
pub const DEPOSIT_APR_VARS: &[&str] = &["reality"];

/// Variables for `hazards.damage_probability_expr`.
///
/// `radius` is the kind's radius in kilometres, bound by the caller.
/// A radius of 0 means the caller skips this formula. The result is a
/// probability.
pub const DAMAGE_PROBABILITY_VARS: &[&str] = &["hazard", "radius"];

/// Variables for `hazards.damage_amount_expr`.
///
/// Reads `hazard`. The result is a damage fraction in 0..=1.
pub const DAMAGE_AMOUNT_VARS: &[&str] = &["hazard"];

/// Variables for `hazards.insurance.premium_per_year_expr`.
///
/// `value` is the plot value in coins and `expected_rate` is the annual
/// hazard probability the caller binds. The result is coins per year.
pub const INSURANCE_PREMIUM_VARS: &[&str] = &["value", "expected_rate"];

/// Variables for `civic.council_size_expr`.
///
/// Reads `city`. The result is a member count.
pub const COUNCIL_SIZE_VARS: &[&str] = &["city"];

/// Variables for `routine.indoor_when_expr`.
///
/// Reads `weather`. The result is a bool.
pub const INDOOR_WHEN_VARS: &[&str] = &["weather"];

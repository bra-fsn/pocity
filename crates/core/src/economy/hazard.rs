//! Hazard damage, insurance, and repairs.
//!
//! [`damage_roll`] is deterministic. The draw comes from `ChaCha8Rng` seeded
//! with `blake3(event_id + plot_id)`. A hazard whose configured radius is 0
//! (drought, in the shipped bundle) deals no damage and skips the formulas.

use rand::rngs::ChaCha8Rng;
use rand::{RngExt, SeedableRng};

use crate::cel::{CompiledBundle, Ctx};
use crate::domain::{Coins, HazardKind};
use crate::reality::RealitySnapshot;

use super::error::EconomyError;
use super::inputs::PlotFacts;
use super::util::{self, DAYS_PER_YEAR, hash_parts};

/// One hazard event as the damage formulas see it.
#[derive(Debug, Clone, PartialEq)]
pub struct HazardFacts {
    /// Stable id, for example `usgs:us7000abcd`.
    pub event_id: String,
    /// Hazard family. The radius comes from config.
    pub kind: HazardKind,
    /// Severity in `0..=1`.
    pub severity: f64,
    /// Distance from the event to the plot, in kilometres.
    pub distance_km: f64,
}

impl HazardFacts {
    /// Binds the `hazard` object.
    #[must_use]
    pub fn to_cel(&self, ctx: Ctx) -> Ctx {
        ctx.obj("hazard", |hazard| {
            hazard
                .num("severity", self.severity)
                .num("distance_km", self.distance_km)
                .str("kind", self.kind.as_str())
        })
    }
}

/// Damage fraction dealt to `plot`, or `None` when the building is missed.
///
/// A radius of 0 returns `None` without evaluating the formulas. Otherwise
/// the probability and the amount come from the CEL expressions, and the
/// roll is a uniform draw in `[0, 1)` from the seeded generator. The amount
/// is returned only when the draw is strictly below the probability.
///
/// # Errors
///
/// [`EconomyError`] when a formula result is not finite.
pub fn damage_roll(
    event: &HazardFacts,
    plot: &PlotFacts,
    bundle: &CompiledBundle,
) -> Result<Option<f32>, EconomyError> {
    let radii = bundle.bundle().hazards.radius_km;
    if !radii.damages_buildings(event.kind) {
        return Ok(None);
    }
    let radius = radii.get(event.kind);
    let probability = bundle
        .damage_probability()
        .eval_f64(&event.to_cel(Ctx::new()).num("radius", radius))?;
    let probability = util::finite(probability)?.clamp(0.0, 1.0);
    let seed = hash_parts(&[event.event_id.as_bytes(), plot.plot_id.as_str().as_bytes()]);
    let mut rng = ChaCha8Rng::from_seed(seed);
    let draw: f64 = rng.random();
    if draw >= probability {
        return Ok(None);
    }
    let amount = bundle.damage_amount().eval_f64(&event.to_cel(Ctx::new()))?;
    Ok(Some(util::to_f32(util::finite(amount)?)?))
}

/// Insurance premium in coins per day.
///
/// The CEL expression returns coins per year from `value` (coins) and
/// `expected_rate` (annual hit probability). This divides that by 365.
///
/// # Errors
///
/// [`EconomyError`] when the premium is not a usable price.
pub fn insurance_premium_per_day(
    value: Coins,
    hazard_rate: f64,
    bundle: &CompiledBundle,
) -> Result<Coins, EconomyError> {
    if !hazard_rate.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    let ctx = Ctx::new()
        .num("value", value.as_coins_f64())
        .num("expected_rate", hazard_rate);
    let per_year = bundle.insurance_premium().eval_f64(&ctx)?;
    util::coins_price(util::finite(per_year)? / DAYS_PER_YEAR)
}

/// Repair bill in coins: `value * damage * repair_cost_ratio`.
///
/// `damage` is the fraction of the building destroyed, `0..=1`.
///
/// # Errors
///
/// [`EconomyError`] when the bill is not a usable price.
pub fn repair_cost(
    value: Coins,
    damage: f64,
    bundle: &CompiledBundle,
) -> Result<Coins, EconomyError> {
    if !damage.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    if damage < 0.0 {
        return Err(EconomyError::NegativePrice);
    }
    let ratio = bundle.bundle().hazards.insurance.repair_cost_ratio;
    util::scale_price(value, damage * ratio)
}

/// Annual damaging-event probability for `kind`, or 0 when the snapshot has none.
#[must_use]
pub fn hazard_rate(reality: &RealitySnapshot, kind: HazardKind) -> f64 {
    reality
        .hazard_rates
        .get(kind.as_str())
        .copied()
        .filter(|rate| rate.is_finite() && *rate >= 0.0)
        .unwrap_or(0.0)
}

//! Need decay, restore, productivity, and mood.
//!
//! Decay rates are points per awake hour. Sleep restores rest per hour and
//! does not decay the other needs (the config's decay is per awake hour).
//! Points are clamped to `0..=100`.

use crate::cel::CompiledBundle;
use crate::config::NeedsConfig;
use crate::domain::{Housing, Mood, Needs};

use super::error::EconomyError;
use super::inputs::AvatarFacts;
use super::util::clamp_need;

/// Applies one stretch of decay or sleep.
///
/// `hours` is a duration in hours. A non-finite or negative duration leaves
/// `needs` unchanged. While `asleep` is true, rest increases by the housing
/// rate and food and fun stay put. While awake, all three decay.
#[must_use]
pub fn decay(
    mut needs: Needs,
    hours: f64,
    asleep: bool,
    housing: Housing,
    cfg: &NeedsConfig,
) -> Needs {
    if !hours.is_finite() || hours < 0.0 {
        return needs;
    }
    if asleep {
        let rest = f64::from(needs.rest) + cfg.sleep.rest_per_hour.get(housing) * hours;
        needs.rest = clamp_need(rest);
        return needs;
    }
    needs.food = clamp_need(f64::from(needs.food) - cfg.decay_per_hour.food * hours);
    needs.rest = clamp_need(f64::from(needs.rest) - cfg.decay_per_hour.rest * hours);
    needs.fun = clamp_need(f64::from(needs.fun) - cfg.decay_per_hour.fun * hours);
    needs
}

/// Adds `gains` and clamps each need to `0..=100`.
///
/// Gains are points, not a rate. A negative gain is a further loss.
#[must_use]
pub fn restore(needs: Needs, gains: &crate::config::NeedPoints) -> Needs {
    Needs {
        food: clamp_need(f64::from(needs.food) + gains.food),
        rest: clamp_need(f64::from(needs.rest) + gains.rest),
        fun: clamp_need(f64::from(needs.fun) + gains.fun),
    }
}

/// Productivity multiplier from `needs.productivity_expr`.
///
/// Dimensionless. The shipped expression is about 0.4 at empty needs and 1
/// at full needs. The homeless multiplier lives in housing config and is
/// applied by the caller.
///
/// # Errors
///
/// [`EconomyError`] when the expression does not return a finite number.
pub fn productivity(avatar: &AvatarFacts, bundle: &CompiledBundle) -> Result<f64, EconomyError> {
    let value = bundle
        .productivity()
        .eval_f64(&avatar.to_cel(crate::cel::Ctx::new()))?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(EconomyError::NonFinite)
    }
}

/// First matching mood rule. The shipped bundle ends with a rule that is
/// always true.
///
/// # Errors
///
/// [`EconomyError`] when a predicate fails or no rule matches.
pub fn mood(avatar: &AvatarFacts, bundle: &CompiledBundle) -> Result<Mood, EconomyError> {
    let ctx = avatar.to_cel(crate::cel::Ctx::new());
    for rule in bundle.mood_rules() {
        if rule.when_expr.eval_bool(&ctx)? {
            return Ok(rule.mood);
        }
    }
    Err(EconomyError::Invalid(String::from("no mood rule matched")))
}

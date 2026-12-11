//! Wages.
//!
//! [`hourly_wage`] is coins per hour of work. It is the reality snapshot's
//! ISCO major-group wage, times the seniority multiplier, the wage index,
//! and productivity.

use crate::config::ProfessionsConfig;
use crate::domain::{Coins, Seniority};
use crate::reality::RealitySnapshot;

use super::error::EconomyError;
use super::util;

/// Coins per hour for one profession at the given seniority.
///
/// `wage = major_group_wage * seniority_mult * wage_index * productivity`.
///
/// # Errors
///
/// [`EconomyError::MissingReality`] when the major group is absent,
/// [`EconomyError::Invalid`] when the profession id is unknown, and
/// [`EconomyError::NegativePrice`] or [`EconomyError::NonFinite`] when the
/// product is not a usable wage.
pub fn hourly_wage(
    profession_id: &str,
    seniority: Seniority,
    reality: &RealitySnapshot,
    wage_index: f64,
    productivity: f64,
    cfg: &ProfessionsConfig,
) -> Result<Coins, EconomyError> {
    let profession = cfg
        .list
        .iter()
        .find(|row| row.id == profession_id)
        .ok_or_else(|| EconomyError::Invalid(format!("unknown profession {profession_id}")))?;
    let base = reality
        .wages_ppp_per_hour
        .get(&profession.major)
        .copied()
        .ok_or_else(|| {
            EconomyError::MissingReality(format!("wages_ppp_per_hour.{}", profession.major))
        })?;
    let mult = match seniority {
        Seniority::Junior => cfg.seniority.junior.mult,
        Seniority::Regular => cfg.seniority.regular.mult,
        Seniority::Senior => cfg.seniority.senior.mult,
    };
    if !base.is_finite()
        || !wage_index.is_finite()
        || !productivity.is_finite()
        || !mult.is_finite()
    {
        return Err(EconomyError::NonFinite);
    }
    util::coins_price(base * mult * wage_index * productivity)
}

/// Highest seniority band whose hour threshold is at most `hours`.
#[must_use]
pub fn seniority_for_hours(hours: u32, cfg: &ProfessionsConfig) -> Seniority {
    if hours >= cfg.seniority.senior.hours {
        Seniority::Senior
    } else if hours >= cfg.seniority.regular.hours {
        Seniority::Regular
    } else {
        Seniority::Junior
    }
}

/// Statutory minimum wage for one hour, in coins.
///
/// `min_wage_ppp_per_hour * wage_index`.
///
/// # Errors
///
/// [`EconomyError`] when the product is not a usable wage.
pub fn min_wage(reality: &RealitySnapshot, wage_index: f64) -> Result<Coins, EconomyError> {
    if !reality.min_wage_ppp_per_hour.is_finite() || !wage_index.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    util::coins_price(reality.min_wage_ppp_per_hour * wage_index)
}

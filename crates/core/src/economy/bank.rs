//! Mortgages and deposit interest.
//!
//! The mortgage payment is a daily annuity over `term_days`. Deposit
//! interest is coins per hour, compounded from the annual rate:
//! `amount * ((1 + apr) ^ (1/8760) - 1)`.

use crate::cel::{CompiledBundle, Ctx};
use crate::domain::Coins;
use crate::reality::RealitySnapshot;

use super::error::EconomyError;
use super::inputs::with_reality;
use super::util::{self, DAYS_PER_YEAR, HOURS_PER_YEAR};

/// What the NPC bank will lend against a plot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MortgageOffer {
    /// `value * ltv`, in centi-coins.
    pub max_principal: Coins,
    /// Annual rate as a fraction, from `bank.mortgage.apr_expr`.
    pub apr: f64,
    /// Annuity payment in coins per day over `term_days`.
    pub payment_per_day: Coins,
}

/// Loan offer for a plot worth `value`.
///
/// # Errors
///
/// [`EconomyError`] when the APR or the payment is not usable.
pub fn mortgage_offer(
    value: Coins,
    reality: &RealitySnapshot,
    bundle: &CompiledBundle,
) -> Result<MortgageOffer, EconomyError> {
    let rules = &bundle.bundle().bank.mortgage;
    let apr = bundle
        .mortgage_apr()
        .eval_f64(&with_reality(Ctx::new(), reality))?;
    if !apr.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    let max_principal = util::scale_price(value, rules.ltv)?;
    let payment = annuity_per_day(max_principal.as_coins_f64(), apr, rules.term_days)?;
    Ok(MortgageOffer {
        max_principal,
        apr,
        payment_per_day: util::coins_price(payment)?,
    })
}

/// Interest credited to a deposit over one hour.
///
/// A zero or negative APR pays nothing. The result is zero when the hourly
/// amount rounds to less than half a centi-coin.
///
/// # Errors
///
/// [`EconomyError`] when `apr` is not finite or the amount overflows.
pub fn deposit_interest_per_hour(amount: Coins, apr: f64) -> Result<Coins, EconomyError> {
    if !apr.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    if apr <= 0.0 || amount.centi() <= 0 {
        return Ok(Coins::ZERO);
    }
    let factor = (1.0 + apr).powf(1.0 / f64::from(HOURS_PER_YEAR)) - 1.0;
    if !factor.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    let interest = util::scale(amount, factor)?;
    if interest.centi() < 0 {
        return Err(EconomyError::NegativePrice);
    }
    Ok(interest)
}

fn annuity_per_day(principal: f64, apr: f64, term_days: u32) -> Result<f64, EconomyError> {
    if !principal.is_finite() || !apr.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    if term_days == 0 || principal <= 0.0 {
        return Ok(0.0);
    }
    let days = f64::from(term_days);
    let daily = apr / DAYS_PER_YEAR;
    if daily.abs() < 1e-15 {
        return Ok(principal / days);
    }
    let growth = (1.0 + daily).powf(days);
    if !growth.is_finite() || (growth - 1.0).abs() < 1e-15 {
        return Ok(principal / days);
    }
    let payment = principal * daily * growth / (growth - 1.0);
    if payment.is_finite() && payment >= 0.0 {
        Ok(payment)
    } else {
        Err(EconomyError::NonFinite)
    }
}

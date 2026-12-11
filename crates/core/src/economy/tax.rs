//! Taxes.
//!
//! Property tax is coins per hour: `value * rate_per_year / 8760`.
//! Sales tax is coins on one amount of revenue: `revenue * rate`.
//! A full year of hourly property tax equals `value * rate_per_year`
//! because `24 * 365 = 8760`.

use crate::domain::Coins;

use super::error::EconomyError;
use super::util::{self, HOURS_PER_YEAR};

/// Property tax for one hour.
///
/// # Errors
///
/// [`EconomyError`] when the rate is not finite or the tax is negative.
pub fn property_tax_per_hour(value: Coins, rate_per_year: f64) -> Result<Coins, EconomyError> {
    if !rate_per_year.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    if rate_per_year < 0.0 {
        return Err(EconomyError::NegativePrice);
    }
    util::scale_price(value, rate_per_year / f64::from(HOURS_PER_YEAR))
}

/// Sales tax on `revenue`.
///
/// # Errors
///
/// [`EconomyError`] when the rate is not finite or the tax is negative.
pub fn sales_tax(revenue: Coins, rate: f64) -> Result<Coins, EconomyError> {
    if !rate.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    if rate < 0.0 {
        return Err(EconomyError::NegativePrice);
    }
    util::scale_price(revenue, rate)
}

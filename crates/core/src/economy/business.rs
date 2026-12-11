//! Business capacity, quality, one hour of trading, and hints.
//!
//! [`hour_result`] amounts are coins for a single hour. Upkeep passed in is
//! that hour's upkeep, not the year's.

use serde_json::{Map, Value};

use crate::cel::CompiledBundle;
use crate::config::BusinessesConfig;
use crate::domain::{Coins, OpeningHours, PriceLevel};

use super::error::EconomyError;
use super::inputs::{BusinessFacts, PlotFacts};
use super::util::{self, scale_price};

/// One hour of a business, in centi-coins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BusinessHour {
    /// Takings this hour.
    pub revenue: Coins,
    /// Stock cost, a fraction of revenue.
    pub stock_cost: Coins,
    /// Wages paid to staff this hour.
    pub staff_cost: Coins,
    /// Building upkeep charged this hour.
    pub upkeep: Coins,
    /// Sales tax on revenue this hour.
    pub sales_tax: Coins,
    /// Revenue minus stock, staff, upkeep, and sales tax. May be negative.
    pub profit: Coins,
}

/// JSON object returned with a hint key.
pub type HintParams = Map<String, Value>;

/// Customer slots per hour: `area_m2 * capacity_per_m2_per_hour`.
///
/// # Errors
///
/// [`EconomyError`] when the category is unknown or the area is not finite.
pub fn capacity(
    area_m2: f64,
    category_id: &str,
    cfg: &BusinessesConfig,
) -> Result<f64, EconomyError> {
    let category = cfg
        .categories
        .get(category_id)
        .ok_or_else(|| EconomyError::Invalid(format!("unknown category {category_id}")))?;
    let slots = area_m2 * category.capacity_per_m2_per_hour;
    if !slots.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    if slots < 0.0 {
        return Err(EconomyError::Invalid(String::from(
            "capacity must be non-negative",
        )));
    }
    Ok(slots)
}

/// Quality in `0..=1` from `businesses.quality_expr`.
///
/// # Errors
///
/// [`EconomyError`] when the expression is not finite.
pub fn quality(
    facts: &BusinessFacts,
    plot: &PlotFacts,
    bundle: &CompiledBundle,
) -> Result<f64, EconomyError> {
    let ctx = facts.to_cel(plot.to_cel(crate::cel::Ctx::new()));
    let value = bundle.quality().eval_f64(&ctx)?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(EconomyError::NonFinite)
    }
}

/// Coins in and out for one open hour.
///
/// `customers` is a count, `ticket` is the standard-price coins per customer,
/// and `price_mult` scales the ticket. `staff_wage` is coins per staff
/// member for this hour. `upkeep` is coins of upkeep for this hour.
/// `sales_tax_rate` is a fraction of revenue.
///
/// # Errors
///
/// [`EconomyError`] when an input is not finite or a price component is negative.
#[allow(clippy::too_many_arguments)]
pub fn hour_result(
    customers: f64,
    ticket: Coins,
    price_mult: f64,
    stock_ratio: f64,
    staff: f64,
    staff_wage: Coins,
    upkeep: Coins,
    sales_tax_rate: f64,
) -> Result<BusinessHour, EconomyError> {
    if !customers.is_finite() || customers < 0.0 || !staff.is_finite() || staff < 0.0 {
        return Err(EconomyError::Invalid(String::from(
            "customers and staff must be non-negative",
        )));
    }
    if !stock_ratio.is_finite()
        || stock_ratio < 0.0
        || !sales_tax_rate.is_finite()
        || sales_tax_rate < 0.0
    {
        return Err(EconomyError::Invalid(String::from(
            "stock ratio and sales tax must be non-negative",
        )));
    }
    let revenue = scale_price(scale_price(ticket, customers)?, price_mult)?;
    let stock_cost = scale_price(revenue, stock_ratio)?;
    let staff_cost = scale_price(staff_wage, staff)?;
    let sales_tax = scale_price(revenue, sales_tax_rate)?;
    if upkeep.centi() < 0 {
        return Err(EconomyError::NegativePrice);
    }
    let profit = revenue
        .checked_sub(stock_cost)
        .and_then(|left| left.checked_sub(staff_cost))
        .and_then(|left| left.checked_sub(upkeep))
        .and_then(|left| left.checked_sub(sales_tax))
        .map_err(util::map_money)?;
    Ok(BusinessHour {
        revenue,
        stock_cost,
        staff_cost,
        upkeep,
        sales_tax,
        profit,
    })
}

/// `true` when `local_hour` falls inside the named opening window.
///
/// Windows are half-open `[start, end)`. A window with `end <= start`
/// crosses midnight (`late` is 16 until 02).
#[must_use]
pub fn is_open(hours: OpeningHours, local_hour: u8, cfg: &BusinessesConfig) -> bool {
    let window = match hours {
        OpeningHours::Day => cfg.hours.day,
        OpeningHours::Evening => cfg.hours.evening,
        OpeningHours::Late => cfg.hours.late,
    };
    hour_in_window(local_hour, window.start(), window.end())
}

/// First matching business hint, with params drawn from the recent hours.
///
/// Params include `staff`, `capacity`, and `recent_profit_centi`. `recent`
/// does not change which hint matches; the predicates only see `business`.
///
/// # Errors
///
/// [`EconomyError`] when a predicate fails.
pub fn hint(
    facts: &BusinessFacts,
    recent: &[BusinessHour],
    bundle: &CompiledBundle,
) -> Result<Option<(String, HintParams)>, EconomyError> {
    let ctx = facts.to_cel(crate::cel::Ctx::new());
    for rule in bundle.hints() {
        if rule.when_expr.eval_bool(&ctx)? {
            let mut params = HintParams::new();
            params.insert(String::from("staff"), Value::from(facts.staff));
            params.insert(String::from("capacity"), Value::from(facts.capacity));
            let profit = recent
                .iter()
                .fold(0_i64, |sum, hour| sum.saturating_add(hour.profit.centi()));
            params.insert(String::from("recent_profit_centi"), Value::from(profit));
            return Ok(Some((rule.key.clone(), params)));
        }
    }
    Ok(None)
}

/// Multiplier for a price level.
#[must_use]
pub fn price_multiplier(level: PriceLevel, cfg: &BusinessesConfig) -> f64 {
    match level {
        PriceLevel::Budget => cfg.price_levels.budget,
        PriceLevel::Standard => cfg.price_levels.standard,
        PriceLevel::Premium => cfg.price_levels.premium,
    }
}

fn hour_in_window(hour: u8, start: u8, end: u8) -> bool {
    if start == end {
        return false;
    }
    if start < end {
        hour >= start && hour < end
    } else {
        hour >= start || hour < end
    }
}

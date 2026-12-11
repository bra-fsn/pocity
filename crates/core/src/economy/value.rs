//! Plot value, rent, and the NPC and player-to-player price bands.
//!
//! CEL coin results are converted with [`Coins::from_coins_f64`](crate::domain::Coins::from_coins_f64).
//! A non-finite or negative price is an error. `rent_per_day` is coins per
//! local day. `transfer_tax` is coins on one sale.

use chrono::{DateTime, TimeDelta, Utc};

use crate::cel::CompiledBundle;
use crate::config::HousingConfig;
use crate::domain::{Coins, PlotKind};
use crate::reality::RealitySnapshot;

use super::error::EconomyError;
use super::inputs::{CityFacts, PlotFacts, with_reality};
use super::util::{self, DAYS_PER_YEAR};

/// NPC buy price and the price the NPC market pays on a sale back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote {
    /// Coins a player pays to buy the plot from an NPC.
    pub buy: Coins,
    /// Coins an NPC pays to buy the plot back.
    pub sell_back: Coins,
}

/// Market value of one plot, in centi-coins.
///
/// Evaluates `plot_value_per_m2_expr` and then `plot_value_expr`. The second
/// formula sees `plot_value_per_m2` (coins per square metre) and `kind_mult`.
///
/// # Errors
///
/// [`EconomyError::NonFinite`], [`EconomyError::NegativePrice`], or a CEL error.
pub fn plot_value(
    plot: &PlotFacts,
    city: &CityFacts,
    reality: &RealitySnapshot,
    bundle: &CompiledBundle,
) -> Result<Coins, EconomyError> {
    let per_m2 = value_per_m2(city, reality, bundle)?;
    let kind = bundle.bundle().economy.kind_mult.get(plot.kind);
    let ctx = plot
        .to_cel(city.to_cel(with_reality(crate::cel::Ctx::new(), reality)))
        .num("plot_value_per_m2", per_m2)
        .num("kind_mult", kind);
    let coins = bundle.plot_value().eval_f64(&ctx)?;
    util::coins_price(coins)
}

fn value_per_m2(
    city: &CityFacts,
    reality: &RealitySnapshot,
    bundle: &CompiledBundle,
) -> Result<f64, EconomyError> {
    let ctx = city.to_cel(with_reality(crate::cel::Ctx::new(), reality));
    let per_m2 = bundle.plot_value_per_m2().eval_f64(&ctx)?;
    if !per_m2.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    if per_m2 < 0.0 {
        return Err(EconomyError::NegativePrice);
    }
    Ok(per_m2)
}

/// Rent for the whole building, in coins per local day.
///
/// `value * rent_yield_per_year / 365`.
///
/// # Errors
///
/// [`EconomyError`] when the yield or the value is not a usable price.
pub fn rent_per_day(value: Coins, bundle: &CompiledBundle) -> Result<Coins, EconomyError> {
    let yield_per_year = bundle.bundle().economy.rent_yield_per_year;
    util::scale_price(value, yield_per_year / DAYS_PER_YEAR)
}

/// Flats in a residential or mixed building.
///
/// `max(1, floor(area_m2 * max(1, levels) * 0.8 / housing.unit_area_m2))`.
/// Other kinds have no rental units and return 0.
///
/// # Errors
///
/// [`EconomyError::NonFinite`] when the area or the unit size is not finite.
pub fn units_in_building(plot: &PlotFacts, cfg: &HousingConfig) -> Result<u32, EconomyError> {
    if !matches!(plot.kind, PlotKind::Residential | PlotKind::Mixed) {
        return Ok(0);
    }
    if !plot.area_m2.is_finite() || !plot.levels.is_finite() || !cfg.unit_area_m2.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    if cfg.unit_area_m2 <= 0.0 {
        return Err(EconomyError::Invalid(String::from(
            "unit area must be positive",
        )));
    }
    let levels = plot.levels.max(1.0);
    let raw = plot.area_m2 * levels * 0.8 / cfg.unit_area_m2;
    Ok(util::floor_to_u32(raw)?.max(1))
}

/// One unit's rent per local day.
///
/// `building_rent * unit_area_m2 / (area_m2 * max(1, levels))`.
///
/// # Errors
///
/// [`EconomyError`] when the area is not positive or the result is not a price.
pub fn unit_rent_per_day(
    building_rent: Coins,
    plot: &PlotFacts,
    cfg: &HousingConfig,
) -> Result<Coins, EconomyError> {
    if !plot.area_m2.is_finite() || !plot.levels.is_finite() || !cfg.unit_area_m2.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    let denom = plot.area_m2 * plot.levels.max(1.0);
    if denom <= 0.0 || cfg.unit_area_m2 < 0.0 {
        return Err(EconomyError::Invalid(String::from(
            "plot area must be positive",
        )));
    }
    util::scale_price(building_rent, cfg.unit_area_m2 / denom)
}

/// NPC buy and sell-back prices.
///
/// Sell-back uses `quick_resale_buy_back_at` when `acquired_at` is within
/// `quick_resale_days` of `now`, and `buy_back_at` otherwise. Both prices
/// are fractions of `value`.
///
/// # Errors
///
/// [`EconomyError`] when a spread is not a usable price.
pub fn quote(
    value: Coins,
    acquired_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    bundle: &CompiledBundle,
) -> Result<Quote, EconomyError> {
    let market = &bundle.bundle().economy.npc_market;
    let buy = util::scale_price(value, market.sell_at)?;
    let quick = acquired_at.is_some_and(|acquired| {
        let age = now.signed_duration_since(acquired);
        age < TimeDelta::try_days(i64::from(market.quick_resale_days)).unwrap_or(TimeDelta::MAX)
    });
    let back_at = if quick {
        market.quick_resale_buy_back_at
    } else {
        market.buy_back_at
    };
    let sell_back = util::scale_price(value, back_at)?;
    Ok(Quote { buy, sell_back })
}

/// Inclusive player-to-player ask band, in coins: `value * (1 ± p2p_band)`.
///
/// # Errors
///
/// [`EconomyError`] when the band does not produce a non-negative price.
pub fn p2p_band(value: Coins, bundle: &CompiledBundle) -> Result<(Coins, Coins), EconomyError> {
    let band = bundle.bundle().economy.p2p_band;
    let low = util::scale_price(value, 1.0 - band)?;
    let high = util::scale_price(value, 1.0 + band)?;
    Ok((low, high))
}

/// Transfer tax on a player-to-player sale, in coins.
///
/// `price * transfer_tax`. The city treasury receives it.
///
/// # Errors
///
/// [`EconomyError`] when the rate does not produce a non-negative tax.
pub fn transfer_tax(price: Coins, bundle: &CompiledBundle) -> Result<Coins, EconomyError> {
    util::scale_price(price, bundle.bundle().economy.transfer_tax)
}

//! Pricing edge.
//!
//! `terra_core::economy` does not export quote, mortgage, or vacancy yet.
//! These functions call the compiled formulas the plot view already uses,
//! so a market quote and a world quote stay on the same numbers.

use chrono::{DateTime, NaiveDate, Utc};
use terra_core::cel::{CompiledBundle, Ctx};
use terra_core::domain::Coins;
use terra_core::reality::RealitySnapshot;

use super::model::{CitySnap, MortgageOffer, PlotSnap, Quote};
use super::rules::{self, Rates};
use crate::error::ApiError;
use crate::pricing::{self, CityInput, PlotInput};

/// Market value from `plot_value_expr`.
///
/// # Errors
///
/// [`ApiError::Internal`] when the formula fails.
pub(crate) fn value(
    bundle: &CompiledBundle,
    plot: &PlotSnap,
    city: &CitySnap,
    reality: &RealitySnapshot,
    now: DateTime<Utc>,
) -> Result<Coins, ApiError> {
    let quoted = price(bundle, plot, city, reality, None, now, plot.npc)?;
    Ok(Coins::from_centi(quoted.value))
}

/// Buy price, sell-back, and whole-building rent.
///
/// # Errors
///
/// [`ApiError::Internal`] when the formula fails.
pub(crate) fn quote(
    bundle: &CompiledBundle,
    plot: &PlotSnap,
    city: &CitySnap,
    reality: &RealitySnapshot,
    acquired_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Result<Quote, ApiError> {
    let quoted = price(bundle, plot, city, reality, acquired_at, now, plot.npc)?;
    Ok(Quote {
        buy: Coins::from_centi(quoted.buy),
        sell_back: Coins::from_centi(quoted.sell_back),
        rent_per_day: Coins::from_centi(quoted.rent_per_day),
    })
}

/// Loan terms. APR is `bank.mortgage.apr_expr`.
///
/// # Errors
///
/// [`ApiError::Internal`] when the expression or the annuity fails.
pub(crate) fn mortgage_offer(
    bundle: &CompiledBundle,
    value: Coins,
    reality: &RealitySnapshot,
    rates: &Rates,
) -> Result<MortgageOffer, ApiError> {
    let apr = annual_rate(bundle.mortgage_apr(), reality)?;
    let principal = rules::mortgage_principal(value, rates.ltv).map_err(ApiError::internal)?;
    let payment =
        rules::annuity_per_day(principal, apr, rates.term_days).map_err(ApiError::internal)?;
    Ok(MortgageOffer {
        max_principal: principal,
        apr,
        payment_per_day: payment,
    })
}

/// Uninsured repair cost.
///
/// # Errors
///
/// [`ApiError::Internal`] when the cost overflows.
pub(crate) fn repair_cost(value: Coins, damage: f64, rates: &Rates) -> Result<Coins, ApiError> {
    rules::repair_cost(value, damage, rates.repair_cost_ratio).map_err(ApiError::internal)
}

/// NPC flats offered on `date`, using the same seed as the plot view.
pub(crate) fn vacant_units(
    bundle: &CompiledBundle,
    plot: &PlotSnap,
    city: &CitySnap,
    reality: &RealitySnapshot,
    date: NaiveDate,
    now: DateTime<Utc>,
) -> Result<u32, ApiError> {
    let quoted = price_on(bundle, plot, city, reality, None, now, true, date)?;
    Ok(quoted.vacant_units)
}

/// Deposit APR from `bank.deposit.apr_expr`.
///
/// # Errors
///
/// [`ApiError::Internal`] when the expression fails.
pub(crate) fn deposit_apr(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
) -> Result<f64, ApiError> {
    annual_rate(bundle.deposit_apr(), reality)
}

fn price(
    bundle: &CompiledBundle,
    plot: &PlotSnap,
    city: &CitySnap,
    reality: &RealitySnapshot,
    acquired_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    npc: bool,
) -> Result<pricing::PlotQuote, ApiError> {
    let date = rules::local_date(now, &city.tz);
    price_on(bundle, plot, city, reality, acquired_at, now, npc, date)
}

#[allow(clippy::too_many_arguments)] // mirrors the SQL column list
fn price_on(
    bundle: &CompiledBundle,
    plot: &PlotSnap,
    city: &CitySnap,
    reality: &RealitySnapshot,
    acquired_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    npc: bool,
    today: NaiveDate,
) -> Result<pricing::PlotQuote, ApiError> {
    pricing::quote_plot(
        bundle,
        &plot_input(plot, acquired_at, npc),
        &city_input(city),
        reality,
        now,
        today,
    )
}

fn annual_rate(
    formula: &terra_core::cel::Formula,
    reality: &RealitySnapshot,
) -> Result<f64, ApiError> {
    let ctx = Ctx::new().obj_map("reality", reality.cel_map());
    let rate = formula.eval_f64(&ctx).map_err(ApiError::internal)?;
    if rate.is_finite() {
        Ok(rate)
    } else {
        Err(ApiError::internal("rate is not finite"))
    }
}

fn plot_input(plot: &PlotSnap, acquired_at: Option<DateTime<Utc>>, npc: bool) -> PlotInput {
    PlotInput {
        plot_id: plot.plot_id.clone(),
        kind: plot.kind,
        area_m2: plot.area_m2,
        height_m: plot.height_m,
        levels: f64::from(plot.levels.max(1)),
        condition: plot.condition,
        damage: plot.damage,
        floors_added: f64::from(plot.floors_added),
        quality_level: f64::from(plot.quality_level),
        slope_deg: plot.slope_deg,
        distance_to_center_km: plot.distance_to_center_km,
        acquired_at,
        npc,
    }
}

fn city_input(city: &CitySnap) -> CityInput {
    CityInput {
        population: city.population,
        members: f64_from_i64(city.members),
        price_index: city.price_index,
        wage_index: city.wage_index,
        vacancy_rate: city.vacancy_rate,
        property_tax_rate: city.property_tax_rate,
        sales_tax_rate: city.sales_tax_rate,
    }
}

fn f64_from_i64(value: i64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    {
        value as f64
    }
}

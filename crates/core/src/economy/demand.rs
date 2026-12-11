//! City-wide demand and how it is split across competitors.
//!
//! Demand is customers per hour for the whole city. [`allocate`] returns
//! customers per competitor for that same hour.

use crate::cel::{CompiledBundle, Ctx};
use crate::config::{BusinessesConfig, Category, WeatherMult};
use crate::reality::RealitySnapshot;

use super::error::EconomyError;
use super::inputs::{BusinessFacts, CityFacts, HourFacts, WeatherSample, with_reality};
use super::util::finite;

/// One business or NPC stand-in competing for an hour of demand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Competitor {
    /// Customer slots this hour.
    pub capacity: f64,
    /// Weight from [`attractiveness`].
    pub attractiveness: f64,
    /// `true` when this row is NPC filler.
    pub is_npc: bool,
}

/// City-wide customers this hour for one category.
///
/// `share` is the sum of `coicop_share * share_of_coicop` for the category.
/// `weather_factor` is the product of the category's weather multipliers
/// for the conditions that apply. When `features.flags.weather_demand` is
/// false the factor is 1.
///
/// # Errors
///
/// [`EconomyError`] when the category is unknown or the expression is not a
/// finite non-negative count.
pub fn category_demand(
    category_id: &str,
    city: &CityFacts,
    reality: &RealitySnapshot,
    hour: &HourFacts,
    weather: &WeatherSample,
    bundle: &CompiledBundle,
) -> Result<f64, EconomyError> {
    let category = category_row(bundle, category_id)?;
    let share = category_share(bundle, category_id, reality)?;
    let profile = hour_profile(category, hour.local)?;
    let factor = weather_factor(
        &category.weather_mult,
        weather,
        bundle.bundle().features.flags.weather_demand,
    );
    let ctx = bind_category(
        city.to_cel(with_reality(Ctx::new(), reality)),
        category_id,
        category,
    )
    .num("share", share)
    .num("hour_profile", profile)
    .num("weather_factor", factor);
    let customers = finite(bundle.demand().eval_f64(&ctx)?)?;
    if customers < 0.0 {
        return Err(EconomyError::Invalid(String::from(
            "demand customers must be non-negative",
        )));
    }
    Ok(customers)
}

/// Product of the weather multipliers whose conditions are active.
///
/// Rain is type 1 and precipitation above 0.5 mm/h. Snow is type 2 and
/// precipitation above 0.2 mm/h. Hot is above 26 °C. Cold is below 0 °C.
/// A missing multiplier is 1. `enabled` false forces 1.
#[must_use]
pub fn weather_factor(mult: &WeatherMult, weather: &WeatherSample, enabled: bool) -> f64 {
    if !enabled {
        return 1.0;
    }
    let mut factor = 1.0;
    if weather.precip_type == 1 && weather.precip_mm_h > 0.5 {
        factor *= mult.rain;
    }
    if weather.precip_type == 2 && weather.precip_mm_h > 0.2 {
        factor *= mult.snow;
    }
    if weather.temp_c > 26.0 {
        factor *= mult.hot;
    }
    if weather.temp_c < 0.0 {
        factor *= mult.cold;
    }
    if factor.is_finite() && factor > 0.0 {
        factor
    } else {
        1.0
    }
}

/// Attractiveness weight of one business. Dimensionless.
///
/// # Errors
///
/// [`EconomyError`] when the expression is not finite.
pub fn attractiveness(facts: &BusinessFacts, bundle: &CompiledBundle) -> Result<f64, EconomyError> {
    let weight = bundle
        .attractiveness()
        .eval_f64(&facts.to_cel(Ctx::new()))?;
    finite(weight)
}

/// Splits `demand` across competitors.
///
/// The first pass is proportional to attractiveness and capped by capacity.
/// Overflow is redistributed once, proportional to spare capacity, so a
/// competitor is never given more than its capacity. When total capacity
/// covers `demand`, the returned amounts sum to `demand`.
///
/// `cfg` is the business bundle the caller already used to score
/// attractiveness. The split itself reads the weights on [`Competitor`].
#[must_use]
pub fn allocate(demand: f64, competitors: &[Competitor], _cfg: &BusinessesConfig) -> Vec<f64> {
    let mut alloc = vec![0.0; competitors.len()];
    if competitors.is_empty() || !demand.is_finite() || demand <= 0.0 {
        return alloc;
    }
    let mut weights = Vec::with_capacity(competitors.len());
    let mut weight_sum = 0.0;
    for competitor in competitors {
        let weight = if competitor.attractiveness.is_finite()
            && competitor.attractiveness > 0.0
            && competitor.capacity.is_finite()
            && competitor.capacity > 0.0
        {
            competitor.attractiveness
        } else {
            0.0
        };
        weight_sum += weight;
        weights.push(weight);
    }
    if weight_sum <= 0.0 {
        return alloc;
    }
    for (index, competitor) in competitors.iter().enumerate() {
        let raw = demand * weights[index] / weight_sum;
        let cap = competitor.capacity.max(0.0);
        alloc[index] = raw.min(cap);
    }
    let taken: f64 = alloc.iter().sum();
    let overflow = demand - taken;
    if overflow <= 1e-12 {
        return alloc;
    }
    let spare: Vec<f64> = alloc
        .iter()
        .zip(competitors)
        .map(|(taken_i, competitor)| (competitor.capacity.max(0.0) - taken_i).max(0.0))
        .collect();
    let spare_sum: f64 = spare.iter().sum();
    if spare_sum <= 0.0 {
        return alloc;
    }
    let fill = overflow.min(spare_sum);
    for (index, spare_i) in spare.iter().enumerate() {
        alloc[index] += fill * spare_i / spare_sum;
    }
    alloc
}

/// NPC customer slots that remain after player capacity, plus slack.
///
/// `max(0, demand * (1 + npc_filler.slack) - player_capacity)` customers
/// per hour.
#[must_use]
pub fn npc_capacity(demand: f64, player_capacity: f64, cfg: &BusinessesConfig) -> f64 {
    if !demand.is_finite() || !player_capacity.is_finite() {
        return 0.0;
    }
    (demand * (1.0 + cfg.npc_filler.slack) - player_capacity).max(0.0)
}

fn category_row<'a>(
    bundle: &'a CompiledBundle,
    category_id: &str,
) -> Result<&'a Category, EconomyError> {
    bundle
        .bundle()
        .businesses
        .categories
        .get(category_id)
        .ok_or_else(|| EconomyError::Invalid(format!("unknown category {category_id}")))
}

fn category_share(
    bundle: &CompiledBundle,
    category_id: &str,
    reality: &RealitySnapshot,
) -> Result<f64, EconomyError> {
    let shares = bundle
        .bundle()
        .businesses
        .share_of_coicop
        .get(category_id)
        .ok_or_else(|| EconomyError::Invalid(format!("unknown category share {category_id}")))?;
    let mut total = 0.0;
    for (code, fraction) in shares {
        let coicop = reality.coicop_shares.get(code).copied().unwrap_or(0.0);
        total += coicop * fraction;
    }
    if total.is_finite() && total >= 0.0 {
        Ok(total)
    } else {
        Err(EconomyError::NonFinite)
    }
}

fn hour_profile(category: &Category, local_hour: u8) -> Result<f64, EconomyError> {
    let index = usize::from(local_hour);
    category
        .hour_profile
        .get(index)
        .copied()
        .ok_or_else(|| EconomyError::Invalid(String::from("local hour must be 0 through 23")))
}

fn bind_category(ctx: Ctx, category_id: &str, category: &Category) -> Ctx {
    ctx.obj("category", |row| {
        row.str("id", category_id)
            .str("coicop", &category.coicop)
            .num("base_ticket", category.base_ticket)
            .num("stock_ratio", category.stock_ratio)
            .num(
                "capacity_per_m2_per_hour",
                category.capacity_per_m2_per_hour,
            )
            .obj("need", |need| {
                need.num("food", category.need.food)
                    .num("rest", category.need.rest)
                    .num("fun", category.need.fun)
            })
    })
}

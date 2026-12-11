//! Plot prices and wages.
//!
//! `terra-core` evaluates the config formulas. The NPC vacancy roll and the
//! hourly wage below stand in for `terra_core::economy` until T09 lands.
//! The same inputs are passed to the compiled formulas the economy crate
//! will call, so a civic building still prices at zero.

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use chrono_tz::Tz;
use terra_core::cel::{CompiledBundle, Ctx, Obj};
use terra_core::domain::{Coins, Housing, Mood, NpcOwner, PlotId, PlotKind, Seniority};
use terra_core::ids::plot_seed;
use terra_core::reality::RealitySnapshot;

use crate::error::ApiError;
use terra_db::cities::CityState as CityStateRow;

/// Numbers the plot view needs from the NPC (or owned) valuation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlotQuote {
    /// Market value in centi-coins.
    pub value: i64,
    /// Price to buy from an NPC.
    pub buy: i64,
    /// Price the NPC pays to buy the plot back.
    pub sell_back: i64,
    /// Building rent per day.
    pub rent_per_day: i64,
    /// Condition in 0..=1.
    pub condition: f64,
    /// How many NPC units are vacant today.
    pub vacant_units: u32,
}

/// Facts the value formula reads off a building.
pub(crate) struct PlotInput {
    /// Plot id, for the seed.
    pub plot_id: PlotId,
    /// Kind wire value.
    pub kind: PlotKind,
    /// Footprint area.
    pub area_m2: f64,
    /// Height in metres.
    pub height_m: f64,
    /// Levels, at least 1 in the formula via `max`.
    pub levels: f64,
    /// Condition before the NPC default replaces it.
    pub condition: f64,
    /// Damage.
    pub damage: f64,
    /// Extra floors.
    pub floors_added: f64,
    /// Looks level.
    pub quality_level: f64,
    /// Slope.
    pub slope_deg: f64,
    /// Distance from the city centre.
    pub distance_to_center_km: f64,
    /// When the player bought it, for the quick-resale window.
    pub acquired_at: Option<DateTime<Utc>>,
    /// True when there is no holdings row and the plot is not civic.
    pub npc: bool,
}

/// City numbers bound into the value formula.
pub(crate) struct CityInput {
    /// Population used for `size_factor`, after the area fallback.
    pub population: f64,
    /// Members.
    pub members: f64,
    /// Price index.
    pub price_index: f64,
    /// Wage index.
    pub wage_index: f64,
    /// Vacancy rate.
    pub vacancy_rate: f64,
    /// Property tax.
    pub property_tax_rate: f64,
    /// Sales tax.
    pub sales_tax_rate: f64,
}

impl CityInput {
    /// Defaults from config, used before a `city_state` row exists.
    #[must_use]
    pub(crate) fn from_bundle(bundle: &CompiledBundle, population: f64) -> Self {
        let economy = &bundle.bundle().economy;
        let housing = &bundle.bundle().housing;
        Self {
            population,
            members: 0.0,
            price_index: 1.0,
            wage_index: 1.0,
            vacancy_rate: housing.vacancy.base_rate,
            property_tax_rate: economy.default_taxes.property_rate_per_year,
            sales_tax_rate: economy.default_taxes.sales_rate,
        }
    }

    /// Overlays a stored city row. Population stays the registry figure.
    #[must_use]
    pub(crate) fn overlay(mut self, state: &CityStateRow) -> Self {
        self.members = f64::from(state.members);
        self.price_index = state.price_index;
        self.wage_index = state.wage_index;
        self.vacancy_rate = state.vacancy_rate;
        self.property_tax_rate = state.property_tax_rate;
        self.sales_tax_rate = state.sales_tax_rate;
        self
    }
}

/// Population for `size_factor`. A missing OSM population uses area.
#[must_use]
pub(crate) fn population_for_size(population: Option<i32>, area_km2: f64) -> f64 {
    if let Some(population) = population.filter(|value| *value > 0) {
        return f64::from(population);
    }
    (area_km2 * 1000.0).clamp(0.0, 2_000_000.0)
}

/// `ln(1 + population / 10000)`, as the config contract defines it.
#[must_use]
pub(crate) fn size_factor(population: f64) -> f64 {
    (1.0 + population / 10_000.0).ln()
}

/// Values a plot with the compiled economy formulas.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when a formula is not finite.
pub(crate) fn quote_plot(
    compiled: &CompiledBundle,
    plot: &PlotInput,
    city: &CityInput,
    reality: &RealitySnapshot,
    now: DateTime<Utc>,
    today: NaiveDate,
) -> Result<PlotQuote, ApiError> {
    let npc_condition = npc_condition(&plot.plot_id);
    let condition = if plot.npc {
        npc_condition
    } else {
        plot.condition
    };
    let per_m2 = per_square_metre(compiled, city, reality)?;
    let kind_mult = compiled.bundle().economy.kind_mult.get(plot.kind);
    let ctx = Ctx::new()
        .obj_map("reality", reality.cel_map())
        .obj("city", |obj| city_obj(obj, city))
        .obj("plot", |obj| {
            obj.num("area_m2", plot.area_m2)
                .num("height_m", plot.height_m)
                .num("levels", plot.levels)
                .str("kind", plot.kind.as_str())
                .num("condition", condition)
                .num("damage", plot.damage)
                .num("floors_added", plot.floors_added)
                .num("quality_level", plot.quality_level)
                .num("slope_deg", plot.slope_deg)
                .num("distance_to_center_km", plot.distance_to_center_km)
        })
        .num("plot_value_per_m2", per_m2)
        .num("kind_mult", kind_mult);
    let value_coins = compiled
        .plot_value()
        .eval_f64(&ctx)
        .map_err(ApiError::internal)?;
    let value = coins_from(value_coins)?;
    let economy = &compiled.bundle().economy;
    let shares = &economy.npc_owner_shares;
    let _ = npc_owner(&plot.plot_id, shares.resident, shares.company);
    let market = &economy.npc_market;
    let quick = plot.acquired_at.is_some_and(|acquired| {
        let window = chrono::Duration::days(i64::from(market.quick_resale_days));
        now < acquired + window
    });
    let back_ratio = if quick {
        market.quick_resale_buy_back_at
    } else {
        market.buy_back_at
    };
    let buy = scale(value, market.sell_at)?;
    let sell_back = scale(value, back_ratio)?;
    let rent_per_day = scale(value, economy.rent_yield_per_year / 365.0)?;
    let vacant_units = if plot.npc {
        npc_vacant_units(
            &plot.plot_id,
            plot.area_m2,
            plot.levels,
            city.vacancy_rate,
            compiled.bundle().housing.unit_area_m2,
            today,
        )
    } else {
        0
    };
    Ok(PlotQuote {
        value: value.centi(),
        buy: buy.centi(),
        sell_back: sell_back.centi(),
        rent_per_day: rent_per_day.centi(),
        condition,
        vacant_units,
    })
}

/// Unit rent from the domain contract.
#[must_use]
pub(crate) fn unit_rent(building_rent: i64, area_m2: f64, levels: f64, unit_area_m2: f64) -> i64 {
    let floor = area_m2 * levels.max(1.0);
    if floor <= 0.0 || unit_area_m2 <= 0.0 {
        return 0;
    }
    let ratio = unit_area_m2 / floor;
    scale(Coins::from_centi(building_rent), ratio).map_or(0, Coins::centi)
}

/// Hourly wage for a junior-or-later worker at the given productivity.
///
/// This is the T09 `hourly_wage` rule: major-group wage times seniority,
/// wage index, and productivity. It does not call into `terra_core::economy`
/// because that module is still a stub.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when the product is not a coin amount.
pub(crate) fn hourly_wage(
    compiled: &CompiledBundle,
    major: &str,
    seniority: Seniority,
    reality: &RealitySnapshot,
    wage_index: f64,
    productivity: f64,
) -> Result<Coins, ApiError> {
    let base = reality
        .wages_ppp_per_hour
        .get(major)
        .copied()
        .unwrap_or(reality.min_wage_ppp_per_hour);
    let mult = match seniority {
        Seniority::Junior => compiled.bundle().professions.seniority.junior.mult,
        Seniority::Regular => compiled.bundle().professions.seniority.regular.mult,
        Seniority::Senior => compiled.bundle().professions.seniority.senior.mult,
    };
    coins_from(base * mult * wage_index * productivity)
}

/// First matching mood rule. Content when none match.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when a rule fails to evaluate.
pub(crate) fn mood(
    compiled: &CompiledBundle,
    food: f64,
    rest: f64,
    fun: f64,
) -> Result<Mood, ApiError> {
    let ctx = Ctx::new().obj("avatar", |avatar| {
        avatar.obj("needs", |needs| {
            needs.num("food", food).num("rest", rest).num("fun", fun)
        })
    });
    for rule in compiled.mood_rules() {
        let matched = rule.when_expr.eval_bool(&ctx).map_err(ApiError::internal)?;
        if matched {
            return Ok(rule.mood);
        }
    }
    Ok(Mood::Content)
}

/// Local calendar date in the city's time zone.
#[must_use]
pub(crate) fn local_date(now: DateTime<Utc>, tz_name: &str) -> NaiveDate {
    match tz_name.parse::<Tz>() {
        Ok(tz) => now.with_timezone(&tz).date_naive(),
        Err(_) => now.date_naive(),
    }
}

/// RFC 3339 local time with the zone's offset.
#[must_use]
pub(crate) fn local_rfc3339(now: DateTime<Utc>, tz_name: &str) -> String {
    match tz_name.parse::<Tz>() {
        Ok(tz) => now.with_timezone(&tz).to_rfc3339(),
        Err(_) => now.to_rfc3339(),
    }
}

/// Haversine distance in kilometres.
#[must_use]
pub(crate) fn haversine_km(lon1: f64, lat1: f64, lon2: f64, lat2: f64) -> f64 {
    let radius = 6371.0_f64;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    2.0 * radius * a.sqrt().asin()
}

/// Deterministic NPC owner class. Not shown on the wire; kept so the seed
/// matches the domain contract when T09 replaces this.
#[must_use]
pub(crate) fn npc_owner(plot_id: &PlotId, resident: f64, company: f64) -> NpcOwner {
    let fraction = seed_unit(plot_seed(plot_id));
    if fraction < resident {
        NpcOwner::Resident
    } else if fraction < resident + company {
        NpcOwner::Company
    } else {
        NpcOwner::Municipality
    }
}

/// Housing wire value, or homeless when the text is unknown.
#[allow(dead_code)] // used by the T12 handlers
#[must_use]
pub(crate) fn housing_or_default(value: &str) -> Housing {
    value.parse().unwrap_or(Housing::Homeless)
}

pub(crate) fn npc_condition(plot_id: &PlotId) -> f64 {
    0.75 + 0.25 * seed_unit(plot_seed(plot_id))
}

fn npc_vacant_units(
    plot_id: &PlotId,
    area_m2: f64,
    levels: f64,
    vacancy_rate: f64,
    unit_area_m2: f64,
    today: NaiveDate,
) -> u32 {
    if unit_area_m2 <= 0.0 {
        return 0;
    }
    let raw = area_m2 * levels.max(1.0) * 0.8 / unit_area_m2;
    let units = raw.floor().max(1.0);
    let mixed = plot_seed(plot_id) ^ date_mix(today);
    let roll = seed_unit(mixed);
    if roll >= vacancy_rate.clamp(0.0, 1.0) {
        return 0;
    }
    let count = (units * vacancy_rate).round();
    if count < 1.0 {
        1
    } else {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            count as u32
        }
    }
}

fn date_mix(today: NaiveDate) -> u64 {
    u64::try_from(today.num_days_from_ce()).unwrap_or(0)
}

fn seed_unit(seed: u64) -> f64 {
    f64::from(u32::try_from(seed % 10_000).unwrap_or(0)) / 10_000.0
}

fn per_square_metre(
    compiled: &CompiledBundle,
    city: &CityInput,
    reality: &RealitySnapshot,
) -> Result<f64, ApiError> {
    let ctx = Ctx::new()
        .obj_map("reality", reality.cel_map())
        .obj("city", |obj| city_obj(obj, city));
    compiled
        .plot_value_per_m2()
        .eval_f64(&ctx)
        .map_err(ApiError::internal)
}

fn city_obj(obj: Obj, city: &CityInput) -> Obj {
    obj.num("population", city.population)
        .num("members", city.members)
        .num("price_index", city.price_index)
        .num("wage_index", city.wage_index)
        .num("vacancy_rate", city.vacancy_rate)
        .num("size_factor", size_factor(city.population))
        .num("property_tax_rate", city.property_tax_rate)
        .num("sales_tax_rate", city.sales_tax_rate)
}

fn coins_from(coins: f64) -> Result<Coins, ApiError> {
    if coins < 0.0 {
        return Err(ApiError::internal("negative price"));
    }
    Coins::from_coins_f64(coins).map_err(ApiError::internal)
}

fn scale(amount: Coins, factor: f64) -> Result<Coins, ApiError> {
    amount.checked_mul_f64(factor).map_err(ApiError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use terra_core::config::Bundle;

    fn compiled() -> CompiledBundle {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let bundle = Bundle::load_dir(&dir).expect("config");
        CompiledBundle::compile(&bundle).expect("compile")
    }

    #[test]
    fn civic_plot_is_worth_nothing() {
        let compiled = compiled();
        let plot_id = PlotId::new("w1").expect("id");
        let plot = PlotInput {
            plot_id,
            kind: PlotKind::Civic,
            area_m2: 5_000.0,
            height_m: 30.0,
            levels: 4.0,
            condition: 1.0,
            damage: 0.0,
            floors_added: 0.0,
            quality_level: 0.0,
            slope_deg: 0.0,
            distance_to_center_km: 0.2,
            acquired_at: None,
            npc: false,
        };
        let city = CityInput::from_bundle(&compiled, 1_700_000.0);
        let quote = quote_plot(
            &compiled,
            &plot,
            &city,
            &RealitySnapshot::sample(),
            DateTime::from_timestamp(1_700_000_000, 0).expect("time"),
            NaiveDate::from_ymd_opt(2026, 6, 1).expect("date"),
        )
        .expect("quote");
        assert_eq!(quote.value, 0);
        assert_eq!(quote.buy, 0);
    }

    #[test]
    fn full_needs_are_happy() {
        let compiled = compiled();
        let mood = mood(&compiled, 80.0, 80.0, 80.0).expect("mood");
        assert_eq!(mood, Mood::Happy);
    }

    #[test]
    fn junior_barista_wage_is_positive() {
        let compiled = compiled();
        let wage = hourly_wage(
            &compiled,
            "5",
            Seniority::Junior,
            &RealitySnapshot::sample(),
            1.0,
            1.0,
        )
        .expect("wage");
        assert!(wage.centi() > 0);
    }
}

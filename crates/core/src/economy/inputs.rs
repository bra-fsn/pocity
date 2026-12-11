//! Plain facts fed to the CEL formulas.
//!
//! Money fields on these structs are in coins (`f64`), matching CEL. Ledger
//! amounts stay in [`Coins`](crate::domain::Coins) and are converted at the
//! boundary. Each `to_cel` method adds that struct's variable to an existing
//! context so callers can chain them.

use crate::cel::{Ctx, Obj};
use crate::domain::{
    AccountId, BusinessCategory, Housing, Needs, PlotId, PlotKind, PriceLevel, Traits,
};
use crate::reality::RealitySnapshot;

/// Registry building plus the holding fields formulas read.
///
/// Lengths are metres, areas square metres, angles degrees, and `condition`
/// and `damage` are fractions in `0..=1`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlotFacts {
    /// Plot id. The NPC seed is `blake3("plot:" + id)`.
    pub plot_id: PlotId,
    /// Footprint area in square metres.
    pub area_m2: f64,
    /// Building height in metres.
    pub height_m: f64,
    /// Storeys. Formulas treat a missing level as 1 via `max(1, levels)`.
    pub levels: f64,
    /// Registry class.
    pub kind: PlotKind,
    /// Condition in `0..=1`.
    pub condition: f64,
    /// Hazard damage in `0..=1`.
    pub damage: f64,
    /// Floors the owner has added.
    pub floors_added: f64,
    /// Looks upgrade level.
    pub quality_level: f64,
    /// Ground slope in degrees.
    pub slope_deg: f64,
    /// Distance from the city centre in kilometres.
    pub distance_to_center_km: f64,
    /// Centroid longitude in degrees.
    pub lon: f64,
    /// Centroid latitude in degrees.
    pub lat: f64,
    /// Primary business category from the registry, when the building has one.
    pub business_category: Option<BusinessCategory>,
    /// `true` when a player business row already occupies the plot.
    pub player_operated: bool,
}

impl PlotFacts {
    /// Binds the `plot` object.
    #[must_use]
    pub fn to_cel(&self, ctx: Ctx) -> Ctx {
        ctx.obj("plot", |plot| {
            plot.num("area_m2", self.area_m2)
                .num("height_m", self.height_m)
                .num("levels", self.levels)
                .str("kind", self.kind.as_str())
                .num("condition", self.condition)
                .num("damage", self.damage)
                .num("floors_added", self.floors_added)
                .num("quality_level", self.quality_level)
                .num("slope_deg", self.slope_deg)
                .num("distance_to_center_km", self.distance_to_center_km)
        })
    }
}

/// City aggregates formulas read. Rates are fractions, indexes are levels.
#[derive(Debug, Clone, PartialEq)]
pub struct CityFacts {
    /// Census population. `None` uses the area fallback.
    pub population: Option<f64>,
    /// City area in square kilometres, used when population is missing.
    pub area_km2: f64,
    /// Player members. Council size reads this.
    pub members: f64,
    /// Compounded price level. Starts at 1.
    pub price_index: f64,
    /// Compounded wage level. Starts at 1.
    pub wage_index: f64,
    /// Vacant rental fraction, `0..=1`.
    pub vacancy_rate: f64,
    /// Property tax as a fraction of value per year.
    pub property_tax_rate: f64,
    /// Sales tax as a fraction of revenue.
    pub sales_tax_rate: f64,
    /// ISO 3166-1 alpha-2 country code, upper case.
    pub country: String,
    /// Seconds east of UTC. The simulation uses a fixed offset.
    pub utc_offset_secs: i32,
}

impl CityFacts {
    /// Population used for `size_factor` and demand.
    ///
    /// A missing population becomes `area_km2 * 1000`, capped at 2,000,000.
    #[must_use]
    pub fn effective_population(&self) -> f64 {
        if let Some(population) = self.population
            && population.is_finite()
            && population >= 0.0
        {
            return population;
        }
        (self.area_km2 * 1_000.0).clamp(0.0, 2_000_000.0)
    }

    /// `ln(1 + population / 10000)`, using [`Self::effective_population`].
    #[must_use]
    pub fn size_factor(&self) -> f64 {
        (1.0 + self.effective_population() / 10_000.0).ln()
    }

    /// Binds the `city` object. `population` is the effective population.
    #[must_use]
    pub fn to_cel(&self, ctx: Ctx) -> Ctx {
        ctx.obj("city", |city| {
            city.num("population", self.effective_population())
                .num("members", self.members)
                .num("price_index", self.price_index)
                .num("wage_index", self.wage_index)
                .num("vacancy_rate", self.vacancy_rate)
                .num("size_factor", self.size_factor())
                .num("property_tax_rate", self.property_tax_rate)
                .num("sales_tax_rate", self.sales_tax_rate)
        })
    }
}

/// Avatar state formulas read. Needs are points in `0..=100`.
#[derive(Debug, Clone, PartialEq)]
pub struct AvatarFacts {
    /// Account the routine seed is derived from.
    pub account_id: AccountId,
    /// Food, rest, and fun.
    pub needs: Needs,
    /// Trait weights in `0..=1`.
    pub traits: Traits,
    /// Seniority wage multiplier already looked up from config.
    pub seniority_mult: f64,
    /// Where the avatar sleeps.
    pub housing: Housing,
    /// Discretionary coins still available today.
    pub budget_left: f64,
    /// Hobby ids, used by place picking.
    pub hobbies: Vec<crate::domain::Hobby>,
    /// Profession id, for example `barista`.
    pub profession: String,
}

impl AvatarFacts {
    /// Binds the `avatar` object.
    #[must_use]
    pub fn to_cel(&self, ctx: Ctx) -> Ctx {
        ctx.obj("avatar", |avatar| {
            avatar
                .obj("needs", |needs| {
                    needs
                        .num("food", f64::from(self.needs.food))
                        .num("rest", f64::from(self.needs.rest))
                        .num("fun", f64::from(self.needs.fun))
                })
                .obj("traits", |traits| bind_traits(traits, &self.traits))
                .num("seniority_mult", self.seniority_mult)
                .str("housing", self.housing.as_str())
                .num("budget_left", self.budget_left)
        })
    }
}

fn bind_traits(mut traits: Obj, values: &Traits) -> Obj {
    for kind in crate::domain::Trait::ALL {
        traits = traits.num(kind.as_str(), f64::from(values.get(*kind)));
    }
    traits
}

/// One competitor or player business, in the units the quality and
/// attractiveness formulas read.
#[derive(Debug, Clone, PartialEq)]
pub struct BusinessFacts {
    /// Category id.
    pub category: BusinessCategory,
    /// Quality in `0..=1`. Attractiveness reads this; quality computes it.
    pub quality: f64,
    /// Price multiplier from the price level.
    pub price_mult: f64,
    /// Staff on shift this hour.
    pub staff: f64,
    /// Customer slots this hour.
    pub capacity: f64,
    /// Distance from the demand point in metres.
    pub distance_m: f64,
    /// `true` for an NPC stand-in.
    pub is_npc: bool,
    /// Share of customers who are regulars, `0..=1`.
    pub regular_share: f64,
    /// Menu band. The multiplier is also on [`Self::price_mult`].
    pub price_level: PriceLevel,
}

impl BusinessFacts {
    /// Binds the `business` object.
    #[must_use]
    pub fn to_cel(&self, ctx: Ctx) -> Ctx {
        ctx.obj("business", |business| {
            business
                .num("quality", self.quality)
                .num("price_mult", self.price_mult)
                .num("staff", self.staff)
                .num("capacity", self.capacity)
                .num("distance_m", self.distance_m)
                .bool("is_npc", self.is_npc)
                .num("regular_share", self.regular_share)
                .str("id", self.category.as_str())
        })
    }
}

/// One weather sample. Continuous fields are physical units, not encoded bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherSample {
    /// Cloud cover, `0..=1`.
    pub cloud: f64,
    /// Precipitation in millimetres per hour.
    pub precip_mm_h: f64,
    /// `0` none, `1` rain, `2` snow, `3` ice.
    pub precip_type: u8,
    /// Air temperature in degrees Celsius.
    pub temp_c: f64,
    /// Eastward wind in metres per second.
    pub wind_u_ms: f64,
    /// Northward wind in metres per second.
    pub wind_v_ms: f64,
    /// Wind speed in metres per second.
    pub wind_ms: f64,
    /// Thunder likelihood, `0..=1`.
    pub thunder: f64,
    /// Visibility in metres.
    pub vis_m: f64,
}

impl WeatherSample {
    /// A calm, dry, mild sample used when a caller has no frame.
    #[must_use]
    pub const fn clear() -> Self {
        Self {
            cloud: 0.0,
            precip_mm_h: 0.0,
            precip_type: 0,
            temp_c: 15.0,
            wind_u_ms: 0.0,
            wind_v_ms: 0.0,
            wind_ms: 0.0,
            thunder: 0.0,
            vis_m: 20_000.0,
        }
    }

    /// Binds the `weather` object. `type` is the precipitation enum.
    #[must_use]
    pub fn to_cel(&self, ctx: Ctx) -> Ctx {
        ctx.obj("weather", |weather| {
            weather
                .num("cloud", self.cloud)
                .num("precip_mm_h", self.precip_mm_h)
                .num("type", f64::from(self.precip_type))
                .num("temp_c", self.temp_c)
                .num("wind_ms", self.wind_ms)
                .num("thunder", self.thunder)
        })
    }
}

/// Local clock fields. `weekday` is Monday = 1 through Sunday = 7.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HourFacts {
    /// Local hour, `0..=23`.
    pub local: u8,
    /// ISO weekday, Monday = 1.
    pub weekday: u8,
    /// `true` when the local date is in `routine.holidays` for the city.
    pub is_holiday: bool,
}

impl HourFacts {
    /// Binds the `hour` object.
    #[must_use]
    pub fn to_cel(&self, ctx: Ctx) -> Ctx {
        ctx.obj("hour", |hour| {
            hour.num("local", f64::from(self.local))
                .num("weekday", f64::from(self.weekday))
                .bool("is_holiday", self.is_holiday)
        })
    }
}

/// Binds the `reality` object onto an existing context.
#[must_use]
pub fn with_reality(ctx: Ctx, reality: &RealitySnapshot) -> Ctx {
    ctx.obj_map("reality", reality.cel_map())
}

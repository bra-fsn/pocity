//! `businesses.yaml`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Categories, demand formulas, and the NPC filler.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusinessesConfig {
    /// Informational file version.
    pub version: u32,
    /// Price-level multipliers.
    pub price_levels: PriceLevels,
    /// Opening-hour presets, as `[start, end]` local hours.
    pub hours: OpeningWindows,
    /// Maximum staff per square metre of floor area.
    pub staff_cap_per_m2: f64,
    /// Profession paid when a business has no more specific wage.
    pub staff_wage_profession_fallback: String,
    /// The thirteen launch categories.
    pub categories: Categories,
    /// City-wide customers per hour.
    ///
    /// Variables: [`DEMAND_VARS`](crate::cel::DEMAND_VARS).
    pub demand_customers_per_hour_expr: String,
    /// Weight of one competitor.
    ///
    /// Variables: [`ATTRACTIVENESS_VARS`](crate::cel::ATTRACTIVENESS_VARS).
    pub attractiveness_expr: String,
    /// Quality in 0..=1.
    ///
    /// Variables: [`QUALITY_VARS`](crate::cel::QUALITY_VARS).
    pub quality_expr: String,
    /// How much NPC capacity fills unmet demand.
    pub npc_filler: NpcFiller,
    /// First matching hint wins. `key` is an i18n key.
    pub hints: Vec<BusinessHint>,
    /// Fraction of each COICOP division captured by a category.
    pub share_of_coicop: CategoryShares,
}

/// Budget, standard, and premium multipliers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceLevels {
    /// Budget multiplier.
    pub budget: f64,
    /// Standard multiplier.
    pub standard: f64,
    /// Premium multiplier.
    pub premium: f64,
}

/// The three named opening windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningWindows {
    /// Day window.
    pub day: super::common::HourWindow,
    /// Evening window.
    pub evening: super::common::HourWindow,
    /// Late window, often crossing midnight.
    pub late: super::common::HourWindow,
}

/// NPC stand-in quality and the slack left for players.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcFiller {
    /// Fraction of demand left unmatched before NPCs fill it.
    pub slack: f64,
    /// Quality used for NPC competitors.
    pub npc_quality: f64,
}

/// One business hint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusinessHint {
    /// i18n key.
    pub key: String,
    /// Bool expression.
    ///
    /// Variables: [`HINT_WHEN_VARS`](crate::cel::HINT_WHEN_VARS).
    pub when_expr: String,
}

/// Need points restored by one visit. Missing needs restore nothing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct NeedRestore {
    /// Food points.
    #[serde(default)]
    pub food: f64,
    /// Rest points.
    #[serde(default)]
    pub rest: f64,
    /// Fun points.
    #[serde(default)]
    pub fun: f64,
}

/// Weather multipliers. A missing condition is 1.
///
/// Code, not CEL, decides which conditions apply: rain is type 1 and
/// precipitation above 0.5 mm/h; snow is type 2 and precipitation above
/// 0.2; hot is temperature above 26 °C; cold is temperature below 0 °C.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeatherMult {
    /// Rain multiplier.
    #[serde(default = "one")]
    pub rain: f64,
    /// Snow multiplier.
    #[serde(default = "one")]
    pub snow: f64,
    /// Hot-weather multiplier.
    #[serde(default = "one")]
    pub hot: f64,
    /// Cold-weather multiplier.
    #[serde(default = "one")]
    pub cold: f64,
}

impl Default for WeatherMult {
    fn default() -> Self {
        Self {
            rain: 1.0,
            snow: 1.0,
            hot: 1.0,
            cold: 1.0,
        }
    }
}

fn one() -> f64 {
    1.0
}

/// One business category.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    /// COICOP division this category draws demand from, `"01"` … `"12"`.
    pub coicop: String,
    /// Needs restored by a visit.
    pub need: NeedRestore,
    /// Coins spent by one customer at the standard price.
    pub base_ticket: f64,
    /// Stock cost as a fraction of revenue.
    pub stock_ratio: f64,
    /// Customer slots per square metre per open hour.
    pub capacity_per_m2_per_hour: f64,
    /// Raw OSM tags. Keys are tag keys (`amenity`, `shop`, …).
    pub osm: BTreeMap<String, Vec<String>>,
    /// `OpenMapTiles` `class|subclass` patterns, copied from the client.
    pub omt: Vec<String>,
    /// 24 weights, index 0 is local hour 0.
    pub hour_profile: [f64; 24],
    /// Optional weather multipliers. Missing conditions stay at 1.
    #[serde(default)]
    pub weather_mult: WeatherMult,
}

impl Category {
    /// `base_ticket` in centi-coins.
    ///
    /// # Errors
    ///
    /// [`crate::domain::MoneyError`] when the ticket is not finite.
    pub fn base_ticket_coins(&self) -> Result<crate::domain::Coins, crate::domain::MoneyError> {
        crate::domain::Coins::from_coins_f64(self.base_ticket)
    }
}

macro_rules! by_category {
    ($(#[$meta:meta])* $name:ident, $ty:ty, $($field:ident),+ $(,)?) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $(
                #[doc = concat!("The `", stringify!($field), "` category.")]
                pub $field: $ty,
            )+
        }

        impl $name {
            /// Ids in field order.
            #[must_use]
            pub const fn ids() -> &'static [&'static str] {
                &[$(stringify!($field)),+]
            }

            /// Field for `id`, if it is one of the thirteen categories.
            #[must_use]
            pub fn get(&self, id: &str) -> Option<&$ty> {
                match id {
                    $(stringify!($field) => Some(&self.$field),)+
                    _ => None,
                }
            }
        }
    };
}

by_category! {
    /// The thirteen business categories, keyed by id.
    Categories,
    Category,
    groceries,
    cafe,
    restaurant,
    bar,
    clothing,
    home,
    pharmacy,
    vehicles,
    electronics,
    leisure,
    hobby,
    personal_care,
    hotel,
}

by_category! {
    /// Share of each COICOP division captured by a category.
    ///
    /// Values are fractions. A category's own `coicop` must appear as a key.
    CategoryShares,
    BTreeMap<String, f64>,
    groceries,
    cafe,
    restaurant,
    bar,
    clothing,
    home,
    pharmacy,
    vehicles,
    electronics,
    leisure,
    hobby,
    personal_care,
    hotel,
}

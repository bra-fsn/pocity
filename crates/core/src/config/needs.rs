//! `needs.yaml`.

use serde::{Deserialize, Serialize};

use crate::domain::{Housing, Mood};

use super::common::HourWindow;

/// Need decay, sleep, productivity, and mood.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NeedsConfig {
    /// Informational file version.
    pub version: u32,
    /// Points lost per awake hour.
    pub decay_per_hour: NeedPoints,
    /// When the avatar sleeps, and how fast rest returns.
    pub sleep: SleepRules,
    /// Productivity from the three needs.
    ///
    /// Variables: [`PRODUCTIVITY_VARS`](crate::cel::PRODUCTIVITY_VARS).
    pub productivity_expr: String,
    /// First matching rule wins.
    pub mood_rules: Vec<MoodRule>,
    /// Free food when the avatar cannot pay.
    pub soup_kitchen: SoupKitchen,
}

/// A triple of need points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NeedPoints {
    /// Food points.
    pub food: f64,
    /// Rest points.
    pub rest: f64,
    /// Fun points.
    pub fun: f64,
}

/// Sleep window and rest restored per hour.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SleepRules {
    /// `[bedtime, wake]`, local hours. The window may cross midnight.
    pub hours: HourWindow,
    /// Rest points restored per hour of sleep, by housing.
    pub rest_per_hour: RestByHousing,
}

/// Rest gain while asleep.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestByHousing {
    /// Owner.
    pub owner: f64,
    /// Renter.
    pub renter: f64,
    /// Homeless.
    pub homeless: f64,
}

impl RestByHousing {
    /// Rest points per hour for `housing`.
    #[must_use]
    pub const fn get(self, housing: Housing) -> f64 {
        match housing {
            Housing::Owner => self.owner,
            Housing::Renter => self.renter,
            Housing::Homeless => self.homeless,
        }
    }
}

/// One mood rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoodRule {
    /// Mood selected when `when_expr` is true.
    pub mood: Mood,
    /// Bool expression.
    ///
    /// Variables: [`MOOD_WHEN_VARS`](crate::cel::MOOD_WHEN_VARS).
    pub when_expr: String,
}

/// Soup kitchen restore.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoupKitchen {
    /// Food points restored by one visit.
    pub food_restore: f64,
}

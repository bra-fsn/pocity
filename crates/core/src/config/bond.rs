//! `bond.yaml`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::domain::{Coins, MoneyError, Trait};

/// Familiarity, passport, friendships, and daily choices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BondConfig {
    /// Informational file version.
    pub version: u32,
    /// Visit counts where each familiarity level starts.
    pub familiarity_thresholds: FamiliarityThresholds,
    /// Perks once a place is a regular.
    pub regular_perks: RegularPerks,
    /// The two daily choices.
    pub choices: ChoiceRules,
    /// Stamps and the reward for finishing a city.
    pub passport: Passport,
    /// How friendships form.
    pub friendship: Friendship,
    /// Nudges allowed per local day.
    pub nudges_per_day: u32,
    /// Category id to the trait that prefers it.
    pub trait_affinity: BTreeMap<String, Trait>,
    /// How far a nudge may send the avatar, in metres.
    pub nudge_radius_m: f64,
    /// How far a daily-choice option may be, in metres.
    pub choice_radius_m: f64,
    /// How far the routine searches for a place, in metres.
    pub visit_radius_m: f64,
    /// Hobbies an avatar may keep.
    pub max_hobbies: u32,
    /// Discretionary budget as a share of the hourly wage times 8.
    pub budget: WageBudget,
    /// System messages the client may show. Absent in bundles that predate them.
    #[serde(default)]
    pub system_messages: Vec<SystemMessage>,
}

/// A system message id from `bond.yaml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemMessage {
    /// Maintenance is coming.
    MaintenanceSoon,
    /// Maintenance finished.
    MaintenanceDone,
    /// A welcome event is running.
    WelcomeEvent,
    /// The server is restarting.
    ServerRestart,
    /// The economy rules changed.
    EconomyUpdate,
}

/// Visit counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FamiliarityThresholds {
    /// Visits to become known.
    pub known: u32,
    /// Visits to become a regular.
    pub regular: u32,
    /// Visits to become a favourite.
    pub favourite: u32,
}

/// Regular-customer perks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegularPerks {
    /// Price multiplier.
    pub price_mult: f64,
    /// Extra fun points.
    pub fun_bonus: f64,
}

/// Daily choice parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceRules {
    /// Options offered.
    pub options: u32,
    /// Local hour of the morning choice.
    pub morning_hour: u8,
    /// Local hour of the evening choice.
    pub evening_hour: u8,
    /// Need points added when the chosen place is visited.
    pub boost: ChoiceBoost,
    /// How far a trait weight moves toward the chosen place.
    pub trait_step: f64,
}

/// Need boost from a daily choice.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceBoost {
    /// Food points.
    pub food: f64,
    /// Fun points.
    pub fun: f64,
}

/// Passport stamps. Entries are category ids, civic kinds, `park`, or `viewpoint`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Passport {
    /// Stamp ids.
    pub stamps: Vec<String>,
    /// Coins paid when every stamp in a city is collected.
    pub city_complete_reward: f64,
}

impl Passport {
    /// City completion reward in centi-coins.
    ///
    /// # Errors
    ///
    /// [`MoneyError`] when the reward is not finite.
    pub fn reward_coins(&self) -> Result<Coins, MoneyError> {
        Coins::from_coins_f64(self.city_complete_reward)
    }
}

/// Friendship distances and level thresholds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Friendship {
    /// Metres between two avatars that count as a meeting.
    pub meet_radius_m: f64,
    /// Meeting counts where each friendship level starts.
    pub levels: Vec<u32>,
}

/// Share of a day's wage the avatar may spend freely.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WageBudget {
    /// Default share.
    pub default_share_of_wage: f64,
    /// Maximum share the player may set.
    pub max_share_of_wage: f64,
}

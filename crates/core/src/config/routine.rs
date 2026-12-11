//! `routine.yaml`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::domain::{ActivityKind, Hobby};

/// The local-hour schedule, hobby places, and the indoor rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutineConfig {
    /// Informational file version.
    pub version: u32,
    /// Weekday blocks. `from` is the local hour the block starts.
    pub weekday: Vec<RoutineBlock>,
    /// Weekend blocks.
    pub weekend: Vec<RoutineBlock>,
    /// Hobby to the place kinds that can host it.
    pub hobby_places: HobbyPlaces,
    /// When the avatar prefers an indoor place.
    ///
    /// Variables: [`INDOOR_WHEN_VARS`](crate::cel::INDOOR_WHEN_VARS).
    pub indoor_when_expr: String,
    /// Fixed holiday dates (`MM-DD`) per country. Must contain `default`.
    pub holidays: BTreeMap<String, Vec<String>>,
}

/// One row of the daily template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutineBlock {
    /// Local hour the block starts.
    pub from: u8,
    /// What the avatar does.
    pub kind: ActivityKind,
}

/// Place kinds for every hobby.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HobbyPlaces {
    /// Sport.
    pub sport: Vec<String>,
    /// Reading.
    pub reading: Vec<String>,
    /// Cinema.
    pub cinema: Vec<String>,
    /// Music.
    pub music: Vec<String>,
    /// Food.
    pub food: Vec<String>,
    /// Nature.
    pub nature: Vec<String>,
    /// Shopping.
    pub shopping: Vec<String>,
    /// Nightlife.
    pub nightlife: Vec<String>,
    /// Culture.
    pub culture: Vec<String>,
}

impl HobbyPlaces {
    /// Place kinds for `hobby`.
    #[must_use]
    pub fn get(&self, hobby: Hobby) -> &[String] {
        match hobby {
            Hobby::Sport => &self.sport,
            Hobby::Reading => &self.reading,
            Hobby::Cinema => &self.cinema,
            Hobby::Music => &self.music,
            Hobby::Food => &self.food,
            Hobby::Nature => &self.nature,
            Hobby::Shopping => &self.shopping,
            Hobby::Nightlife => &self.nightlife,
            Hobby::Culture => &self.culture,
        }
    }
}

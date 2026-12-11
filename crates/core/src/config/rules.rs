//! `rules.yaml`. Also served to the client.

use serde::{Deserialize, Serialize};

/// World rules shared with the client.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesConfig {
    /// Informational file version.
    pub version: u32,
    /// Maximum ground slope, in degrees, of a building that can gain floors.
    pub max_build_slope_deg: f64,
}

//! `housing.yaml`.

use serde::{Deserialize, Serialize};

/// Homeless penalties and rental vacancy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HousingConfig {
    /// Informational file version.
    pub version: u32,
    /// Limits applied while `housing` is `homeless`.
    pub homeless: HomelessRules,
    /// How fast NPC tenants fill a listing.
    pub vacancy: Vacancy,
    /// Floor area of one rental unit, in square metres.
    pub unit_area_m2: f64,
    /// A listed unit rent must sit within ± this fraction of the computed rent.
    pub rental_band: f64,
    /// Missed rent days before eviction.
    pub max_failed_rent_days: u32,
}

/// What a homeless avatar cannot do.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HomelessRules {
    /// Whether the avatar may open a business.
    pub can_run_business: bool,
    /// Multiplier on productivity.
    pub productivity_mult: f64,
}

/// Vacancy baseline and the NPC tenant curve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vacancy {
    /// City vacancy used when the reality data has none.
    pub base_rate: f64,
    /// Probability an NPC tenant takes a listing.
    ///
    /// Variables: [`NPC_TENANT_FILL_VARS`](crate::cel::NPC_TENANT_FILL_VARS).
    pub npc_tenant_fill_expr: String,
}

//! `hazards.yaml`.
//!
//! A radius of 0 (drought, in the sample) means the hazard does not damage
//! buildings. Callers skip [`DAMAGE_PROBABILITY_VARS`](crate::cel::DAMAGE_PROBABILITY_VARS)
//! in that case. The expression is still compiled, so a typo fails publish.

use serde::{Deserialize, Serialize};

use crate::domain::HazardKind;

/// Damage model and insurance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HazardsConfig {
    /// Informational file version.
    pub version: u32,
    /// Kilometres. Zero means no building damage.
    pub radius_km: HazardRadii,
    /// Probability a building is hit.
    ///
    /// Variables: [`DAMAGE_PROBABILITY_VARS`](crate::cel::DAMAGE_PROBABILITY_VARS).
    pub damage_probability_expr: String,
    /// Damage fraction when a building is hit.
    ///
    /// Variables: [`DAMAGE_AMOUNT_VARS`](crate::cel::DAMAGE_AMOUNT_VARS).
    pub damage_amount_expr: String,
    /// Premium and repair cost.
    pub insurance: Insurance,
}

/// Radius in kilometres for each [`HazardKind`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HazardRadii {
    /// Earthquake radius.
    pub earthquake: f64,
    /// Flood radius.
    pub flood: f64,
    /// Fire radius.
    pub fire: f64,
    /// Storm radius.
    pub storm: f64,
    /// Volcano radius.
    pub volcano: f64,
    /// Drought radius. Zero skips building damage.
    pub drought: f64,
}

impl HazardRadii {
    /// Radius for `kind`, in kilometres.
    #[must_use]
    pub const fn get(self, kind: HazardKind) -> f64 {
        match kind {
            HazardKind::Earthquake => self.earthquake,
            HazardKind::Flood => self.flood,
            HazardKind::Fire => self.fire,
            HazardKind::Storm => self.storm,
            HazardKind::Volcano => self.volcano,
            HazardKind::Drought => self.drought,
        }
    }

    /// `false` when the radius is 0: the damage formulas must not run.
    #[must_use]
    pub fn damages_buildings(self, kind: HazardKind) -> bool {
        self.get(kind) > 0.0
    }
}

/// Insurance premium and the share of value a repair costs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Insurance {
    /// Coins per year.
    ///
    /// Variables: [`INSURANCE_PREMIUM_VARS`](crate::cel::INSURANCE_PREMIUM_VARS).
    pub premium_per_year_expr: String,
    /// Repair cost as a fraction of value times damage.
    pub repair_cost_ratio: f64,
}

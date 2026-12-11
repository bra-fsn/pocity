//! `professions.yaml`.

use serde::{Deserialize, Serialize};

/// Professions, seniority, and the default work week.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfessionsConfig {
    /// Informational file version.
    pub version: u32,
    /// Wage multiplier and hours-worked threshold per seniority.
    pub seniority: SeniorityTable,
    /// Training fee and the wage multiplier while training.
    pub training: TrainingCost,
    /// Every profession. Ids must be unique.
    pub list: Vec<Profession>,
    /// Default local hours. Shift workers follow their workplace instead.
    pub work_hours: WorkHours,
}

/// Junior, regular, and senior bands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeniorityTable {
    /// Starting band.
    pub junior: SeniorityBand,
    /// Mid band.
    pub regular: SeniorityBand,
    /// Top band.
    pub senior: SeniorityBand,
}

/// One seniority band.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeniorityBand {
    /// Multiplier on the reference wage.
    pub mult: f64,
    /// Hours worked required to reach this band.
    pub hours: u32,
}

/// What training costs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainingCost {
    /// Fee in coins per training day.
    pub fee_coins_per_day: f64,
    /// Wage multiplier while the avatar is still in school.
    pub part_time_wage_mult: f64,
}

impl TrainingCost {
    /// Daily fee in centi-coins.
    ///
    /// # Errors
    ///
    /// [`crate::domain::MoneyError`] when the amount is not finite.
    pub fn fee_coins(&self) -> Result<crate::domain::Coins, crate::domain::MoneyError> {
        crate::domain::Coins::from_coins_f64(self.fee_coins_per_day)
    }
}

/// One profession row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profession {
    /// Stable id, for example `barista`.
    pub id: String,
    /// ISCO-08 unit group code.
    pub isco: String,
    /// ISCO major group, `"1"` through `"9"`.
    pub major: String,
    /// Education required before the avatar can work.
    pub education: EducationTier,
    /// Business categories, civic kinds, or `office`.
    pub workplaces: Vec<String>,
    /// Days of training.
    pub training_days: u32,
}

/// Education required by a profession.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EducationTier {
    /// No formal requirement.
    None,
    /// A vocational course.
    Vocational,
    /// A degree.
    Degree,
}

/// Default working week.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkHours {
    /// Local hour work starts.
    pub start: u8,
    /// Local hour work ends.
    pub end: u8,
    /// ISO weekdays, Monday = 1.
    pub days: Vec<u8>,
}

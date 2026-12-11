//! `travel.yaml`.
//!
//! Fares are coins. `speedup` converts real elapsed time into travel progress:
//! real seconds × speedup = game seconds of the trip.

use serde::{Deserialize, Serialize};

use crate::domain::{Coins, MoneyError, TravelMode};

/// Speed-up and the four modes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TravelConfig {
    /// Informational file version.
    pub version: u32,
    /// Game seconds of progress per real second.
    pub speedup: f64,
    /// Walk, bus, train, and flight.
    pub modes: TravelModes,
}

/// One entry per [`TravelMode`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TravelModes {
    /// Walking.
    pub walk: TravelModeCfg,
    /// Bus.
    pub bus: TravelModeCfg,
    /// Train.
    pub train: TravelModeCfg,
    /// Flight. `min_km` drops the mode under that distance.
    pub flight: TravelModeCfg,
}

impl TravelModes {
    /// Config for `mode`.
    #[must_use]
    pub const fn get(&self, mode: TravelMode) -> &TravelModeCfg {
        match mode {
            TravelMode::Walk => &self.walk,
            TravelMode::Bus => &self.bus,
            TravelMode::Train => &self.train,
            TravelMode::Flight => &self.flight,
        }
    }
}

/// Speed and fare for one mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TravelModeCfg {
    /// Speed in kilometres per hour, before the travel speed-up.
    pub kmh: f64,
    /// Fixed fare in coins.
    pub fare_base: f64,
    /// Fare in coins per kilometre.
    pub fare_per_km: f64,
    /// Shortest trip that may use this mode, in kilometres.
    #[serde(default)]
    pub min_km: Option<f64>,
}

impl TravelModeCfg {
    /// Fixed fare in centi-coins.
    ///
    /// # Errors
    ///
    /// [`MoneyError`] when the fare is not finite.
    pub fn fare_base_coins(&self) -> Result<Coins, MoneyError> {
        Coins::from_coins_f64(self.fare_base)
    }

    /// Per-kilometre fare in centi-coins.
    ///
    /// # Errors
    ///
    /// [`MoneyError`] when the fare is not finite.
    pub fn fare_per_km_coins(&self) -> Result<Coins, MoneyError> {
        Coins::from_coins_f64(self.fare_per_km)
    }
}

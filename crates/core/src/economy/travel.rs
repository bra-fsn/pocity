//! Travel quotes.
//!
//! Distance is the haversine length in kilometres. `duration_real_s` is
//! real seconds a player waits: travel time at `kmh`, divided by
//! `travel.speedup`. A flight whose `min_km` is above the distance is omitted.

use crate::config::TravelConfig;
use crate::domain::{Coins, TravelMode};

use super::error::EconomyError;
use super::util::{coins_price, finite};

/// One mode the avatar can take between two points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TravelQuote {
    /// Walk, bus, train, or flight.
    pub mode: TravelMode,
    /// Coins charged up front.
    pub fare: Coins,
    /// Real seconds until arrival, after the speed-up.
    pub duration_real_s: f64,
}

/// Quotes from `from` to `to`, both `(longitude, latitude)` in degrees.
///
/// Modes follow [`TravelMode::ALL`]. Flight is dropped when the distance
/// is below `min_km`.
///
/// # Errors
///
/// [`EconomyError`] when a coordinate or a fare is not usable.
pub fn quote(
    from: (f64, f64),
    to: (f64, f64),
    cfg: &TravelConfig,
) -> Result<Vec<TravelQuote>, EconomyError> {
    let distance_km = haversine_km(from, to)?;
    let mut quotes = Vec::with_capacity(TravelMode::ALL.len());
    for mode in TravelMode::ALL {
        let spec = cfg.modes.get(*mode);
        if let Some(min_km) = spec.min_km
            && distance_km < min_km
        {
            continue;
        }
        if !spec.kmh.is_finite() || spec.kmh <= 0.0 {
            return Err(EconomyError::Invalid(String::from(
                "travel speed must be positive",
            )));
        }
        if !cfg.speedup.is_finite() || cfg.speedup <= 0.0 {
            return Err(EconomyError::Invalid(String::from(
                "travel speedup must be positive",
            )));
        }
        let hours = distance_km / spec.kmh;
        let duration_real_s = hours * 3_600.0 / cfg.speedup;
        let fare = coins_price(spec.fare_base + spec.fare_per_km * distance_km)?;
        quotes.push(TravelQuote {
            mode: *mode,
            fare,
            duration_real_s,
        });
    }
    Ok(quotes)
}

/// Great-circle distance in kilometres. Mean Earth radius 6,371 km.
///
/// # Errors
///
/// [`EconomyError::NonFinite`] when a coordinate is not finite.
pub fn haversine_km(from: (f64, f64), to: (f64, f64)) -> Result<f64, EconomyError> {
    finite(from.0)?;
    finite(from.1)?;
    finite(to.0)?;
    finite(to.1)?;
    let to_rad = std::f64::consts::PI / 180.0;
    let lat1 = from.1 * to_rad;
    let lat2 = to.1 * to_rad;
    let dlat = (to.1 - from.1) * to_rad;
    let dlon = (to.0 - from.0) * to_rad;
    let h = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    let distance = 2.0 * 6_371.0 * h.clamp(0.0, 1.0).sqrt().asin();
    finite(distance)
}

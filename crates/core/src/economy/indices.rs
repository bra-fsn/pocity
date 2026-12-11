//! Price and wage indexes.
//!
//! Levels compound every hour and never jump when a new reality snapshot
//! changes the annual rate. The gap between the previous rate and the new
//! one closes linearly over 8,760 hours via [`glide`].

use crate::reality::RealitySnapshot;

use super::util::HOURS_PER_YEAR;

/// Compounded price and wage levels, plus the glide that follows a rate change.
///
/// Indexes are dimensionless levels (1 at the start of a snapshot). Rates are
/// annual fractions, for example `0.042` for 4.2 percent a year.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Indices {
    /// Price level.
    pub price_index: f64,
    /// Wage level.
    pub wage_index: f64,
    /// Annual price rate at the start of the current glide.
    pub price_glide_from: f64,
    /// Annual price rate the glide moves toward.
    pub price_glide_to: f64,
    /// Hours since the price rate last changed.
    pub price_glide_hours: u32,
    /// Annual wage rate at the start of the current glide.
    pub wage_glide_from: f64,
    /// Annual wage rate the glide moves toward.
    pub wage_glide_to: f64,
    /// Hours since the wage rate last changed.
    pub wage_glide_hours: u32,
}

impl Indices {
    /// Levels of 1, already settled on `price_rate` and `wage_rate`.
    #[must_use]
    pub const fn start(price_rate: f64, wage_rate: f64) -> Self {
        Self {
            price_index: 1.0,
            wage_index: 1.0,
            price_glide_from: price_rate,
            price_glide_to: price_rate,
            price_glide_hours: HOURS_PER_YEAR,
            wage_glide_from: wage_rate,
            wage_glide_to: wage_rate,
            wage_glide_hours: HOURS_PER_YEAR,
        }
    }
}

/// Effective annual rate `hours_since_change` after a snapshot changes it.
///
/// The result moves linearly from `prev_rate` to `new_rate` and reaches
/// `new_rate` at 8,760 hours. The level that compounds at this rate does
/// not jump at the change.
#[must_use]
pub fn glide(prev_rate: f64, new_rate: f64, hours_since_change: u32) -> f64 {
    let capped = hours_since_change.min(HOURS_PER_YEAR);
    let t = f64::from(capped) / f64::from(HOURS_PER_YEAR);
    prev_rate + (new_rate - prev_rate) * t
}

/// Advances both indexes by `hours`.
///
/// Each hour multiplies an index by `(1 + rate) ^ (1/8760)`, where `rate`
/// is the glide between the stored rate and the snapshot rate. When the
/// snapshot rate differs from the glide target, the glide restarts from the
/// rate in force at that moment and the level is left unchanged.
#[must_use]
pub fn advance_indices(prev: Indices, reality: &RealitySnapshot, hours: u32) -> Indices {
    let mut next = retarget(prev, reality);
    for _ in 0..hours {
        let price_rate = glide(
            next.price_glide_from,
            next.price_glide_to,
            next.price_glide_hours,
        );
        let wage_rate = glide(
            next.wage_glide_from,
            next.wage_glide_to,
            next.wage_glide_hours,
        );
        next.price_index *= hourly_growth(price_rate);
        next.wage_index *= hourly_growth(wage_rate);
        next.price_glide_hours = next.price_glide_hours.saturating_add(1);
        next.wage_glide_hours = next.wage_glide_hours.saturating_add(1);
    }
    next
}

// An exact compare is intended: any change of the published rate restarts the glide.
#[allow(clippy::float_cmp)]
fn retarget(mut indices: Indices, reality: &RealitySnapshot) -> Indices {
    if indices.price_glide_to != reality.cpi_rate {
        let current = glide(
            indices.price_glide_from,
            indices.price_glide_to,
            indices.price_glide_hours,
        );
        indices.price_glide_from = current;
        indices.price_glide_to = reality.cpi_rate;
        indices.price_glide_hours = 0;
    }
    if indices.wage_glide_to != reality.wage_growth_rate {
        let current = glide(
            indices.wage_glide_from,
            indices.wage_glide_to,
            indices.wage_glide_hours,
        );
        indices.wage_glide_from = current;
        indices.wage_glide_to = reality.wage_growth_rate;
        indices.wage_glide_hours = 0;
    }
    indices
}

fn hourly_growth(annual_rate: f64) -> f64 {
    let base = (1.0 + annual_rate).max(0.0);
    if base == 0.0 {
        return 0.0;
    }
    base.powf(1.0 / f64::from(HOURS_PER_YEAR))
}

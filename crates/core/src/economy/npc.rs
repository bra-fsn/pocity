//! Deterministic NPC plot state and vacant rental units.
//!
//! Owner class and condition come from `blake3("plot:" + plot_id)` and do
//! not change with the hour. Vacant units are recomputed per local date.

use chrono::NaiveDate;

use crate::cel::CompiledBundle;
use crate::config::HousingConfig;
use crate::domain::{BusinessCategory, Coins, NpcOwner};
use crate::reality::RealitySnapshot;

use super::error::EconomyError;
use super::inputs::{CityFacts, PlotFacts};
use super::util::{self, hash_parts, u64_prefix, unit_interval};
use super::value::{self, units_in_building};

/// Computed state of a plot with no holdings row.
#[derive(Debug, Clone, PartialEq)]
pub struct NpcPlotState {
    /// Resident, company, or municipality, from `npc_owner_shares`.
    pub owner_type: NpcOwner,
    /// Market value in centi-coins.
    pub value: Coins,
    /// Whole-building rent in coins per local day.
    pub rent_per_day: Coins,
    /// Condition in `0..=1`, derived from the plot seed.
    pub condition: f64,
    /// NPC units offered for rent on this local date.
    pub vacant_units: u32,
    /// Category the NPC runs here, when the registry has one and no player does.
    pub npc_business: Option<BusinessCategory>,
}

/// First 8 bytes of `blake3("plot:" + plot_id)`, as a little-endian `u64`.
#[must_use]
pub fn plot_seed(plot_id: &str) -> u64 {
    let hash = hash_parts(&[b"plot:", plot_id.as_bytes()]);
    u64_prefix(&hash)
}

/// NPC state for one local date.
///
/// `date` is the city's local calendar date. Vacancy does not change inside
/// that date. Condition replaces `plot.condition` for the value formula so
/// two callers with the same id agree.
///
/// # Errors
///
/// [`EconomyError`] when the value or the rent is not a usable price.
pub fn npc_plot_state(
    plot: &PlotFacts,
    city: &CityFacts,
    reality: &RealitySnapshot,
    date: NaiveDate,
    bundle: &CompiledBundle,
) -> Result<NpcPlotState, EconomyError> {
    let condition = npc_condition(plot.plot_id.as_str());
    let mut valued = plot.clone();
    valued.condition = condition;
    let value = value::plot_value(&valued, city, reality, bundle)?;
    let rent_per_day = value::rent_per_day(value, bundle)?;
    let vacant_units = npc_vacant_units(plot, city, date, &bundle.bundle().housing)?;
    let npc_business = if plot.player_operated {
        None
    } else {
        plot.business_category
    };
    Ok(NpcPlotState {
        owner_type: owner_type(plot.plot_id.as_str(), bundle),
        value,
        rent_per_day,
        condition,
        vacant_units,
        npc_business,
    })
}

/// Vacant NPC units on `date`.
///
/// `round(units * vacancy_rate)`, and at least 1 when the seeded roll falls
/// inside the vacancy rate. A building with no rental units returns 0.
/// The roll mixes the plot seed with the ISO date, so it is stable for the
/// whole local day.
///
/// # Errors
///
/// [`EconomyError`] when the unit count cannot be computed.
pub fn npc_vacant_units(
    plot: &PlotFacts,
    city: &CityFacts,
    date: NaiveDate,
    cfg: &HousingConfig,
) -> Result<u32, EconomyError> {
    let units = units_in_building(plot, cfg)?;
    if units == 0 {
        return Ok(0);
    }
    let rate = if city.vacancy_rate.is_finite() {
        city.vacancy_rate.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut vacant = util::round_to_u32(f64::from(units) * rate)?;
    if roll_vacant(plot.plot_id.as_str(), date, rate) {
        vacant = vacant.max(1);
    }
    Ok(vacant.min(units))
}

fn owner_type(plot_id: &str, bundle: &CompiledBundle) -> NpcOwner {
    let shares = &bundle.bundle().economy.npc_owner_shares;
    let draw = unit_interval(plot_seed(plot_id));
    if draw < shares.resident {
        NpcOwner::Resident
    } else if draw < shares.resident + shares.company {
        NpcOwner::Company
    } else {
        NpcOwner::Municipality
    }
}

/// Condition in `0.55..=1`, from byte 8 of the plot hash.
fn npc_condition(plot_id: &str) -> f64 {
    let hash = hash_parts(&[b"plot:", plot_id.as_bytes()]);
    let byte = hash[8];
    0.55 + 0.45 * (f64::from(byte) / 255.0)
}

fn roll_vacant(plot_id: &str, date: NaiveDate, rate: f64) -> bool {
    let iso = date.format("%Y-%m-%d").to_string();
    let hash = hash_parts(&[b"vacant:", plot_id.as_bytes(), b":", iso.as_bytes()]);
    unit_interval(u64_prefix(&hash)) < rate
}

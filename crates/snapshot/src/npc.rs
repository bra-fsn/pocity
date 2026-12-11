//! NPC vacancy summaries.
//!
//! Counts and rents come from [`terra_core::economy::npc::npc_plot_state`]
//! and [`terra_core::economy::value::unit_rent_per_day`]. A missing config
//! bundle still counts units with the domain formula and a 60 m² unit, and
//! omits the rent.

use chrono::{DateTime, NaiveDate, Offset, Utc};
use chrono_tz::Tz;
use terra_core::cel::CompiledBundle;
use terra_core::domain::{Coins, PlotId, PlotKind};
use terra_core::economy::inputs::{CityFacts, PlotFacts};
use terra_core::economy::npc::{self, npc_plot_state};
use terra_core::economy::travel::haversine_km;
use terra_core::economy::value::{self, unit_rent_per_day};
use terra_core::reality::RealitySnapshot;

use crate::source::{CityRecord, NpcBuilding};

/// One NPC building's vacant units for a local date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vacancy {
    /// Plot the units belong to.
    pub plot_id: String,
    /// Vacant units.
    pub units: u32,
    /// Unit rent per day, centi-coins, when the value formula ran.
    pub rent_centi: Option<i64>,
}

/// City facts the value formula reads, using config defaults when the city has no state row.
#[must_use]
pub fn city_facts(
    record: &CityRecord,
    bundle: Option<&CompiledBundle>,
    hour: DateTime<Utc>,
) -> CityFacts {
    let vacancy_default = bundle.map_or(0.05, |item| item.bundle().housing.vacancy.base_rate);
    let property_default = bundle.map_or(0.006, |item| {
        item.bundle().economy.default_taxes.property_rate_per_year
    });
    let sales_default = bundle.map_or(0.08, |item| item.bundle().economy.default_taxes.sales_rate);
    let (vacancy, price, wage, property, sales, members) = record.state.as_ref().map_or(
        (
            vacancy_default,
            1.0,
            1.0,
            property_default,
            sales_default,
            0_i64,
        ),
        |state| {
            (
                state.vacancy_rate,
                state.price_index,
                state.wage_index,
                state.property_tax_rate,
                state.sales_tax_rate,
                i64::from(state.members),
            )
        },
    );
    CityFacts {
        population: record.population.map(f64::from),
        area_km2: if record.area_km2.is_finite() {
            record.area_km2
        } else {
            0.0
        },
        members: members_f64(members),
        price_index: finite_or(price, 1.0),
        wage_index: finite_or(wage, 1.0),
        vacancy_rate: finite_or(vacancy, vacancy_default),
        property_tax_rate: finite_or(property, property_default),
        sales_tax_rate: finite_or(sales, sales_default),
        country: record.country.clone(),
        utc_offset_secs: utc_offset_secs(&record.tz, hour),
    }
}

/// Vacancy rows for `buildings`. A failed value formula omits the rent and still counts units.
#[must_use]
pub fn vacancies_for(
    buildings: &[NpcBuilding],
    city: &CityFacts,
    center: (f64, f64),
    reality: Option<&RealitySnapshot>,
    bundle: Option<&CompiledBundle>,
    date: NaiveDate,
) -> Vec<Vacancy> {
    buildings
        .iter()
        .filter_map(|building| vacancy_for(building, city, center, reality, bundle, date))
        .collect()
}

fn vacancy_for(
    building: &NpcBuilding,
    city: &CityFacts,
    center: (f64, f64),
    reality: Option<&RealitySnapshot>,
    bundle: Option<&CompiledBundle>,
    date: NaiveDate,
) -> Option<Vacancy> {
    let plot = plot_facts(building, center)?;
    if let (Some(bundle), Some(reality)) = (bundle, reality) {
        match npc_plot_state(&plot, city, reality, date, bundle) {
            Ok(state) => {
                let rent_centi =
                    unit_rent_per_day(state.rent_per_day, &plot, &bundle.bundle().housing)
                        .ok()
                        .map(Coins::centi);
                return Some(Vacancy {
                    plot_id: building.plot_id.clone(),
                    units: state.vacant_units,
                    rent_centi,
                });
            }
            Err(err) => {
                tracing::warn!(
                    plot_id = %building.plot_id,
                    error = %err,
                    "npc plot state failed"
                );
            }
        }
    }
    let units = fallback_units(building, &plot, city, bundle, date);
    Some(Vacancy {
        plot_id: building.plot_id.clone(),
        units,
        rent_centi: None,
    })
}

fn plot_facts(building: &NpcBuilding, center: (f64, f64)) -> Option<PlotFacts> {
    let plot_id = PlotId::new(building.plot_id.clone()).ok()?;
    let kind = building.kind.parse::<PlotKind>().unwrap_or(PlotKind::Other);
    if !matches!(kind, PlotKind::Residential | PlotKind::Mixed) {
        return None;
    }
    let distance = haversine_km((building.lon, building.lat), center).unwrap_or(0.0);
    Some(PlotFacts {
        plot_id,
        area_m2: finite_or(building.area_m2, 0.0),
        height_m: finite_opt(building.height_m),
        levels: f64::from(building.levels.max(1)),
        kind,
        condition: 1.0,
        damage: 0.0,
        floors_added: 0.0,
        quality_level: 0.0,
        slope_deg: finite_opt(building.slope_deg),
        distance_to_center_km: distance,
        lon: building.lon,
        lat: building.lat,
        business_category: None,
        player_operated: false,
    })
}

fn fallback_units(
    building: &NpcBuilding,
    plot: &PlotFacts,
    city: &CityFacts,
    bundle: Option<&CompiledBundle>,
    date: NaiveDate,
) -> u32 {
    let Some(bundle) = bundle else {
        let units = units_in_building(plot.area_m2, plot.levels, 60.0);
        return npc_vacant_units(&building.plot_id, units, city.vacancy_rate, date).min(units);
    };
    let cfg = &bundle.bundle().housing;
    let Ok(units) = value::units_in_building(plot, cfg) else {
        return 0;
    };
    npc::npc_vacant_units(plot, city, date, cfg)
        .unwrap_or(0)
        .min(units)
}

/// `max(1, floor(area_m2 × max(1, levels) × 0.8 / unit_area_m2))`.
#[must_use]
pub fn units_in_building(area_m2: f64, levels: f64, unit_area_m2: f64) -> u32 {
    if !area_m2.is_finite() || !levels.is_finite() || unit_area_m2 <= 0.0 {
        return 1;
    }
    let raw = (area_m2 * levels.max(1.0) * 0.8 / unit_area_m2).floor();
    floor_units(raw).max(1)
}

/// `round(units × vacancy_rate)`, and at least 1 when the seeded roll says vacant.
#[must_use]
pub fn npc_vacant_units(plot_id: &str, units: u32, vacancy_rate: f64, date: NaiveDate) -> u32 {
    let rate = if vacancy_rate.is_finite() {
        vacancy_rate.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let rounded = floor_units((f64::from(units) * rate).round());
    if seeded_vacant(plot_id, date, rate) {
        rounded.max(1).min(units)
    } else {
        rounded.min(units)
    }
}

fn seeded_vacant(plot_id: &str, date: NaiveDate, rate: f64) -> bool {
    if !rate.is_finite() || rate <= 0.0 {
        return false;
    }
    if rate >= 1.0 {
        return true;
    }
    let iso = date.format("%Y-%m-%d").to_string();
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"vacant:");
    hasher.update(plot_id.as_bytes());
    hasher.update(b":");
    hasher.update(iso.as_bytes());
    let hash = hasher.finalize();
    let Some(prefix) = hash.as_bytes().get(..8) else {
        return false;
    };
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(prefix);
    unit_interval(u64::from_le_bytes(bytes)) < rate
}

/// Top 53 bits of `n` as a fraction in `[0, 1)`.
fn unit_interval(n: u64) -> f64 {
    let top = n >> 11;
    let lo = u32::try_from(top & 0xFFFF_FFFF).unwrap_or(0);
    let hi = u32::try_from(top >> 32).unwrap_or(0);
    let value = f64::from(hi).mul_add(4_294_967_296.0, f64::from(lo));
    value / 9_007_199_254_740_992.0
}

/// Floor of a non-negative finite value, capped at one million units.
fn floor_units(value: f64) -> u32 {
    const LIMIT: u32 = 1_000_000;
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    if value >= f64::from(LIMIT) {
        return LIMIT;
    }
    let mut lo = 0_u32;
    let mut hi = LIMIT;
    while lo + 1 < hi {
        let mid = lo.midpoint(hi);
        if f64::from(mid) <= value {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// Members as `f64` without a narrowing cast.
#[must_use]
pub fn members_f64(members: i64) -> f64 {
    let clipped = u32::try_from(members.max(0)).unwrap_or(u32::MAX);
    f64::from(clipped)
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

fn finite_opt(value: Option<f64>) -> f64 {
    value.filter(|item| item.is_finite()).unwrap_or(0.0)
}

fn utc_offset_secs(tz_name: &str, hour: DateTime<Utc>) -> i32 {
    tz_name.parse::<Tz>().ok().map_or(0, |tz| {
        hour.with_timezone(&tz).offset().fix().local_minus_utc()
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn unit_count_matches_the_domain_formula() {
        assert_eq!(units_in_building(120.0, 1.0, 60.0), 1);
        assert_eq!(units_in_building(1_000.0, 5.0, 60.0), 66);
        assert_eq!(units_in_building(10.0, 1.0, 60.0), 1);
    }

    #[test]
    fn vacant_units_follow_the_rate_and_the_seed() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 10).expect("date");
        assert_eq!(npc_vacant_units("w1", 10, 0.0, date), 0);
        assert_eq!(npc_vacant_units("w1", 10, 1.0, date), 10);
        let once = npc_vacant_units("w24435121", 1, 0.05, date);
        let twice = npc_vacant_units("w24435121", 1, 0.05, date);
        assert_eq!(once, twice);
        assert!(once <= 1);
    }

    #[test]
    fn missing_bundle_omits_rent_and_counts_units() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 10).expect("date");
        let building = NpcBuilding {
            plot_id: String::from("w24435121"),
            area_m2: 1_000.0,
            levels: 5,
            kind: String::from("residential"),
            lon: 19.05,
            lat: 47.5,
            height_m: None,
            slope_deg: None,
        };
        let city = CityFacts {
            population: Some(10_000.0),
            area_km2: 525.0,
            members: 1.0,
            price_index: 1.0,
            wage_index: 1.0,
            vacancy_rate: 1.0,
            property_tax_rate: 0.006,
            sales_tax_rate: 0.08,
            country: String::from("HU"),
            utc_offset_secs: 3600,
        };
        let rows = vacancies_for(&[building], &city, (19.04, 47.49), None, None, date);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].units, 66);
        assert_eq!(rows[0].rent_centi, None);
    }
}

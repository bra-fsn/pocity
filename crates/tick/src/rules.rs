//! Adapters between the tick's row types and the `terra-core::economy` rules.
//!
//! The formulas live in `terra-core`. What stays here is glue that core does
//! not offer: the tick's row types (`i16` levels, bare need triples), the
//! min-wage floor, the homeless productivity multiplier, and the sleep-window
//! test (core's `hour_in_window` is private). Anything core exports is
//! called from the stages directly.

use chrono::NaiveDate;
use terra_core::cel::CompiledBundle;
use terra_core::config::HourWindow;
use terra_core::domain::{AccountId, Coins, Familiarity, Housing, Mood, Needs, Seniority, Traits};
use terra_core::economy::error::EconomyError;
use terra_core::economy::inputs::AvatarFacts;
use terra_core::economy::{bond, needs as core_needs, wages};
use terra_core::reality::RealitySnapshot;
use uuid::Uuid;

/// Whether `local_hour` sits in a window. A window that wraps midnight includes both sides.
#[must_use]
pub fn hour_in_window(local_hour: u8, window: HourWindow) -> bool {
    let start = window.start();
    let end = window.end();
    if start == end {
        return false;
    }
    if start < end {
        local_hour >= start && local_hour < end
    } else {
        local_hour >= start || local_hour < end
    }
}

/// Default profession work window, weekdays only. Holidays are not work days.
#[must_use]
pub fn in_work_hours(local_hour: u8, weekday: u8, holiday: bool, bundle: &CompiledBundle) -> bool {
    let hours = &bundle.bundle().professions.work_hours;
    if holiday || !hours.days.contains(&weekday) {
        return false;
    }
    local_hour >= hours.start && local_hour < hours.end
}

/// Facts for the CEL formulas that read needs only (productivity, mood).
#[must_use]
pub fn needs_facts(needs: Needs, housing: Housing) -> AvatarFacts {
    avatar_facts(
        AccountId::from_uuid(Uuid::nil()),
        needs,
        housing,
        Traits::default(),
        Vec::new(),
    )
}

/// Facts for one avatar. `profession` and the budget are not read by any shipped formula.
#[must_use]
pub fn avatar_facts(
    account_id: AccountId,
    needs: Needs,
    housing: Housing,
    traits: Traits,
    hobbies: Vec<terra_core::domain::Hobby>,
) -> AvatarFacts {
    AvatarFacts {
        account_id,
        needs,
        traits,
        seniority_mult: 1.0,
        housing,
        budget_left: 0.0,
        hobbies,
        profession: String::new(),
    }
}

/// Hourly wage in centi-coins, at least the statutory minimum for the city.
///
/// Core's `hourly_wage` (reference wage x seniority x wage index x
/// productivity) is the base. A profession whose major group is missing from the
/// snapshot pays the minimum wage, and no wage is below it.
///
/// # Errors
///
/// [`EconomyError`] when the profession is unknown or an amount is not finite.
pub fn hourly_wage(
    profession: &str,
    seniority: Seniority,
    reality: &RealitySnapshot,
    wage_index: f64,
    productivity: f64,
    bundle: &CompiledBundle,
) -> Result<Coins, EconomyError> {
    let floor = wages::min_wage(reality, wage_index)?;
    let base = match wages::hourly_wage(
        profession,
        seniority,
        reality,
        wage_index,
        productivity,
        &bundle.bundle().professions,
    ) {
        Ok(wage) => wage,
        Err(EconomyError::MissingReality(_)) => floor,
        Err(err) => return Err(err),
    };
    Ok(if base.centi() < floor.centi() {
        floor
    } else {
        base
    })
}

/// Productivity from `needs.productivity_expr`; the homeless multiplier is applied here.
///
/// # Errors
///
/// Returns an error when the formula fails, is not finite, or is negative.
pub fn productivity(
    needs: Needs,
    housing: Housing,
    bundle: &CompiledBundle,
) -> anyhow::Result<f64> {
    let mut value = core_needs::productivity(&needs_facts(needs, housing), bundle)?;
    if housing == Housing::Homeless {
        value *= bundle.bundle().housing.homeless.productivity_mult;
    }
    if !value.is_finite() || value < 0.0 {
        anyhow::bail!("productivity formula returned {value}");
    }
    Ok(value)
}

/// First matching mood rule, or [`Mood::Content`] when none matches or a rule fails.
#[must_use]
pub fn mood(needs: Needs, bundle: &CompiledBundle) -> Mood {
    core_needs::mood(&needs_facts(needs, Housing::Renter), bundle).unwrap_or(Mood::Content)
}

/// Familiarity level 0..=3 from the visit count.
#[must_use]
pub fn familiarity_level(visits: u32, bundle: &CompiledBundle) -> i16 {
    match bond::familiarity_level(visits, &bundle.bundle().bond) {
        Familiarity::New => 0,
        Familiarity::Known => 1,
        Familiarity::Regular => 2,
        Familiarity::Favourite => 3,
    }
}

/// Friendship level: one step per threshold the meet count has reached.
#[must_use]
pub fn friendship_level(meets: u32, bundle: &CompiledBundle) -> i16 {
    i16::try_from(bond::friendship_level(meets, &bundle.bundle().bond)).unwrap_or(i16::MAX)
}

/// True when `have` contains every passport stamp. An empty stamp list is never complete.
#[must_use]
pub fn passport_complete(
    have: &std::collections::HashSet<String>,
    bundle: &CompiledBundle,
) -> bool {
    let cfg = &bundle.bundle().bond;
    !cfg.passport.stamps.is_empty() && bond::passport_complete(have.iter().map(String::as_str), cfg)
}

/// Haversine distance in metres (core's kilometres times 1,000).
#[must_use]
pub fn distance_m(lon1: f64, lat1: f64, lon2: f64, lat2: f64) -> f64 {
    terra_core::economy::travel::haversine_km((lon1, lat1), (lon2, lat2))
        .map_or(f64::INFINITY, |km| km * 1_000.0)
}

/// Seed for a routine place pick: `blake3("account|date|slot")`.
#[must_use]
pub fn pick_seed(account: Uuid, date: NaiveDate, slot: &str) -> [u8; 32] {
    let text = format!("{account}|{date}|{slot}");
    *blake3::hash(text.as_bytes()).as_bytes()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn bundle() -> CompiledBundle {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let raw = terra_core::config::Bundle::load_dir(&dir).expect("config");
        CompiledBundle::compile(&raw).expect("compile")
    }

    #[test]
    fn wage_never_falls_below_the_minimum() {
        let bundle = bundle();
        let reality = RealitySnapshot::sample();
        let floor = wages::min_wage(&reality, 1.0).expect("floor");
        let tiny =
            hourly_wage("clerk", Seniority::Junior, &reality, 1.0, 0.0, &bundle).expect("wage");
        assert_eq!(tiny.centi(), floor.centi());
        let full =
            hourly_wage("clerk", Seniority::Senior, &reality, 1.0, 1.0, &bundle).expect("wage");
        assert!(full.centi() >= floor.centi());
    }

    #[test]
    fn homeless_productivity_is_scaled_and_mood_falls_back() {
        let bundle = bundle();
        let full = Needs {
            food: 100.0,
            rest: 100.0,
            fun: 100.0,
        };
        let home = productivity(full, Housing::Owner, &bundle).expect("owner");
        let street = productivity(full, Housing::Homeless, &bundle).expect("homeless");
        assert!((home - 1.0).abs() < 1e-9);
        assert!(street < home);
        assert_eq!(mood(full, &bundle), Mood::Happy);
    }

    #[test]
    fn levels_and_distance_follow_core() {
        let bundle = bundle();
        assert_eq!(familiarity_level(0, &bundle), 0);
        assert_eq!(familiarity_level(1_000, &bundle), 3);
        assert_eq!(friendship_level(0, &bundle), 0);
        assert!(friendship_level(1_000, &bundle) >= 1);
        let metres = distance_m(19.04, 47.5, 19.04, 47.51);
        assert!((metres - 1_111.9).abs() < 5.0, "{metres}");
        assert!(!passport_complete(
            &std::collections::HashSet::new(),
            &bundle
        ));
    }

    #[test]
    fn sleep_window_wraps_midnight() {
        let bundle = bundle();
        let window = bundle.bundle().needs.sleep.hours;
        assert!(hour_in_window(23, window));
        assert!(hour_in_window(3, window));
        assert!(!hour_in_window(12, window));
    }
}

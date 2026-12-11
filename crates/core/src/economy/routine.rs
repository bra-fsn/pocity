//! Daily routine: the schedule, place weights, and the two choices.
//!
//! Place picks use `ChaCha8Rng` seeded from the account, the local date, and
//! the slot. The same seed returns the same index.

use chrono::{Datelike, NaiveDate};

use rand::rngs::ChaCha8Rng;
use rand::{RngExt, SeedableRng};

use crate::cel::CompiledBundle;
use crate::config::RoutineConfig;
use crate::domain::{AccountId, ActivityKind, DailySlot};

use super::error::EconomyError;
use super::inputs::{AvatarFacts, HourFacts, WeatherSample};
use super::util::hash_parts;

/// A place the routine may visit.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaceOption {
    /// Category id, civic kind, `park`, or `viewpoint`.
    pub kind: String,
    /// Walking distance in metres.
    pub distance_m: f64,
    /// `true` when the place is indoors.
    pub indoor: bool,
    /// Visits so far, used as familiarity.
    pub visits: u32,
}

/// Activity whose block contains `local_hour`.
///
/// Weekdays 1 through 5 use `routine.weekday`. Saturday, Sunday, and any
/// other value use `routine.weekend`. Hours before the first block continue
/// the last block, so midnight stays asleep when sleep starts at 23.
#[must_use]
pub fn activity_at(local_hour: u8, weekday: u8, cfg: &RoutineConfig) -> ActivityKind {
    let blocks = if (1..=5).contains(&weekday) {
        cfg.weekday.as_slice()
    } else {
        cfg.weekend.as_slice()
    };
    block_at(local_hour, blocks)
}

/// [`activity_at`] with holidays forced onto the weekend template.
#[must_use]
pub fn activity_on(hour: &HourFacts, cfg: &RoutineConfig) -> ActivityKind {
    let weekday = if hour.is_holiday { 6 } else { hour.weekday };
    activity_at(hour.local, weekday, cfg)
}

fn block_at(local_hour: u8, blocks: &[crate::config::RoutineBlock]) -> ActivityKind {
    let Some(first) = blocks.first() else {
        return ActivityKind::Sleep;
    };
    if local_hour < first.from {
        return blocks
            .last()
            .map_or(ActivityKind::Sleep, |block| block.kind);
    }
    let mut chosen = first.kind;
    for block in blocks {
        if block.from <= local_hour {
            chosen = block.kind;
        }
    }
    chosen
}

/// Local hour fields, including the holiday flag for `country`.
///
/// Holiday lists are `MM-DD` strings. An unknown country uses the `default`
/// list. `weekday` is Monday = 1.
#[must_use]
pub fn hour_facts(
    date: NaiveDate,
    local_hour: u8,
    country: &str,
    cfg: &RoutineConfig,
) -> HourFacts {
    HourFacts {
        local: local_hour,
        weekday: weekday_number(date),
        is_holiday: is_holiday(country, date, cfg),
    }
}

/// `true` when `date` is a fixed holiday for `country`.
#[must_use]
pub fn is_holiday(country: &str, date: NaiveDate, cfg: &RoutineConfig) -> bool {
    let key = format!("{:02}-{:02}", date.month(), date.day());
    let list = cfg
        .holidays
        .get(country)
        .or_else(|| cfg.holidays.get("default"));
    list.is_some_and(|days| days.iter().any(|day| day == &key))
}

fn weekday_number(date: NaiveDate) -> u8 {
    u8::try_from(date.weekday().number_from_monday()).unwrap_or(1)
}

/// 32-byte seed for [`pick_place`]: account id, ISO date, slot name.
#[must_use]
pub fn choice_seed(account: AccountId, date: NaiveDate, slot: DailySlot) -> [u8; 32] {
    let iso = date.format("%Y-%m-%d").to_string();
    hash_parts(&[
        account.as_uuid().as_bytes(),
        iso.as_bytes(),
        slot.as_str().as_bytes(),
    ])
}

/// Weighted index of one place, or `None` when every weight is 0.
///
/// Weights multiply distance (`exp(-metres/800)`), trait affinity, a hobby
/// match, familiarity, and the indoor rule. `seed` is the `ChaCha8Rng` key.
///
/// # Errors
///
/// [`EconomyError`] when the indoor predicate fails.
pub fn pick_place(
    candidates: &[PlaceOption],
    avatar: &AvatarFacts,
    weather: &WeatherSample,
    seed: &[u8; 32],
    bundle: &CompiledBundle,
) -> Result<Option<usize>, EconomyError> {
    if candidates.is_empty() {
        return Ok(None);
    }
    let indoor = prefers_indoor(weather, bundle)?;
    let weights = weights(candidates, avatar, indoor, bundle);
    let mut rng = ChaCha8Rng::from_seed(*seed);
    Ok(weighted_index(&weights, &mut rng))
}

/// Up to `bond.choices.options` distinct places, best weight first in draw order.
///
/// The draw is one `ChaCha8Rng` stream seeded by [`choice_seed`], without
/// putting a chosen index back.
///
/// # Errors
///
/// [`EconomyError`] when the indoor predicate fails.
pub fn daily_choice_options(
    candidates: &[PlaceOption],
    avatar: &AvatarFacts,
    weather: &WeatherSample,
    date: NaiveDate,
    slot: DailySlot,
    bundle: &CompiledBundle,
) -> Result<Vec<usize>, EconomyError> {
    let want = usize::try_from(bundle.bundle().bond.choices.options).unwrap_or(3);
    if candidates.is_empty() || want == 0 {
        return Ok(Vec::new());
    }
    let indoor = prefers_indoor(weather, bundle)?;
    let mut weights = weights(candidates, avatar, indoor, bundle);
    let seed = choice_seed(avatar.account_id, date, slot);
    let mut rng = ChaCha8Rng::from_seed(seed);
    let mut chosen = Vec::with_capacity(want.min(candidates.len()));
    for _ in 0..want {
        let Some(index) = weighted_index(&weights, &mut rng) else {
            break;
        };
        weights[index] = 0.0;
        chosen.push(index);
    }
    Ok(chosen)
}

fn prefers_indoor(weather: &WeatherSample, bundle: &CompiledBundle) -> Result<bool, EconomyError> {
    Ok(bundle
        .indoor_when()
        .eval_bool(&weather.to_cel(crate::cel::Ctx::new()))?)
}

fn weights(
    candidates: &[PlaceOption],
    avatar: &AvatarFacts,
    indoor: bool,
    bundle: &CompiledBundle,
) -> Vec<f64> {
    let bond = &bundle.bundle().bond;
    let hobbies = &bundle.bundle().routine.hobby_places;
    candidates
        .iter()
        .map(|place| {
            let distance = (-place.distance_m.max(0.0) / 800.0).exp();
            let trait_bonus = bond
                .trait_affinity
                .get(&place.kind)
                .map_or(1.0, |kind| 1.0 + f64::from(avatar.traits.get(*kind)));
            let hobby_bonus = if avatar
                .hobbies
                .iter()
                .any(|hobby| hobbies.get(*hobby).iter().any(|kind| kind == &place.kind))
            {
                1.5
            } else {
                1.0
            };
            let familiar = 1.0 + 0.02 * f64::from(place.visits.min(50));
            let setting = if indoor {
                if place.indoor { 3.0 } else { 0.25 }
            } else if place.indoor {
                1.0
            } else {
                1.2
            };
            let weight = distance * trait_bonus * hobby_bonus * familiar * setting;
            if weight.is_finite() && weight > 0.0 {
                weight
            } else {
                0.0
            }
        })
        .collect()
}

fn weighted_index(weights: &[f64], rng: &mut ChaCha8Rng) -> Option<usize> {
    let total: f64 = weights.iter().copied().sum();
    if total <= 0.0 {
        return None;
    }
    let mut draw = rng.random_range(0.0..total);
    for (index, weight) in weights.iter().copied().enumerate() {
        if weight <= 0.0 {
            continue;
        }
        if draw < weight {
            return Some(index);
        }
        draw -= weight;
    }
    weights.iter().rposition(|weight| *weight > 0.0)
}

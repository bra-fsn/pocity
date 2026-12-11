//! Familiarity, friendship, and the city passport.
//!
//! Levels are counts of visits or meetings. Thresholds come from `bond.yaml`.

use crate::config::BondConfig;
use crate::domain::Familiarity;

/// Familiarity from a visit count.
///
/// Below `known` is [`Familiarity::New`]. Higher thresholds win.
#[must_use]
pub fn familiarity_level(visits: u32, cfg: &BondConfig) -> Familiarity {
    let steps = &cfg.familiarity_thresholds;
    if visits >= steps.favourite {
        Familiarity::Favourite
    } else if visits >= steps.regular {
        Familiarity::Regular
    } else if visits >= steps.known {
        Familiarity::Known
    } else {
        Familiarity::New
    }
}

/// How many friendship thresholds `meets` has reached.
///
/// The shipped list is `[3, 10]`, so the result is 0, 1, or 2.
#[must_use]
pub fn friendship_level(meets: u32, cfg: &BondConfig) -> u32 {
    u32::try_from(
        cfg.friendship
            .levels
            .iter()
            .filter(|level| meets >= **level)
            .count(),
    )
    .unwrap_or(0)
}

/// `true` when `stamps` contains every id in `bond.passport.stamps`.
#[must_use]
pub fn passport_complete<'a>(stamps: impl IntoIterator<Item = &'a str>, cfg: &BondConfig) -> bool {
    let have: Vec<&str> = stamps.into_iter().collect();
    cfg.passport
        .stamps
        .iter()
        .all(|stamp| have.contains(&stamp.as_str()))
}

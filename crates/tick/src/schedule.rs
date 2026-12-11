//! Pure scheduler decisions: which game hour is ready, and which hours to catch up.

use std::collections::HashSet;

use chrono::{DateTime, TimeDelta, Utc};
use terra_core::domain::GameHour;

/// The game hour whose interval has ended, plus the 30 second grace.
///
/// When game time is `H + 1h + 30s`, the hour to run is `H`.
#[must_use]
pub fn hour_to_process(now: DateTime<Utc>) -> GameHour {
    let shifted = now - TimeDelta::seconds(3_600 + 30);
    GameHour::containing(shifted)
}

/// The previous game hour, if it is representable.
#[must_use]
pub fn previous_hour(hour: GameHour) -> Option<GameHour> {
    hour.start()
        .checked_sub_signed(TimeDelta::hours(1))
        .map(GameHour::containing)
}

/// Hours in `(latest - 24h, latest]` that are not done, from `earliest` forward.
///
/// `done` contains hours whose `tick_runs` row is `done`. The result is oldest first.
#[must_use]
pub fn catch_up(latest: GameHour, earliest: GameHour, done: &HashSet<GameHour>) -> Vec<GameHour> {
    let mut window = Vec::with_capacity(24);
    let mut cursor = latest;
    for _ in 0..24 {
        window.push(cursor);
        match previous_hour(cursor) {
            Some(prev) => cursor = prev,
            None => break,
        }
    }
    window.reverse();
    window
        .into_iter()
        .filter(|hour| *hour >= earliest && !done.contains(hour))
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn hour(y: i32, m: u32, d: u32, h: u32) -> GameHour {
        GameHour::containing(
            Utc.with_ymd_and_hms(y, m, d, h, 0, 0)
                .single()
                .expect("hour"),
        )
    }

    #[test]
    fn grace_waits_until_thirty_seconds_after_the_hour() {
        let ready = Utc
            .with_ymd_and_hms(2026, 5, 1, 14, 0, 30)
            .single()
            .expect("ready");
        let early = Utc
            .with_ymd_and_hms(2026, 5, 1, 14, 0, 29)
            .single()
            .expect("early");
        assert_eq!(hour_to_process(ready), hour(2026, 5, 1, 13));
        assert_eq!(hour_to_process(early), hour(2026, 5, 1, 12));
    }

    #[test]
    fn catch_up_is_oldest_first_and_capped() {
        let latest = hour(2026, 5, 2, 12);
        let earliest = hour(2026, 5, 2, 10);
        let mut done = HashSet::new();
        done.insert(hour(2026, 5, 2, 11));
        let hours = catch_up(latest, earliest, &done);
        assert_eq!(hours, vec![hour(2026, 5, 2, 10), hour(2026, 5, 2, 12)]);
    }
}

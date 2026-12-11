//! Per-city ring of recent public events, rebuilt from the `EVENTS` stream.

use std::collections::{HashMap, VecDeque};

use chrono::{DateTime, TimeDelta, Utc};

use crate::model::PublicEvent;

/// How many events a city snapshot keeps.
pub const RING_LIMIT: usize = 50;

/// Window named by `events_24h`.
pub const WINDOW_HOURS: i64 = 24;

/// In-memory rings, one deque per city. The back is the newest event.
#[derive(Debug, Default, Clone)]
pub struct EventLog {
    by_city: HashMap<i64, VecDeque<PublicEvent>>,
}

impl EventLog {
    /// Empty log.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Pushes `event`, dropping the oldest past [`RING_LIMIT`].
    pub fn push(&mut self, city_id: i64, event: PublicEvent) {
        let ring = self.by_city.entry(city_id).or_default();
        ring.push_back(event);
        while ring.len() > RING_LIMIT {
            ring.pop_front();
        }
    }

    /// Newest events in the 24 hours ending at `now`, oldest first, capped at 50.
    #[must_use]
    pub fn events_24h(&self, city_id: i64, now: DateTime<Utc>) -> Vec<PublicEvent> {
        let Some(ring) = self.by_city.get(&city_id) else {
            return Vec::new();
        };
        let Some(start) = now.checked_sub_signed(TimeDelta::hours(WINDOW_HOURS)) else {
            return Vec::new();
        };
        ring.iter()
            .filter(|event| event.time >= start && event.time <= now)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn event(hour: u32) -> PublicEvent {
        PublicEvent {
            kind: "stamp".to_owned(),
            plot: Some("w1".to_owned()),
            time: DateTime::parse_from_rfc3339(&format!("2026-12-10T{hour:02}:00:00Z"))
                .expect("time")
                .with_timezone(&Utc),
        }
    }

    #[test]
    fn ring_keeps_the_newest_fifty_inside_a_day() {
        let mut log = EventLog::new();
        for n in 0..60 {
            let mut item = event(0);
            item.time += TimeDelta::minutes(i64::from(n));
            item.kind = format!("k{n}");
            log.push(1, item);
        }
        let now = DateTime::parse_from_rfc3339("2026-12-10T02:00:00Z")
            .expect("now")
            .with_timezone(&Utc);
        let window = log.events_24h(1, now);
        assert_eq!(window.len(), 50);
        assert_eq!(window.first().expect("first").kind, "k10");
        assert_eq!(window.last().expect("last").kind, "k59");
        assert_eq!(log.events_24h(2, now).len(), 0);
    }
}

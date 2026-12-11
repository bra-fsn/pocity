//! The game hour.

use std::fmt;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A UTC timestamp truncated to the hour.
///
/// The tick for hour `H` covers `[H, H + 1h)` and runs just after `H + 1h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GameHour(DateTime<Utc>);

impl GameHour {
    /// Truncates `ts` to the start of its UTC hour.
    ///
    /// # Panics
    ///
    /// Panics if the truncated timestamp cannot be represented. A `DateTime`
    /// that was constructed successfully stays inside the representable range
    /// after truncation to the hour.
    #[must_use]
    pub fn containing(ts: DateTime<Utc>) -> Self {
        let hours = ts.timestamp().div_euclid(3600);
        let hour_secs = hours
            .checked_mul(3600)
            .expect("hour truncation of a valid timestamp stays in i64");
        let truncated = DateTime::<Utc>::from_timestamp(hour_secs, 0)
            .expect("truncated hour timestamp is in range");
        Self(truncated)
    }

    /// Start of the hour, inclusive.
    #[must_use]
    pub const fn start(self) -> DateTime<Utc> {
        self.0
    }

    /// Start of the next hour, the exclusive end of this tick's interval.
    #[must_use]
    pub fn end(self) -> Option<DateTime<Utc>> {
        self.0.checked_add_signed(TimeDelta::hours(1))
    }

    /// The following hour, if it is still representable.
    #[must_use]
    pub fn next(self) -> Option<Self> {
        self.end().map(Self)
    }
}

impl fmt::Display for GameHour {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl Serialize for GameHour {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for GameHour {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let ts = DateTime::<Utc>::deserialize(deserializer)?;
        Ok(Self::containing(ts))
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn truncates_to_the_hour() {
        let ts = Utc
            .with_ymd_and_hms(2026, 5, 1, 13, 45, 9)
            .single()
            .expect("timestamp");
        let hour = GameHour::containing(ts);
        assert_eq!(
            hour.start(),
            Utc.with_ymd_and_hms(2026, 5, 1, 13, 0, 0)
                .single()
                .expect("hour start")
        );
        assert_eq!(
            hour.end().expect("next hour"),
            Utc.with_ymd_and_hms(2026, 5, 1, 14, 0, 0)
                .single()
                .expect("hour end")
        );
    }
}

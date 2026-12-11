//! The game clock shared by the API and the tick.
//!
//! Every "now" in those processes must come from here, never `Utc::now()`
//! directly. With `TICK_ACCELERATION` above 1, game time runs that many
//! times faster from `TICK_EPOCH`.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use thiserror::Error;

use crate::domain::GameHour;

/// Failure reading the clock from the environment.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ClockError {
    /// `TICK_ACCELERATION` was missing a positive integer.
    #[error("invalid tick acceleration {0}")]
    Acceleration(String),
    /// Acceleration is above 1 and `TICK_EPOCH` is unset.
    #[error("tick epoch is required when acceleration is above 1")]
    MissingEpoch,
    /// `TICK_EPOCH` was not an RFC 3339 timestamp.
    #[error("invalid tick epoch")]
    Epoch,
}

/// Shared view of "now" for the API and the tick.
///
/// Acceleration `1` returns wall-clock UTC and ignores the epoch.
/// Otherwise game time is `epoch + (real_now − epoch) × acceleration`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameClock {
    acceleration: u32,
    epoch: Option<DateTime<Utc>>,
}

impl GameClock {
    /// Builds a clock.
    ///
    /// # Errors
    ///
    /// [`ClockError::Acceleration`] when `acceleration` is 0, and
    /// [`ClockError::MissingEpoch`] when acceleration is above 1 and
    /// `epoch` is `None`.
    pub fn new(acceleration: u32, epoch: Option<DateTime<Utc>>) -> Result<Self, ClockError> {
        if acceleration == 0 {
            return Err(ClockError::Acceleration(String::from("0")));
        }
        if acceleration > 1 && epoch.is_none() {
            return Err(ClockError::MissingEpoch);
        }
        Ok(Self {
            acceleration,
            epoch,
        })
    }

    /// Reads `TICK_ACCELERATION` (default 1) and `TICK_EPOCH`.
    ///
    /// `TICK_EPOCH` is required only when acceleration is above 1. It is
    /// an RFC 3339 timestamp.
    ///
    /// # Errors
    ///
    /// [`ClockError`] when the variables are present but unusable.
    pub fn from_env() -> Result<Self, ClockError> {
        let acceleration = std::env::var("TICK_ACCELERATION").unwrap_or_else(|_| String::from("1"));
        let epoch = match std::env::var("TICK_EPOCH") {
            Ok(value) => Some(value),
            Err(std::env::VarError::NotPresent) => None,
            Err(std::env::VarError::NotUnicode(_)) => return Err(ClockError::Epoch),
        };
        Self::from_values(&acceleration, epoch.as_deref())
    }

    /// Parses the same variables `from_env` reads. Exposed so tests do not
    /// mutate the process environment.
    ///
    /// # Errors
    ///
    /// [`ClockError`] when the strings are not a positive integer and an
    /// optional RFC 3339 timestamp.
    pub fn from_values(acceleration: &str, epoch: Option<&str>) -> Result<Self, ClockError> {
        let acceleration = acceleration
            .trim()
            .parse::<u32>()
            .map_err(|_| ClockError::Acceleration(acceleration.to_owned()))?;
        let epoch = match epoch {
            Some(value) => Some(parse_epoch(value)?),
            None => None,
        };
        Self::new(acceleration, epoch)
    }

    /// Configured speed-up. `1` means wall clock.
    #[must_use]
    pub const fn acceleration(self) -> u32 {
        self.acceleration
    }

    /// Epoch used when acceleration is above 1.
    #[must_use]
    pub const fn epoch(self) -> Option<DateTime<Utc>> {
        self.epoch
    }

    /// Game time at this wall-clock instant.
    ///
    /// # Panics
    ///
    /// Panics if acceleration is above 1 and no epoch was configured.
    /// [`Self::new`] rejects that combination.
    #[must_use]
    pub fn game_time_at(self, real_now: DateTime<Utc>) -> DateTime<Utc> {
        if self.acceleration == 1 {
            return real_now;
        }
        let epoch = self
            .epoch
            .expect("epoch is required when acceleration is above 1");
        let elapsed = real_now.signed_duration_since(epoch);
        epoch + scale_delta(elapsed, self.acceleration)
    }

    /// Current game time.
    #[must_use]
    pub fn now(self) -> DateTime<Utc> {
        self.game_time_at(Utc::now())
    }

    /// Game hour containing [`Self::now`].
    #[must_use]
    pub fn current_hour(self) -> GameHour {
        GameHour::containing(self.now())
    }

    /// Wall-clock wait from `real_now` until game time reaches `game_time`.
    ///
    /// A game time that is already in the past yields a zero duration.
    /// The wait is rounded up to the next nanosecond so a sleeper does not
    /// wake before the game time has arrived.
    #[must_use]
    pub fn real_duration_between(
        self,
        game_time: DateTime<Utc>,
        real_now: DateTime<Utc>,
    ) -> Duration {
        let game_now = self.game_time_at(real_now);
        let Ok(game_wait) = game_time.signed_duration_since(game_now).to_std() else {
            return Duration::ZERO;
        };
        if self.acceleration <= 1 {
            return game_wait;
        }
        div_duration(game_wait, self.acceleration)
    }

    /// Wall-clock wait until `game_time`, measured from the real now.
    #[must_use]
    pub fn real_duration_until(self, game_time: DateTime<Utc>) -> Duration {
        self.real_duration_between(game_time, Utc::now())
    }
}

fn parse_epoch(value: &str) -> Result<DateTime<Utc>, ClockError> {
    DateTime::parse_from_rfc3339(value.trim())
        .map(|ts| ts.with_timezone(&Utc))
        .map_err(|_| ClockError::Epoch)
}

fn scale_delta(elapsed: TimeDelta, acceleration: u32) -> TimeDelta {
    let accel = i64::from(acceleration);
    let millis = elapsed.num_milliseconds();
    let scaled = millis.saturating_mul(accel);
    TimeDelta::try_milliseconds(scaled).unwrap_or_else(|| {
        if scaled < 0 {
            TimeDelta::try_milliseconds(i64::MIN / 4).unwrap_or(TimeDelta::zero())
        } else {
            TimeDelta::try_milliseconds(i64::MAX / 4).unwrap_or(TimeDelta::zero())
        }
    })
}

fn div_duration(wait: Duration, acceleration: u32) -> Duration {
    let accel = u64::from(acceleration);
    let secs = wait.as_secs();
    let nanos = u64::from(wait.subsec_nanos());
    let real_secs = secs / accel;
    let rem_secs = secs % accel;
    let total_rem_nanos = rem_secs.saturating_mul(1_000_000_000).saturating_add(nanos);
    let mut extra = total_rem_nanos / accel;
    if total_rem_nanos % accel != 0 {
        extra = extra.saturating_add(1);
    }
    let extra_secs = extra / 1_000_000_000;
    let extra_nanos = extra % 1_000_000_000;
    let nanos_u32 = u32::try_from(extra_nanos).unwrap_or(u32::MAX);
    Duration::new(real_secs.saturating_add(extra_secs), nanos_u32)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn utc(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, 1, hour, minute, 0)
            .single()
            .expect("timestamp")
    }

    #[test]
    fn acceleration_one_is_wall_clock() {
        let clock = GameClock::from_values("1", None).expect("clock");
        let now = utc(12, 30);
        assert_eq!(clock.game_time_at(now), now);
        assert_eq!(
            clock.real_duration_between(utc(12, 31), now),
            Duration::from_secs(60)
        );
    }

    #[test]
    fn acceleration_scales_from_the_epoch() {
        let epoch = utc(0, 0);
        let clock = GameClock::new(24, Some(epoch)).expect("clock");
        let real = utc(1, 0);
        assert_eq!(clock.game_time_at(real), utc(0, 0) + TimeDelta::hours(24));
        let game_target = epoch + TimeDelta::hours(24);
        assert_eq!(
            clock.real_duration_between(game_target, epoch),
            Duration::from_secs(3600)
        );
        assert_eq!(clock.real_duration_between(epoch, real), Duration::ZERO);
    }

    #[test]
    fn epoch_is_required_above_one() {
        assert!(matches!(
            GameClock::from_values("2", None),
            Err(ClockError::MissingEpoch)
        ));
        assert!(GameClock::from_values("0", None).is_err());
        let clock = GameClock::from_values("4", Some("2026-01-01T00:00:00Z")).expect("epoch");
        assert_eq!(clock.acceleration(), 4);
        assert!(clock.epoch().is_some());
    }
}

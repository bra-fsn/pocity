//! Small types shared by several config files.

use serde::{Deserialize, Serialize};

/// Two local hours, serialized as a YAML array `[start, end]`.
///
/// `end` may be less than `start` when the window crosses midnight
/// (`late: [16, 2]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HourWindow(
    /// Start hour, 0–23.
    pub u8,
    /// End hour, 0–23.
    pub u8,
);

impl HourWindow {
    /// Start hour.
    #[must_use]
    pub const fn start(self) -> u8 {
        self.0
    }

    /// End hour.
    #[must_use]
    pub const fn end(self) -> u8 {
        self.1
    }

    /// Both hours are in `0..=23`.
    #[must_use]
    pub const fn is_clock_hour(self) -> bool {
        self.0 <= 23 && self.1 <= 23
    }
}

/// A calendar day without a year, used by election dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonthDay {
    /// Month, 1–12.
    pub month: u8,
    /// Day of month, 1–31.
    pub day: u8,
}

//! Money as integer centi-coins (1 coin = 100), as in the main game.

use serde::{Deserialize, Serialize};

use crate::error::Error;

/// An amount in centi-coins. Never a float.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Coins(pub i64);

impl Coins {
    pub const ZERO: Self = Self(0);

    /// Whole coins to centi-coins.
    #[must_use]
    pub const fn whole(n: i64) -> Self {
        Self(n * 100)
    }

    /// Checked addition.
    ///
    /// # Errors
    /// Returns [`Error::Overflow`] when the sum does not fit.
    pub fn checked_add(self, other: Self) -> Result<Self, Error> {
        self.0.checked_add(other.0).map(Self).ok_or(Error::Overflow)
    }

    /// Checked multiplication by a count.
    ///
    /// # Errors
    /// Returns [`Error::Overflow`] when the product does not fit.
    pub fn times(self, n: i64) -> Result<Self, Error> {
        self.0.checked_mul(n).map(Self).ok_or(Error::Overflow)
    }
}

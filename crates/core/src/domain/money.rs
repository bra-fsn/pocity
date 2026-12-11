//! Integer centi-coins.

use std::fmt;

use thiserror::Error;

/// A coin amount in centi-coins (1 coin = 100).
///
/// Display is the whole-coin count, rounded down (toward −∞). Locale
/// grouping belongs to the client.
///
/// # Examples
///
/// ```
/// use terra_core::domain::Coins;
/// assert_eq!(Coins::from_centi(250).to_string(), "2");
/// assert_eq!(Coins::from_centi(199).to_string(), "1");
/// assert_eq!(Coins::from_centi(-101).to_string(), "-2");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[must_use]
pub struct Coins(i64);

/// Failure of a coin conversion or arithmetic operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MoneyError {
    /// The input was NaN or infinite.
    #[error("non-finite coin amount")]
    NonFinite,
    /// The result does not fit in an `i64` of centi-coins, or it is larger
    /// than the range where every integer is an exact `f64` (2^53).
    #[error("coin amount overflow")]
    Overflow,
}

impl Coins {
    /// Zero coins.
    pub const ZERO: Self = Self(0);

    /// Builds a value from raw centi-coins.
    pub const fn from_centi(centi: i64) -> Self {
        Self(centi)
    }

    /// Raw centi-coins.
    #[must_use]
    pub const fn centi(self) -> i64 {
        self.0
    }

    /// Whole coins, rounded down.
    #[must_use]
    pub const fn whole_coins(self) -> i64 {
        self.0.div_euclid(100)
    }

    /// Coins as a decimal, for CEL and display math.
    ///
    /// Amounts whose centi-coin count is above 2^53 in magnitude are not
    /// exactly representable; those return the nearest `f64`.
    #[must_use]
    pub fn as_coins_f64(self) -> f64 {
        match f64_from_i64_exact(self.0) {
            Ok(centi) => centi / 100.0,
            Err(overflow) => {
                let _ = overflow;
                #[allow(clippy::cast_precision_loss)]
                let centi = self.0 as f64;
                centi / 100.0
            }
        }
    }

    /// Converts a coin amount (not centi-coins) into centi-coins.
    ///
    /// The product with 100 is rounded half to even. Non-finite inputs and
    /// results outside the exact integer range are errors.
    ///
    /// # Errors
    ///
    /// [`MoneyError::NonFinite`] or [`MoneyError::Overflow`].
    pub fn from_coins_f64(coins: f64) -> Result<Self, MoneyError> {
        if !coins.is_finite() {
            return Err(MoneyError::NonFinite);
        }
        round_half_even(coins * 100.0).map(Self)
    }

    /// Checked addition.
    ///
    /// # Errors
    ///
    /// [`MoneyError::Overflow`] when the sum does not fit in `i64`.
    pub const fn checked_add(self, other: Self) -> Result<Self, MoneyError> {
        match self.0.checked_add(other.0) {
            Some(sum) => Ok(Self(sum)),
            None => Err(MoneyError::Overflow),
        }
    }

    /// Checked subtraction.
    ///
    /// # Errors
    ///
    /// [`MoneyError::Overflow`] when the difference does not fit in `i64`.
    pub const fn checked_sub(self, other: Self) -> Result<Self, MoneyError> {
        match self.0.checked_sub(other.0) {
            Some(diff) => Ok(Self(diff)),
            None => Err(MoneyError::Overflow),
        }
    }

    /// Multiplies centi-coins by a dimensionless factor and rounds half to even.
    ///
    /// # Errors
    ///
    /// [`MoneyError::NonFinite`] when `factor` is not finite, or
    /// [`MoneyError::Overflow`] when the rounded product is out of range.
    pub fn checked_mul_f64(self, factor: f64) -> Result<Self, MoneyError> {
        if !factor.is_finite() {
            return Err(MoneyError::NonFinite);
        }
        let centi = f64_from_i64_exact(self.0)?;
        round_half_even(centi * factor).map(Self)
    }
}

impl fmt::Display for Coins {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.whole_coins())
    }
}

/// Largest magnitude at which every integer is an exact `f64`.
const EXACT_INT_LIMIT: f64 = 9_007_199_254_740_992.0;

/// How close a fraction must be to 0.5 before half-to-even snaps it.
const HALF_EPS: f64 = 1e-8;

fn f64_from_i64_exact(value: i64) -> Result<f64, MoneyError> {
    let small = i32::try_from(value);
    if let Ok(small) = small {
        return Ok(f64::from(small));
    }
    if value <= -9_007_199_254_740_992 || value >= 9_007_199_254_740_992 {
        return Err(MoneyError::Overflow);
    }
    #[allow(clippy::cast_precision_loss)]
    let widened = value as f64;
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let round_trip = widened as i64;
    if round_trip == value {
        Ok(widened)
    } else {
        Err(MoneyError::Overflow)
    }
}

fn round_half_even(value: f64) -> Result<i64, MoneyError> {
    if !value.is_finite() {
        return Err(MoneyError::NonFinite);
    }
    if value >= EXACT_INT_LIMIT || value <= -EXACT_INT_LIMIT {
        return Err(MoneyError::Overflow);
    }
    // Snap binary dust around a true half (coin × 100 is not always dyadic).
    let floor = value.floor();
    let frac = value - floor;
    let rounded = if (frac - 0.5).abs() <= HALF_EPS {
        if floor.rem_euclid(2.0) == 0.0 {
            floor
        } else {
            floor + 1.0
        }
    } else if frac > 0.5 {
        floor + 1.0
    } else {
        floor
    };
    if rounded.fract() != 0.0 || rounded >= EXACT_INT_LIMIT || rounded <= -EXACT_INT_LIMIT {
        return Err(MoneyError::Overflow);
    }
    #[allow(clippy::cast_possible_truncation)]
    let centi = rounded as i64;
    Ok(centi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addition_and_overflow() {
        let sum = Coins::from_centi(40)
            .checked_add(Coins::from_centi(2))
            .expect("sum fits");
        assert_eq!(sum.centi(), 42);
        assert!(
            Coins::from_centi(i64::MAX)
                .checked_add(Coins::from_centi(1))
                .is_err()
        );
    }

    #[test]
    fn subtraction_can_go_negative() {
        let diff = Coins::from_centi(1)
            .checked_sub(Coins::from_centi(5))
            .expect("diff fits");
        assert_eq!(diff.centi(), -4);
        assert!(
            Coins::from_centi(i64::MIN)
                .checked_sub(Coins::from_centi(1))
                .is_err()
        );
    }

    #[test]
    fn half_even_multiplication() {
        assert_eq!(
            Coins::from_centi(1)
                .checked_mul_f64(0.5)
                .expect("finite")
                .centi(),
            0
        );
        assert_eq!(
            Coins::from_centi(2)
                .checked_mul_f64(0.5)
                .expect("finite")
                .centi(),
            1
        );
        assert_eq!(
            Coins::from_centi(3)
                .checked_mul_f64(0.5)
                .expect("finite")
                .centi(),
            2
        );
        assert_eq!(
            Coins::from_centi(5)
                .checked_mul_f64(0.5)
                .expect("finite")
                .centi(),
            2
        );
        assert_eq!(
            Coins::from_centi(100)
                .checked_mul_f64(1.5)
                .expect("finite")
                .centi(),
            150
        );
    }

    #[test]
    fn from_coins_scales_by_one_hundred() {
        assert_eq!(Coins::from_coins_f64(1.0).expect("finite").centi(), 100);
        assert_eq!(Coins::from_coins_f64(0.0).expect("finite").centi(), 0);
        assert_eq!(Coins::from_coins_f64(1.5).expect("finite").centi(), 150);
        assert_eq!(Coins::from_coins_f64(-1.5).expect("finite").centi(), -150);
        assert!(Coins::from_coins_f64(f64::NAN).is_err());
        assert!(Coins::from_coins_f64(f64::INFINITY).is_err());
        assert!(Coins::from_centi(1).checked_mul_f64(f64::NAN).is_err());
        assert!(Coins::from_centi(1).checked_mul_f64(f64::INFINITY).is_err());
    }

    #[test]
    fn half_even_on_half_cents() {
        // 1.005 coins = 100.5 centi, and 100 is even.
        let low = Coins::from_coins_f64(1.005).expect("finite");
        assert_eq!(low.centi(), 100);
        // 1.015 coins = 101.5 centi, and 101 is odd, so the result is 102.
        let high = Coins::from_coins_f64(1.015).expect("finite");
        assert_eq!(high.centi(), 102);
    }

    #[test]
    fn display_rounds_down() {
        assert_eq!(Coins::from_centi(250).to_string(), "2");
        assert_eq!(Coins::from_centi(99).to_string(), "0");
        assert_eq!(Coins::from_centi(-1).to_string(), "-1");
        assert_eq!(Coins::from_centi(10_000).as_coins_f64(), 100.0);
    }
}

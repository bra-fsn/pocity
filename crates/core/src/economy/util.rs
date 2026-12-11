//! Numeric helpers shared by the rule modules.

use crate::domain::{Coins, MoneyError};

use super::error::EconomyError;

/// Hours in the 365-day year used by hourly rates (`24 * 365`).
pub(crate) const HOURS_PER_YEAR: u32 = 8_760;

/// Days in the year used by daily rates. Rent and tax use 365, not 365.25.
pub(crate) const DAYS_PER_YEAR: f64 = 365.0;

pub(crate) fn map_money(err: MoneyError) -> EconomyError {
    match err {
        MoneyError::NonFinite => EconomyError::NonFinite,
        MoneyError::Overflow => EconomyError::Invalid(String::from("coin amount overflow")),
    }
}

/// A finite coin amount that is zero or positive.
pub(crate) fn coins_price(value: f64) -> Result<Coins, EconomyError> {
    if !value.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    if value < 0.0 {
        return Err(EconomyError::NegativePrice);
    }
    Coins::from_coins_f64(value).map_err(map_money)
}

pub(crate) fn scale(amount: Coins, factor: f64) -> Result<Coins, EconomyError> {
    if !factor.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    amount.checked_mul_f64(factor).map_err(map_money)
}

/// Scales a non-negative amount by a non-negative factor.
pub(crate) fn scale_price(amount: Coins, factor: f64) -> Result<Coins, EconomyError> {
    if factor < 0.0 {
        return Err(EconomyError::NegativePrice);
    }
    let scaled = scale(amount, factor)?;
    if scaled.centi() < 0 {
        return Err(EconomyError::NegativePrice);
    }
    Ok(scaled)
}

pub(crate) fn finite(value: f64) -> Result<f64, EconomyError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(EconomyError::NonFinite)
    }
}

/// Floors a non-negative finite value into `u32`.
///
/// Negative inputs become 0. Values above one billion are rejected so the
/// conversion stays inside the exact integer range of `f64`.
pub(crate) fn floor_to_u32(value: f64) -> Result<u32, EconomyError> {
    if !value.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    if value < 0.0 {
        return Ok(0);
    }
    let floored = value.floor();
    if floored > 1_000_000_000.0 {
        return Err(EconomyError::Invalid(String::from(
            "value does not fit in u32",
        )));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(floored as u32)
}

pub(crate) fn round_to_u32(value: f64) -> Result<u32, EconomyError> {
    if !value.is_finite() {
        return Err(EconomyError::NonFinite);
    }
    if value <= 0.0 {
        return Ok(0);
    }
    floor_to_u32(value.round())
}

pub(crate) fn to_f32(value: f64) -> Result<f32, EconomyError> {
    let finite = finite(value)?;
    #[allow(clippy::cast_possible_truncation)]
    Ok(finite as f32)
}

/// Clamps a need into `0..=100`. Non-finite inputs become 0.
pub(crate) fn clamp_need(value: f64) -> f32 {
    let clamped = if value.is_finite() {
        value.clamp(0.0, 100.0)
    } else {
        0.0
    };
    #[allow(clippy::cast_possible_truncation)]
    {
        clamped as f32
    }
}

/// Maps a `u64` onto `[0, 1)` using its top 53 bits.
pub(crate) fn unit_interval(value: u64) -> f64 {
    let top = value >> 11;
    #[allow(clippy::cast_precision_loss)]
    let numer = top as f64;
    numer / 9_007_199_254_740_992.0
}

pub(crate) fn u64_prefix(bytes: &[u8; 32]) -> u64 {
    u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ])
}

pub(crate) fn hash_parts(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    for part in parts {
        hasher.update(part);
    }
    *hasher.finalize().as_bytes()
}

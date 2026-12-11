//! Error type shared by the engine and the HTTP layer.
//!
//! Messages are lowercase keys, never prose: the page translates them.

use thiserror::Error;

/// Everything that can go wrong in a request.
#[derive(Debug, Error)]
pub enum Error {
    #[error("not found: {0}")]
    NotFound(&'static str),
    #[error("bad request: {0}")]
    BadRequest(&'static str),
    #[error("bad answer: {0}")]
    BadAnswer(&'static str),
    #[error("insufficient funds")]
    InsufficientFunds,
    #[error("stake above the cap")]
    StakeTooHigh,
    #[error("stake below the minimum")]
    StakeTooLow,
    #[error("daily loss cap reached")]
    DailyLossCap,
    #[error("already entered")]
    AlreadyEntered,
    #[error("already submitted")]
    AlreadySubmitted,
    #[error("submission too late")]
    TooLate,
    #[error("submission too fast")]
    TooFast,
    #[error("implausible input: {0}")]
    Implausible(&'static str),
    #[error("rate limited")]
    RateLimited,
    #[error("entry window closed")]
    WindowClosed,
    #[error("wrong state: {0}")]
    WrongState(&'static str),
    #[error("same pair duel limit reached")]
    PairLimit,
    #[error("cannot duel yourself")]
    SelfDuel,
    #[error("idempotency key reused with different parameters")]
    KeyConflict,
    #[error("entropy source failed")]
    Entropy(#[source] std::io::Error),
    #[error("amount overflow")]
    Overflow,
}

impl Error {
    /// Stable machine-readable key for the client.
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::NotFound(w) => format!("not_found.{w}"),
            Self::BadRequest(w) => format!("bad_request.{w}"),
            Self::BadAnswer(w) => format!("bad_answer.{w}"),
            Self::InsufficientFunds => "insufficient_funds".into(),
            Self::StakeTooHigh => "stake_too_high".into(),
            Self::StakeTooLow => "stake_too_low".into(),
            Self::DailyLossCap => "daily_loss_cap".into(),
            Self::AlreadyEntered => "already_entered".into(),
            Self::AlreadySubmitted => "already_submitted".into(),
            Self::TooLate => "too_late".into(),
            Self::TooFast => "too_fast".into(),
            Self::Implausible(w) => format!("implausible.{w}"),
            Self::RateLimited => "rate_limited".into(),
            Self::WindowClosed => "window_closed".into(),
            Self::WrongState(w) => format!("wrong_state.{w}"),
            Self::PairLimit => "pair_limit".into(),
            Self::SelfDuel => "self_duel".into(),
            Self::KeyConflict => "key_conflict".into(),
            Self::Entropy(_) => "entropy".into(),
            Self::Overflow => "overflow".into(),
        }
    }

    /// HTTP status code for the error.
    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Self::NotFound(_) => 404,
            Self::BadRequest(_) | Self::BadAnswer(_) => 400,
            Self::InsufficientFunds => 402,
            Self::StakeTooHigh | Self::StakeTooLow | Self::DailyLossCap => 403,
            Self::AlreadyEntered
            | Self::AlreadySubmitted
            | Self::KeyConflict
            | Self::WrongState(_)
            | Self::PairLimit
            | Self::SelfDuel
            | Self::WindowClosed => 409,
            Self::TooLate | Self::TooFast => 408,
            Self::Implausible(_) => 422,
            Self::RateLimited => 429,
            Self::Entropy(_) | Self::Overflow => 500,
        }
    }
}

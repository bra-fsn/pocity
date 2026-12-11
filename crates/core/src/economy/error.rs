//! Errors from the pure economy rules.

use thiserror::Error;

use crate::cel::CelError;

/// A rule could not be evaluated.
///
/// Library errors use keys or short lowercase phrases, with no trailing period.
#[derive(Debug, Error)]
pub enum EconomyError {
    /// The CEL expression failed to evaluate.
    #[error(transparent)]
    Cel(#[from] CelError),
    /// A coin amount or formula result was NaN or infinite.
    #[error("non-finite coin amount")]
    NonFinite,
    /// A price, wage, or tax that must be zero or positive came out negative.
    #[error("negative price")]
    NegativePrice,
    /// A reality-snapshot field the rule needs is absent.
    #[error("missing reality field {0}")]
    MissingReality(String),
    /// An input is outside the domain of the rule.
    #[error("invalid economy input: {0}")]
    Invalid(String),
}

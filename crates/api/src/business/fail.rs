//! Maps failures onto the API error type.

use crate::error::ApiError;

/// `400 validation` with `params.field`.
pub(crate) fn validation(field: &str) -> ApiError {
    ApiError::validation(field)
}

/// `500 internal`. The message is a log detail, not player-facing prose.
pub(crate) fn internal(message: impl std::fmt::Display) -> ApiError {
    ApiError::internal(message)
}

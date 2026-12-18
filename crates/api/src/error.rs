//! Error JSON from the API contract.
//!
//! Every response is `{"error":{"code","key","params"}}`. `key` is an i18n
//! key the client translates. Rust does not send prose.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::store::DbError;

/// A failed API call.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// Missing or rejected session.
    #[error("unauthorized")]
    Unauthorized,
    /// CSRF header missing on a mutation.
    #[error("forbidden")]
    Forbidden,
    /// The account status is `suspended`.
    #[error("account suspended")]
    AccountSuspended,
    /// The row or place does not exist.
    #[error("not found")]
    NotFound,
    /// A field failed to parse. `params.field` names it.
    #[error("validation")]
    Validation {
        /// Request field that failed.
        field: String,
    },
    /// The token bucket is empty.
    #[error("rate limited")]
    RateLimited {
        /// Seconds the client should wait.
        retry_after: u64,
    },
    /// A player, escrow, or deposit balance would go negative.
    #[error("insufficient funds")]
    InsufficientFunds {
        /// Centi-coins required, when the caller knows them.
        needed: Option<i64>,
    },
    /// The quoted price moved.
    #[error("price changed")]
    PriceChanged,
    /// The travel mode cannot be booked for the distance left.
    #[error("mode unavailable")]
    ModeUnavailable,
    /// The plot is not on the market.
    #[error("not for sale")]
    NotForSale,
    /// Civic plots cannot be bought.
    #[error("public building")]
    PublicBuilding,
    /// The plot already has an owner.
    #[error("already owned")]
    AlreadyOwned,
    /// The caller does not own the plot.
    #[error("not owner")]
    NotOwner,
    /// The bid does not beat the current top.
    #[error("bid too low")]
    BidTooLow,
    /// The auction is no longer open.
    #[error("auction closed")]
    AuctionClosed,
    /// The avatar is in another city.
    #[error("not in city")]
    NotInCity,
    /// Homeless avatars cannot do this.
    #[error("homeless restriction")]
    HomelessRestriction,
    /// The category is not allowed here.
    #[error("zoning")]
    Zoning,
    /// The action is still on cooldown.
    #[error("cooldown")]
    Cooldown,
    /// The caller is not a city member.
    #[error("not member")]
    NotMember,
    /// The caller is not on the council.
    #[error("not council")]
    NotCouncil,
    /// The election is in the wrong phase.
    #[error("phase")]
    Phase,
    /// A concurrent update lost. The client may retry.
    #[error("conflict")]
    Conflict,
    /// Selling this plot would make the caller homeless.
    #[error("would be homeless")]
    WouldBeHomeless,
    /// The plot cannot take another floor.
    #[error("not buildable")]
    NotBuildable,
    /// An admin froze the plot.
    #[error("plot frozen")]
    PlotFrozen,
    /// The city has no election row to act on.
    #[error("no election")]
    NoElection,
    /// A bankrupt former owner may not bid on their own fire sale.
    #[error("own fire sale")]
    OwnFireSale,
    /// The idempotency key was used for another endpoint or another body.
    #[error("idempotency mismatch")]
    IdempotencyMismatch,
    /// Another request with this idempotency key is still running.
    #[error("request in progress")]
    RequestInProgress,
    /// Internal: the ledger key was already posted, so another attempt of this
    /// request won. Flows turn it into a replay; it never reaches a client.
    #[error("replayed")]
    Replayed,
    /// The route exists and a later task fills it.
    #[error("not implemented")]
    NotImplemented,
    /// An unexpected failure. The detail is logged, not returned.
    #[error("internal")]
    Internal(#[source] anyhow::Error),
}

impl ApiError {
    /// Validation error for one field.
    #[must_use]
    pub fn validation(field: impl Into<String>) -> Self {
        Self::Validation {
            field: field.into(),
        }
    }

    /// Logs `err` and returns [`Self::Internal`].
    #[must_use]
    pub fn internal(err: impl std::fmt::Display) -> Self {
        let detail = err.to_string();
        tracing::error!(error = %detail, "internal error");
        Self::Internal(anyhow::anyhow!("{detail}"))
    }

    /// Contract error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::AccountSuspended => "account_suspended",
            Self::NotFound => "not_found",
            Self::Validation { .. } => "validation",
            Self::RateLimited { .. } => "rate_limited",
            Self::InsufficientFunds { .. } => "insufficient_funds",
            Self::PriceChanged => "price_changed",
            Self::ModeUnavailable => "mode_unavailable",
            Self::NotForSale => "not_for_sale",
            Self::PublicBuilding => "public_building",
            Self::AlreadyOwned => "already_owned",
            Self::NotOwner => "not_owner",
            Self::BidTooLow => "bid_too_low",
            Self::AuctionClosed => "auction_closed",
            Self::NotInCity => "not_in_city",
            Self::HomelessRestriction => "homeless_restriction",
            Self::Zoning => "zoning",
            Self::Cooldown => "cooldown",
            Self::NotMember => "not_member",
            Self::NotCouncil => "not_council",
            Self::Phase => "phase",
            Self::Conflict | Self::Replayed => "conflict",
            Self::WouldBeHomeless => "would_be_homeless",
            Self::NotBuildable => "not_buildable",
            Self::PlotFrozen => "plot_frozen",
            Self::NoElection => "no_election",
            Self::OwnFireSale => "own_fire_sale",
            Self::IdempotencyMismatch => "idempotency_mismatch",
            Self::RequestInProgress => "request_in_progress",
            Self::NotImplemented => "not_implemented",
            Self::Internal(_) => "internal",
        }
    }

    /// HTTP status for [`Self::code`].
    #[must_use]
    pub const fn status(&self) -> StatusCode {
        match self {
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden | Self::AccountSuspended => StatusCode::FORBIDDEN,
            Self::NotFound | Self::NoElection => StatusCode::NOT_FOUND,
            Self::IdempotencyMismatch => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Validation { .. } => StatusCode::BAD_REQUEST,
            Self::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
            Self::NotImplemented => StatusCode::NOT_IMPLEMENTED,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::InsufficientFunds { .. }
            | Self::PriceChanged
            | Self::ModeUnavailable
            | Self::NotForSale
            | Self::PublicBuilding
            | Self::AlreadyOwned
            | Self::NotOwner
            | Self::BidTooLow
            | Self::AuctionClosed
            | Self::NotInCity
            | Self::HomelessRestriction
            | Self::Zoning
            | Self::Cooldown
            | Self::NotMember
            | Self::NotCouncil
            | Self::Phase
            | Self::Conflict
            | Self::WouldBeHomeless
            | Self::NotBuildable
            | Self::Replayed
            | Self::OwnFireSale
            | Self::RequestInProgress
            | Self::PlotFrozen => StatusCode::CONFLICT,
        }
    }

    fn params(&self) -> Value {
        match self {
            Self::Validation { field } => json!({ "field": field }),
            Self::InsufficientFunds {
                needed: Some(needed),
            } => json!({ "needed": needed }),
            Self::RateLimited { retry_after } => json!({ "retry_after": retry_after }),
            _ => json!({}),
        }
    }
}

impl From<DbError> for ApiError {
    fn from(err: DbError) -> Self {
        match err {
            DbError::NotFound => Self::NotFound,
            DbError::Conflict => Self::Conflict,
            DbError::InsufficientFunds => Self::InsufficientFunds { needed: None },
            DbError::Constraint(key) => match key.as_str() {
                "plot_frozen" => Self::PlotFrozen,
                "auction_closed" => Self::AuctionClosed,
                "idempotency_endpoint" => Self::IdempotencyMismatch,
                _ => Self::internal(format!("constraint {key}")),
            },
            DbError::Unbalanced => Self::internal("unbalanced ledger lines"),
            DbError::Sql(source) => Self::internal(source),
        }
    }
}

/// Response extension on a `conflict` that came from the database (a
/// deadlock, a serialization failure or a lock timeout). The transaction was
/// rolled back, so the idempotency layer may run the request again.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RetryableConflict;

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        let retryable = matches!(self, Self::Conflict);
        let retry = match self {
            Self::RateLimited { retry_after } => Some(retry_after),
            _ => None,
        };
        let body = Json(json!({
            "error": {
                "code": self.code(),
                "key": format!("err.{}", self.code()),
                "params": self.params(),
            }
        }));
        let mut response = (status, body).into_response();
        if retryable {
            response.extensions_mut().insert(RetryableConflict);
        }
        if let Some(retry_after) = retry
            && let Ok(value) = HeaderValue::from_str(&retry_after.to_string())
        {
            response.headers_mut().insert(header::RETRY_AFTER, value);
        }
        response
    }
}

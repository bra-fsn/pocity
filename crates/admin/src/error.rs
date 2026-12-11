//! HTTP errors for the admin API.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::db::AdminError;

/// A JSON error body `{error: {code, key, params}}`.
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    field: Option<String>,
}

impl ApiError {
    /// 400 validation.
    pub fn validation(field: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "validation",
            field: Some(field.into()),
        }
    }

    /// 403.
    pub fn forbidden() -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
            field: None,
        }
    }

    /// 404.
    pub fn not_found() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found",
            field: None,
        }
    }

    /// 409.
    pub fn conflict(code: &'static str) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            code,
            field: None,
        }
    }

    /// 503 when NATS, S3, or a dependency is down.
    pub fn unavailable(field: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "unavailable",
            field: Some(field.into()),
        }
    }

    /// 500. The detail stays in the log.
    pub fn internal() -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal",
            field: None,
        }
    }
}

impl From<AdminError> for ApiError {
    fn from(err: AdminError) -> Self {
        match err {
            AdminError::NotFound => Self::not_found(),
            AdminError::Conflict => Self::conflict("conflict"),
            AdminError::InsufficientFunds => Self::conflict("insufficient_funds"),
            AdminError::Frozen => Self::conflict("plot_frozen"),
            AdminError::Validation(field) => Self::validation(field),
            AdminError::Unbalanced | AdminError::Sql(_) => Self::internal(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let key = format!("err.{}", self.code);
        let params = self
            .field
            .map_or_else(|| json!({}), |field| json!({"field": field}));
        let body = json!({"error": {"code": self.code, "key": key, "params": params}});
        (self.status, Json(body)).into_response()
    }
}

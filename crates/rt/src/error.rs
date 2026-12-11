//! HTTP error bodies. The shape matches the API contract: a code, an i18n
//! key, and params. The gateway never returns prose.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

pub(crate) fn json_error(
    status: StatusCode,
    code: &'static str,
    key: &'static str,
    params: &Value,
) -> Response {
    let body = json!({
        "error": { "code": code, "key": key, "params": params }
    });
    (status, Json(body)).into_response()
}

pub(crate) fn unauthorized() -> Response {
    json_error(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "err.unauthorized",
        &json!({}),
    )
}

pub(crate) fn forbidden() -> Response {
    json_error(
        StatusCode::FORBIDDEN,
        "forbidden",
        "err.forbidden",
        &json!({}),
    )
}

pub(crate) fn not_found() -> Response {
    json_error(
        StatusCode::NOT_FOUND,
        "not_found",
        "err.not_found",
        &json!({}),
    )
}

pub(crate) fn validation(field: &'static str) -> Response {
    json_error(
        StatusCode::BAD_REQUEST,
        "validation",
        "err.validation",
        &json!({ "field": field }),
    )
}

pub(crate) fn too_many(scope: &'static str) -> Response {
    let mut response = json_error(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "err.rate_limited",
        &json!({ "scope": scope }),
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("5"));
    response
}

pub(crate) fn unavailable() -> Response {
    json_error(
        StatusCode::SERVICE_UNAVAILABLE,
        "internal",
        "err.internal",
        &json!({}),
    )
}

pub(crate) fn internal() -> Response {
    json_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "err.internal",
        &json!({}),
    )
}

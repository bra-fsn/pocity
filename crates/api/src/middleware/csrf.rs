//! Mutating requests must send `X-Terra-CSRF: 1`.

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;

use crate::error::ApiError;
use crate::state::AppState;

pub(crate) async fn layer(
    State(_state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    if is_mutation(request.method()) {
        let header = request
            .headers()
            .get("x-terra-csrf")
            .and_then(|value| value.to_str().ok());
        if header != Some("1") {
            return Err(ApiError::Forbidden);
        }
    }
    Ok(next.run(request).await)
}

pub(crate) fn is_mutation(method: &axum::http::Method) -> bool {
    matches!(
        *method,
        axum::http::Method::POST
            | axum::http::Method::PUT
            | axum::http::Method::PATCH
            | axum::http::Method::DELETE
    )
}

//! `terra_http_requests_total` and `terra_http_request_seconds`.

use std::time::Instant;

use axum::extract::{MatchedPath, Request, State};
use axum::middleware::Next;
use axum::response::Response;

use crate::state::AppState;

pub(crate) async fn layer(
    State(_state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let started = Instant::now();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| "unmatched".to_owned(), |path| path.as_str().to_owned());
    let response = next.run(request).await;
    let status = response.status().as_u16().to_string();
    metrics::counter!("terra_http_requests_total", "route" => route.clone(), "status" => status)
        .increment(1);
    metrics::histogram!("terra_http_request_seconds", "route" => route)
        .record(started.elapsed().as_secs_f64());
    response
}

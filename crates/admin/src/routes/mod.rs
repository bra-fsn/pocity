//! HTTP routes for `/admin/` and the internal alert hook.

mod read;
mod write;

use std::net::SocketAddr;
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;

use crate::gate::{self, ClientIp};
use crate::state::AppState;

/// Builds the admin router.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/admin/_auth", get(auth_probe))
        .route("/health", get(health))
        .route("/internal/alerts", post(alerts))
        .merge(read::routes())
        .merge(write::routes())
        .layer(axum::middleware::from_fn(count_http))
        .with_state(state)
}

/// Serves HTTP on 8082 and metrics on 9100 until `cancel` fires.
///
/// # Errors
///
/// Returns the first bind or serve error.
pub async fn serve(
    state: AppState,
    handle: metrics_exporter_prometheus::PrometheusHandle,
    cancel: tokio_util::sync::CancellationToken,
) -> anyhow::Result<()> {
    let app = router(state);
    let http = tokio::net::TcpListener::bind("0.0.0.0:8082").await?;
    let metrics_listener = tokio::net::TcpListener::bind("0.0.0.0:9100").await?;
    let metrics = Router::new().route(
        "/metrics",
        get(move || {
            let handle = handle.clone();
            async move { handle.render() }
        }),
    );
    let http_cancel = cancel.clone();
    let metrics_cancel = cancel.clone();
    let http_task = tokio::spawn(async move {
        axum::serve(
            http,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move { http_cancel.cancelled().await })
        .await
    });
    let metrics_task = tokio::spawn(async move {
        axum::serve(metrics_listener, metrics.into_make_service())
            .with_graceful_shutdown(async move { metrics_cancel.cancelled().await })
            .await
    });
    tokio::select! {
        result = http_task => { result??; }
        result = metrics_task => { result??; }
    }
    Ok(())
}

async fn auth_probe(
    State(state): State<AppState>,
    headers: HeaderMap,
    client: ClientIp,
) -> Result<Response, gate::AuthFailure> {
    let operator = gate::authenticate(&state, &headers, Some(client.0)).await?;
    Ok(operator.header_response())
}

async fn health() -> Json<serde_json::Value> {
    Json(json!({"ok": true}))
}

async fn alerts(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> StatusCode {
    let given = headers
        .get("x-alert-token")
        .map(object_store::HeaderValue::as_bytes)
        .unwrap_or_default();
    let allowed = state
        .alert_token
        .as_ref()
        .is_some_and(|token| crate::auth::ct_eq(token.as_bytes(), given));
    if !allowed {
        return StatusCode::UNAUTHORIZED;
    }
    let names = alert_names(&body);
    tracing::info!(alerts = %names, bytes = body.len(), "grafana alert");
    if let Some(url) = &state.alert_webhook
        && let Err(err) = state
            .http
            .post(url)
            .body(body)
            .header("content-type", "application/json")
            .send()
            .await
    {
        tracing::warn!(error = %err, "alert webhook forward failed");
    }
    StatusCode::NO_CONTENT
}

fn alert_names(body: &[u8]) -> String {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(body) else {
        return String::from("unparsed");
    };
    value
        .get("alerts")
        .and_then(|alerts| alerts.as_array())
        .map(|alerts| {
            alerts
                .iter()
                .filter_map(|alert| {
                    alert
                        .pointer("/labels/alertname")
                        .and_then(|item| item.as_str())
                })
                .collect::<Vec<_>>()
                .join(",")
        })
        .filter(|names| !names.is_empty())
        .unwrap_or_else(|| String::from("grafana"))
}

async fn count_http(request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    let started = Instant::now();
    let response = next.run(request).await;
    let status = response.status().as_u16().to_string();
    let route = route_label(&path);
    metrics::counter!("terra_http_requests_total", "route" => route, "status" => status)
        .increment(1);
    metrics::histogram!("terra_http_request_seconds", "route" => route)
        .record(started.elapsed().as_secs_f64());
    response
}

fn route_label(path: &str) -> &'static str {
    if path.starts_with("/admin/api/players") {
        "players"
    } else if path.starts_with("/admin/api/plots") {
        "plots"
    } else if path.starts_with("/admin/api/businesses") {
        "businesses"
    } else if path.starts_with("/admin/api/cities") || path.starts_with("/admin/api/elections") {
        "cities"
    } else if path.starts_with("/admin/api/tick") {
        "tick"
    } else if path.starts_with("/admin/api/config") {
        "config"
    } else if path.starts_with("/admin/api/reality") {
        "reality"
    } else if path.starts_with("/admin/api/hazards") {
        "hazards"
    } else if path.starts_with("/admin/api/audit") {
        "audit"
    } else if path.starts_with("/admin/_auth") {
        "auth"
    } else if path == "/health" {
        "health"
    } else {
        "admin"
    }
}

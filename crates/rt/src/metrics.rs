//! Prometheus metrics on `:9100`.
//!
//! Names used by the gateway:
//! - `terra_rt_connections` (gauge)
//! - `terra_rt_messages_routed_total` (counter)
//! - `terra_rt_messages_dropped_total` (counter, label `reason`)
//! - `terra_http_requests_total` and `terra_http_request_seconds`
//! - `terra_config_version`, updated by the shared config watch

use std::time::Instant;

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;

pub(crate) fn install(addr: std::net::SocketAddr) -> anyhow::Result<()> {
    metrics_exporter_prometheus::PrometheusBuilder::new()
        .with_http_listener(addr)
        .install()
        .map_err(|err| anyhow::anyhow!("prometheus exporter: {err}"))?;
    tracing::info!(%addr, "metrics listening");
    Ok(())
}

pub(crate) async fn track(request: Request, next: Next) -> Response {
    let route = route_label(request.uri().path());
    let started = Instant::now();
    let response = next.run(request).await;
    let status = status_label(response.status().as_u16());
    metrics::counter!("terra_http_requests_total", "route" => route, "status" => status)
        .increment(1);
    metrics::histogram!("terra_http_request_seconds", "route" => route)
        .record(started.elapsed().as_secs_f64());
    response
}

fn route_label(path: &str) -> &'static str {
    match path {
        "/rt/ws" => "/rt/ws",
        "/rt/sse" => "/rt/sse",
        "/rt/watch" => "/rt/watch",
        "/health" => "/health",
        _ => "other",
    }
}

fn status_label(code: u16) -> &'static str {
    match code {
        101 => "101",
        200 => "200",
        204 => "204",
        400 => "400",
        401 => "401",
        403 => "403",
        404 => "404",
        413 => "413",
        429 => "429",
        500 => "500",
        503 => "503",
        _ => "other",
    }
}

//! `/rt/ws`, `/rt/sse`, `/rt/watch`, and `/health`.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::auth::{self, AuthReject, ClientIp, Identity};
use crate::conn;
use crate::error;
use crate::frames;
use crate::hub::{CHANNEL_CAPACITY, ConnHandle, ConnId, Guard, LimitKind, WatchError};
use crate::session::Sessions;
use crate::state::AppState;

const BODY_LIMIT: usize = 64 * 1024;
const WS_MESSAGE_LIMIT: usize = 64 * 1024;

pub(crate) fn router(state: AppState) -> Router {
    Router::new()
        .route("/rt/ws", get(ws))
        .route("/rt/sse", get(sse))
        .route("/rt/watch", post(watch))
        .route("/health", get(health))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(axum::middleware::from_fn(crate::metrics::track))
        .with_state(state)
}

async fn ws(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let identity = match auth::authenticate(&state.jwt_secret, &headers, &state.sessions).await {
        Ok(identity) => identity,
        Err(reject) => return reject_auth(reject),
    };
    let opened = match open_connection(&state, ip, identity).await {
        Ok(opened) => opened,
        Err(response) => return response,
    };
    let cancel = state.cancel.clone();
    let sessions = Arc::clone(&state.sessions);
    upgrade
        .max_message_size(WS_MESSAGE_LIMIT)
        .max_frame_size(WS_MESSAGE_LIMIT)
        .on_upgrade(move |socket| async move {
            conn::run_ws(socket, opened, cancel, sessions).await;
        })
}

async fn sse(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
) -> Response {
    let identity = match auth::authenticate(&state.jwt_secret, &headers, &state.sessions).await {
        Ok(identity) => identity,
        Err(reject) => return reject_auth(reject),
    };
    let opened = match open_connection(&state, ip, identity).await {
        Ok(opened) => opened,
        Err(response) => return response,
    };
    let stream = conn::sse_stream(opened, state.cancel.clone(), Arc::clone(&state.sessions));
    Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(std::time::Duration::from_secs(25))
                .text("ping"),
        )
        .into_response()
}

#[derive(Deserialize)]
struct WatchBody {
    conn_id: Uuid,
    cities: Vec<i64>,
}

async fn watch(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !auth::csrf_ok(&headers) {
        return error::forbidden();
    }
    let identity = match auth::authenticate(&state.jwt_secret, &headers, &state.sessions).await {
        Ok(identity) => identity,
        Err(reject) => return reject_auth(reject),
    };
    let parsed: WatchBody = match serde_json::from_slice(&body) {
        Ok(parsed) => parsed,
        Err(_) => return error::validation("body"),
    };
    let id = ConnId(parsed.conn_id);
    let Some((owner_account, owner_ip)) = state.hub.owner(id).await else {
        return error::not_found();
    };
    if !same_caller(owner_account, owner_ip, &identity, ip) {
        return error::forbidden();
    }
    let cities = frames::dedup_cities(parsed.cities);
    match state.hub.set_watch(id, cities).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(WatchError::TooMany) => error::validation("cities"),
        Err(WatchError::Unknown) => error::not_found(),
    }
}

async fn health(State(state): State<AppState>) -> Response {
    let db = db_status(&state).await;
    let nats = nats_status(&state);
    let status = if db == "down" || nats == "down" {
        "degraded"
    } else {
        "ok"
    };
    let body = json!({
        "status": status,
        "db": db,
        "nats": nats,
        "config_version": state.config_version.load(Ordering::Relaxed),
        "connections": state.hub.connection_count().await,
    });
    axum::Json(body).into_response()
}

async fn open_connection(
    state: &AppState,
    ip: std::net::IpAddr,
    identity: Identity,
) -> Result<conn::Live, Response> {
    let (tx, inbound) = mpsc::channel(CHANNEL_CAPACITY);
    let handle = match state.hub.connect(identity.account, ip, tx.clone()).await {
        Ok(handle) => handle,
        Err(LimitKind::Ip) => return Err(error::too_many("ip")),
        Err(LimitKind::Account) => return Err(error::too_many("account")),
    };
    let ConnHandle { id, close } = handle;
    let hello = frames::hello(
        id.get(),
        identity.account,
        state.config_version.load(Ordering::Relaxed),
    );
    if tx.try_send(hello).is_err() {
        state.hub.disconnect(id).await;
        return Err(error::internal());
    }
    drop(tx);
    tracing::debug!(
        conn_id = %id.get(),
        account = ?identity.account,
        %ip,
        "connected"
    );
    Ok(conn::Live {
        inbound,
        close,
        guard: Guard::new(Arc::clone(&state.hub), id),
        account: identity.account,
        ver: identity.ver,
    })
}

fn same_caller(
    owner_account: Option<terra_core::domain::AccountId>,
    owner_ip: std::net::IpAddr,
    caller: &Identity,
    caller_ip: std::net::IpAddr,
) -> bool {
    match (owner_account, caller.account) {
        (Some(owner), Some(caller_account)) => owner == caller_account,
        (None, None) => owner_ip == caller_ip,
        _ => false,
    }
}

fn reject_auth(reject: AuthReject) -> Response {
    match reject {
        AuthReject::Unauthorized => error::unauthorized(),
        AuthReject::Unavailable => error::unavailable(),
    }
}

async fn db_status(state: &AppState) -> &'static str {
    match &state.sessions_source {
        Sessions::Memory(_) => "skipped",
        Sessions::Postgres(db) => match terra_db::api::health::ping(db).await {
            Ok(()) => "ok",
            Err(err) => {
                tracing::warn!(error = %err, "postgres health check failed");
                "down"
            }
        },
    }
}

fn nats_status(state: &AppState) -> &'static str {
    match &state.nats {
        None => "skipped",
        Some(client) => match client.connection_state() {
            async_nats::connection::State::Connected => "ok",
            _ => "down",
        },
    }
}

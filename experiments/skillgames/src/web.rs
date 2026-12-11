//! HTTP layer: JSON API plus the embedded static page.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::engine::Engine;
use crate::error::Error;
use crate::games::Game;
use crate::ledger::PlayerId;
use crate::money::Coins;

const COOKIE: &str = "sg_session";

/// Shared application state.
pub struct App {
    engine: Mutex<Engine>,
}

impl App {
    #[must_use]
    pub fn new(engine: Engine) -> Self {
        Self {
            engine: Mutex::new(engine),
        }
    }

    /// Run the periodic housekeeping.
    ///
    /// # Errors
    /// Propagates engine errors.
    pub fn tick(&self) -> Result<(), Error> {
        lock(&self.engine).tick(now_ms())
    }
}

fn lock(m: &Mutex<Engine>) -> MutexGuard<'_, Engine> {
    // A poisoned lock still holds consistent state: the engine never panics mid-update.
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0))
}

fn cookie_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    raw.split(';')
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_owned())
}

fn error_response(e: &Error) -> Response {
    let status = StatusCode::from_u16(e.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(json!({ "error": e.key() }))).into_response()
}

/// Resolve the session (creating a player when needed), run `f`, build the response.
fn respond<F>(app: &App, headers: &HeaderMap, f: F) -> Response
where
    F: FnOnce(&mut Engine, PlayerId, u64) -> Result<Value, Error>,
{
    let now = now_ms();
    let mut eng = lock(&app.engine);
    let token = cookie_token(headers);
    let (pid, created) = match eng.session(token.as_deref(), now) {
        Ok(x) => x,
        Err(e) => return error_response(&e),
    };
    let result = f(&mut eng, pid, now);
    let set_cookie = if created {
        eng.token_of(pid)
            .map(|t| format!("{COOKIE}={t}; Path=/; SameSite=Lax; Max-Age=31536000"))
    } else {
        None
    };
    drop(eng);
    let mut resp = match result {
        Ok(v) => Json(v).into_response(),
        Err(e) => error_response(&e),
    };
    if let Some(c) = set_cookie.and_then(|c| HeaderValue::from_str(&c).ok()) {
        resp.headers_mut().append(header::SET_COOKIE, c);
    }
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

#[derive(Deserialize)]
struct SoloBody {
    game: Game,
}

#[derive(Deserialize)]
struct KeyBody {
    idempotency_key: String,
}

#[derive(Deserialize)]
struct SubmitBody {
    idempotency_key: String,
    answer: Value,
}

#[derive(Deserialize)]
struct DuelBody {
    game: Game,
    stake_cc: i64,
    idempotency_key: String,
}

async fn me(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    respond(&app, &headers, |e, p, now| e.me(p, now))
}

async fn lobby(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    respond(&app, &headers, |e, p, now| Ok(e.lobby(p, now)))
}

async fn ledger(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    respond(&app, &headers, |e, p, _| Ok(e.ledger_view(p)))
}

async fn solo(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(b): Json<SoloBody>,
) -> Response {
    respond(&app, &headers, |e, p, now| e.solo_start(p, b.game, now))
}

async fn attempt_get(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<u64>,
) -> Response {
    respond(&app, &headers, |e, p, _| e.attempt_view(p, id))
}

async fn attempt_start(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<u64>,
) -> Response {
    respond(&app, &headers, |e, p, now| e.start_attempt(p, id, now))
}

async fn attempt_submit(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<u64>,
    Json(b): Json<SubmitBody>,
) -> Response {
    respond(&app, &headers, |e, p, now| {
        e.submit(p, id, &b.idempotency_key, &b.answer, now)
    })
}

async fn tournament_get(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<u64>,
) -> Response {
    respond(&app, &headers, |e, p, now| e.tournament_view(p, id, now))
}

async fn tournament_enter(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<u64>,
    Json(b): Json<KeyBody>,
) -> Response {
    respond(&app, &headers, |e, p, now| {
        e.enter_tournament(p, id, &b.idempotency_key, now)
    })
}

async fn duel_create(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(b): Json<DuelBody>,
) -> Response {
    respond(&app, &headers, |e, p, now| {
        e.create_duel(p, b.game, Coins(b.stake_cc), &b.idempotency_key, now)
    })
}

async fn duel_accept(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<u64>,
    Json(b): Json<KeyBody>,
) -> Response {
    respond(&app, &headers, |e, p, now| {
        e.accept_duel(p, id, &b.idempotency_key, now)
    })
}

fn asset(body: &'static str, mime: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

/// Build the router: API plus the three embedded static files.
pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route(
            "/",
            get(|| async {
                asset(
                    include_str!("../static/index.html"),
                    "text/html; charset=utf-8",
                )
            }),
        )
        .route(
            "/app.js",
            get(|| async {
                asset(
                    include_str!("../static/app.js"),
                    "text/javascript; charset=utf-8",
                )
            }),
        )
        .route(
            "/style.css",
            get(|| async {
                asset(
                    include_str!("../static/style.css"),
                    "text/css; charset=utf-8",
                )
            }),
        )
        .route("/api/me", get(me))
        .route("/api/lobby", get(lobby))
        .route("/api/ledger", get(ledger))
        .route("/api/solo", post(solo))
        .route("/api/attempts/{id}", get(attempt_get))
        .route("/api/attempts/{id}/start", post(attempt_start))
        .route("/api/attempts/{id}/submit", post(attempt_submit))
        .route("/api/tournaments/{id}", get(tournament_get))
        .route("/api/tournaments/{id}/enter", post(tournament_enter))
        .route("/api/duels", post(duel_create))
        .route("/api/duels/{id}/accept", post(duel_accept))
        .with_state(app)
}

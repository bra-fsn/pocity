//! Per-socket tasks: WebSocket read/write loop and the SSE stream.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use axum::response::sse::Event;
use futures::Stream;
use futures::stream;
use serde_json::Value;
use terra_core::domain::AccountId;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep_until};
use tokio_util::sync::CancellationToken;

use crate::frames;
use crate::hub::{CloseReason, ConnId, Guard, Hub};
use crate::session::SessionCache;

const PING_INTERVAL: Duration = Duration::from_secs(25);
const SILENCE_TIMEOUT: Duration = Duration::from_secs(60);
const ANONYMOUS_LIFETIME: Duration = Duration::from_hours(2);
const SESSION_RECHECK: Duration = Duration::from_secs(60);
const SEND_TIMEOUT: Duration = Duration::from_secs(2);

struct Watchdog {
    cancel: CancellationToken,
    sessions: Arc<SessionCache>,
    account: Option<AccountId>,
    ver: Option<i32>,
    anonymous: bool,
    anon_deadline: Instant,
}

impl Watchdog {
    fn new(
        cancel: CancellationToken,
        sessions: Arc<SessionCache>,
        account: Option<AccountId>,
        ver: Option<i32>,
    ) -> Self {
        Self {
            cancel,
            sessions,
            account,
            ver,
            anonymous: account.is_none(),
            anon_deadline: Instant::now() + ANONYMOUS_LIFETIME,
        }
    }

    async fn revoked(&self) -> bool {
        let (Some(account), Some(ver)) = (self.account, self.ver) else {
            return false;
        };
        match self.sessions.reload(account).await {
            Ok(Some(current)) => current != ver,
            Ok(None) => true,
            Err(err) => {
                tracing::warn!(error = %err, %account, "session recheck failed");
                false
            }
        }
    }
}

/// Pieces the HTTP handler hands to a socket task.
pub(crate) struct Live {
    pub inbound: mpsc::Receiver<Arc<str>>,
    pub close: watch::Receiver<Option<CloseReason>>,
    pub guard: Guard,
    pub account: Option<AccountId>,
    pub ver: Option<i32>,
}

pub(crate) async fn run_ws(
    mut socket: WebSocket,
    live: Live,
    cancel: CancellationToken,
    sessions: Arc<SessionCache>,
) {
    let Live {
        mut inbound,
        mut close,
        guard,
        account,
        ver,
    } = live;
    let watchdog = Watchdog::new(cancel, sessions, account, ver);
    let mut last_client = Instant::now();
    let mut next_ping = Instant::now() + PING_INTERVAL;
    let mut next_session = Instant::now() + SESSION_RECHECK;
    loop {
        let silence_at = last_client + SILENCE_TIMEOUT;
        tokio::select! {
            biased;
            () = watchdog.cancel.cancelled() => {
                let _ = send_close(&mut socket, CloseReason::Shutdown).await;
                break;
            }
            changed = close.changed() => {
                if changed.is_err() {
                    break;
                }
                let reason = (*close.borrow()).unwrap_or(CloseReason::Gone);
                let _ = send_close(&mut socket, reason).await;
                break;
            }
            () = sleep_until(watchdog.anon_deadline), if watchdog.anonymous => {
                let _ = send_close(&mut socket, CloseReason::Idle).await;
                break;
            }
            () = sleep_until(next_session), if watchdog.account.is_some() => {
                next_session = Instant::now() + SESSION_RECHECK;
                if watchdog.revoked().await {
                    let _ = send_close(&mut socket, CloseReason::SessionRevoked).await;
                    break;
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(message)) => {
                        last_client = Instant::now();
                        if !on_client(&mut socket, &guard, message).await {
                            break;
                        }
                    }
                    _ => break,
                }
            }
            outgoing = inbound.recv() => {
                match outgoing {
                    Some(frame) => {
                        if !send_text(&mut socket, &frame).await {
                            break;
                        }
                    }
                    None => break,
                }
            }
            () = sleep_until(next_ping) => {
                let ping = Message::Ping(axum::body::Bytes::new());
                if send_message(&mut socket, ping).await.is_err() {
                    break;
                }
                next_ping = Instant::now() + PING_INTERVAL;
            }
            () = sleep_until(silence_at) => {
                let _ = send_close(&mut socket, CloseReason::Silence).await;
                break;
            }
        }
    }
    guard.release().await;
}

pub(crate) fn sse_stream(
    live: Live,
    cancel: CancellationToken,
    sessions: Arc<SessionCache>,
) -> impl Stream<Item = Result<Event, Infallible>> + Send {
    let Live {
        inbound,
        close,
        guard,
        account,
        ver,
    } = live;
    let watchdog = Watchdog::new(cancel, sessions, account, ver);
    let hub = guard.hub();
    let id = guard.id();
    tokio::spawn(async move {
        supervise(watchdog, close, hub, id).await;
    });
    stream::unfold((inbound, Some(guard)), |(mut inbound, guard)| async move {
        let guard = guard?;
        if let Some(frame) = inbound.recv().await {
            let event = Event::default().data(&*frame);
            Some((Ok(event), (inbound, Some(guard))))
        } else {
            guard.release().await;
            None
        }
    })
}

async fn supervise(
    watchdog: Watchdog,
    mut close_rx: watch::Receiver<Option<CloseReason>>,
    hub: Arc<Hub>,
    id: ConnId,
) {
    let mut next_session = Instant::now() + SESSION_RECHECK;
    loop {
        tokio::select! {
            biased;
            () = watchdog.cancel.cancelled() => break,
            changed = close_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                break;
            }
            () = sleep_until(watchdog.anon_deadline), if watchdog.anonymous => break,
            () = sleep_until(next_session), if watchdog.account.is_some() => {
                next_session = Instant::now() + SESSION_RECHECK;
                if watchdog.revoked().await {
                    break;
                }
            }
        }
    }
    hub.disconnect(id).await;
}

async fn on_client(socket: &mut WebSocket, guard: &Guard, message: Message) -> bool {
    match message {
        Message::Ping(payload) => send_message(socket, Message::Pong(payload)).await.is_ok(),
        Message::Pong(_) | Message::Binary(_) => true,
        Message::Close(_) => false,
        Message::Text(text) => on_text(socket, guard, text.as_str()).await,
    }
}

async fn on_text(socket: &mut WebSocket, guard: &Guard, text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return true;
    };
    let Some(op) = value.get("op").and_then(Value::as_str) else {
        return true;
    };
    match op {
        "ping" => send_text(socket, &frames::pong()).await,
        "watch" => {
            let Some(cities) = city_list(value.get("cities")) else {
                return true;
            };
            let cities = frames::dedup_cities(cities);
            if let Err(err) = guard.watch(cities).await {
                tracing::debug!(conn_id = %guard.id().get(), ?err, "watch rejected");
            }
            true
        }
        _ => true,
    }
}

fn city_list(value: Option<&Value>) -> Option<Vec<i64>> {
    let items = value?.as_array()?;
    let mut cities = Vec::with_capacity(items.len());
    for item in items {
        cities.push(item.as_i64()?);
    }
    Some(cities)
}

async fn send_text(socket: &mut WebSocket, frame: &Arc<str>) -> bool {
    let text = Utf8Bytes::from(&**frame);
    send_message(socket, Message::Text(text)).await.is_ok()
}

async fn send_close(socket: &mut WebSocket, reason: CloseReason) -> bool {
    let (code, text) = close_parts(reason);
    let frame = CloseFrame {
        code,
        reason: Utf8Bytes::from_static(text),
    };
    send_message(socket, Message::Close(Some(frame)))
        .await
        .is_ok()
}

fn close_parts(reason: CloseReason) -> (u16, &'static str) {
    match reason {
        CloseReason::Overflow => (1013, "overloaded"),
        CloseReason::SessionRevoked => (1008, "session"),
        CloseReason::Silence => (1001, "silence"),
        CloseReason::Idle => (1001, "idle"),
        CloseReason::Shutdown | CloseReason::Gone => (1001, "going away"),
    }
}

async fn send_message(socket: &mut WebSocket, message: Message) -> Result<(), axum::Error> {
    match tokio::time::timeout(SEND_TIMEOUT, socket.send(message)).await {
        Ok(result) => result,
        Err(_) => Err(axum::Error::new("send timed out")),
    }
}

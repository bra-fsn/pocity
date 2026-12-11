//! One core-NATS subscription per subject, shared by every socket in the
//! process. `JetStream` is intentionally not used: a missed message is
//! recovered through `GET /notifications?since=` on reconnect.

use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use serde_json::Value;
use terra_core::config_watch::ConfigHandle;
use terra_core::domain::{AccountId, CityId};
use tokio_util::sync::CancellationToken;

use crate::frames;
use crate::hub::Hub;

const RETRY: Duration = Duration::from_secs(1);
const CONFIG_POLL: Duration = Duration::from_secs(1);

pub(crate) async fn run(client: async_nats::Client, hub: Arc<Hub>, cancel: CancellationToken) {
    tokio::join!(
        subscribe(&client, "player.*.notify", &hub, &cancel),
        subscribe(&client, "player.*.state", &hub, &cancel),
        subscribe(&client, "city.*.event", &hub, &cancel),
        subscribe(&client, "world.tick.done", &hub, &cancel),
        subscribe(&client, "world.hazard.new", &hub, &cancel),
    );
}

pub(crate) async fn watch_config(
    client: async_nats::Client,
    version: Arc<std::sync::atomic::AtomicU64>,
    cancel: CancellationToken,
) {
    let mut delay = RETRY;
    loop {
        if cancel.is_cancelled() {
            return;
        }
        match Box::pin(ConfigHandle::connect(&client, "config")).await {
            Ok(handle) => {
                tracing::info!(version = handle.version(), "config watch connected");
                loop {
                    version.store(handle.version(), std::sync::atomic::Ordering::Relaxed);
                    tokio::select! {
                        () = cancel.cancelled() => return,
                        () = tokio::time::sleep(CONFIG_POLL) => {}
                    }
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "config watch unavailable");
                tokio::select! {
                    () = cancel.cancelled() => return,
                    () = tokio::time::sleep(delay) => {}
                }
                delay = (delay * 2).min(Duration::from_secs(30));
            }
        }
    }
}

async fn subscribe(
    client: &async_nats::Client,
    subject: &'static str,
    hub: &Arc<Hub>,
    cancel: &CancellationToken,
) {
    let mut delay = RETRY;
    loop {
        if cancel.is_cancelled() {
            return;
        }
        let mut subscription = match client.subscribe(subject).await {
            Ok(subscription) => {
                delay = RETRY;
                tracing::info!(subject, "subscribed");
                subscription
            }
            Err(err) => {
                tracing::warn!(subject, error = %err, "subscribe failed");
                tokio::select! {
                    () = cancel.cancelled() => return,
                    () = tokio::time::sleep(delay) => {}
                }
                delay = (delay * 2).min(Duration::from_secs(30));
                continue;
            }
        };
        loop {
            tokio::select! {
                () = cancel.cancelled() => return,
                message = subscription.next() => {
                    match message {
                        Some(message) => dispatch(hub, message.subject.as_str(), &message.payload).await,
                        None => break,
                    }
                }
            }
        }
        tracing::warn!(subject, "subscription ended");
    }
}

async fn dispatch(hub: &Hub, subject: &str, payload: &[u8]) {
    let value = match serde_json::from_slice::<Value>(payload) {
        Ok(value) => value,
        Err(err) => {
            tracing::warn!(subject, error = %err, "nats payload is not json");
            count_bad();
            return;
        }
    };
    match classify(subject, &value) {
        Route::Account(account, frame) => hub.route_account(account, frame).await,
        Route::City(city, frame) => hub.route_city(city, frame).await,
        Route::All(frame) => hub.route_all(frame).await,
        Route::Bad => {
            tracing::warn!(subject, "nats payload missing required fields");
            count_bad();
        }
    }
}

enum Route {
    Account(AccountId, Arc<str>),
    City(CityId, Arc<str>),
    All(Arc<str>),
    Bad,
}

fn classify(subject: &str, value: &Value) -> Route {
    let Some((root, middle, leaf)) = split_three(subject) else {
        return Route::Bad;
    };
    match (root, middle, leaf) {
        ("player", id, "notify") => match id.parse::<AccountId>() {
            Ok(account) => match frames::notify_frame(value) {
                Some(frame) => Route::Account(account, frame),
                None => Route::Bad,
            },
            Err(_) => Route::Bad,
        },
        ("player", id, "state") => match id.parse::<AccountId>() {
            Ok(account) => match frames::state_frame(value) {
                Some(frame) => Route::Account(account, frame),
                None => Route::Bad,
            },
            Err(_) => Route::Bad,
        },
        ("city", id, "event") => match id.parse::<i64>() {
            Ok(raw) => {
                let city = CityId::new(raw);
                match frames::city_frame(city, value) {
                    Some(frame) => Route::City(city, frame),
                    None => Route::Bad,
                }
            }
            Err(_) => Route::Bad,
        },
        ("world", "tick", "done") => match frames::tick_frame(value) {
            Some((city, frame)) => Route::City(city, frame),
            None => Route::Bad,
        },
        ("world", "hazard", "new") => match frames::hazard_frame(value) {
            Some(frame) => Route::All(frame),
            None => Route::Bad,
        },
        _ => Route::Bad,
    }
}

fn split_three(subject: &str) -> Option<(&str, &str, &str)> {
    let mut parts = subject.split('.');
    let root = parts.next()?;
    let middle = parts.next()?;
    let leaf = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    Some((root, middle, leaf))
}

fn count_bad() {
    metrics::counter!("terra_rt_messages_dropped_total", "reason" => "bad_payload").increment(1);
}

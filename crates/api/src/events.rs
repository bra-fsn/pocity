//! NATS publish helpers.
//!
//! Notification rows are the source of truth. A publish failure is logged
//! and does not fail the request. `ts` is added when the payload is an object.

use serde_json::{Value, json};
use terra_core::domain::{AccountId, CityId};
use uuid::Uuid;

use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Tx;

/// Writes `game.notifications` and publishes `player.<id>.notify`.
///
/// The publish may race the surrounding commit. The row is what clients
/// reconcile against.
///
/// # Errors
///
/// Returns [`ApiError`] when the insert fails.
pub async fn notify(
    state: &AppState,
    tx: &mut Tx<'_>,
    account: AccountId,
    kind: &str,
    payload: &Value,
) -> Result<Uuid, ApiError> {
    let id = terra_db::notifications::create(tx, account, kind, payload).await?;
    let body = json!({
        "ts": state.now(),
        "id": id,
        "kind": kind,
        "payload": payload,
    });
    publish(state, &format!("player.{account}.notify"), &body).await;
    Ok(id)
}

/// Publishes `player.<id>.state`.
pub async fn player_state(state: &AppState, account: AccountId, payload: Value) {
    let body = with_ts(state, payload);
    publish(state, &format!("player.{account}.state"), &body).await;
}

/// Publishes `city.<id>.event`.
pub async fn city_event(state: &AppState, city: CityId, payload: Value) {
    let body = with_ts(state, payload);
    publish(state, &format!("city.{city}.event"), &body).await;
}

fn with_ts(state: &AppState, mut payload: Value) -> Value {
    if let Some(object) = payload.as_object_mut() {
        object.entry("ts").or_insert_with(|| json!(state.now()));
        payload
    } else {
        json!({ "ts": state.now(), "data": payload })
    }
}

async fn publish(state: &AppState, subject: &str, payload: &Value) {
    let Some(nats) = &state.nats else {
        return;
    };
    let bytes = match serde_json::to_vec(payload) {
        Ok(bytes) => bytes,
        Err(err) => {
            tracing::warn!(error = %err, %subject, "nats payload");
            return;
        }
    };
    if let Err(err) = nats.publish(subject.to_owned(), bytes.into()).await {
        tracing::warn!(error = %err, %subject, "nats publish failed");
    }
}

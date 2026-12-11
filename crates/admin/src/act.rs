//! One admin mutation: preview or a single transaction plus an audit row.

use std::future::Future;
use std::pin::Pin;

use axum::Json;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::db::{self, AuditInsert, DomainEvent, Outcome, Tx};
use crate::error::ApiError;
use crate::ops;
use crate::state::AppState;

/// What to do around the SQL, besides the audit row.
pub enum Side {
    /// SQL only.
    None,
    /// `admin.tick_paused`.
    TickPaused(bool),
    /// City overlay from `result.levers`.
    CityLevers(i64),
    /// Publish this bundle as the next version. The version is filled into `result`.
    Publish(Box<terra_core::config::Bundle>),
    /// Core NATS after commit.
    Core {
        /// Subject.
        subject: String,
        /// JSON body. `ts` is added when missing.
        payload: Value,
    },
    /// `JetStream` `tick.city.<id>` after commit.
    Enqueue {
        /// City id.
        city_id: i64,
        /// Hours to publish.
        hours: Vec<chrono::DateTime<chrono::Utc>>,
    },
}

/// Identifies the audit row.
pub struct Spec {
    /// Operator name.
    pub admin: String,
    /// Stable action id.
    pub action: &'static str,
    /// Target kind.
    pub target_kind: &'static str,
    /// Target id.
    pub target_id: String,
    /// Checked reason.
    pub reason: String,
    /// Request JSON without the idempotency key.
    pub request: Value,
    /// Client address.
    pub ip: Option<String>,
    /// Roll the transaction back.
    pub preview: bool,
    /// Required idempotency key.
    pub idem: String,
}

type OpFuture<'a> = Pin<Box<dyn Future<Output = Result<Outcome, db::AdminError>> + Send + 'a>>;

/// Runs `op` inside a transaction.
///
/// Preview rolls back and touches nothing else. A commit goes in this order,
/// all in one transaction:
///
/// 1. take the `(admin, action, key)` lock and return the stored response when
///    the key was already committed, so concurrent or repeated requests with
///    one key apply once;
/// 2. run `op`;
/// 3. insert the audit row, so no live change can exist without it;
/// 4. apply the KV side effect (bundle publish, lever overlay, tick pause);
///    a failure rolls everything back, audit row included;
/// 5. commit, then publish NATS events.
///
/// The stored audit response is written before the side effect, so for the
/// actions with a KV side effect it carries `side_effect` instead of the
/// resulting `version`; the first response includes the version.
///
/// # Errors
///
/// [`ApiError`] from SQL, validation, or a dependency used before commit.
pub async fn commit<F>(
    state: &AppState,
    spec: Spec,
    side: Side,
    op: F,
) -> Result<Json<Value>, ApiError>
where
    F: for<'a, 'b> FnOnce(&'a mut Tx<'b>) -> OpFuture<'a>,
{
    let mut tx = state.pool.begin().await.map_err(|err| {
        tracing::error!(error = %err, "admin transaction failed to open");
        ApiError::internal()
    })?;
    if spec.preview {
        let outcome = op(&mut tx).await?;
        tx.rollback().await.map_err(|err| {
            tracing::error!(error = %err, "admin preview failed to roll back");
            ApiError::internal()
        })?;
        return Ok(Json(envelope(true, None, &outcome, None)));
    }
    if let Some((id, stored)) =
        db::reserve_key(&mut tx, &spec.admin, spec.action, &spec.idem).await?
    {
        let _ = tx.rollback().await;
        return Ok(Json(replay_of(id, stored)));
    }
    let mut outcome = op(&mut tx).await?;
    let audit_id = Uuid::now_v7();
    let mut request = spec.request.clone();
    if let Some(object) = request.as_object_mut() {
        object.insert(String::from("idempotency_key"), json!(spec.idem));
        object.insert(String::from("reason"), json!(spec.reason));
    }
    let mut stored = envelope(false, Some(audit_id), &outcome, None);
    if let (Some(name), Some(object)) = (side_name(&side), stored.as_object_mut()) {
        object.insert(String::from("side_effect"), json!(name));
    }
    let row = AuditInsert {
        id: audit_id,
        admin: spec.admin.clone(),
        action: spec.action.to_owned(),
        target_kind: spec.target_kind.to_owned(),
        target_id: spec.target_id,
        reason: spec.reason,
        request,
        result: stored,
        ip: spec.ip,
    };
    if let Err(err) = db::insert_audit(&mut tx, &row).await {
        let _ = tx.rollback().await;
        tracing::error!(action = spec.action, "audit insert failed; nothing applied");
        return Err(err.into());
    }
    if let Err(err) = apply_side_effect(state, &side, &mut outcome).await {
        let _ = tx.rollback().await;
        return Err(err);
    }
    tx.commit().await.map_err(|err| {
        tracing::error!(
            error = %err,
            action = spec.action,
            "admin commit failed after the side effect was applied"
        );
        ApiError::internal()
    })?;
    std::mem::take(&mut outcome.supply).emit();
    let nats_error = publish_after(state, &side, &outcome.events).await;
    let mut response = envelope(false, Some(audit_id), &outcome, None);
    if let Some(message) = nats_error
        && let Some(object) = response.as_object_mut()
    {
        object.insert(String::from("nats_error"), json!(message));
    }
    Ok(Json(response))
}

fn replay_of(id: Uuid, stored: Value) -> Value {
    let mut body = stored;
    if let Some(object) = body.as_object_mut() {
        object.insert(String::from("replay"), json!(true));
        object.insert(String::from("audit_id"), json!(id));
    }
    body
}

fn side_name(side: &Side) -> Option<&'static str> {
    match side {
        Side::None | Side::Core { .. } | Side::Enqueue { .. } => None,
        Side::TickPaused(_) => Some("tick_paused"),
        Side::CityLevers(_) => Some("city_levers"),
        Side::Publish(_) => Some("publish_bundle"),
    }
}

async fn apply_side_effect(
    state: &AppState,
    side: &Side,
    outcome: &mut Outcome,
) -> Result<(), ApiError> {
    match side {
        Side::None | Side::Core { .. } | Side::Enqueue { .. } => Ok(()),
        Side::TickPaused(paused) => ops::set_tick_paused(state, *paused).await,
        Side::CityLevers(city_id) => {
            let levers = outcome
                .result
                .get("levers")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let version = ops::publish_levers(state, *city_id, &levers).await?;
            if let Some(object) = outcome.result.as_object_mut() {
                object.insert(String::from("overlay_version"), json!(version));
            }
            Ok(())
        }
        Side::Publish(bundle) => {
            let mut bundle = bundle.clone();
            let version = ops::publish_bundle(state, &mut bundle).await?;
            if let Some(object) = outcome.result.as_object_mut() {
                object.insert(String::from("version"), json!(version));
                object.insert(String::from("effective_at"), json!(bundle.effective_at));
            }
            Ok(())
        }
    }
}

async fn publish_after(state: &AppState, side: &Side, events: &[DomainEvent]) -> Option<String> {
    let mut extra = Vec::new();
    match side {
        Side::Core { subject, payload } => {
            let mut body = payload.clone();
            if let Some(object) = body.as_object_mut() {
                object
                    .entry("ts")
                    .or_insert_with(|| json!(chrono::Utc::now().to_rfc3339()));
            }
            if ops::publish_core(state, subject, &body).await.is_err() {
                return Some(String::from("nats"));
            }
        }
        Side::Enqueue { city_id, hours } => {
            for hour in hours {
                extra.push(DomainEvent {
                    subject: format!("tick.city.{city_id}"),
                    payload: json!({"ts": chrono::Utc::now().to_rfc3339(), "city_id": city_id, "hour": hour}),
                    jetstream: true,
                });
            }
        }
        _ => {}
    }
    let mut all = events.to_vec();
    all.extend(extra);
    if all.is_empty() {
        return None;
    }
    ops::publish_events(state, &all).await.err()
}

fn envelope(
    preview: bool,
    audit_id: Option<Uuid>,
    outcome: &Outcome,
    nats_error: Option<&str>,
) -> Value {
    json!({
        "preview": preview,
        "audit_id": audit_id,
        "effects": outcome.effects,
        "result": outcome.result,
        "nats_error": nats_error,
    })
}

/// An outcome with no SQL of its own.
pub fn planned(result: Value, detail: &str) -> Outcome {
    Outcome {
        effects: json!({"ledger": [], "rows": [{"table": detail, "op": "update", "id": detail, "detail": detail}]}),
        result,
        events: Vec::new(),
        supply: terra_db::Supply::default(),
    }
}

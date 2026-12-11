//! JSON frames on the socket. Field names match the realtime spec.

use std::sync::Arc;

use serde_json::{Map, Value, json};
use terra_core::domain::{AccountId, CityId};
use uuid::Uuid;

pub(crate) const MAX_WATCHED_CITIES: usize = 9;

pub(crate) fn hello(conn_id: Uuid, account: Option<AccountId>, config_version: u64) -> Arc<str> {
    to_arc(&json!({
        "t": "hello",
        "conn_id": conn_id,
        "account_id": account,
        "config_version": config_version,
    }))
}

pub(crate) fn pong() -> Arc<str> {
    Arc::from("{\"t\":\"pong\"}")
}

/// `player.<id>.notify` → `{t, kind, payload, id}` plus `ts` when present.
/// The `id` is the payload's `id` (the `game.notifications` row).
pub(crate) fn notify_frame(payload: &Value) -> Option<Arc<str>> {
    let id = payload.get("id")?.clone();
    let kind = payload.get("kind")?.as_str()?;
    if kind.is_empty() {
        return None;
    }
    let body = payload.get("payload").cloned().unwrap_or(Value::Null);
    let mut frame = Map::new();
    frame.insert(arc_key("t"), json!("notify"));
    frame.insert(arc_key("kind"), json!(kind));
    frame.insert(arc_key("payload"), body);
    frame.insert(arc_key("id"), id);
    copy_ts(payload, &mut frame);
    to_arc_map(frame)
}

/// `player.<id>.state` is forwarded with `t` set. Unknown fields stay, so a
/// later partial update still reaches the browser.
pub(crate) fn state_frame(payload: &Value) -> Option<Arc<str>> {
    tagged("state", payload)
}

/// `city.<id>.event` for sockets watching that city.
pub(crate) fn city_frame(city: CityId, payload: &Value) -> Option<Arc<str>> {
    let kind = payload.get("kind")?.as_str()?;
    if kind.is_empty() {
        return None;
    }
    let mut frame = Map::new();
    frame.insert(arc_key("t"), json!("city"));
    frame.insert(arc_key("city_id"), json!(city.get()));
    frame.insert(arc_key("kind"), json!(kind));
    frame.insert(
        arc_key("data"),
        payload.get("data").cloned().unwrap_or(Value::Null),
    );
    for key in ["plot_id", "business_id", "proposal_id"] {
        if let Some(value) = payload.get(key) {
            frame.insert(arc_key(key), value.clone());
        }
    }
    copy_ts(payload, &mut frame);
    to_arc_map(frame)
}

/// `world.tick.done` for sockets watching `city_id`.
pub(crate) fn tick_frame(payload: &Value) -> Option<(CityId, Arc<str>)> {
    let city_raw = payload.get("city_id")?.as_i64()?;
    let hour = payload.get("hour")?.clone();
    let metrics = payload.get("metrics")?.clone();
    let mut frame = Map::new();
    frame.insert(arc_key("t"), json!("tick"));
    frame.insert(arc_key("city_id"), json!(city_raw));
    frame.insert(arc_key("hour"), hour);
    frame.insert(arc_key("metrics"), metrics);
    copy_ts(payload, &mut frame);
    let text = to_arc_map(frame)?;
    Some((CityId::new(city_raw), text))
}

/// `world.hazard.new`, broadcast to every socket.
pub(crate) fn hazard_frame(payload: &Value) -> Option<Arc<str>> {
    let _event = payload.get("event_id")?;
    tagged("hazard", payload)
}

fn tagged(kind: &str, payload: &Value) -> Option<Arc<str>> {
    let mut frame = payload.as_object()?.clone();
    frame.insert(arc_key("t"), json!(kind));
    to_arc_map(frame)
}

fn copy_ts(payload: &Value, frame: &mut Map<String, Value>) {
    if let Some(ts) = payload.get("ts") {
        frame.insert(arc_key("ts"), ts.clone());
    }
}

fn arc_key(key: &str) -> String {
    key.to_owned()
}

fn to_arc(value: &Value) -> Arc<str> {
    match serde_json::to_string(value) {
        Ok(text) => Arc::from(text),
        Err(err) => {
            tracing::error!(error = %err, "frame encode failed");
            Arc::from("{}")
        }
    }
}

fn to_arc_map(frame: Map<String, Value>) -> Option<Arc<str>> {
    let text = serde_json::to_string(&Value::Object(frame)).ok()?;
    Some(Arc::from(text))
}

/// Dedup while keeping the first occurrence. Order is not meaningful for
/// routing; stable order keeps tests obvious.
pub(crate) fn dedup_cities(cities: Vec<i64>) -> Vec<CityId> {
    let mut out = Vec::with_capacity(cities.len());
    for id in cities {
        let city = CityId::new(id);
        if !out.contains(&city) {
            out.push(city);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn notify_id_is_the_payload_id() {
        let raw = r#"{
            "id":"11111111-1111-7111-8111-111111111111",
            "kind":"outbid",
            "payload":{"auction_id":"a","plot_id":"w1","top_bid":10},
            "ts":"2026-01-01T00:00:00Z"
        }"#;
        let value: Value = serde_json::from_str(raw).expect("json");
        let frame = notify_frame(&value).expect("frame");
        let parsed: Value = serde_json::from_str(&frame).expect("frame json");
        assert_eq!(parsed["t"], "notify");
        assert_eq!(parsed["id"], "11111111-1111-7111-8111-111111111111");
        assert_eq!(parsed["kind"], "outbid");
        assert_eq!(parsed["payload"]["top_bid"], 10);
        assert_eq!(parsed["ts"], "2026-01-01T00:00:00Z");
    }

    #[test]
    fn tick_and_hazard_shapes() {
        let tick = serde_json::json!({
            "city_id": 37244,
            "hour": "2026-01-01T00:00:00Z",
            "duration_ms": 12,
            "metrics": {"members": 1},
            "ts": "2026-01-01T01:00:00Z"
        });
        let (city, frame) = tick_frame(&tick).expect("tick");
        assert_eq!(city.get(), 37244);
        let parsed: Value = serde_json::from_str(&frame).expect("json");
        assert_eq!(parsed["t"], "tick");
        assert_eq!(parsed["hour"], "2026-01-01T00:00:00Z");
        assert_eq!(parsed["metrics"]["members"], 1);
        assert!(parsed.get("duration_ms").is_none());

        let hazard = serde_json::json!({
            "event_id": "usgs:us1",
            "kind": "earthquake",
            "severity": 2,
            "bbox": [18.0, 47.0, 19.0, 48.0],
            "ts": "2026-01-01T00:00:00Z"
        });
        let frame = hazard_frame(&hazard).expect("hazard");
        let parsed: Value = serde_json::from_str(&frame).expect("json");
        assert_eq!(parsed["t"], "hazard");
        assert_eq!(parsed["event_id"], "usgs:us1");
        assert!(hazard_frame(&json!({"kind": "x"})).is_none());
    }

    #[test]
    fn dedup_keeps_first_and_order() {
        let cities = dedup_cities(vec![3, 1, 3, 1, 2]);
        assert_eq!(
            cities.iter().map(|city| city.get()).collect::<Vec<_>>(),
            vec![3, 1, 2]
        );
    }
}

//! Core-NATS fan-out. Ignored unless NATS is reachable:
//! `cargo test -p terra-rt --test nats_fanout -- --ignored`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use terra_core::domain::AccountId;
use terra_core::ids::new_v7;
use terra_rt::{Limits, MemorySessions, Sessions, Settings, serve};
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::{
    connect_async, tungstenite::Message, tungstenite::client::IntoClientRequest,
};
use tokio_util::sync::CancellationToken;

const SECRET: &str = "dev-only-not-for-production-jwt-secret";

fn sign(account: AccountId, ver: i64) -> String {
    let exp = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_secs()
            + 3_600,
    )
    .expect("exp");
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({ "sub": account.as_uuid(), "ver": ver, "exp": exp }),
        &jsonwebtoken::EncodingKey::from_secret(SECRET.as_bytes()).expect("key"),
    )
    .expect("sign")
}

async fn next_matching(
    socket: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let message = timeout(remaining, socket.next())
            .await
            .expect("timed out waiting for a frame")
            .expect("closed")
            .expect("frame");
        let Message::Text(text) = message else {
            continue;
        };
        let value: Value = serde_json::from_str(text.as_str()).expect("json");
        if pred(&value) {
            return value;
        }
    }
}

#[tokio::test]
#[ignore = "needs NATS at NATS_URL or nats://127.0.0.1:4222"]
#[allow(clippy::too_many_lines)]
async fn notify_and_city_events_reach_only_the_right_socket() {
    let nats_url = std::env::var("NATS_URL").unwrap_or_else(|_| "nats://127.0.0.1:4222".to_owned());
    let server_nats = async_nats::connect(&nats_url).await.expect("nats");
    let publisher = async_nats::connect(&nats_url).await.expect("publisher");

    let memory = Arc::new(MemorySessions::new());
    let account = AccountId::from_uuid(new_v7());
    memory.insert(account, 1);
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let cancel = CancellationToken::new();
    let cancel_server = cancel.clone();
    let task = tokio::spawn(async move {
        serve(
            listener,
            Settings {
                sessions: Sessions::Memory(memory),
                nats: Some(server_nats),
                jwt_secret: SECRET.to_owned(),
                limits: Limits::default(),
                metrics: None,
                trusted_proxies: terra_core::net::TrustedProxies::parse("127.0.0.0/8")
                    .expect("proxies"),
            },
            cancel_server,
        )
        .await
        .expect("serve");
    });

    let token = sign(account, 1);
    let mut auth_req = format!("ws://{addr}/rt/ws")
        .into_client_request()
        .expect("req");
    auth_req.headers_mut().insert(
        "Cookie",
        format!("terra_session={token}").parse().expect("cookie"),
    );
    auth_req
        .headers_mut()
        .insert("X-Forwarded-For", "203.0.113.10".parse().expect("ip"));
    let (mut auth, _) = connect_async(auth_req).await.expect("auth socket");

    let mut anon_req = format!("ws://{addr}/rt/ws")
        .into_client_request()
        .expect("req");
    anon_req
        .headers_mut()
        .insert("X-Forwarded-For", "203.0.113.11".parse().expect("ip"));
    let (mut anon, _) = connect_async(anon_req).await.expect("anon socket");

    let auth_hello = next_matching(&mut auth, |v| v["t"] == "hello").await;
    let anon_hello = next_matching(&mut anon, |v| v["t"] == "hello").await;
    assert_eq!(auth_hello["account_id"], account.as_uuid().to_string());
    assert!(anon_hello["account_id"].is_null());

    let city = 7_300_000_000_i64;
    auth.send(Message::Text(
        format!(r#"{{"op":"watch","cities":[{city}]}}"#).into(),
    ))
    .await
    .expect("auth watch");
    // Anonymous watches a different city, so a city event must not leak.
    anon.send(Message::Text(
        r#"{"op":"watch","cities":[7300000001]}"#.into(),
    ))
    .await
    .expect("anon watch");
    tokio::time::sleep(Duration::from_millis(50)).await;

    let notify_id = "22222222-2222-7222-8222-222222222222";
    let notify = json!({
        "id": notify_id,
        "kind": "outbid",
        "payload": {"auction_id": "a", "plot_id": "w1", "top_bid": 10},
        "ts": "2026-01-01T00:00:00Z"
    });
    let city_event = json!({
        "kind": "auction_bid",
        "plot_id": "w1",
        "data": {"top_bid": 10},
        "ts": "2026-01-01T00:00:00Z"
    });

    let auth_subject = format!("player.{account}.notify");
    let city_subject = format!("city.{city}.event");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut saw_notify = false;
    let mut saw_city = false;
    while tokio::time::Instant::now() < deadline && !(saw_notify && saw_city) {
        publisher
            .publish(
                auth_subject.clone(),
                serde_json::to_vec(&notify).expect("bytes").into(),
            )
            .await
            .expect("publish notify");
        publisher
            .publish(
                city_subject.clone(),
                serde_json::to_vec(&city_event).expect("bytes").into(),
            )
            .await
            .expect("publish city");
        publisher.flush().await.expect("flush");
        let step = timeout(Duration::from_millis(200), auth.next()).await;
        if let Ok(Some(Ok(Message::Text(text)))) = step {
            let value: Value = serde_json::from_str(text.as_str()).expect("json");
            if value["t"] == "notify" && value["id"] == notify_id {
                assert_eq!(value["kind"], "outbid");
                assert_eq!(value["payload"]["top_bid"], 10);
                saw_notify = true;
            }
            if value["t"] == "city" && value["city_id"] == city {
                saw_city = true;
            }
        }
    }
    assert!(saw_notify, "authenticated socket missed notify");
    assert!(saw_city, "authenticated socket missed city event");

    let leaked = timeout(Duration::from_millis(300), anon.next()).await;
    if let Ok(Some(Ok(Message::Text(text)))) = leaked {
        let value: Value = serde_json::from_str(text.as_str()).expect("json");
        assert_ne!(
            value["t"], "notify",
            "anonymous socket received a player notify"
        );
        assert_ne!(
            value["city_id"], city,
            "anonymous socket received the other city's event"
        );
    }

    // Budapest tick goes only to a watcher of that city.
    anon.send(Message::Text(r#"{"op":"watch","cities":[37244]}"#.into()))
        .await
        .expect("budapest");
    tokio::time::sleep(Duration::from_millis(30)).await;
    let tick = json!({
        "city_id": 37244,
        "hour": "2026-01-01T00:00:00Z",
        "duration_ms": 4,
        "metrics": {"members": 2, "price_index": 1.0},
        "ts": "2026-01-01T01:00:00Z"
    });
    publisher
        .publish(
            "world.tick.done",
            serde_json::to_vec(&tick).expect("bytes").into(),
        )
        .await
        .expect("tick");
    publisher.flush().await.expect("flush");
    let frame = next_matching(&mut anon, |value| {
        value["t"] == "tick" && value["city_id"] == 37244
    })
    .await;
    assert_eq!(frame["city_id"], 37244);
    assert_eq!(frame["metrics"]["members"], 2);

    cancel.cancel();
    let _ = timeout(Duration::from_secs(3), task).await;
}

//! Socket protocol tests. No NATS and no Postgres: session versions come
//! from [`terra_rt::MemorySessions`].

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::{SinkExt, StreamExt};
use serde_json::Value;
use terra_core::domain::AccountId;
use terra_core::ids::new_v7;
use terra_rt::{Limits, MemorySessions, Sessions, Settings, serve};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::{
    connect_async, tungstenite::Message, tungstenite::client::IntoClientRequest,
};
use tokio_util::sync::CancellationToken;

const SECRET: &str = "dev-only-not-for-production-jwt-secret";

struct Running {
    addr: SocketAddr,
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

async fn start(limits: Limits, sessions: Arc<MemorySessions>) -> Running {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let cancel = CancellationToken::new();
    let cancel_server = cancel.clone();
    let task = tokio::spawn(async move {
        serve(
            listener,
            Settings {
                sessions: Sessions::Memory(sessions),
                nats: None,
                jwt_secret: SECRET.to_owned(),
                limits,
                metrics: None,
                trusted_proxies: terra_core::net::TrustedProxies::parse("127.0.0.0/8")
                    .expect("proxies"),
            },
            cancel_server,
        )
        .await
        .expect("serve");
    });
    Running { addr, cancel, task }
}

impl Running {
    async fn stop(self) {
        self.cancel.cancel();
        let _ = timeout(Duration::from_secs(3), self.task).await;
    }
}

fn sign(account: AccountId, ver: i64) -> String {
    let exp = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_secs()
            + 3_600,
    )
    .expect("exp");
    let claims = serde_json::json!({
        "sub": account.as_uuid(),
        "ver": ver,
        "exp": exp,
    });
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(SECRET.as_bytes()).expect("key"),
    )
    .expect("sign")
}

async fn ws_text(
    addr: SocketAddr,
    cookie: Option<&str>,
) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>> {
    let mut request = format!("ws://{addr}/rt/ws")
        .into_client_request()
        .expect("request");
    if let Some(cookie) = cookie {
        request.headers_mut().insert(
            "Cookie",
            format!("terra_session={cookie}").parse().expect("cookie"),
        );
    }
    let (socket, response) = connect_async(request).await.expect("connect");
    assert_eq!(response.status().as_u16(), 101);
    socket
}

async fn next_text(
    socket: &mut tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>,
) -> Value {
    let message = timeout(Duration::from_secs(2), socket.next())
        .await
        .expect("timeout")
        .expect("message")
        .expect("frame");
    let Message::Text(text) = message else {
        panic!("expected text, got {message:?}");
    };
    serde_json::from_str(text.as_str()).expect("json")
}

async fn http(addr: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.expect("tcp");
    stream.write_all(request.as_bytes()).await.expect("write");
    let mut buf = vec![0_u8; 8192];
    let n = timeout(Duration::from_secs(2), stream.read(&mut buf))
        .await
        .expect("read timeout")
        .expect("read");
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[tokio::test]
async fn anonymous_hello_ping_and_bad_token() {
    let running = start(Limits::default(), Arc::new(MemorySessions::new())).await;

    let mut socket = ws_text(running.addr, None).await;
    let hello = next_text(&mut socket).await;
    assert_eq!(hello["t"], "hello");
    assert!(hello["account_id"].is_null());
    assert!(hello["conn_id"].is_string());
    socket
        .send(Message::Text(r#"{"op":"ping"}"#.into()))
        .await
        .expect("ping");
    let pong = next_text(&mut socket).await;
    assert_eq!(pong["t"], "pong");

    let status = http(
        running.addr,
        "GET /rt/ws HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nCookie: terra_session=not-a-jwt\r\n\r\n",
    )
    .await;
    assert!(status.starts_with("HTTP/1.1 401"), "{status}");

    let health = http(
        running.addr,
        "GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n",
    )
    .await;
    assert!(health.contains("\"status\":\"ok\""), "{health}");
    assert!(health.contains("\"connections\":"), "{health}");

    running.stop().await;
}

#[tokio::test]
async fn authenticated_hello_uses_session_ver() {
    let memory = Arc::new(MemorySessions::new());
    let account = AccountId::from_uuid(new_v7());
    memory.insert(account, 3);
    let running = start(Limits::default(), Arc::clone(&memory)).await;
    let token = sign(account, 3);
    let mut socket = ws_text(running.addr, Some(&token)).await;
    let hello = next_text(&mut socket).await;
    assert_eq!(hello["t"], "hello");
    assert_eq!(hello["account_id"], account.as_uuid().to_string());

    let stale = sign(account, 2);
    let status = http(
        running.addr,
        &format!(
            "GET /rt/ws HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nCookie: terra_session={stale}\r\n\r\n"
        ),
    )
    .await;
    assert!(status.starts_with("HTTP/1.1 401"), "{status}");
    running.stop().await;
}

#[tokio::test]
async fn sse_watch_requires_csrf_and_the_same_caller() {
    let running = start(Limits::default(), Arc::new(MemorySessions::new())).await;
    let mut stream = TcpStream::connect(running.addr).await.expect("tcp");
    stream
        .write_all(
            b"GET /rt/sse HTTP/1.1\r\nHost: localhost\r\nAccept: text/event-stream\r\nX-Forwarded-For: 203.0.113.50\r\n\r\n",
        )
        .await
        .expect("write");
    let mut buf = vec![0_u8; 4096];
    let n = timeout(Duration::from_secs(2), stream.read(&mut buf))
        .await
        .expect("sse timeout")
        .expect("sse");
    let body = String::from_utf8_lossy(&buf[..n]);
    assert!(body.contains("200"), "{body}");
    let data = body.split("data:").nth(1).expect("data").trim();
    let hello: Value = serde_json::from_str(data).expect("hello");
    let conn_id = hello["conn_id"].as_str().expect("conn");
    assert!(hello["account_id"].is_null());

    let missing = http(
        running.addr,
        &format!(
            "POST /rt/watch HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nX-Forwarded-For: 203.0.113.50\r\n\r\n{{\"conn_id\":\"{conn_id}\",\"cities\":[37244]}}",
            format!(r#"{{"conn_id":"{conn_id}","cities":[37244]}}"#).len()
        ),
    )
    .await;
    assert!(missing.starts_with("HTTP/1.1 403"), "{missing}");

    let payload = format!(r#"{{"conn_id":"{conn_id}","cities":[37244]}}"#);
    let ok = http(
        running.addr,
        &format!(
            "POST /rt/watch HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nX-Terra-CSRF: 1\r\nX-Forwarded-For: 203.0.113.50\r\n\r\n{payload}",
            payload.len()
        ),
    )
    .await;
    assert!(ok.starts_with("HTTP/1.1 204"), "{ok}");

    let other_ip = http(
        running.addr,
        &format!(
            "POST /rt/watch HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nX-Terra-CSRF: 1\r\nX-Forwarded-For: 203.0.113.99\r\n\r\n{payload}",
            payload.len()
        ),
    )
    .await;
    assert!(other_ip.starts_with("HTTP/1.1 403"), "{other_ip}");

    let too_many = format!(r#"{{"conn_id":"{conn_id}","cities":[1,2,3,4,5,6,7,8,9,10]}}"#);
    let rejected = http(
        running.addr,
        &format!(
            "POST /rt/watch HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nX-Terra-CSRF: 1\r\nX-Forwarded-For: 203.0.113.50\r\n\r\n{too_many}",
            too_many.len()
        ),
    )
    .await;
    assert!(rejected.starts_with("HTTP/1.1 400"), "{rejected}");
    assert!(rejected.contains("cities"), "{rejected}");

    drop(stream);
    running.stop().await;
}

#[tokio::test]
async fn eleventh_socket_from_one_ip_is_rejected() {
    let running = start(
        Limits {
            per_ip: 1,
            per_account: 5,
        },
        Arc::new(MemorySessions::new()),
    )
    .await;
    let mut held = Vec::new();
    for _ in 0..1 {
        let mut request = format!("ws://{}/rt/ws", running.addr)
            .into_client_request()
            .expect("request");
        request
            .headers_mut()
            .insert("X-Forwarded-For", "203.0.113.7".parse().expect("ip"));
        let (socket, _) = connect_async(request).await.expect("first of cap");
        held.push(socket);
    }
    let mut again = format!("ws://{}/rt/ws", running.addr)
        .into_client_request()
        .expect("request");
    again
        .headers_mut()
        .insert("X-Forwarded-For", "203.0.113.7".parse().expect("ip"));
    let err = connect_async(again).await.expect_err("over cap");
    let text = err.to_string();
    assert!(text.contains("429"), "{text}");
    drop(held);
    running.stop().await;
}

//! Idle-connection probe.
//!
//! ```text
//! cargo run --release --example load -- --connections 2000
//! ```
//!
//! The child process is the gateway. The parent opens that many `WebSocket`
//! clients and prints the child's `VmRSS`. Production caps stay at 10 per
//! IP and 5 per account; this probe raises them so one host can hold the
//! idle set the acceptance check asks for.

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use futures::{SinkExt, StreamExt};
use terra_rt::{Limits, MemorySessions, Sessions, Settings, serve};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::sync::Semaphore;
use tokio_tungstenite::{
    connect_async, tungstenite::Message, tungstenite::client::IntoClientRequest,
};
use tokio_util::sync::CancellationToken;

const SECRET: &str = "dev-only-not-for-production-jwt-secret";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    raise_nofile()?;
    if std::env::args().any(|arg| arg == "--server") {
        return server().await;
    }
    client().await
}

fn raise_nofile() -> anyhow::Result<()> {
    let target = 16_384_u64;
    let (soft, hard) = rlimit::Resource::NOFILE
        .get()
        .context("read RLIMIT_NOFILE")?;
    if soft >= target {
        return Ok(());
    }
    let ceiling = hard.max(target);
    if rlimit::Resource::NOFILE.set(target, ceiling).is_err() {
        rlimit::Resource::NOFILE
            .set(hard, hard)
            .context("raise RLIMIT_NOFILE")?;
    }
    Ok(())
}

fn connection_count() -> anyhow::Result<usize> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--connections" {
            let raw = args.next().context("--connections needs a number")?;
            return raw.parse().context("connections");
        }
        if let Some(raw) = arg.strip_prefix("--connections=") {
            return raw.parse().context("connections");
        }
    }
    Ok(2_000)
}

async fn server() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await.context("bind")?;
    let addr = listener.local_addr().context("local address")?;
    println!("ready {addr}");
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let cancel = CancellationToken::new();
    let cancel_signal = cancel.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        cancel_signal.cancel();
    });
    serve(
        listener,
        Settings {
            sessions: Sessions::Memory(Arc::new(MemorySessions::new())),
            nats: None,
            jwt_secret: SECRET.to_owned(),
            limits: Limits {
                per_ip: 100_000,
                per_account: 100_000,
            },
            metrics: None,
            trusted_proxies: terra_core::net::TrustedProxies::parse("127.0.0.0/8")
                .expect("proxies"),
        },
        cancel,
    )
    .await
}

async fn client() -> anyhow::Result<()> {
    let connections = connection_count()?;
    let exe = std::env::current_exe().context("current exe")?;
    let mut child = Command::new(exe)
        .arg("--server")
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .context("spawn server")?;
    let stdout = child.stdout.take().context("server stdout")?;
    let mut lines = BufReader::new(stdout).lines();
    let ready = lines
        .next_line()
        .await
        .context("read ready")?
        .context("server exited before ready")?;
    let addr = ready
        .strip_prefix("ready ")
        .context("ready line")?
        .to_owned();

    let limit = Arc::new(Semaphore::new(200));
    let mut tasks = Vec::with_capacity(connections);
    for index in 0..connections {
        let permit = Arc::clone(&limit);
        let addr = addr.clone();
        tasks.push(tokio::spawn(async move {
            let _permit = permit.acquire_owned().await.context("semaphore")?;
            let mut request = format!("ws://{addr}/rt/ws")
                .into_client_request()
                .context("request")?;
            // Distinct forwarded addresses keep the probe honest about the
            // header parser while still allowing the raised cap.
            let ip = format!(
                "10.{}.{}.{}",
                index / 65_536,
                (index / 256) % 256,
                index % 256
            );
            request
                .headers_mut()
                .insert("X-Forwarded-For", ip.parse().context("ip")?);
            let (mut socket, _) = connect_async(request).await.context("connect")?;
            let hello = tokio::time::timeout(Duration::from_secs(5), socket.next())
                .await
                .context("hello timeout")?
                .context("closed")?
                .context("hello frame")?;
            let Message::Text(text) = hello else {
                anyhow::bail!("expected hello text");
            };
            if !text.as_str().contains("\"t\":\"hello\"") {
                anyhow::bail!("unexpected hello: {text}");
            }
            // Hold the socket open and answer protocol pings so the server's
            // silence timer does not close an otherwise idle client.
            let (mut write, mut read) = socket.split();
            tokio::spawn(async move {
                while let Some(message) = read.next().await {
                    if let Ok(Message::Ping(payload)) = message {
                        let _ = write.send(Message::Pong(payload)).await;
                    }
                }
            });
            Ok::<(), anyhow::Error>(())
        }));
    }

    let mut opened = 0_usize;
    for task in tasks {
        task.await.context("join")??;
        opened += 1;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;

    let pid = child.id().context("server pid")?;
    let rss_kib = child_rss(pid).await?;
    let limit_kib = 200 * 1024;
    println!("connections={opened} rss_kib={rss_kib} limit_kib={limit_kib}");
    let _ = child.kill().await;
    let _ = child.wait().await;
    if rss_kib >= limit_kib {
        anyhow::bail!("rss {rss_kib} KiB is not under {limit_kib} KiB");
    }
    Ok(())
}

async fn child_rss(pid: u32) -> anyhow::Result<u64> {
    let text = tokio::fs::read_to_string(format!("/proc/{pid}/status"))
        .await
        .context("read VmRSS")?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kib: u64 = rest
                .split_whitespace()
                .next()
                .context("VmRSS value")?
                .parse()
                .context("parse VmRSS")?;
            return Ok(kib);
        }
    }
    anyhow::bail!("VmRSS missing")
}

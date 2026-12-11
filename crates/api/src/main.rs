//! `terra-api` process. HTTP on `BIND`, Prometheus on `METRICS_BIND`.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::Router;
use axum::routing::get;
use clap::Parser;
use terra_api::state::{AppState, Mailer, Settings, SharedConfig};
use terra_api::store::{self, Db};
use terra_core::clock::GameClock;
use terra_core::config_watch::ConfigHandle;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Parser)]
#[command(name = "terra-api")]
struct Args {
    /// Postgres URL for `terra_app`.
    #[arg(long, env = "DATABASE_URL")]
    database_url: String,
    /// NATS server.
    #[arg(long, env = "NATS_URL", default_value = "nats://127.0.0.1:4222")]
    nats_url: String,
    /// HS256 secret. Never logged.
    #[arg(long, env = "JWT_SECRET")]
    jwt_secret: String,
    /// Origin used in magic links.
    #[arg(long, env = "PUBLIC_URL", default_value = "http://localhost:8091")]
    public_url: String,
    /// HTTP listen address.
    #[arg(long, env = "BIND", default_value = "0.0.0.0:8080")]
    bind: String,
    /// Prometheus listen address.
    #[arg(long, env = "METRICS_BIND", default_value = "0.0.0.0:9100")]
    metrics_bind: String,
    /// Photon base URL.
    #[arg(long, env = "GEOCODER_URL", default_value = "https://photon.komoot.io")]
    geocoder_url: String,
    /// SMTP host.
    #[arg(long, env = "SMTP_HOST", default_value = "127.0.0.1")]
    smtp_host: String,
    /// SMTP port.
    #[arg(long, env = "SMTP_PORT", default_value_t = 1025_u16)]
    smtp_port: u16,
    /// `off` for Mailpit. Anything else starts TLS.
    #[arg(long, env = "SMTP_TLS", default_value = "off")]
    smtp_tls: String,
    /// From address.
    #[arg(long, env = "SMTP_FROM", default_value = "noreply@terrastead.local")]
    smtp_from: String,
    /// SMTP user. With `SMTP_PASSWORD`, turns on authentication.
    #[arg(long, env = "SMTP_USERNAME", default_value = "")]
    smtp_username: String,
    /// SMTP password. Never logged.
    #[arg(
        long,
        env = "SMTP_PASSWORD",
        default_value = "",
        hide_env_values = true
    )]
    smtp_password: String,
    /// `Domain` of the session cookie, for example `.terrastead.world`.
    #[arg(long, env = "COOKIE_DOMAIN", default_value = "")]
    cookie_domain: String,
    /// Business portal URL, served in the public config.
    #[arg(long, env = "BUSINESS_URL", default_value = "/business/")]
    business_url: String,
    /// NATS KV bucket that holds the config bundle.
    #[arg(long, env = "CONFIG_BUCKET", default_value = "config")]
    config_bucket: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let args = Args::parse();
    terra_api::auth::check_jwt_secret(&args.jwt_secret, terra_api::auth::dev_mode())?;
    terra_api::geo::trusted_from_env()
        .map_err(|err| anyhow::anyhow!("API_TRUSTED_PROXIES: {err}"))?;
    let recorder = metrics_exporter_prometheus::PrometheusBuilder::new()
        .install_recorder()
        .context("metrics recorder")?;
    let cancel = CancellationToken::new();
    let state = Box::pin(wait_ready(&args, cancel.clone())).await?;
    terra_api::spawn_player_gauge(state.clone());
    let metrics_cancel = cancel.clone();
    let metrics_bind = args.metrics_bind.clone();
    let metrics = tokio::spawn(async move {
        if let Err(err) = serve_metrics(metrics_bind, recorder, metrics_cancel).await {
            tracing::error!(error = %err, "metrics server stopped");
        }
    });
    let listener = tokio::net::TcpListener::bind(&args.bind)
        .await
        .with_context(|| format!("bind {}", args.bind))?;
    tracing::info!(addr = %args.bind, "listening");
    let app = terra_api::app(state);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal().await;
        cancel.cancel();
    })
    .await
    .context("http server")?;
    metrics.abort();
    Ok(())
}

async fn wait_ready(args: &Args, cancel: CancellationToken) -> anyhow::Result<AppState> {
    let mut attempt = 0_u32;
    loop {
        if cancel.is_cancelled() {
            anyhow::bail!("shutdown before the api was ready");
        }
        attempt += 1;
        if let Ok(state) = Box::pin(try_ready(args, cancel.clone())).await {
            return Ok(state);
        }
        tracing::warn!(attempt, "schema or config bundle is not ready");
        tokio::select! {
            () = cancel.cancelled() => anyhow::bail!("shutdown before the api was ready"),
            () = tokio::time::sleep(Duration::from_secs(2)) => {}
        }
    }
}

async fn try_ready(args: &Args, cancel: CancellationToken) -> Result<AppState, ()> {
    let nats = async_nats::connect(&args.nats_url).await.map_err(|_| ())?;
    let js = async_nats::jetstream::new(nats.clone());
    let handle = Box::pin(ConfigHandle::connect(&nats, &args.config_bucket))
        .await
        .map_err(|_| ())?;
    let db = Db::connect(&args.database_url, 8).await.map_err(|_| ())?;
    let ready = store::schema_ready(&db).await.unwrap_or(false);
    if !ready {
        return Err(());
    }
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| ())?;
    let clock = GameClock::from_env().map_err(|_| ())?;
    let mailer = build_mailer(args).map_err(|_| ())?;
    let trusted = terra_api::geo::trusted_from_env().map_err(|err| {
        tracing::error!(%err, "API_TRUSTED_PROXIES");
    })?;
    let geo = terra_api::geo::Geo {
        db: terra_api::geo::GeoDb::from_env().await,
        trusted,
    };
    Ok(AppState {
        db,
        nats: Some(nats),
        js: Some(js),
        config: SharedConfig::live(handle),
        mailer,
        http,
        limits: terra_api::state::RateLimiter::new(),
        clock,
        settings: Settings {
            public_url: args.public_url.clone(),
            secure_cookie: secure_cookie(&args.public_url),
            geocoder_url: args.geocoder_url.clone(),
            jwt_secret: Arc::<[u8]>::from(args.jwt_secret.as_bytes()),
            cookie_domain: Some(args.cookie_domain.trim().to_owned()).filter(|d| !d.is_empty()),
            business_url: args.business_url.clone(),
        },
        sessions: terra_api::state::SessionCache::new(),
        touches: terra_api::state::TouchCache::default(),
        search: terra_api::state::SearchCache::new(),
        geo,
        cancel,
    })
}

/// How the SMTP connection is secured (`SMTP_TLS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SmtpTls {
    /// Plain, for Mailpit.
    Off,
    /// Upgrade with STARTTLS (port 587).
    StartTls,
    /// TLS from the first byte (port 465).
    Tls,
}

impl SmtpTls {
    fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "false" | "" => Self::Off,
            "tls" | "smtps" | "implicit" => Self::Tls,
            _ => Self::StartTls,
        }
    }
}

fn build_mailer(args: &Args) -> anyhow::Result<Mailer> {
    type Builder = lettre::transport::smtp::AsyncSmtpTransportBuilder;
    let builder: Builder = match SmtpTls::parse(&args.smtp_tls) {
        SmtpTls::Off => {
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::builder_dangerous(&args.smtp_host)
        }
        SmtpTls::StartTls => {
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::starttls_relay(&args.smtp_host)
                .context("smtp starttls relay")?
        }
        SmtpTls::Tls => {
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::relay(&args.smtp_host)
                .context("smtp tls relay")?
        }
    };
    let mut builder = builder.port(args.smtp_port);
    if !args.smtp_username.is_empty() {
        builder = builder.credentials(lettre::transport::smtp::authentication::Credentials::new(
            args.smtp_username.clone(),
            args.smtp_password.clone(),
        ));
    }
    Ok(Mailer::Smtp {
        transport: Arc::new(builder.build()),
        from: args.smtp_from.clone(),
    })
}

fn secure_cookie(public_url: &str) -> bool {
    let lower = public_url.to_ascii_lowercase();
    lower.starts_with("https://") && !lower.contains("localhost") && !lower.contains("127.0.0.1")
}

async fn serve_metrics(
    bind: String,
    recorder: metrics_exporter_prometheus::PrometheusHandle,
    cancel: CancellationToken,
) -> anyhow::Result<()> {
    let app = Router::new().route(
        "/metrics",
        get(move || {
            let body = recorder.render();
            async move { body }
        }),
    );
    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .with_context(|| format!("metrics bind {bind}"))?;
    axum::serve(listener, app.into_make_service())
        .with_graceful_shutdown(cancel.cancelled_owned())
        .await
        .context("metrics server")
}

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        result = ctrl_c => {
            if result.is_err() {
                tracing::warn!("ctrl-c listener failed");
            }
        }
        () = terminate => {}
    }
    tracing::info!("shutdown");
}

#[cfg(test)]
mod tests {
    use super::SmtpTls;

    #[test]
    fn smtp_tls_modes() {
        assert_eq!(SmtpTls::parse("off"), SmtpTls::Off);
        assert_eq!(SmtpTls::parse(""), SmtpTls::Off);
        assert_eq!(SmtpTls::parse("starttls"), SmtpTls::StartTls);
        assert_eq!(SmtpTls::parse("on"), SmtpTls::StartTls);
        assert_eq!(SmtpTls::parse("TLS"), SmtpTls::Tls);
    }
}

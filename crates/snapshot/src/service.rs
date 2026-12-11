//! Process loop: `JetStream`, debounce, and `--backfill`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context;
use async_nats::jetstream;
use async_nats::jetstream::AckKind;
use async_nats::jetstream::consumer::pull;
use async_nats::jetstream::consumer::{AckPolicy, DeliverPolicy, PullConsumer};
use chrono::{DateTime, TimeDelta, Utc};
use futures::StreamExt;
use terra_core::cel::CompiledBundle;
use terra_core::config::Bundle;
use terra_core::config_watch::ConfigHandle;
use tokio::signal::unix::{SignalKind, signal};

use crate::model::{CityMetrics, PublicEvent};
use crate::objects::{ObjectHeaders, S3Objects, SnapshotObjects};
use crate::publish::{DirtySet, FlushReport, Publisher};
use crate::queries::Db;
use crate::source::SnapshotSource;
use crate::tiles;

/// How long dirty cities wait before a flush, unless an hour closes.
pub const FLUSH_INTERVAL: Duration = Duration::from_secs(30);

const CONSUMER: &str = "snapshot";
/// Deliveries before `JetStream` stops redelivering a message that keeps failing.
const MAX_DELIVER: i64 = 5;
/// Redelivery delay after a transient failure (database read).
const RETRY_DELAY: Duration = Duration::from_secs(5);
/// Applied-but-unflushed messages held before a flush is forced.
const MAX_PENDING_ACKS: usize = 512;

/// Running snapshot publisher.
pub struct Service {
    db: Db,
    objects: S3Objects,
    nats: async_nats::Client,
    rules: Rules,
    publisher: Publisher,
    dirty: DirtySet,
    consumer: Option<PullConsumer>,
    /// Applied messages, acknowledged only once a flush has persisted their
    /// effect. A crash before that redelivers them, so the dirty set is not lost.
    pending_acks: Vec<jetstream::Message>,
}

enum Rules {
    Live(ConfigHandle),
    Fixed(Arc<CompiledBundle>),
    Missing,
}

impl Rules {
    fn bundle(&self) -> Option<Arc<CompiledBundle>> {
        match self {
            Self::Live(handle) => Some(handle.current()),
            Self::Fixed(bundle) => Some(Arc::clone(bundle)),
            Self::Missing => None,
        }
    }

    fn version(&self) -> u64 {
        self.bundle().map_or(0, |bundle| bundle.version())
    }
}

impl Service {
    /// Connects to Postgres, object storage, and NATS using the process environment.
    ///
    /// # Errors
    ///
    /// Returns an error when a required variable is missing or a connection fails.
    pub async fn from_env() -> anyhow::Result<Self> {
        let database = std::env::var("DATABASE_URL").context("missing DATABASE_URL")?;
        let nats_url = std::env::var("NATS_URL").context("missing NATS_URL")?;
        let db = Db::connect(&database).await?;
        let objects = S3Objects::from_env()?;
        let nats = async_nats::connect(nats_url)
            .await
            .context("connect nats")?;
        let rules = load_rules(&nats).await;
        record_version(&rules);
        let mut publisher = Publisher::new();
        publisher.load_manifest(&objects).await?;
        Ok(Self {
            db,
            objects,
            nats,
            rules,
            publisher,
            dirty: DirtySet::default(),
            consumer: None,
            pending_acks: Vec::new(),
        })
    }

    /// Pool for the integration test's seed SQL.
    #[must_use]
    pub fn pool(&self) -> &sqlx::PgPool {
        self.db.pool()
    }

    /// Uncompressed object bytes.
    ///
    /// # Errors
    ///
    /// Returns an error when the store request fails.
    pub async fn object_json(&self, key: &str) -> anyhow::Result<Option<Vec<u8>>> {
        self.objects.get_json(key).await
    }

    /// Headers stored on `key`.
    ///
    /// # Errors
    ///
    /// Returns an error when the object is missing or the store request fails.
    pub async fn object_headers(&self, key: &str) -> anyhow::Result<ObjectHeaders> {
        self.objects.headers(key).await
    }

    /// Fills the event rings from the last seven days of `city.*.event`.
    ///
    /// # Errors
    ///
    /// Returns an error when the `EVENTS` stream cannot be read.
    pub async fn replay_events(&mut self) -> anyhow::Result<()> {
        let js = jetstream::new(self.nats.clone());
        let stream = js.get_stream("EVENTS").await.context("events stream")?;
        let start = Utc::now() - TimeDelta::days(7);
        let consumer = stream
            .create_consumer(pull::Config {
                filter_subject: "city.*.event".to_owned(),
                deliver_policy: DeliverPolicy::ByStartTime { start_time: start },
                ack_policy: AckPolicy::Explicit,
                inactive_threshold: Duration::from_secs(60),
                ..pull::Config::default()
            })
            .await
            .context("event replay consumer")?;
        let mut scanned = 0_usize;
        loop {
            let mut batch = consumer
                .fetch()
                .max_messages(256)
                .expires(Duration::from_millis(400))
                .messages()
                .await
                .context("replay fetch")?;
            let mut count = 0_usize;
            while let Some(item) = batch.next().await {
                let message = item.map_err(|err| anyhow::anyhow!("replay message: {err}"))?;
                count += 1;
                remember_event(
                    &mut self.publisher,
                    message.message.subject.as_str(),
                    &message.message.payload,
                );
                if let Err(err) = message.ack().await {
                    tracing::warn!(error = %err, "replay ack failed");
                }
            }
            if count == 0 {
                break;
            }
            scanned += count;
            if scanned >= 250_000 {
                tracing::warn!(scanned, "stopped event replay at the safety cap");
                break;
            }
        }
        tracing::info!(scanned, "rebuilt city event rings");
        Ok(())
    }

    /// Durable consumer for new tick and city events.
    ///
    /// # Errors
    ///
    /// Returns an error when the consumer cannot be created.
    pub async fn subscribe(&mut self) -> anyhow::Result<()> {
        let js = jetstream::new(self.nats.clone());
        let stream = js.get_stream("EVENTS").await.context("events stream")?;
        let consumer = stream
            .get_or_create_consumer(
                CONSUMER,
                pull::Config {
                    durable_name: Some(CONSUMER.to_owned()),
                    name: Some(CONSUMER.to_owned()),
                    filter_subjects: vec![
                        "world.tick.done".to_owned(),
                        "world.tick.hour_done".to_owned(),
                        "city.*.event".to_owned(),
                    ],
                    deliver_policy: DeliverPolicy::New,
                    ack_policy: AckPolicy::Explicit,
                    ack_wait: Duration::from_secs(120),
                    max_deliver: MAX_DELIVER,
                    ..pull::Config::default()
                },
            )
            .await
            .context("snapshot consumer")?;
        self.consumer = Some(consumer);
        Ok(())
    }

    /// Pulls one short batch and updates the dirty set. Does not flush.
    ///
    /// # Errors
    ///
    /// Returns an error when the consumer is missing or the pull fails.
    /// A malformed payload is terminated (counted and logged), a transient
    /// failure is naked for redelivery, and applied messages are acknowledged
    /// only after the next successful [`Self::flush`].
    pub async fn poll_batch(&mut self) -> anyhow::Result<()> {
        let messages = {
            let consumer = self
                .consumer
                .as_ref()
                .context("snapshot consumer is not subscribed")?;
            let mut batch = consumer
                .fetch()
                .max_messages(64)
                .expires(Duration::from_secs(1))
                .messages()
                .await
                .context("fetch events")?;
            let mut messages = Vec::new();
            while let Some(item) = batch.next().await {
                messages.push(item.map_err(|err| anyhow::anyhow!("event message: {err}"))?);
            }
            messages
        };
        for message in messages {
            let applied = apply_message(
                &mut self.publisher,
                &mut self.dirty,
                &self.db,
                message.message.subject.as_str(),
                &message.message.payload,
            )
            .await;
            match applied {
                Ok(()) => self.pending_acks.push(message),
                Err(ApplyError::Malformed(err)) => {
                    // Redelivery cannot fix a bad payload: terminate it.
                    metrics::counter!("terra_snapshot_malformed_events_total").increment(1);
                    tracing::warn!(
                        error = %err,
                        subject = message.message.subject.as_str(),
                        "dropping malformed event"
                    );
                    if let Err(term_err) = message.ack_with(AckKind::Term).await {
                        tracing::warn!(error = %term_err, "term failed");
                    }
                }
                Err(ApplyError::Transient(err)) => {
                    tracing::warn!(
                        error = %err,
                        subject = message.message.subject.as_str(),
                        "event will be retried"
                    );
                    if let Err(nak_err) = message.ack_with(AckKind::Nak(Some(RETRY_DELAY))).await {
                        tracing::warn!(error = %nak_err, "nak failed");
                    }
                }
            }
        }
        if self.pending_acks.len() >= MAX_PENDING_ACKS {
            self.dirty.flush_now = true;
        }
        Ok(())
    }

    /// Acknowledges every applied message after its effect has been flushed.
    async fn ack_flushed(&mut self) {
        for message in self.pending_acks.drain(..) {
            if let Err(err) = message.ack().await {
                tracing::warn!(error = %err, "ack failed");
            }
        }
    }

    /// Extends the ack deadline of held messages while a flush keeps failing.
    async fn keep_pending_alive(&self) {
        for message in &self.pending_acks {
            let _ = message.ack_with(AckKind::Progress).await;
        }
    }

    /// Exports every active city once.
    ///
    /// # Errors
    ///
    /// Returns an error when a read or a write fails.
    pub async fn backfill(&mut self) -> anyhow::Result<FlushReport> {
        let cities = self.db.active_cities().await?;
        for city in cities {
            self.dirty.cities.insert(city.city_id);
        }
        self.dirty.flush_now = true;
        self.flush().await
    }

    /// `true` after `world.tick.hour_done` until the flush completes.
    #[must_use]
    pub fn wants_flush(&self) -> bool {
        self.dirty.flush_now
    }

    /// Flushes the dirty set now.
    ///
    /// # Errors
    ///
    /// Returns an error when a read or a write fails. The dirty set is kept.
    pub async fn flush(&mut self) -> anyhow::Result<FlushReport> {
        let bundle = self.rules.bundle();
        let report = self
            .publisher
            .flush(
                &mut self.dirty,
                &self.db,
                &self.objects,
                bundle.as_deref(),
                Utc::now(),
            )
            .await?;
        record_version(&self.rules);
        self.ack_flushed().await;
        tracing::info!(
            cities = report.cities,
            written = report.written,
            skipped = report.skipped,
            deleted = report.deleted,
            "flushed snapshots"
        );
        Ok(report)
    }

    /// Consumes events until the process is signalled.
    ///
    /// # Errors
    ///
    /// Returns an error when the consumer is missing or signal handling fails.
    /// A failed flush is logged and retried on the next pass.
    pub async fn run(&mut self) -> anyhow::Result<()> {
        if self.consumer.is_none() {
            self.subscribe().await?;
        }
        let mut terminate = signal(SignalKind::terminate()).context("listen for sigterm")?;
        let mut interrupt = signal(SignalKind::interrupt()).context("listen for sigint")?;
        let mut last_flush = Instant::now();
        loop {
            tokio::select! {
                _ = interrupt.recv() => {
                    tracing::info!("shutting down");
                    break;
                }
                _ = terminate.recv() => {
                    tracing::info!("shutting down");
                    break;
                }
                result = self.poll_batch() => {
                    if let Err(err) = result {
                        tracing::warn!(error = format!("{err:#}"), "snapshot poll failed");
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        continue;
                    }
                    let due = last_flush.elapsed() >= FLUSH_INTERVAL;
                    let pending = !self.dirty.cities.is_empty() || !self.dirty.tiles.is_empty();
                    if self.dirty.flush_now || (due && pending) {
                        match self.flush().await {
                            Ok(_) => last_flush = Instant::now(),
                            Err(err) => {
                                tracing::error!(error = format!("{err:#}"), "flush failed");
                                self.keep_pending_alive().await;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// Prometheus `/metrics` on port 9100.
///
/// # Errors
///
/// Returns an error when the listener cannot bind.
pub fn install_metrics() -> anyhow::Result<()> {
    metrics_exporter_prometheus::PrometheusBuilder::new()
        .with_http_listener(std::net::SocketAddr::from(([0, 0, 0, 0], 9100)))
        .install()
        .map_err(|err| anyhow::anyhow!("metrics listener: {err}"))?;
    Ok(())
}

async fn load_rules(nats: &async_nats::Client) -> Rules {
    match Box::pin(ConfigHandle::connect(nats, "config")).await {
        Ok(handle) => {
            tracing::info!(version = handle.version(), "watching config bundle");
            return Rules::Live(handle);
        }
        Err(err) => {
            tracing::warn!(error = %err, "config bucket has no effective bundle");
        }
    }
    match load_disk_bundle() {
        Ok(bundle) => {
            tracing::info!(version = bundle.version(), "loaded config from config/");
            Rules::Fixed(Arc::new(bundle))
        }
        Err(err) => {
            tracing::error!(error = %err, "no config bundle; npc rents will be omitted");
            Rules::Missing
        }
    }
}

fn load_disk_bundle() -> anyhow::Result<CompiledBundle> {
    let bundle = Bundle::load_dir("config").map_err(|err| anyhow::anyhow!("read config: {err}"))?;
    CompiledBundle::compile(&bundle).map_err(|err| anyhow::anyhow!("compile config: {err}"))
}

fn record_version(rules: &Rules) {
    let shown = u32::try_from(rules.version()).unwrap_or(u32::MAX);
    metrics::gauge!("terra_config_version").set(f64::from(shown));
}

fn remember_event(publisher: &mut Publisher, subject: &str, payload: &[u8]) {
    let Some(city_id) = city_id_from_subject(subject) else {
        return;
    };
    let Ok(body) = serde_json::from_slice::<CityEvent>(payload) else {
        return;
    };
    publisher.note_event(city_id, event_from(&body));
}

/// Why one event could not be applied.
enum ApplyError {
    /// The payload cannot be parsed; redelivery will not help.
    Malformed(anyhow::Error),
    /// A read failed; the event may succeed later.
    Transient(anyhow::Error),
}

fn parse<T: serde::de::DeserializeOwned>(
    payload: &[u8],
    what: &'static str,
) -> Result<T, ApplyError> {
    serde_json::from_slice(payload)
        .with_context(|| what)
        .map_err(ApplyError::Malformed)
}

async fn apply_message(
    publisher: &mut Publisher,
    dirty: &mut DirtySet,
    db: &Db,
    subject: &str,
    payload: &[u8],
) -> Result<(), ApplyError> {
    if subject == "world.tick.done" {
        let body: TickDone = parse(payload, "tick done payload")?;
        publisher.note_tick(body.city_id, body.hour, body.metrics);
        dirty.cities.insert(body.city_id);
        return Ok(());
    }
    if subject == "world.tick.hour_done" {
        let body: HourDone = parse(payload, "hour done payload")?;
        publisher.note_hour(body.hour);
        dirty.flush_now = true;
        return Ok(());
    }
    if let Some(city_id) = city_id_from_subject(subject) {
        let body: CityEvent = parse(payload, "city event payload")?;
        publisher.note_event(city_id, event_from(&body));
        dirty.cities.insert(city_id);
        if let Some(plot_id) = body.plot_id.as_deref()
            && let Some((lon, lat)) = db.centroid(plot_id).await.map_err(ApplyError::Transient)?
            && let Some(tile) = tiles::tile_of(lon, lat)
        {
            dirty.tiles.insert((city_id, tile.x, tile.y));
        }
    }
    Ok(())
}

fn event_from(body: &CityEvent) -> PublicEvent {
    PublicEvent {
        kind: body.kind.clone(),
        plot: body.plot_id.clone(),
        time: body.ts.unwrap_or_else(Utc::now),
    }
}

fn city_id_from_subject(subject: &str) -> Option<i64> {
    let mut parts = subject.split('.');
    if parts.next() != Some("city") {
        return None;
    }
    let id = parts.next()?;
    if parts.next() != Some("event") || parts.next().is_some() {
        return None;
    }
    id.parse().ok()
}

#[derive(serde::Deserialize)]
struct TickDone {
    city_id: i64,
    hour: DateTime<Utc>,
    #[serde(default)]
    metrics: Option<CityMetrics>,
}

#[derive(serde::Deserialize)]
struct HourDone {
    hour: DateTime<Utc>,
}

#[derive(serde::Deserialize)]
struct CityEvent {
    kind: String,
    #[serde(default)]
    plot_id: Option<String>,
    #[serde(default)]
    ts: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_json_is_malformed_not_transient() {
        assert!(matches!(
            parse::<HourDone>(b"{nope", "hour done payload"),
            Err(ApplyError::Malformed(_))
        ));
        assert!(parse::<HourDone>(br#"{"hour":"2026-01-01T00:00:00Z"}"#, "x").is_ok());
    }
}

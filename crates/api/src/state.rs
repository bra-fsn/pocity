//! Process state shared by every request.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use async_nats::jetstream;
use chrono::{DateTime, Utc};
use terra_core::cel::CompiledBundle;
use terra_core::clock::GameClock;
use terra_core::config::Bundle;
use terra_core::config_watch::{CityLevers, ConfigHandle};
use terra_core::domain::CityId;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::store::Db;

/// How a request is throttled.
#[derive(Clone)]
pub struct RateLimiter {
    buckets: Arc<Mutex<HashMap<String, Bucket>>>,
}

#[derive(Clone, Copy)]
struct Bucket {
    tokens: f64,
    updated: Instant,
}

impl RateLimiter {
    /// An empty set of buckets.
    #[must_use]
    pub fn new() -> Self {
        Self {
            buckets: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Takes one token. `Ok(())` when the request may proceed.
    ///
    /// The error is how many seconds the caller should wait.
    pub fn take(&self, key: &str, burst: f64, per_second: f64) -> Result<(), u64> {
        let mut guard = self
            .buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = Instant::now();
        let bucket = guard.entry(key.to_owned()).or_insert(Bucket {
            tokens: burst,
            updated: now,
        });
        let elapsed = now.saturating_duration_since(bucket.updated).as_secs_f64();
        let rate = per_second.max(0.0);
        let filled = (bucket.tokens + elapsed * rate).min(burst.max(0.0));
        if filled >= 1.0 {
            bucket.tokens = filled - 1.0;
            bucket.updated = now;
            Ok(())
        } else {
            bucket.tokens = filled;
            bucket.updated = now;
            Err(retry_after(filled, rate))
        }
    }
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

fn retry_after(tokens: f64, rate: f64) -> u64 {
    if rate <= 0.0 {
        return 1;
    }
    let wait = ((1.0 - tokens) / rate).ceil();
    if !wait.is_finite() || wait <= 1.0 {
        return 1;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let secs = wait as u64;
    secs.max(1)
}

/// Cached session version and suspension flag.
#[derive(Clone)]
pub struct SessionCache {
    rows: Arc<Mutex<HashMap<Uuid, SessionSnap>>>,
}

#[derive(Clone, Copy)]
struct SessionSnap {
    ver: i32,
    suspended: bool,
    fetched: Instant,
}

impl SessionCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self {
            rows: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// A fresh entry, or none when it is older than 60 seconds.
    #[must_use]
    pub fn get(&self, account: Uuid) -> Option<(i32, bool)> {
        let guard = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let snap = guard.get(&account)?;
        if snap.fetched.elapsed() > Duration::from_secs(60) {
            return None;
        }
        Some((snap.ver, snap.suspended))
    }

    /// Stores a session check.
    pub fn insert(&self, account: Uuid, ver: i32, suspended: bool) {
        let mut guard = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.insert(
            account,
            SessionSnap {
                ver,
                suspended,
                fetched: Instant::now(),
            },
        );
    }

    /// Drops a cache entry. Logout calls this so the next request sees the new version.
    pub fn invalidate(&self, account: Uuid) {
        let mut guard = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.remove(&account);
    }
}

impl Default for SessionCache {
    fn default() -> Self {
        Self::new()
    }
}

/// Remembers which accounts were touched in the last five minutes.
#[derive(Clone, Default)]
pub struct TouchCache {
    rows: Arc<Mutex<HashMap<Uuid, Instant>>>,
}

impl TouchCache {
    /// True when this process already moved `last_seen_at` recently.
    #[must_use]
    pub fn recently(&self, account: Uuid) -> bool {
        let guard = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .get(&account)
            .is_some_and(|at| at.elapsed() < Duration::from_mins(5))
    }

    /// Records a touch.
    pub fn mark(&self, account: Uuid) {
        let mut guard = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.insert(account, Instant::now());
    }
}

type SearchRows = HashMap<(String, String), (Instant, serde_json::Value)>;

/// Geocoder responses, kept for ten minutes per `(query, lang)`.
#[derive(Clone, Default)]
pub struct SearchCache {
    rows: Arc<Mutex<SearchRows>>,
}

impl SearchCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a cached payload when it is younger than ten minutes.
    #[must_use]
    pub fn get(&self, query: &str, lang: &str) -> Option<serde_json::Value> {
        let guard = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (at, value) = guard.get(&(query.to_owned(), lang.to_owned()))?;
        if at.elapsed() > Duration::from_secs(600) {
            return None;
        }
        Some(value.clone())
    }

    /// Stores a payload.
    pub fn insert(&self, query: &str, lang: &str, value: serde_json::Value) {
        let mut guard = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.insert((query.to_owned(), lang.to_owned()), (Instant::now(), value));
    }
}

/// One captured message. The recipient address is not stored.
#[derive(Debug, Clone)]
pub struct CapturedMail {
    /// Subject line.
    pub subject: String,
    /// Plain body, including the sign-in link.
    pub body: String,
}

/// In-memory mailbox used by tests.
#[derive(Clone, Default)]
pub struct MailCapture {
    messages: Arc<Mutex<Vec<CapturedMail>>>,
}

impl MailCapture {
    /// Appends a message.
    pub fn push(&self, mail: CapturedMail) {
        let mut guard = self
            .messages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.push(mail);
    }

    /// Copies the captured messages.
    #[must_use]
    pub fn messages(&self) -> Vec<CapturedMail> {
        self.messages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// SMTP sender or a test capture.
#[derive(Clone)]
pub enum Mailer {
    /// Real SMTP transport.
    Smtp {
        /// Transport.
        transport: Arc<lettre::AsyncSmtpTransport<lettre::Tokio1Executor>>,
        /// From address.
        from: String,
    },
    /// Test capture.
    Capture(MailCapture),
}

/// The published bundle, or a fixed bundle in tests.
#[derive(Clone)]
pub struct SharedConfig {
    inner: Arc<ConfigKind>,
}

enum ConfigKind {
    Live(ConfigHandle),
    Fixed(Arc<CompiledBundle>),
}

impl SharedConfig {
    /// Watches the NATS config bucket.
    #[must_use]
    pub fn live(handle: ConfigHandle) -> Self {
        Self {
            inner: Arc::new(ConfigKind::Live(handle)),
        }
    }

    /// A bundle that does not change. Tests use this.
    #[must_use]
    pub fn fixed(bundle: Arc<CompiledBundle>) -> Self {
        Self {
            inner: Arc::new(ConfigKind::Fixed(bundle)),
        }
    }

    /// The bundle services should read.
    #[must_use]
    pub fn current(&self) -> Arc<CompiledBundle> {
        match self.inner.as_ref() {
            ConfigKind::Live(handle) => handle.current(),
            ConfigKind::Fixed(bundle) => Arc::clone(bundle),
        }
    }

    /// Version of [`Self::current`].
    #[must_use]
    pub fn version(&self) -> u64 {
        self.current().version()
    }

    /// Council levers published to the city KV bucket.
    #[must_use]
    pub fn city_levers(&self, city_id: CityId) -> Option<CityLevers> {
        match self.inner.as_ref() {
            ConfigKind::Live(handle) => handle.city_levers(city_id),
            ConfigKind::Fixed(_) => None,
        }
    }
}

/// Values that are not the database or the config bundle.
#[derive(Clone)]
pub struct Settings {
    /// Public origin, no trailing slash required.
    pub public_url: String,
    /// `Secure` on the session cookie.
    pub secure_cookie: bool,
    /// Photon base URL.
    pub geocoder_url: String,
    /// HS256 secret. Never log this.
    pub jwt_secret: Arc<[u8]>,
    /// `Domain` of the session cookie (`COOKIE_DOMAIN`, for example
    /// `.terrastead.world`), so sign-in carries to the business host. `None`
    /// scopes the cookie to the API host.
    pub cookie_domain: Option<String>,
    /// Where the business portal lives (`BUSINESS_URL`), served in the public
    /// config as `business_url`.
    pub business_url: String,
}

/// Everything a handler can reach.
#[derive(Clone)]
pub struct AppState {
    /// Game database. SQL in this crate until `terra-db` compiles.
    pub db: Db,
    /// NATS connection. Absent in tests; publish then becomes a no-op.
    pub nats: Option<async_nats::Client>,
    /// `JetStream` context for the same connection.
    pub js: Option<jetstream::Context>,
    /// Hot config, or a fixed bundle in tests.
    pub config: SharedConfig,
    /// Magic-link mail.
    pub mailer: Mailer,
    /// Outbound HTTP, used for geocoding.
    pub http: reqwest::Client,
    /// In-memory token buckets.
    pub limits: RateLimiter,
    /// Game clock.
    pub clock: GameClock,
    /// Cookie and geocoder settings.
    pub settings: Settings,
    /// Session version cache.
    pub sessions: SessionCache,
    /// Last-seen throttle.
    pub touches: TouchCache,
    /// Geocoder cache.
    pub search: SearchCache,
    /// IP location database and trusted proxies.
    pub geo: crate::geo::Geo,
    /// Shutdown signal. Background tasks watch it.
    pub cancel: CancellationToken,
}

impl AppState {
    /// State for router tests. The pool connects on the first query.
    ///
    /// # Errors
    ///
    /// Returns an error when the URL is invalid or the repo config does not compile.
    pub fn for_tests(database_url: &str, mail: MailCapture) -> anyhow::Result<Self> {
        let db = Db::connect_lazy(database_url)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()?;
        let clock = GameClock::new(1, None)?;
        Ok(Self {
            db,
            nats: None,
            js: None,
            config: SharedConfig::fixed(test_bundle()),
            mailer: Mailer::Capture(mail),
            http,
            limits: RateLimiter::new(),
            clock,
            settings: Settings {
                public_url: String::from("http://127.0.0.1:8080"),
                secure_cookie: false,
                geocoder_url: String::from("http://127.0.0.1:9"),
                jwt_secret: Arc::<[u8]>::from(b"test-secret-not-production".as_slice()),
                cookie_domain: None,
                business_url: String::from("/business/"),
            },
            sessions: SessionCache::new(),
            touches: TouchCache::default(),
            search: SearchCache::new(),
            geo: crate::geo::Geo::disabled(),
            cancel: CancellationToken::new(),
        })
    }

    /// Game time.
    #[must_use]
    pub fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }
}

#[allow(clippy::expect_used)]
fn test_bundle() -> Arc<CompiledBundle> {
    static CELL: OnceLock<Arc<CompiledBundle>> = OnceLock::new();
    Arc::clone(CELL.get_or_init(|| {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let bundle = Bundle::load_dir(&dir).expect("repo config bundle");
        Arc::new(CompiledBundle::compile(&bundle).expect("compile config bundle"))
    }))
}

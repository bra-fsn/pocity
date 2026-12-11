//! IP location from a DB-IP "IP to City Lite" mmdb file (CC BY 4.0).
//!
//! The file is read-only here. The `geoip` init job replaces it atomically
//! about once a month; [`GeoDb::refresh`] notices the new mtime (at most one
//! `stat` per minute) and swaps the reader in. No lookup leaves the process,
//! and no address is logged or stored.

mod proxy;
#[cfg(test)]
pub(crate) mod testdb;

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime};

use maxminddb::{Reader, geoip2};
use terra_core::config::FeaturedCity;

pub use proxy::{TrustedProxies, client_ip, is_public, private_defaults, trusted_from_env};

/// How often the file's mtime is checked.
const RECHECK: Duration = Duration::from_mins(1);

type Loaded = Reader<Vec<u8>>;

/// One resolved location, rounded to two decimals (about 1 km).
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// Longitude, degrees.
    pub lon: f64,
    /// Latitude, degrees.
    pub lat: f64,
    /// City name, English.
    pub city: String,
    /// ISO 3166-1 alpha-2 code.
    pub country: String,
}

impl Place {
    /// The configured fallback city.
    #[must_use]
    pub fn featured(city: &FeaturedCity) -> Self {
        Self {
            lon: round2(city.lon),
            lat: round2(city.lat),
            city: city.name.clone(),
            country: city.country.clone(),
        }
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[derive(Default)]
struct Watch {
    mtime: Option<SystemTime>,
    checked: Option<Instant>,
}

/// The mmdb reader plus its hot-reload bookkeeping. Cheap to clone.
#[derive(Clone)]
pub struct GeoDb {
    path: Option<Arc<PathBuf>>,
    reader: Arc<RwLock<Option<Arc<Loaded>>>>,
    watch: Arc<tokio::sync::Mutex<Watch>>,
}

impl GeoDb {
    /// A database with no file. Every lookup misses.
    #[must_use]
    pub fn none() -> Self {
        Self::at(None)
    }

    fn at(path: Option<PathBuf>) -> Self {
        Self {
            path: path.map(Arc::new),
            reader: Arc::new(RwLock::new(None)),
            watch: Arc::new(tokio::sync::Mutex::new(Watch::default())),
        }
    }

    /// Opens `path` if it exists. A missing or broken file is not an error:
    /// lookups miss until a good file appears.
    pub async fn open(path: impl Into<PathBuf>) -> Self {
        let db = Self::at(Some(path.into()));
        db.reload(true).await;
        db
    }

    /// Reads `GEOIP_DB`. Unset or empty means no database.
    pub async fn from_env() -> Self {
        match std::env::var("GEOIP_DB") {
            Ok(path) if !path.trim().is_empty() => Self::open(path.trim()).await,
            _ => Self::none(),
        }
    }

    /// Reloads when the file changed. Does at most one `stat` per minute.
    pub async fn refresh(&self) {
        self.reload(false).await;
    }

    async fn reload(&self, force: bool) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let mut watch = self.watch.lock().await;
        if !force && watch.checked.is_some_and(|at| at.elapsed() < RECHECK) {
            return;
        }
        watch.checked = Some(Instant::now());
        let mtime = tokio::fs::metadata(path)
            .await
            .ok()
            .and_then(|meta| meta.modified().ok());
        if mtime.is_none() || mtime == watch.mtime {
            return;
        }
        match read_reader(path.clone()).await {
            Ok(reader) => {
                watch.mtime = mtime;
                *self
                    .reader
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(reader));
                tracing::info!("geoip database loaded");
            }
            Err(err) => {
                // Keep the old reader and do not retry until the mtime moves again.
                watch.mtime = mtime;
                tracing::warn!(error = %err, "geoip database could not be read");
            }
        }
    }

    /// `true` once a database is loaded.
    #[must_use]
    pub fn is_loaded(&self) -> bool {
        self.current().is_some()
    }

    fn current(&self) -> Option<Arc<Loaded>> {
        self.reader
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The city for `ip`, or `None` when there is no database, no match, or
    /// the record has no coordinates.
    #[must_use]
    pub fn lookup(&self, ip: IpAddr) -> Option<Place> {
        let reader = self.current()?;
        let found = reader.lookup(ip.to_canonical()).ok()?;
        let record = found.decode::<geoip2::City>().ok()??;
        let lat = record.location.latitude?;
        let lon = record.location.longitude?;
        if !(lat.is_finite() && lon.is_finite()) || lat.abs() > 90.0 || lon.abs() > 180.0 {
            return None;
        }
        let city = record.city.names.english?;
        let country = record.country.iso_code.unwrap_or_default();
        Some(Place {
            lon: round2(lon),
            lat: round2(lat),
            city: city.to_owned(),
            country: country.to_owned(),
        })
    }
}

async fn read_reader(path: PathBuf) -> anyhow::Result<Loaded> {
    tokio::task::spawn_blocking(move || read_blocking(&path)).await?
}

fn read_blocking(path: &Path) -> anyhow::Result<Loaded> {
    Ok(Reader::open_readfile(path)?)
}

/// Geo state for [`crate::AppState`].
#[derive(Clone)]
pub struct Geo {
    /// The mmdb reader.
    pub db: GeoDb,
    /// Peers whose `X-Real-IP` is believed.
    pub trusted: TrustedProxies,
}

impl Geo {
    /// No database; loopback and private ranges trusted. For tests.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            db: GeoDb::none(),
            trusted: private_defaults(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn looks_up_a_city_and_rounds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("city.mmdb");
        std::fs::write(
            &path,
            testdb::build(&[("8.8.8.0", 24, "Budapest", "HU", 47.4979, 19.0402)]),
        )
        .unwrap();
        let db = GeoDb::open(&path).await;
        let place = db.lookup("8.8.8.77".parse().unwrap()).unwrap();
        assert_eq!(place.city, "Budapest");
        assert_eq!(place.country, "HU");
        assert!((place.lat - 47.50).abs() < 1e-9);
        assert!((place.lon - 19.04).abs() < 1e-9);
        assert!(db.lookup("9.9.9.9".parse().unwrap()).is_none());
        assert!(db.lookup("2001:db8::1".parse().unwrap()).is_none());
    }

    #[tokio::test]
    async fn missing_or_corrupt_file_misses() {
        let dir = tempfile::tempdir().unwrap();
        let db = GeoDb::open(dir.path().join("absent.mmdb")).await;
        assert!(!db.is_loaded());
        assert!(db.lookup("8.8.8.8".parse().unwrap()).is_none());
        let bad = dir.path().join("bad.mmdb");
        std::fs::write(&bad, b"not a database").unwrap();
        let db = GeoDb::open(&bad).await;
        assert!(!db.is_loaded());
    }

    #[tokio::test]
    async fn reloads_when_the_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("city.mmdb");
        std::fs::write(
            &path,
            testdb::build(&[("8.8.8.0", 24, "Budapest", "HU", 47.4979, 19.0402)]),
        )
        .unwrap();
        let db = GeoDb::open(&path).await;
        let ip: IpAddr = "8.8.8.8".parse().unwrap();
        assert_eq!(db.lookup(ip).unwrap().city, "Budapest");
        std::fs::write(
            &path,
            testdb::build(&[("8.8.8.0", 24, "Vienna", "AT", 48.2082, 16.3738)]),
        )
        .unwrap();
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();
        // Within a minute of the last check nothing is re-read.
        db.refresh().await;
        assert_eq!(db.lookup(ip).unwrap().city, "Budapest");
        db.watch.lock().await.checked = None;
        db.refresh().await;
        assert_eq!(db.lookup(ip).unwrap().city, "Vienna");
    }

    /// Smoke test against the real DB-IP file: `GEOIP_DB=... cargo test -- --ignored`.
    #[tokio::test]
    #[ignore = "needs GEOIP_DB pointing at the real DB-IP City Lite file"]
    async fn real_dbip_file_resolves_a_public_address() {
        let db = GeoDb::from_env().await;
        assert!(db.is_loaded());
        let place = db.lookup("8.8.8.8".parse().unwrap()).unwrap();
        assert!(!place.city.is_empty() && place.country.len() == 2);
        eprintln!("{place:?}");
        assert!(db.lookup("2001:4860:4860::8888".parse().unwrap()).is_some());
    }
}

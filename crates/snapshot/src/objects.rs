//! Gzip JSON objects in the public bucket.
//!
//! Every object is `Content-Type: application/json`, `Content-Encoding: gzip`,
//! and `Cache-Control: max-age=60`. The publisher hashes the uncompressed
//! JSON and skips the put when that hash is unchanged.

use anyhow::Context;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use object_store::aws::AmazonS3Builder;
use object_store::path::Path;
use object_store::{
    Attribute, Attributes, GetOptions, ObjectStore, ObjectStoreExt, PutOptions, PutPayload,
};
use std::io::{Read, Write};
use std::sync::Arc;

#[cfg(test)]
use std::sync::Mutex;

use crate::model::CACHE_CONTROL;

/// Headers a browser should see on a snapshot object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectHeaders {
    /// `Content-Type`.
    pub content_type: Option<String>,
    /// `Content-Encoding`.
    pub content_encoding: Option<String>,
    /// `Cache-Control`.
    pub cache_control: Option<String>,
}

/// Writes and reads snapshot objects.
pub trait SnapshotObjects: Send + Sync {
    /// Stores uncompressed `json` as gzip, with the snapshot headers.
    fn put_json(
        &self,
        key: &str,
        json: &[u8],
    ) -> impl std::future::Future<Output = anyhow::Result<()>> + Send;

    /// Deletes `key`. A missing object is success.
    fn delete(&self, key: &str) -> impl std::future::Future<Output = anyhow::Result<()>> + Send;

    /// Uncompressed bytes, or `None` when the key is absent.
    fn get_json(
        &self,
        key: &str,
    ) -> impl std::future::Future<Output = anyhow::Result<Option<Vec<u8>>>> + Send;
}

/// Public-bucket client.
pub struct S3Objects {
    store: Arc<dyn ObjectStore>,
}

impl S3Objects {
    /// Connects with the `S3_*` variables from the storage contract.
    ///
    /// # Errors
    ///
    /// Returns an error when a required variable is missing or the client rejects the endpoint.
    pub fn from_env() -> anyhow::Result<Self> {
        let endpoint = required("S3_ENDPOINT")?;
        let region = required("S3_REGION")?;
        let access = required("S3_ACCESS_KEY_ID")?;
        let secret = required("S3_SECRET_ACCESS_KEY")?;
        let bucket = required("S3_BUCKET_WORLD")?;
        let path_style = std::env::var("S3_FORCE_PATH_STYLE").map_or(true, |value| {
            matches!(value.as_str(), "1" | "true" | "TRUE" | "True")
        });
        let store = AmazonS3Builder::new()
            .with_endpoint(endpoint.clone())
            .with_region(region)
            .with_access_key_id(access)
            .with_secret_access_key(secret)
            .with_bucket_name(bucket)
            .with_allow_http(endpoint.starts_with("http://"))
            .with_virtual_hosted_style_request(!path_style)
            .build()
            .context("s3 client")?;
        Ok(Self {
            store: Arc::new(store),
        })
    }

    /// Headers stored on `key`.
    ///
    /// # Errors
    ///
    /// Returns an error when the object is missing or the store request fails.
    pub async fn headers(&self, key: &str) -> anyhow::Result<ObjectHeaders> {
        let path = object_path(key)?;
        let result = self
            .store
            .get_opts(
                &path,
                GetOptions {
                    head: true,
                    ..GetOptions::default()
                },
            )
            .await
            .with_context(|| format!("head {key}"))?;
        Ok(ObjectHeaders {
            content_type: attr(&result.attributes, &Attribute::ContentType),
            content_encoding: attr(&result.attributes, &Attribute::ContentEncoding),
            cache_control: attr(&result.attributes, &Attribute::CacheControl),
        })
    }
}

impl SnapshotObjects for S3Objects {
    async fn put_json(&self, key: &str, json: &[u8]) -> anyhow::Result<()> {
        let path = object_path(key)?;
        let body = gzip(json).with_context(|| format!("gzip {key}"))?;
        let mut attributes = Attributes::new();
        attributes.insert(Attribute::ContentType, "application/json".into());
        attributes.insert(Attribute::ContentEncoding, "gzip".into());
        attributes.insert(Attribute::CacheControl, CACHE_CONTROL.into());
        let options = PutOptions {
            attributes,
            ..PutOptions::default()
        };
        self.store
            .put_opts(&path, PutPayload::from(body), options)
            .await
            .with_context(|| format!("put {key}"))?;
        Ok(())
    }

    async fn delete(&self, key: &str) -> anyhow::Result<()> {
        let path = object_path(key)?;
        match self.store.delete(&path).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(err) => Err(err).with_context(|| format!("delete {key}")),
        }
    }

    async fn get_json(&self, key: &str) -> anyhow::Result<Option<Vec<u8>>> {
        let path = object_path(key)?;
        let result = match self.store.get(&path).await {
            Ok(result) => result,
            Err(object_store::Error::NotFound { .. }) => return Ok(None),
            Err(err) => return Err(err).with_context(|| format!("get {key}")),
        };
        let bytes = result
            .bytes()
            .await
            .with_context(|| format!("read {key}"))?;
        if bytes.starts_with(&[0x1f, 0x8b]) {
            gunzip(&bytes)
                .with_context(|| format!("gunzip {key}"))
                .map(Some)
        } else {
            Ok(Some(bytes.to_vec()))
        }
    }
}

/// In-memory store for hash-skip tests. It records uncompressed JSON.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct MemoryObjects {
    inner: Mutex<MemoryState>,
}

#[cfg(test)]
#[derive(Debug, Default)]
struct MemoryState {
    values: std::collections::BTreeMap<String, Vec<u8>>,
    puts: usize,
    deletes: usize,
}

#[cfg(test)]
impl MemoryObjects {
    /// Empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many puts have landed.
    #[must_use]
    pub fn puts(&self) -> usize {
        self.inner.lock().map_or(0, |guard| guard.puts)
    }

    /// How many deletes have landed.
    #[must_use]
    pub fn deletes(&self) -> usize {
        self.inner.lock().map_or(0, |guard| guard.deletes)
    }

    /// Whether `key` is present.
    #[must_use]
    pub fn contains(&self, key: &str) -> bool {
        self.inner
            .lock()
            .is_ok_and(|guard| guard.values.contains_key(key))
    }
}

#[cfg(test)]
impl SnapshotObjects for MemoryObjects {
    async fn put_json(&self, key: &str, json: &[u8]) -> anyhow::Result<()> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.puts += 1;
        guard.values.insert(key.to_owned(), json.to_vec());
        Ok(())
    }

    async fn delete(&self, key: &str) -> anyhow::Result<()> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.deletes += 1;
        guard.values.remove(key);
        Ok(())
    }

    async fn get_json(&self, key: &str) -> anyhow::Result<Option<Vec<u8>>> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(guard.values.get(key).cloned())
    }
}

fn required(name: &str) -> anyhow::Result<String> {
    std::env::var(name).with_context(|| format!("missing {name}"))
}

fn object_path(key: &str) -> anyhow::Result<Path> {
    Path::parse(key).with_context(|| format!("object key {key}"))
}

fn attr(attributes: &Attributes, key: &Attribute) -> Option<String> {
    attributes.get(key).map(|value| value.as_ref().to_owned())
}

/// Gzip with a header a browser accepts.
pub fn gzip(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::new(6));
    encoder.write_all(bytes).context("gzip write")?;
    encoder.finish().context("gzip finish")
}

/// Inverse of [`gzip`].
pub fn gunzip(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut decoder = GzDecoder::new(bytes);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out).context("gzip read")?;
    Ok(out)
}

/// `blake3` hex of `bytes`.
#[must_use]
pub fn content_hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn gzip_round_trip_and_stable_hash() {
        let raw = br#"{"hour":"2026-12-10T21:00:00Z"}"#;
        let compressed = gzip(raw).expect("gzip");
        assert_eq!(compressed[0], 0x1f);
        assert_eq!(compressed[1], 0x8b);
        assert_eq!(gunzip(&compressed).expect("gunzip"), raw);
        assert_eq!(content_hash(raw), content_hash(raw));
        assert_ne!(content_hash(raw), content_hash(b"{}"));
    }
}

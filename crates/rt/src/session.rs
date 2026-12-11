//! `accounts.session_ver`, cached for 60 seconds.
//!
//! The SQL lives here until `terra-db` exposes a session-version lookup.
//! Logout is visible on the next forced recheck, which each socket runs
//! once a minute.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use terra_core::domain::AccountId;
use tokio::time::Instant;
use uuid::Uuid;

/// How long a successful `session_ver` read is reused.
pub(crate) const SESSION_CACHE_TTL: Duration = Duration::from_secs(60);

/// Where a JWT `ver` claim is checked.
#[derive(Clone)]
pub enum Sessions {
    /// `SELECT session_ver FROM game.accounts WHERE account_id = $1`.
    Postgres(terra_db::Db),
    /// Process-local table used by tests.
    Memory(Arc<MemorySessions>),
}

impl Sessions {
    async fn load(&self, account: AccountId) -> Result<Option<i32>, SessionError> {
        match self {
            Self::Postgres(pool) => load_postgres(pool, account).await,
            Self::Memory(memory) => Ok(memory.get(account)),
        }
    }
}

/// In-memory `session_ver` values for tests and the idle-connection probe.
#[derive(Debug, Default)]
pub struct MemorySessions {
    rows: Mutex<HashMap<Uuid, i32>>,
}

impl MemorySessions {
    /// Empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces the session version for `account`.
    pub fn insert(&self, account: AccountId, version: i32) {
        let mut rows = lock(&self.rows);
        rows.insert(account.as_uuid(), version);
    }

    /// The stored version, if the account was inserted.
    #[must_use]
    pub fn get(&self, account: AccountId) -> Option<i32> {
        lock(&self.rows).get(&account.as_uuid()).copied()
    }
}

/// The database rejected the lookup.
#[derive(Debug)]
pub(crate) struct SessionError {
    message: String,
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for SessionError {}

pub(crate) struct SessionCache {
    sessions: Sessions,
    ttl: Duration,
    entries: Mutex<HashMap<Uuid, (i32, Instant)>>,
}

impl SessionCache {
    pub(crate) fn new(sessions: Sessions, ttl: Duration) -> Self {
        Self {
            sessions,
            ttl,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// True when `ver` matches the account.
    ///
    /// A fresh cache entry that already equals `ver` skips the database. A
    /// mismatch or an expired entry reloads, so a new login is not rejected
    /// by a cached older version. An old token can still match for up to
    /// [`SESSION_CACHE_TTL`] after logout.
    ///
    /// # Errors
    ///
    /// [`SessionError`] when Postgres is unreachable.
    pub(crate) async fn matches(&self, account: AccountId, ver: i32) -> Result<bool, SessionError> {
        if self.fresh(account) == Some(ver) {
            return Ok(true);
        }
        Ok(self.reload(account).await? == Some(ver))
    }

    /// Reads `session_ver` from the backend and refreshes the cache.
    ///
    /// # Errors
    ///
    /// [`SessionError`] when Postgres is unreachable.
    pub(crate) async fn reload(&self, account: AccountId) -> Result<Option<i32>, SessionError> {
        let loaded = self.sessions.load(account).await?;
        if let Some(version) = loaded {
            self.store(account, version);
        } else {
            self.invalidate(account);
        }
        Ok(loaded)
    }

    fn fresh(&self, account: AccountId) -> Option<i32> {
        let entries = lock(&self.entries);
        let (version, stored_at) = entries.get(&account.as_uuid())?;
        if stored_at.elapsed() < self.ttl {
            Some(*version)
        } else {
            None
        }
    }

    fn store(&self, account: AccountId, version: i32) {
        lock(&self.entries).insert(account.as_uuid(), (version, Instant::now()));
    }

    fn invalidate(&self, account: AccountId) {
        lock(&self.entries).remove(&account.as_uuid());
    }
}

async fn load_postgres(db: &terra_db::Db, account: AccountId) -> Result<Option<i32>, SessionError> {
    let lookup = async {
        let mut tx = db.tx().await?;
        terra_db::accounts::session_ver(&mut tx, account).await
    };
    lookup.await.map_err(|err| SessionError {
        message: format!("session lookup failed: {err}"),
    })
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use std::sync::Arc;
    use std::time::Duration;

    use terra_core::domain::AccountId;
    use terra_core::ids::new_v7;

    use super::{MemorySessions, SessionCache, Sessions};

    #[tokio::test(start_paused = true)]
    async fn cache_holds_a_version_until_the_ttl() {
        let memory = Arc::new(MemorySessions::new());
        let account = AccountId::from_uuid(new_v7());
        memory.insert(account, 1);
        let cache = SessionCache::new(
            Sessions::Memory(Arc::clone(&memory)),
            Duration::from_secs(60),
        );

        assert!(cache.matches(account, 1).await.expect("load"));
        memory.insert(account, 2);
        assert!(cache.matches(account, 1).await.expect("cached"));
        assert!(cache.matches(account, 2).await.expect("reload on mismatch"));
        assert!(!cache.matches(account, 1).await.expect("cache updated"));

        memory.insert(account, 3);
        tokio::time::advance(Duration::from_secs(60)).await;
        assert!(cache.matches(account, 3).await.expect("expired"));
    }

    #[tokio::test(start_paused = true)]
    async fn forced_recheck_sees_logout_inside_the_ttl() {
        let memory = Arc::new(MemorySessions::new());
        let account = AccountId::from_uuid(new_v7());
        memory.insert(account, 4);
        let cache = SessionCache::new(Sessions::Memory(memory.clone()), Duration::from_secs(60));
        assert!(cache.matches(account, 4).await.expect("load"));
        memory.insert(account, 5);
        assert_eq!(cache.reload(account).await.expect("force"), Some(5));
        assert!(cache.matches(account, 5).await.expect("stored"));
        assert!(!cache.matches(account, 4).await.expect("old token"));
    }
}

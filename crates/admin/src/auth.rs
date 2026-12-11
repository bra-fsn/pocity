//! Admin passwords, Basic authentication, and the in-memory lockout.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{SystemTime, UNIX_EPOCH};

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ipnet::IpNet;
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Memory cost required of every stored hash: 64 MiB, in kibibytes.
pub const M_KIB: u32 = 65_536;
/// Time cost. Hashes with a smaller `t` are refused.
pub const T_COST: u32 = 3;
/// Parallelism. Hashes with `p` below this are refused.
pub const P_COST: u32 = 1;
/// The failure that sets the first lock: five bad passwords are allowed, the
/// fifth locks the next attempt.
const LOCK_AFTER: u32 = 5;
/// Idle time after which a failure counter (and its map entry) is forgotten.
const STRIKE_TTL_MS: u64 = 3_600_000;
/// Longest a map may grow before the oldest unlocked entries are evicted.
const MAX_ENTRIES: usize = 10_000;
/// Minimum time between TTL sweeps.
const SWEEP_EVERY_MS: u64 = 60_000;
/// Longest lock, in seconds.
const LOCK_CAP_SECS: u64 = 900;
/// Successful Basic checks are reused for this long.
pub const CACHE_MS: u64 = 300_000;

/// A named operator.
#[derive(Debug, Clone)]
pub struct AdminUser {
    /// `ADMIN_USERS` name.
    pub name: String,
    /// Argon2id PHC string.
    pub phc: String,
}

/// Why a hash or an allowlist entry was refused.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AuthError {
    /// `ADMIN_USERS` had no entries.
    #[error("ADMIN_USERS is empty")]
    Empty,
    /// One entry was not `name:$argon2id$...`.
    #[error("admin user entry is invalid")]
    Entry,
    /// The same name appeared twice.
    #[error("duplicate admin user {0}")]
    Duplicate(String),
    /// The hash is missing, not argon2id, or weaker than the required parameters.
    #[error("admin hash is too weak")]
    Weak,
    /// The process could not build the argon2 parameters.
    #[error("argon2 parameters")]
    Params,
    /// `Authorization` was not Basic.
    #[error("basic auth header")]
    Basic,
    /// A CIDR in `ADMIN_IP_ALLOWLIST` did not parse.
    #[error("admin allowlist {0}")]
    Allowlist(String),
}

/// Failure counters for one IP or one user.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Strike {
    /// Failed attempts since the last success.
    pub failures: u32,
    /// Unix milliseconds when the lock ends, if one is active.
    pub locked_until_ms: Option<u64>,
    /// Unix milliseconds of the last change; drives the TTL sweep.
    pub last_ms: u64,
}

/// Per-IP and per-user lockouts for this process.
#[derive(Debug, Default)]
pub struct Lockouts {
    by_ip: HashMap<String, Strike>,
    by_user: HashMap<String, Strike>,
    last_sweep_ms: u64,
}

/// Lock duration after `failures` bad passwords.
///
/// The first four failures do not lock. The fifth locks for one second, and
/// each further failure doubles that, up to 15 minutes.
#[must_use]
pub fn lock_seconds(failures: u32) -> Option<u64> {
    if failures < LOCK_AFTER {
        return None;
    }
    let exp = failures - LOCK_AFTER;
    let shift = u32::min(exp, 10);
    Some((1_u64 << shift).min(LOCK_CAP_SECS))
}

/// Records one failure and sets the lock when the threshold is crossed.
pub fn register_failure(strike: &mut Strike, now_ms: u64) {
    strike.failures = strike.failures.saturating_add(1);
    strike.last_ms = now_ms;
    if let Some(seconds) = lock_seconds(strike.failures) {
        strike.locked_until_ms = Some(now_ms.saturating_add(seconds.saturating_mul(1_000)));
    }
}

/// Milliseconds left on a lock, if it is still in the future.
#[must_use]
pub fn remaining_ms(strike: &Strike, now_ms: u64) -> Option<u64> {
    let until = strike.locked_until_ms?;
    until.checked_sub(now_ms).filter(|left| *left > 0)
}

impl Lockouts {
    /// The longer of the IP lock and the user lock.
    #[must_use]
    pub fn blocked(&self, ip: &str, user: &str, now_ms: u64) -> Option<u64> {
        let ip_left = self
            .by_ip
            .get(ip)
            .and_then(|strike| remaining_ms(strike, now_ms));
        let user_left = self
            .by_user
            .get(user)
            .and_then(|strike| remaining_ms(strike, now_ms));
        match (ip_left, user_left) {
            (Some(left), Some(right)) => Some(left.max(right)),
            (Some(left), None) => Some(left),
            (None, Some(right)) => Some(right),
            (None, None) => None,
        }
    }

    /// Counts a failure for both the address and the user name.
    pub fn fail(&mut self, ip: &str, user: &str, now_ms: u64) {
        self.sweep(now_ms);
        register_failure(self.by_ip.entry(ip.to_owned()).or_default(), now_ms);
        register_failure(self.by_user.entry(user.to_owned()).or_default(), now_ms);
    }

    /// Checks the lock and, when none is active, counts the attempt as a
    /// failure before the password is verified, in one step. Concurrent guesses
    /// each count, so a burst cannot outrun the lock. A good password then
    /// calls [`Self::succeed`], which clears the pending count.
    ///
    /// # Errors
    ///
    /// Milliseconds left on the active lock.
    pub fn reserve(&mut self, ip: &str, user: &str, now_ms: u64) -> Result<(), u64> {
        if let Some(left) = self.blocked(ip, user, now_ms) {
            return Err(left);
        }
        self.fail(ip, user, now_ms);
        Ok(())
    }

    /// Drops idle entries, then the oldest unlocked ones above [`MAX_ENTRIES`].
    fn sweep(&mut self, now_ms: u64) {
        let over = self.by_ip.len() > MAX_ENTRIES || self.by_user.len() > MAX_ENTRIES;
        if !over && now_ms.saturating_sub(self.last_sweep_ms) < SWEEP_EVERY_MS {
            return;
        }
        self.last_sweep_ms = now_ms;
        prune(&mut self.by_ip, now_ms);
        prune(&mut self.by_user, now_ms);
    }

    /// Clears both counters after a good password.
    pub fn succeed(&mut self, ip: &str, user: &str) {
        self.by_ip.remove(ip);
        self.by_user.remove(user);
    }

    /// Raises the local IP strike up to a value read from another replica.
    pub fn merge_ip(&mut self, ip: &str, remote: &Strike) {
        self.sweep(now_ms());
        let local = self.by_ip.entry(ip.to_owned()).or_default();
        local.last_ms = now_ms();
        if remote.failures > local.failures {
            local.failures = remote.failures;
        }
        if let Some(until) = remote.locked_until_ms {
            local.locked_until_ms = Some(
                local
                    .locked_until_ms
                    .map_or(until, |current| current.max(until)),
            );
        }
    }

    /// The IP strike, for the NATS `locks` value.
    #[must_use]
    pub fn ip_strike(&self, ip: &str) -> Option<Strike> {
        self.by_ip.get(ip).cloned()
    }
}

fn locked(strike: &Strike, now_ms: u64) -> bool {
    remaining_ms(strike, now_ms).is_some()
}

fn prune(map: &mut HashMap<String, Strike>, now_ms: u64) {
    map.retain(|_, strike| {
        locked(strike, now_ms) || now_ms.saturating_sub(strike.last_ms) < STRIKE_TTL_MS
    });
    if map.len() > MAX_ENTRIES {
        let mut idle: Vec<(u64, String)> = map
            .iter()
            .filter(|(_, strike)| !locked(strike, now_ms))
            .map(|(key, strike)| (strike.last_ms, key.clone()))
            .collect();
        idle.sort_unstable();
        let excess = map.len() - MAX_ENTRIES;
        for (_, key) in idle.into_iter().take(excess) {
            map.remove(&key);
        }
    }
}

/// Parsed `ADMIN_IP_ALLOWLIST`. Empty means every address.
#[derive(Debug, Clone, Default)]
pub struct Allowlist {
    nets: Vec<IpNet>,
}

impl Allowlist {
    /// Parses a comma-separated CIDR list. A bare address is a single host.
    ///
    /// # Errors
    ///
    /// [`AuthError::Allowlist`] when a token is neither a CIDR nor an address.
    pub fn parse(raw: &str) -> Result<Self, AuthError> {
        let mut nets = Vec::new();
        for part in raw.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if let Ok(net) = part.parse::<IpNet>() {
                nets.push(net);
            } else if let Ok(ip) = part.parse::<IpAddr>() {
                nets.push(IpNet::from(ip));
            } else {
                return Err(AuthError::Allowlist(part.to_owned()));
            }
        }
        Ok(Self { nets })
    }

    /// `true` when the list is empty or `ip` is inside one of the networks.
    #[must_use]
    pub fn permits(&self, ip: IpAddr) -> bool {
        self.nets.is_empty() || self.nets.iter().any(|net| net.contains(&ip))
    }
}

/// Argon2id hasher with the required parameters.
///
/// # Errors
///
/// [`AuthError::Params`] when the parameter set is rejected by the crate.
pub fn hasher() -> Result<Argon2<'static>, AuthError> {
    let params = Params::new(M_KIB, T_COST, P_COST, None).map_err(|_| AuthError::Params)?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

/// Hashes `password` with the required parameters.
///
/// # Errors
///
/// [`AuthError`] when the parameters or the hash fail.
pub fn hash_password(password: &str) -> Result<String, AuthError> {
    if password.is_empty() {
        return Err(AuthError::Entry);
    }
    let argon = hasher()?;
    let salt = SaltString::generate(&mut OsRng);
    let hash = argon
        .hash_password(password.as_bytes(), &salt)
        .map_err(|_| AuthError::Params)?;
    Ok(hash.to_string())
}

/// Accepts argon2id hashes at least as strong as [`M_KIB`], [`T_COST`], [`P_COST`].
///
/// # Errors
///
/// [`AuthError::Weak`] otherwise.
pub fn phc_is_allowed(phc: &str) -> Result<(), AuthError> {
    let hash = PasswordHash::new(phc).map_err(|_| AuthError::Weak)?;
    if hash.algorithm.as_str() != "argon2id" {
        return Err(AuthError::Weak);
    }
    if let Some(version) = hash.version
        && version.to_string() != "19"
    {
        return Err(AuthError::Weak);
    }
    let memory = decimal_param(&hash, "m")?;
    let time = decimal_param(&hash, "t")?;
    let parallel = decimal_param(&hash, "p")?;
    if memory < u64::from(M_KIB) || time < u64::from(T_COST) || parallel < u64::from(P_COST) {
        return Err(AuthError::Weak);
    }
    Ok(())
}

fn decimal_param(hash: &PasswordHash<'_>, name: &str) -> Result<u64, AuthError> {
    let value = hash.params.get(name).ok_or(AuthError::Weak)?;
    value.decimal().map(u64::from).map_err(|_| AuthError::Weak)
}

/// Splits `name:<phc>` entries separated by `;`.
///
/// # Errors
///
/// [`AuthError`] when the list is empty, a hash is weak, or a name repeats.
pub fn parse_admin_users(raw: &str) -> Result<Vec<AdminUser>, AuthError> {
    let mut users = Vec::new();
    for part in raw.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some(split) = part.find(":$argon2") else {
            return Err(AuthError::Entry);
        };
        let name = part[..split].trim();
        let phc = part[split + 1..].trim();
        if name.is_empty() || name.contains(':') {
            return Err(AuthError::Entry);
        }
        phc_is_allowed(phc)?;
        if users.iter().any(|user: &AdminUser| user.name == name) {
            return Err(AuthError::Duplicate(name.to_owned()));
        }
        users.push(AdminUser {
            name: name.to_owned(),
            phc: phc.to_owned(),
        });
    }
    if users.is_empty() {
        return Err(AuthError::Empty);
    }
    Ok(users)
}

/// Decodes `Basic <base64(user:password)>`. The password may contain colons.
///
/// # Errors
///
/// [`AuthError::Basic`] when the scheme, encoding, or user is unusable.
pub fn parse_basic(header: &str) -> Result<(String, String), AuthError> {
    let Some((scheme, encoded)) = header.split_once(' ') else {
        return Err(AuthError::Basic);
    };
    if !scheme.eq_ignore_ascii_case("basic") {
        return Err(AuthError::Basic);
    }
    let bytes = STANDARD
        .decode(encoded.trim().as_bytes())
        .map_err(|_| AuthError::Basic)?;
    let text = String::from_utf8(bytes).map_err(|_| AuthError::Basic)?;
    let Some((user, password)) = text.split_once(':') else {
        return Err(AuthError::Basic);
    };
    if user.is_empty() {
        return Err(AuthError::Basic);
    }
    Ok((user.to_owned(), password.to_owned()))
}

/// SHA-256 of the raw `Authorization` header. The cache key, not a password.
#[must_use]
pub fn header_digest(header: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(header.as_bytes());
    hasher.finalize().into()
}

/// Unix time in milliseconds.
#[must_use]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

/// NATS key `admin.fail.<ip>` with punctuation replaced.
#[must_use]
pub fn fail_key(ip: &str) -> String {
    let mut key = String::from("admin.fail.");
    for ch in ip.chars() {
        if ch.is_ascii_alphanumeric() {
            key.push(ch);
        } else {
            key.push('_');
        }
    }
    key
}

/// Verifies `password` against one user's PHC string.
///
/// # Errors
///
/// [`AuthError::Basic`] when the password does not match or the hash is bad.
pub fn verify_password(phc: &str, password: &str) -> Result<(), AuthError> {
    let hash = PasswordHash::new(phc).map_err(|_| AuthError::Basic)?;
    hasher()?
        .verify_password(password.as_bytes(), &hash)
        .map_err(|_| AuthError::Basic)
}

/// One cached successful check.
#[derive(Debug, Clone)]
pub struct CacheEntry {
    /// User name.
    pub user: String,
    /// Digest of the Authorization header.
    pub digest: [u8; 32],
    /// Unix milliseconds when the entry stops being valid.
    pub until_ms: u64,
}

/// Finds a live cache entry.
#[must_use]
pub fn cache_hit(entries: &[CacheEntry], user: &str, digest: [u8; 32], now: u64) -> bool {
    entries
        .iter()
        .any(|entry| entry.user == user && ct_eq(&entry.digest, &digest) && entry.until_ms > now)
}

/// Constant-time byte comparison. Lengths are not secret.
#[must_use]
pub fn ct_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let diff = left
        .iter()
        .zip(right)
        .fold(0_u8, |acc, (a, b)| acc | (a ^ b));
    std::hint::black_box(diff) == 0
}

pub use terra_core::net::TrustedProxies;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_weak_hash() {
        let params = Params::new(8, 1, 1, None).unwrap();
        let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
        let salt = SaltString::generate(&mut OsRng);
        let hash = argon.hash_password(b"secret", &salt).unwrap().to_string();
        assert_eq!(phc_is_allowed(&hash), Err(AuthError::Weak));
        assert!(phc_is_allowed("$argon2i$v=19$m=65536,t=3,p=1$c2FsdHNhbHQ$aGFzaA").is_err());
    }

    #[test]
    fn accepts_the_required_parameters() {
        let hash = hash_password("correct horse").unwrap();
        assert!(phc_is_allowed(&hash).is_ok());
        let users = parse_admin_users(&format!("dev:{hash}")).unwrap();
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].name, "dev");
    }

    #[test]
    fn parses_basic_headers() {
        let token = STANDARD.encode(b"dev:s3cret:extra");
        let header = format!("Basic {token}");
        let (user, password) = parse_basic(&header).unwrap();
        assert_eq!(user, "dev");
        assert_eq!(password, "s3cret:extra");
        assert!(parse_basic("Bearer x").is_err());
        assert!(parse_basic("Basic $$$").is_err());
    }

    #[test]
    fn locks_after_five_failures_and_backs_off() {
        assert_eq!(lock_seconds(4), None);
        assert_eq!(lock_seconds(5), Some(1));
        assert_eq!(lock_seconds(6), Some(2));
        assert_eq!(lock_seconds(7), Some(4));
        assert_eq!(lock_seconds(15), Some(LOCK_CAP_SECS));

        let mut book = Lockouts::default();
        let now = 1_000_000_u64;
        for _ in 0..4 {
            book.fail("203.0.113.8", "dev", now);
            assert!(book.blocked("203.0.113.8", "dev", now).is_none());
        }
        book.fail("203.0.113.8", "dev", now);
        let first = book.blocked("203.0.113.8", "dev", now).unwrap();
        assert_eq!(first, 1_000);
        book.fail("203.0.113.8", "dev", now);
        let second = book.blocked("203.0.113.8", "dev", now).unwrap();
        assert_eq!(second, 2_000);
        book.succeed("203.0.113.8", "dev");
        assert!(book.blocked("203.0.113.8", "dev", now).is_none());
    }

    #[test]
    fn reserve_counts_concurrent_attempts_before_they_finish() {
        let mut book = Lockouts::default();
        let now = 5_000_000_u64;
        // Five guesses are admitted while none has finished; the sixth is locked.
        for _ in 0..5 {
            assert!(book.reserve("198.51.100.1", "dev", now).is_ok());
        }
        assert_eq!(book.reserve("198.51.100.1", "dev", now), Err(1_000));
        // A good password clears the pending count.
        book.succeed("198.51.100.1", "dev");
        assert!(book.reserve("198.51.100.1", "dev", now).is_ok());
    }

    #[test]
    fn idle_entries_are_pruned_and_locked_ones_kept() {
        let mut book = Lockouts::default();
        let t0 = 1_000_000_u64;
        book.fail("192.0.2.1", "ghost", t0);
        for _ in 0..5 {
            book.fail("192.0.2.2", "dev", t0);
        }
        let later = t0 + STRIKE_TTL_MS + SWEEP_EVERY_MS;
        book.fail("192.0.2.3", "other", later);
        assert!(book.ip_strike("192.0.2.1").is_none());
        assert!(!book.by_user.contains_key("ghost"));
        // The lock on 192.0.2.2 ended long ago, so it is idle too.
        assert!(book.ip_strike("192.0.2.2").is_none());
        assert!(book.ip_strike("192.0.2.3").is_some());
    }

    #[test]
    fn maps_are_bounded() {
        let mut map: HashMap<String, Strike> = HashMap::new();
        let now = 10_000_000_u64;
        for i in 0..(MAX_ENTRIES + 50) {
            map.insert(
                format!("k{i}"),
                Strike {
                    failures: 1,
                    locked_until_ms: None,
                    last_ms: now - 1_000 + i as u64,
                },
            );
        }
        prune(&mut map, now);
        assert_eq!(map.len(), MAX_ENTRIES);
        assert!(!map.contains_key("k0"));
    }

    #[test]
    fn allowlist_rejects_other_networks() {
        let list = Allowlist::parse("10.0.0.0/8, 192.168.1.9").unwrap();
        assert!(list.permits("10.1.2.3".parse().unwrap()));
        assert!(list.permits("192.168.1.9".parse().unwrap()));
        assert!(!list.permits("203.0.113.4".parse().unwrap()));
        assert!(
            Allowlist::parse("")
                .unwrap()
                .permits("8.8.8.8".parse().unwrap())
        );
    }
}

//! Deterministic ledger idempotency keys for one city-hour.

use chrono::{DateTime, SecondsFormat, Utc};
use uuid::Uuid;

/// Namespace for `Uuid::new_v5` tick keys.
pub const TICK_NS: Uuid = uuid::uuid!("6b1d8c3a-4e2f-5a70-9c18-2d4b6e8f0a11");

/// Stable id for a notification produced by one city-hour, in stage order.
#[must_use]
pub fn notice_id(city: i64, hour: DateTime<Utc>, index: usize) -> Uuid {
    let stamp = hour.to_rfc3339_opts(SecondsFormat::Secs, true);
    Uuid::new_v5(
        &TICK_NS,
        format!("notice:{city}:{stamp}:{index}").as_bytes(),
    )
}

/// Key for `stage:kind:city:hour[:extra]`.
///
/// `hour` is the UTC start of the game hour, rendered as RFC 3339 with a
/// `Z` suffix. An empty `extra` is omitted, so the key has no trailing colon.
#[must_use]
pub fn ledger_idem(stage: &str, kind: &str, city: i64, hour: DateTime<Utc>, extra: &str) -> Uuid {
    let stamp = hour.to_rfc3339_opts(SecondsFormat::Secs, true);
    let name = if extra.is_empty() {
        format!("{stage}:{kind}:{city}:{stamp}")
    } else {
        format!("{stage}:{kind}:{city}:{stamp}:{extra}")
    };
    Uuid::new_v5(&TICK_NS, name.as_bytes())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn hour() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 5, 1, 13, 0, 0)
            .single()
            .expect("hour")
    }

    #[test]
    fn keys_are_stable_and_extra_changes_them() {
        let first = ledger_idem("wages", "wage", 37244, hour(), "");
        let second = ledger_idem("wages", "wage", 37244, hour(), "");
        let other = ledger_idem("wages", "wage", 37244, hour(), "staff");
        assert_eq!(first, second);
        assert_ne!(first, other);
        assert_eq!(first.get_version(), Some(uuid::Version::Sha1));
    }
}

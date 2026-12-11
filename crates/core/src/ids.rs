//! Identifier helpers shared by every service.
//!
//! New row ids are `UUIDv7`. Plot seeds are the first 8 bytes of
//! `blake3("plot:" + plot_id)`, little-endian, so NPC state is the same
//! in the API, the tick, and the snapshot publisher.

use uuid::Uuid;

use crate::domain::PlotId;

/// A new `UUIDv7`.
#[must_use]
pub fn new_v7() -> Uuid {
    Uuid::now_v7()
}

/// Deterministic seed for `plot_id`.
///
/// The digest input is the UTF-8 bytes of `plot:` concatenated with the
/// plot id. The returned integer is the first 8 digest bytes, little-endian.
///
/// # Panics
///
/// Panics if a `blake3` digest is shorter than 8 bytes. The digest is 32 bytes.
#[must_use]
pub fn plot_seed(plot_id: &PlotId) -> u64 {
    let mut input = String::from("plot:");
    input.push_str(plot_id.as_str());
    let hash = blake3::hash(input.as_bytes());
    let bytes = hash.as_bytes();
    let prefix = bytes.get(..8).expect("blake3 hash is 32 bytes");
    let mut le = [0_u8; 8];
    le.copy_from_slice(prefix);
    u64::from_le_bytes(le)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_is_stable_and_v7_moves() {
        let plot = PlotId::new("w24435121").expect("plot");
        assert_eq!(plot_seed(&plot), plot_seed(&plot));
        let other = PlotId::new("w1").expect("other");
        assert_ne!(plot_seed(&plot), plot_seed(&other));
        let first = new_v7();
        let second = new_v7();
        assert_ne!(first, second);
        assert_eq!(first.get_version(), Some(uuid::Version::SortRand));
    }
}

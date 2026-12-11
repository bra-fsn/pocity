//! Seed commit and reveal.
//!
//! The server draws a 32-byte seed, publishes `commit = SHA-256("sg-commit-v1:" || seed)`
//! before play, and reveals the seed after the window closes. Anyone can hash the
//! revealed seed and compare. The puzzle for a game is derived from the seed with
//! `SHA-256(seed || game name)`, so one seed yields independent puzzles per game.

use std::fmt::Write as _;
use std::io::Read as _;

use sha2::{Digest, Sha256};

use crate::error::Error;
use crate::games::Game;
use crate::rng::Rng;

const COMMIT_DOMAIN: &[u8] = b"sg-commit-v1:";

/// A 32-byte secret seed.
#[derive(Clone, PartialEq, Eq)]
pub struct Seed([u8; 32]);

impl std::fmt::Debug for Seed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print a live seed: it would defeat the commitment.
        f.write_str("Seed(..)")
    }
}

impl Seed {
    /// Draw a seed from the operating system.
    ///
    /// # Errors
    /// Returns [`Error::Entropy`] when `/dev/urandom` cannot be read.
    pub fn random() -> Result<Self, Error> {
        let mut bytes = [0u8; 32];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(Error::Entropy)?;
        Ok(Self(bytes))
    }

    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Lowercase hex form (the revealed value).
    #[must_use]
    pub fn to_hex(&self) -> String {
        hex(&self.0)
    }

    /// Public commitment to this seed.
    #[must_use]
    pub fn commit(&self) -> String {
        let mut h = Sha256::new();
        h.update(COMMIT_DOMAIN);
        h.update(self.0);
        hex(&h.finalize())
    }

    /// Deterministic generator for one game's puzzle.
    #[must_use]
    pub fn rng_for(&self, game: Game) -> Rng {
        let mut h = Sha256::new();
        h.update(self.0);
        h.update(game.as_str().as_bytes());
        let d = h.finalize();
        let mut first = [0u8; 8];
        first.copy_from_slice(&d[..8]);
        Rng::new(u64::from_le_bytes(first))
    }
}

/// Check a revealed seed (hex) against a published commitment.
#[must_use]
pub fn verify_reveal(commit: &str, revealed_hex: &str) -> bool {
    let Some(bytes) = unhex(revealed_hex) else {
        return false;
    };
    let mut h = Sha256::new();
    h.update(COMMIT_DOMAIN);
    h.update(&bytes);
    hex(&h.finalize()) == commit
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_reveal_roundtrip_and_tamper() {
        let seed = Seed::from_bytes([7; 32]);
        let commit = seed.commit();
        assert!(verify_reveal(&commit, &seed.to_hex()));
        let other = Seed::from_bytes([8; 32]);
        assert!(!verify_reveal(&commit, &other.to_hex()));
        assert!(!verify_reveal(&commit, "zz"));
    }

    #[test]
    fn same_seed_same_stream_different_games_differ() {
        let seed = Seed::from_bytes([1; 32]);
        let a = seed.rng_for(Game::Dash).next_u64();
        assert_eq!(a, seed.rng_for(Game::Dash).next_u64());
        assert_ne!(a, seed.rng_for(Game::Timing).next_u64());
    }
}

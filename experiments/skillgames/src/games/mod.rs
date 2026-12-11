//! The three skill games. Everything here is pure: a seed produces a puzzle, and a
//! puzzle plus an answer produces a score. No clock, no I/O, no hidden state.

pub mod dash;
pub mod price;
pub mod timing;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Error;
use crate::fairness::Seed;

/// Maximum points of any game.
pub const MAX_POINTS: u32 = 1000;

/// Which game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Game {
    Dash,
    Price,
    Timing,
}

impl Game {
    pub const ALL: [Self; 3] = [Self::Dash, Self::Price, Self::Timing];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dash => "dash",
            Self::Price => "price",
            Self::Timing => "timing",
        }
    }

    /// Time the player has once the attempt starts.
    #[must_use]
    pub const fn time_limit_ms(self) -> u64 {
        match self {
            Self::Dash | Self::Price => 90_000,
            Self::Timing => timing::TOTAL_MS,
        }
    }

    /// Fastest plausible total time. Anything quicker is rejected as scripted.
    #[must_use]
    pub const fn min_think_ms(self) -> u64 {
        match self {
            Self::Dash => 3_000,
            Self::Price => 4_000,
            Self::Timing => timing::TOTAL_MS - 1_500,
        }
    }
}

/// A generated puzzle.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "game", rename_all = "snake_case")]
pub enum Puzzle {
    Dash(dash::DashPuzzle),
    Price(price::PricePuzzle),
    Timing(timing::TimingPuzzle),
}

/// The result of scoring.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    /// 0..=[`MAX_POINTS`], higher is better.
    pub points: u32,
    /// Explanation shown to the player once allowed (optimum, true values, ...).
    pub detail: Value,
}

impl Puzzle {
    /// Derive the puzzle for `game` from `seed`. Deterministic.
    #[must_use]
    pub fn generate(game: Game, seed: &Seed) -> Self {
        let mut rng = seed.rng_for(game);
        match game {
            Game::Dash => Self::Dash(dash::generate(&mut rng)),
            Game::Price => Self::Price(price::generate(&mut rng)),
            Game::Timing => Self::Timing(timing::generate(&mut rng)),
        }
    }

    #[must_use]
    pub const fn game(&self) -> Game {
        match self {
            Self::Dash(_) => Game::Dash,
            Self::Price(_) => Game::Price,
            Self::Timing(_) => Game::Timing,
        }
    }

    /// Score an answer.
    ///
    /// # Errors
    /// [`Error::BadAnswer`] for a malformed answer, [`Error::Implausible`] for a
    /// physically implausible one.
    pub fn score(&self, answer: &Value) -> Result<Score, Error> {
        match self {
            Self::Dash(p) => dash::score(p, answer),
            Self::Price(p) => price::score(p, answer),
            Self::Timing(p) => timing::score(p, answer),
        }
    }
}

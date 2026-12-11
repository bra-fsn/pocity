//! Timing: stop a moving needle on a target, five rounds.
//!
//! The server sends the parameters and a start token (the attempt's server-side
//! start time). The client sends press times in ms since it received the puzzle.
//! The needle is a triangle wave of the elapsed time, so the server can recompute
//! the exact needle position at any claimed press time.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{MAX_POINTS, Score};
use crate::error::Error;
use crate::rng::Rng;

pub const ROUNDS: usize = 5;
pub const ROUND_MS: u64 = 6_000;
pub const TOTAL_MS: u64 = ROUNDS as u64 * ROUND_MS;
/// Nobody reacts to a fresh round faster than this.
pub const MIN_REACTION_MS: u64 = 150;
/// A normalised position error below this counts as "machine precise".
const MACHINE_PRECISE: f64 = 0.002;
/// Score is zero at this normalised position error.
const ZERO_AT: f64 = 0.25;

/// One round: needle period and target centre.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimingRound {
    pub period_ms: u32,
    pub target: f64,
    pub half_width: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimingPuzzle {
    pub rounds: Vec<TimingRound>,
    pub round_ms: u64,
    pub min_reaction_ms: u64,
}

#[derive(Debug, Deserialize)]
struct TimingAnswer {
    /// Press time per round in ms since the client got the puzzle; `null` = no press.
    presses_ms: Vec<Option<u64>>,
}

pub fn generate(rng: &mut Rng) -> TimingPuzzle {
    let mut rounds = Vec::with_capacity(ROUNDS);
    for i in 0..ROUNDS {
        // Rounds get faster.
        let base = 2_200_u64.saturating_sub(250 * u64::try_from(i).unwrap_or(0));
        let period = base + rng.below(300);
        let target = 0.15 + 0.7 * ((rng.unit() * 1000.0).floor() / 1000.0);
        rounds.push(TimingRound {
            period_ms: u32::try_from(period).unwrap_or(2_000),
            target: (target * 1000.0).round() / 1000.0,
            half_width: 0.04,
        });
    }
    TimingPuzzle {
        rounds,
        round_ms: ROUND_MS,
        min_reaction_ms: MIN_REACTION_MS,
    }
}

/// Needle position in `[0, 1]` at `t_ms` for a round with the given period.
#[must_use]
pub fn needle(period_ms: u32, t_ms: u64) -> f64 {
    let period = u64::from(period_ms.max(1));
    let phase = (t_ms % period) as f64 / period as f64;
    if phase < 0.5 {
        phase * 2.0
    } else {
        2.0 - phase * 2.0
    }
}

/// Largest claimed press time in an answer (0 when none), for clock plausibility checks.
#[must_use]
pub fn latest_press_ms(answer: &Value) -> u64 {
    answer
        .get("presses_ms")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_u64).max().unwrap_or(0))
        .unwrap_or(0)
}

/// Score the presses and reject implausible input.
///
/// # Errors
/// [`Error::BadAnswer`] for a malformed answer; [`Error::Implausible`] when a press
/// is before the minimum reaction time or outside its round, or when most presses are
/// machine-precise.
pub fn score(p: &TimingPuzzle, answer: &Value) -> Result<Score, Error> {
    let a: TimingAnswer =
        serde_json::from_value(answer.clone()).map_err(|_| Error::BadAnswer("shape"))?;
    if a.presses_ms.len() != p.rounds.len() {
        return Err(Error::BadAnswer("press_count"));
    }
    let mut total = 0.0;
    let mut precise = 0usize;
    let mut per = Vec::new();
    for (i, (round, press)) in p.rounds.iter().zip(&a.presses_ms).enumerate() {
        let start = u64::try_from(i).unwrap_or(0) * p.round_ms;
        let Some(t) = *press else {
            per.push(json!({ "pressed": false, "points": 0 }));
            continue;
        };
        if t < start + p.min_reaction_ms {
            return Err(Error::Implausible("reaction_too_fast"));
        }
        if t > start + p.round_ms {
            return Err(Error::Implausible("outside_round"));
        }
        let err = (needle(round.period_ms, t) - round.target).abs();
        if err < MACHINE_PRECISE {
            precise += 1;
        }
        let pts = f64::from(MAX_POINTS) / ROUNDS as f64 * (1.0 - err / ZERO_AT).clamp(0.0, 1.0);
        total += pts;
        per.push(json!({ "pressed": true, "error": err, "points": pts.round() }));
    }
    // A human cannot land within ~2 ms on most rounds; a script can.
    if precise >= 4 {
        return Err(Error::Implausible("machine_precision"));
    }
    let points = u32::try_from(total.round() as i64)
        .unwrap_or(0)
        .min(MAX_POINTS);
    Ok(Score {
        points,
        detail: json!({ "rounds": per }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fairness::Seed;
    use crate::games::{Game, Puzzle};

    fn puzzle() -> TimingPuzzle {
        let Puzzle::Timing(p) = Puzzle::generate(Game::Timing, &Seed::from_bytes([5; 32])) else {
            panic!("timing")
        };
        p
    }

    /// First time in the round, at least `min_reaction` after its start, where the
    /// needle is `offset` (normalised) away from the target.
    fn press_at_error(p: &TimingPuzzle, i: usize, offset: f64) -> u64 {
        let start = i as u64 * p.round_ms;
        let r = &p.rounds[i];
        (start + p.min_reaction_ms..start + p.round_ms)
            .min_by(|a, b| {
                let ea = (needle(r.period_ms, *a) - r.target - offset).abs();
                let eb = (needle(r.period_ms, *b) - r.target - offset).abs();
                ea.total_cmp(&eb)
            })
            .unwrap()
    }

    #[test]
    fn deterministic() {
        assert_eq!(puzzle(), puzzle());
    }

    #[test]
    fn needle_is_a_triangle_wave() {
        assert!((needle(1000, 0) - 0.0).abs() < 1e-9);
        assert!((needle(1000, 500) - 1.0).abs() < 1e-9);
        assert!((needle(1000, 250) - 0.5).abs() < 1e-9);
        assert!((needle(1000, 750) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn closer_presses_score_higher_and_no_press_scores_zero() {
        let p = puzzle();
        let mk = |off: f64| -> Value {
            let presses: Vec<u64> = (0..ROUNDS).map(|i| press_at_error(&p, i, off)).collect();
            json!({ "presses_ms": presses })
        };
        let good = score(&p, &mk(0.03)).unwrap().points;
        let bad = score(&p, &mk(0.15)).unwrap().points;
        assert!(good > bad, "{good} {bad}");
        let none = score(&p, &json!({ "presses_ms": [null, null, null, null, null] })).unwrap();
        assert_eq!(none.points, 0);
    }

    #[test]
    fn too_fast_reaction_is_rejected() {
        let p = puzzle();
        let ans = json!({ "presses_ms": [100, null, null, null, null] });
        assert!(matches!(
            score(&p, &ans),
            Err(Error::Implausible("reaction_too_fast"))
        ));
    }

    #[test]
    fn press_outside_its_round_is_rejected() {
        let p = puzzle();
        let ans = json!({ "presses_ms": [7000, null, null, null, null] });
        assert!(matches!(
            score(&p, &ans),
            Err(Error::Implausible("outside_round"))
        ));
    }

    #[test]
    fn machine_precision_is_rejected() {
        let p = puzzle();
        let presses: Vec<u64> = (0..ROUNDS).map(|i| press_at_error(&p, i, 0.0)).collect();
        // The search above lands within ~1 ms of the exact target time.
        let r = score(&p, &json!({ "presses_ms": presses }));
        assert!(
            matches!(r, Err(Error::Implausible("machine_precision"))),
            "{r:?}"
        );
    }
}

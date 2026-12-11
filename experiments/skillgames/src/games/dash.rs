//! Delivery dash: visit every stop on a small street grid and return to the depot,
//! driving as little as possible. The server computes the true optimum (Held-Karp)
//! and scores `1000 * optimum / your_length`.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{MAX_POINTS, Score};
use crate::error::Error;
use crate::rng::Rng;

pub const WIDTH: u8 = 8;
pub const HEIGHT: u8 = 8;
pub const STOPS: usize = 7;

/// A cell on the grid, `(x, y)`.
pub type Cell = (u8, u8);

/// The street grid: blocked cells are buildings, free cells are street.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DashPuzzle {
    pub width: u8,
    pub height: u8,
    pub blocked: Vec<Cell>,
    pub depot: Cell,
    pub stops: Vec<Cell>,
}

#[derive(Debug, Deserialize)]
struct DashAnswer {
    order: Vec<usize>,
}

pub fn generate(rng: &mut Rng) -> DashPuzzle {
    loop {
        let mut blocked = Vec::new();
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                if rng.below(100) < 22 {
                    blocked.push((x, y));
                }
            }
        }
        let free: Vec<Cell> = (0..HEIGHT)
            .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
            .filter(|c| !blocked.contains(c))
            .collect();
        if free.is_empty() {
            continue;
        }
        let depot = free[usize::try_from(rng.below(free.len() as u64)).unwrap_or(0)];
        let mut puzzle = DashPuzzle {
            width: WIDTH,
            height: HEIGHT,
            blocked,
            depot,
            stops: Vec::new(),
        };
        let dist = bfs(&puzzle, depot);
        let mut reachable: Vec<Cell> = free
            .into_iter()
            .filter(|c| *c != depot && dist[idx(*c)].is_some())
            .collect();
        if reachable.len() < STOPS {
            continue;
        }
        rng.shuffle(&mut reachable);
        reachable.truncate(STOPS);
        // Sorted so the stop numbering carries no information about the optimum.
        reachable.sort_unstable();
        puzzle.stops = reachable;
        return puzzle;
    }
}

fn idx((x, y): Cell) -> usize {
    usize::from(y) * usize::from(WIDTH) + usize::from(x)
}

/// Street distances from `from` to every cell (`None` = unreachable).
#[must_use]
pub fn bfs(p: &DashPuzzle, from: Cell) -> Vec<Option<u32>> {
    let mut dist = vec![None; usize::from(WIDTH) * usize::from(HEIGHT)];
    let mut q = VecDeque::new();
    dist[idx(from)] = Some(0);
    q.push_back(from);
    while let Some((x, y)) = q.pop_front() {
        let d = dist[idx((x, y))].unwrap_or(0);
        let mut next = Vec::with_capacity(4);
        if x > 0 {
            next.push((x - 1, y));
        }
        if x + 1 < p.width {
            next.push((x + 1, y));
        }
        if y > 0 {
            next.push((x, y - 1));
        }
        if y + 1 < p.height {
            next.push((x, y + 1));
        }
        for c in next {
            if dist[idx(c)].is_none() && !p.blocked.contains(&c) {
                dist[idx(c)] = Some(d + 1);
                q.push_back(c);
            }
        }
    }
    dist
}

/// Pairwise distance matrix over `[depot, stops...]`.
fn matrix(p: &DashPuzzle) -> Vec<Vec<u32>> {
    let nodes: Vec<Cell> = std::iter::once(p.depot)
        .chain(p.stops.iter().copied())
        .collect();
    nodes
        .iter()
        .map(|&a| {
            let d = bfs(p, a);
            nodes
                .iter()
                .map(|&b| d[idx(b)].unwrap_or(u32::MAX / 4))
                .collect()
        })
        .collect()
}

/// Length of the shortest closed tour depot -> all stops -> depot (Held-Karp).
#[must_use]
pub fn optimum(p: &DashPuzzle) -> u32 {
    let m = matrix(p);
    let n = p.stops.len();
    if n == 0 {
        return 0;
    }
    let full = 1usize << n;
    let inf = u32::MAX / 2;
    // dp[mask][last]: shortest path from the depot visiting `mask`, ending at `last`.
    let mut dp = vec![vec![inf; n]; full];
    for j in 0..n {
        dp[1 << j][j] = m[0][j + 1];
    }
    for mask in 1..full {
        for last in 0..n {
            let cur = dp[mask][last];
            if mask & (1 << last) == 0 || cur >= inf {
                continue;
            }
            for nx in 0..n {
                if mask & (1 << nx) != 0 {
                    continue;
                }
                let cand = cur.saturating_add(m[last + 1][nx + 1]);
                let slot = &mut dp[mask | (1 << nx)][nx];
                if cand < *slot {
                    *slot = cand;
                }
            }
        }
    }
    (0..n)
        .map(|j| dp[full - 1][j].saturating_add(m[j + 1][0]))
        .min()
        .unwrap_or(0)
}

/// Length of a closed tour visiting the stops in `order`.
///
/// # Errors
/// [`Error::BadAnswer`] unless `order` is a permutation of the stop indices.
pub fn route_length(p: &DashPuzzle, order: &[usize]) -> Result<u32, Error> {
    let n = p.stops.len();
    let mut seen = vec![false; n];
    if order.len() != n {
        return Err(Error::BadAnswer("order_length"));
    }
    for &i in order {
        match seen.get_mut(i) {
            Some(s) if !*s => *s = true,
            _ => return Err(Error::BadAnswer("order_not_permutation")),
        }
    }
    let m = matrix(p);
    let mut total = 0u32;
    let mut prev = 0usize;
    for &i in order {
        total = total.saturating_add(m[prev][i + 1]);
        prev = i + 1;
    }
    Ok(total.saturating_add(m[prev][0]))
}

/// Score a submitted order: `floor(1000 * optimum / length)`.
///
/// # Errors
/// [`Error::BadAnswer`] for a malformed answer.
pub fn score(p: &DashPuzzle, answer: &Value) -> Result<Score, Error> {
    let a: DashAnswer =
        serde_json::from_value(answer.clone()).map_err(|_| Error::BadAnswer("shape"))?;
    let len = route_length(p, &a.order)?;
    let opt = optimum(p);
    let points = if len == 0 {
        MAX_POINTS
    } else {
        u32::try_from(u64::from(MAX_POINTS) * u64::from(opt) / u64::from(len))
            .unwrap_or(MAX_POINTS)
            .min(MAX_POINTS)
    };
    Ok(Score {
        points,
        detail: json!({ "length": len, "optimum": opt }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fairness::Seed;
    use crate::games::{Game, Puzzle};

    fn open_grid(stops: Vec<Cell>) -> DashPuzzle {
        DashPuzzle {
            width: WIDTH,
            height: HEIGHT,
            blocked: vec![],
            depot: (0, 0),
            stops,
        }
    }

    #[test]
    fn optimum_of_a_line_is_out_and_back() {
        // Stops on one row: the best tour goes to the far end and back.
        let p = open_grid(vec![(1, 0), (3, 0), (5, 0)]);
        assert_eq!(optimum(&p), 10);
    }

    #[test]
    fn optimum_of_a_square_is_its_perimeter() {
        let p = open_grid(vec![(2, 0), (2, 2), (0, 2)]);
        assert_eq!(optimum(&p), 8);
    }

    #[test]
    fn optimum_never_beaten_by_any_permutation() {
        let p = open_grid(vec![(4, 1), (1, 3), (6, 5), (2, 6)]);
        let opt = optimum(&p);
        let mut best = u32::MAX;
        let mut perm = vec![0, 1, 2, 3];
        permute(&mut perm, 0, &mut |o| {
            best = best.min(route_length(&p, o).unwrap_or(u32::MAX));
        });
        assert_eq!(opt, best);
    }

    fn permute(v: &mut Vec<usize>, k: usize, f: &mut impl FnMut(&[usize])) {
        if k == v.len() {
            f(v);
            return;
        }
        for i in k..v.len() {
            v.swap(k, i);
            permute(v, k + 1, f);
            v.swap(k, i);
        }
    }

    #[test]
    fn score_is_ordered_by_route_quality() {
        let p = open_grid(vec![(1, 0), (3, 0), (5, 0)]);
        let best = score(&p, &json!({"order":[0,1,2]})).unwrap();
        let worse = score(&p, &json!({"order":[2,0,1]})).unwrap();
        assert_eq!(best.points, MAX_POINTS);
        assert!(worse.points < best.points);
    }

    #[test]
    fn rejects_non_permutations() {
        let p = open_grid(vec![(1, 0), (3, 0)]);
        assert!(score(&p, &json!({"order":[0,0]})).is_err());
        assert!(score(&p, &json!({"order":[0]})).is_err());
        assert!(score(&p, &json!({"order":[0,5]})).is_err());
        assert!(score(&p, &json!({"nope":1})).is_err());
    }

    #[test]
    fn generation_is_deterministic_and_solvable() {
        let seed = Seed::from_bytes([42; 32]);
        let a = Puzzle::generate(Game::Dash, &seed);
        let b = Puzzle::generate(Game::Dash, &seed);
        assert_eq!(a, b);
        let Puzzle::Dash(p) = a else { panic!("dash") };
        assert_eq!(p.stops.len(), STOPS);
        assert!(optimum(&p) < u32::MAX / 4);
        let other = Puzzle::generate(Game::Dash, &Seed::from_bytes([43; 32]));
        assert_ne!(Puzzle::Dash(p), other);
    }
}

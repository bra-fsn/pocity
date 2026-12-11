//! Price is right: city-knowledge questions with numeric answers. Closeness scores.
//!
//! Rents are computed with the economy formulas from `config/economy.yaml`
//! (`plot_value_per_m2_expr`, `rent_yield_per_year`) over a small fixture of city
//! inputs. Climate questions use a fixed climatology fixture (the live GFS bake is
//! a forecast and not reachable without the full stack). Every seed applies a small
//! "market of the day" jitter so memorising the fixture does not win.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{MAX_POINTS, Score};
use crate::error::Error;
use crate::rng::Rng;

pub const QUESTIONS: usize = 5;
const POINTS_PER_QUESTION: f64 = 200.0;
/// Rent score is zero at this multiplicative error (x2 / x0.5).
const LOG_ZERO_AT: f64 = std::f64::consts::LN_2;
/// Temperature score is zero at this absolute error in degrees C.
const TEMP_ZERO_AT: f64 = 8.0;

// config/economy.yaml
const RENT_YIELD_PER_YEAR: f64 = 0.055;
const GDP_TO_VALUE_PER_M2: f64 = 0.08;
const UNIT_AREA_M2: f64 = 60.0;

/// How a question is scored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    /// Ratio error (rents).
    Log,
    /// Absolute error (temperatures).
    Linear,
}

/// One question as the client sees it. The truth never leaves the server.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PriceQuestion {
    pub prompt: String,
    pub unit: String,
    pub scale: Scale,
    /// Slider bounds: fixed per kind, so they say nothing about the answer.
    pub lo: f64,
    pub hi: f64,
    #[serde(skip)]
    pub truth: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PricePuzzle {
    pub questions: Vec<PriceQuestion>,
}

#[derive(Debug, Deserialize)]
struct PriceAnswer {
    guesses: Vec<f64>,
}

struct CityInput {
    name: &'static str,
    gdp_pc_ppp: f64,
    size_factor: f64,
    price_index: f64,
    /// `(district, location multiplier)`
    districts: &'static [(&'static str, f64)],
    july_max_c: f64,
    january_max_c: f64,
}

const CITIES: &[CityInput] = &[
    CityInput {
        name: "Budapest",
        gdp_pc_ppp: 45_200.0,
        size_factor: 5.0,
        price_index: 1.0,
        districts: &[
            ("V. district (Belvaros)", 1.45),
            ("VII. district", 1.15),
            ("XI. district", 1.0),
            ("VIII. district", 0.85),
            ("XX. district", 0.65),
        ],
        july_max_c: 28.0,
        january_max_c: 2.5,
    },
    CityInput {
        name: "Vienna",
        gdp_pc_ppp: 62_000.0,
        size_factor: 5.0,
        price_index: 1.15,
        districts: &[("1st district", 1.6), ("10th district", 0.8)],
        july_max_c: 26.0,
        january_max_c: 2.0,
    },
    CityInput {
        name: "Szeged",
        gdp_pc_ppp: 33_000.0,
        size_factor: 3.0,
        price_index: 0.8,
        districts: &[("city centre", 1.2), ("outskirts", 0.7)],
        july_max_c: 29.5,
        january_max_c: 3.0,
    },
    CityInput {
        name: "Berlin",
        gdp_pc_ppp: 60_000.0,
        size_factor: 5.0,
        price_index: 1.1,
        districts: &[("Mitte", 1.4), ("Marzahn", 0.7)],
        july_max_c: 24.5,
        january_max_c: 3.0,
    },
    CityInput {
        name: "Lisbon",
        gdp_pc_ppp: 42_000.0,
        size_factor: 4.5,
        price_index: 1.0,
        districts: &[("Chiado", 1.5), ("Benfica", 0.9)],
        july_max_c: 28.5,
        january_max_c: 15.0,
    },
    CityInput {
        name: "Helsinki",
        gdp_pc_ppp: 55_000.0,
        size_factor: 4.0,
        price_index: 1.2,
        districts: &[("Kamppi", 1.3)],
        july_max_c: 22.0,
        january_max_c: -3.0,
    },
    CityInput {
        name: "Debrecen",
        gdp_pc_ppp: 34_000.0,
        size_factor: 3.2,
        price_index: 0.8,
        districts: &[("city centre", 1.2)],
        july_max_c: 27.5,
        january_max_c: 1.0,
    },
];

/// Monthly rent of a 60 m2 residential unit, in coins, from the economy formulas.
#[must_use]
pub fn monthly_rent(city: &CityInputView, location: f64) -> f64 {
    let value_per_m2 = city.gdp_pc_ppp
        * GDP_TO_VALUE_PER_M2
        * (0.7 + 0.3 * city.size_factor / 5.0)
        * city.price_index
        * location;
    value_per_m2 * UNIT_AREA_M2 * RENT_YIELD_PER_YEAR / 12.0
}

/// The numeric inputs of the rent formula.
pub struct CityInputView {
    pub gdp_pc_ppp: f64,
    pub size_factor: f64,
    pub price_index: f64,
}

enum Item {
    Rent(usize, usize),
    July(usize),
    January(usize),
}

fn all_items() -> Vec<Item> {
    let mut items = Vec::new();
    for (ci, c) in CITIES.iter().enumerate() {
        for di in 0..c.districts.len() {
            items.push(Item::Rent(ci, di));
        }
        items.push(Item::July(ci));
        items.push(Item::January(ci));
    }
    items
}

fn build(item: &Item, rng: &mut Rng) -> PriceQuestion {
    match *item {
        Item::Rent(ci, di) => {
            let c = &CITIES[ci];
            let (district, loc) = c.districts[di];
            let base = monthly_rent(
                &CityInputView {
                    gdp_pc_ppp: c.gdp_pc_ppp,
                    size_factor: c.size_factor,
                    price_index: c.price_index,
                },
                loc,
            );
            // Market of the day: +-8 %.
            let jitter = 0.92 + 0.16 * rng.unit();
            PriceQuestion {
                prompt: format!("Monthly rent of a 60 m2 flat, {district}, {}", c.name),
                unit: "coins / month".into(),
                scale: Scale::Log,
                lo: 200.0,
                hi: 4_000.0,
                truth: (base * jitter).round(),
            }
        }
        Item::July(ci) | Item::January(ci) => {
            let c = &CITIES[ci];
            let (label, base) = match item {
                Item::July(_) => ("July", c.july_max_c),
                _ => ("January", c.january_max_c),
            };
            let jitter = -1.0 + 2.0 * rng.unit();
            PriceQuestion {
                prompt: format!("Typical daily high in {label}, {}", c.name),
                unit: "deg C".into(),
                scale: Scale::Linear,
                lo: -15.0,
                hi: 45.0,
                truth: ((base + jitter) * 10.0).round() / 10.0,
            }
        }
    }
}

pub fn generate(rng: &mut Rng) -> PricePuzzle {
    let mut items = all_items();
    rng.shuffle(&mut items);
    items.truncate(QUESTIONS);
    let questions = items.iter().map(|i| build(i, rng)).collect();
    PricePuzzle { questions }
}

fn question_points(q: &PriceQuestion, guess: f64) -> f64 {
    let closeness = match q.scale {
        Scale::Log => 1.0 - (guess / q.truth).ln().abs() / LOG_ZERO_AT,
        Scale::Linear => 1.0 - (guess - q.truth).abs() / TEMP_ZERO_AT,
    };
    POINTS_PER_QUESTION * closeness.clamp(0.0, 1.0)
}

/// Score the guesses by closeness.
///
/// # Errors
/// [`Error::BadAnswer`] for a wrong count, non-finite or (for rents) non-positive guesses.
pub fn score(p: &PricePuzzle, answer: &Value) -> Result<Score, Error> {
    let a: PriceAnswer =
        serde_json::from_value(answer.clone()).map_err(|_| Error::BadAnswer("shape"))?;
    if a.guesses.len() != p.questions.len() {
        return Err(Error::BadAnswer("guess_count"));
    }
    let mut total = 0.0;
    let mut per = Vec::new();
    for (q, &g) in p.questions.iter().zip(&a.guesses) {
        if !g.is_finite() || (q.scale == Scale::Log && g <= 0.0) {
            return Err(Error::BadAnswer("guess_value"));
        }
        let pts = question_points(q, g);
        total += pts;
        per.push(json!({ "truth": q.truth, "guess": g, "points": pts.round() }));
    }
    let points = u32::try_from(total.round() as i64)
        .unwrap_or(0)
        .min(MAX_POINTS);
    Ok(Score {
        points,
        detail: json!({ "questions": per }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fairness::Seed;
    use crate::games::{Game, Puzzle};

    fn puzzle() -> PricePuzzle {
        let Puzzle::Price(p) = Puzzle::generate(Game::Price, &Seed::from_bytes([9; 32])) else {
            panic!("price")
        };
        p
    }

    #[test]
    fn deterministic_and_five_questions() {
        assert_eq!(puzzle(), puzzle());
        assert_eq!(puzzle().questions.len(), QUESTIONS);
    }

    #[test]
    fn exact_answers_score_max_and_closer_beats_farther() {
        let p = puzzle();
        let exact: Vec<f64> = p.questions.iter().map(|q| q.truth).collect();
        let near: Vec<f64> = p.questions.iter().map(|q| q.truth * 1.1 + 0.2).collect();
        let far: Vec<f64> = p.questions.iter().map(|q| q.truth * 1.6 + 5.0).collect();
        let s = |g: &Vec<f64>| score(&p, &json!({ "guesses": g })).unwrap().points;
        assert_eq!(s(&exact), MAX_POINTS);
        assert!(s(&exact) > s(&near));
        assert!(s(&near) > s(&far));
    }

    #[test]
    fn truth_is_not_serialised_to_the_client() {
        let v = serde_json::to_value(puzzle()).unwrap();
        assert!(!v.to_string().contains("truth"));
    }

    #[test]
    fn rent_formula_matches_economy_calibration() {
        // Budapest, location 1.0: about 3645 coins/m2 * 60 m2 * 5.5 % / 12 = ~1002.
        let r = monthly_rent(
            &CityInputView {
                gdp_pc_ppp: 45_200.0,
                size_factor: 5.0,
                price_index: 1.0,
            },
            1.0,
        );
        assert!((r - 1_000.0).abs() < 15.0, "{r}");
    }

    #[test]
    fn rejects_bad_guesses() {
        let p = puzzle();
        assert!(score(&p, &json!({"guesses":[1,2]})).is_err());
        let zeros = vec![0.0; QUESTIONS];
        // Zero is invalid for ratio questions; the fixture always mixes in a rent.
        let has_log = p.questions.iter().any(|q| q.scale == Scale::Log);
        assert_eq!(score(&p, &json!({ "guesses": zeros })).is_err(), has_log);
    }
}

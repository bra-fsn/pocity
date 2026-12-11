//! Property tests: allocation, needs, indices.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod economy_common;

use economy_common::{bundle, hu};
use proptest::prelude::*;
use terra_core::config::NeedPoints;
use terra_core::domain::{Housing, Needs};
use terra_core::economy::demand::{Competitor, allocate, npc_capacity};
use terra_core::economy::indices::{Indices, advance_indices, glide};
use terra_core::economy::needs::{decay, restore};

fn competitor() -> impl Strategy<Value = Competitor> {
    (0.0_f64..60.0, 0.0_f64..10.0, any::<bool>()).prop_map(|(capacity, attractiveness, is_npc)| {
        Competitor {
            capacity,
            attractiveness,
            is_npc,
        }
    })
}

fn needs() -> impl Strategy<Value = Needs> {
    (0.0_f32..=100.0, 0.0_f32..=100.0, 0.0_f32..=100.0).prop_map(|(food, rest, fun)| Needs {
        food,
        rest,
        fun,
    })
}

fn housing() -> impl Strategy<Value = Housing> {
    prop_oneof![
        Just(Housing::Homeless),
        Just(Housing::Renter),
        Just(Housing::Owner)
    ]
}

fn in_range(n: &Needs) -> bool {
    [n.food, n.rest, n.fun]
        .iter()
        .all(|v| (0.0..=100.0).contains(v))
}

proptest! {
    #[test]
    fn allocate_respects_capacity_and_conserves_demand(
        demand in 0.0_f64..2000.0,
        comps in proptest::collection::vec(competitor(), 0..12),
    ) {
        let cfg = &bundle().bundle().businesses;
        let out = allocate(demand, &comps, cfg);
        prop_assert_eq!(out.len(), comps.len());
        for (got, c) in out.iter().zip(&comps) {
            prop_assert!(*got >= 0.0);
            prop_assert!(*got <= c.capacity + 1e-9, "{} > {}", got, c.capacity);
        }
        let eligible: f64 = comps
            .iter()
            .filter(|c| c.capacity > 0.0 && c.attractiveness > 0.0)
            .map(|c| c.capacity)
            .sum();
        let total: f64 = out.iter().sum();
        if eligible >= demand {
            prop_assert!((total - demand).abs() < 1e-6, "total {} demand {}", total, demand);
        } else {
            prop_assert!(total <= eligible + 1e-6);
        }
    }

    #[test]
    fn npc_capacity_is_never_negative(d in 0.0_f64..1e6, p in 0.0_f64..1e6) {
        prop_assert!(npc_capacity(d, p, &bundle().bundle().businesses) >= 0.0);
    }

    #[test]
    fn decay_stays_in_range(n in needs(), hours in -5.0_f64..400.0, asleep: bool, h in housing()) {
        let out = decay(n, hours, asleep, h, &bundle().bundle().needs);
        prop_assert!(in_range(&out), "{:?}", out);
    }

    #[test]
    fn restore_stays_in_range(
        n in needs(),
        food in -400.0_f64..400.0,
        rest in -400.0_f64..400.0,
        fun in -400.0_f64..400.0,
    ) {
        let out = restore(n, &NeedPoints { food, rest, fun });
        prop_assert!(in_range(&out), "{:?}", out);
    }

    #[test]
    fn decay_while_awake_never_raises_needs(n in needs(), hours in 0.0_f64..100.0, h in housing()) {
        let out = decay(n, hours, false, h, &bundle().bundle().needs);
        prop_assert!(out.food <= n.food && out.rest <= n.rest && out.fun <= n.fun);
    }

    #[test]
    fn glide_is_between_endpoints_and_continuous(
        prev in -0.05_f64..0.3,
        new in -0.05_f64..0.3,
        h in 0_u32..20_000,
    ) {
        let g = glide(prev, new, h);
        prop_assert!(g >= prev.min(new) - 1e-12 && g <= prev.max(new) + 1e-12);
        let step = (glide(prev, new, h + 1) - g).abs();
        prop_assert!(step <= (new - prev).abs() / 8760.0 + 1e-12);
        if h >= 8760 {
            prop_assert!((g - new).abs() < 1e-12);
        }
    }

    #[test]
    fn index_never_jumps_by_more_than_one_hours_growth(
        old_cpi in -0.05_f64..0.3,
        old_wage in -0.05_f64..0.3,
        since in 0_u32..9000,
        cpi in -0.05_f64..0.3,
        wage in -0.05_f64..0.3,
    ) {
        let mut snap = hu();
        snap.cpi_rate = cpi;
        snap.wage_growth_rate = wage;
        let mut prev = Indices::start(old_cpi, old_wage);
        prev.price_glide_hours = since;
        prev.wage_glide_hours = since;
        let next = advance_indices(prev, &snap, 1);
        let hi = |r: &[f64]| r.iter().copied().fold(f64::MIN, f64::max);
        let lo = |r: &[f64]| r.iter().copied().fold(f64::MAX, f64::min);
        let price = [old_cpi, cpi];
        let ratio = next.price_index / prev.price_index;
        prop_assert!(ratio <= (1.0 + hi(&price)).powf(1.0 / 8760.0) + 1e-12);
        prop_assert!(ratio >= (1.0 + lo(&price)).powf(1.0 / 8760.0) - 1e-12);
        let wages = [old_wage, wage];
        let ratio = next.wage_index / prev.wage_index;
        prop_assert!(ratio <= (1.0 + hi(&wages)).powf(1.0 / 8760.0) + 1e-12);
        prop_assert!(ratio >= (1.0 + lo(&wages)).powf(1.0 / 8760.0) - 1e-12);
    }
}

#[test]
fn a_year_at_a_steady_rate_compounds_to_one_plus_rate() {
    let snap = hu();
    let start = Indices::start(snap.cpi_rate, snap.wage_growth_rate);
    let end = advance_indices(start, &snap, 8760);
    assert!((end.price_index - (1.0 + snap.cpi_rate)).abs() < 1e-9);
    assert!((end.wage_index - (1.0 + snap.wage_growth_rate)).abs() < 1e-9);
}

#[test]
fn advancing_in_pieces_equals_advancing_at_once() {
    let mut snap = hu();
    let start = Indices::start(0.02, 0.03);
    snap.cpi_rate = 0.08;
    let whole = advance_indices(start, &snap, 500);
    let part = advance_indices(advance_indices(start, &snap, 200), &snap, 300);
    assert!((whole.price_index - part.price_index).abs() < 1e-12);
    assert!((whole.wage_index - part.wage_index).abs() < 1e-12);
}

#[test]
fn a_rate_change_does_not_move_the_level() {
    let mut snap = hu();
    let start = Indices::start(0.02, 0.03);
    let before = advance_indices(start, &snap, 0);
    snap.cpi_rate = 0.5;
    let after = advance_indices(before, &snap, 0);
    assert_eq!(before.price_index, after.price_index);
}

#[test]
fn restore_clamps_a_known_case() {
    let out = restore(
        Needs {
            food: 90.0,
            rest: 5.0,
            fun: 50.0,
        },
        &NeedPoints {
            food: 50.0,
            rest: -20.0,
            fun: 10.0,
        },
    );
    assert_eq!((out.food, out.rest, out.fun), (100.0, 0.0, 60.0));
}

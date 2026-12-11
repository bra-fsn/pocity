//! Offline simulation: bounds, determinism, balance probes and timing.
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

use std::time::Instant;

use economy_common::{bundle, hu};
use terra_core::economy::sim::{EconomyStubError, SimReport, SimScenario, run};

fn budapest(days: u32) -> SimReport {
    run(bundle(), &hu(), &SimScenario::new("budapest", days)).expect("budapest sim")
}

#[test]
fn budapest_30_days_passes_the_bounds_and_is_fast() {
    let start = Instant::now();
    let report = budapest(30);
    let took = start.elapsed();
    assert_eq!(report.days(), 30);
    assert_eq!(report.daily().len(), 30);
    // The spec budget is 5 s in release mode. A debug build gets 10x.
    let budget = if cfg!(debug_assertions) { 50 } else { 5 };
    assert!(took.as_secs() < budget, "sim took {took:?}");
    let bounds = &bundle().bundle().features.sim_bounds;
    let mut prev = report.opening_supply().centi() as f64;
    for day in report.daily() {
        let supply = day.supply.centi() as f64;
        assert!(
            ((supply - prev) / prev).abs() <= bounds.max_supply_drift_per_day,
            "day {} drift",
            day.index
        );
        prev = supply;
        assert!(day.minted.centi() >= 0 && day.burned.centi() >= 0);
        assert_eq!(
            day.minted_by_kind.values().sum::<i64>(),
            day.minted.centi(),
            "minted kinds add up on day {}",
            day.index
        );
        assert_eq!(day.burned_by_kind.values().sum::<i64>(), day.burned.centi());
        assert!(day.npc_share.values().all(|s| (0.0..=1.0).contains(s)));
        assert_eq!(day.homeless + day.renters + day.owners, 50);
    }
    assert_eq!(report.daily()[0].index, 1);
}

#[test]
fn simulation_is_deterministic() {
    let a = budapest(10);
    let b = budapest(10);
    assert_eq!(a, b);
    assert_eq!(a.to_string(), b.to_string());
}

#[test]
fn balance_probes_behave() {
    let report = budapest(30);
    let by_id = |id: &str| {
        report
            .probes()
            .iter()
            .find(|p| p.id == id)
            .unwrap_or_else(|| panic!("probe {id}"))
    };
    let barista = by_id("barista_renter");
    let cleaner = by_id("cleaner_homeless");
    assert!(
        barista.net_centi() > 0,
        "junior barista renter net {}",
        barista.net_centi()
    );
    assert!(
        cleaner.net_centi() > barista.net_centi(),
        "homeless cleaner {} must out-grow the renter {}",
        cleaner.net_centi(),
        barista.net_centi()
    );
    assert_eq!(barista.start_balance, cleaner.start_balance);
}

#[test]
fn report_prints_a_daily_table() {
    let text = budapest(3).to_string();
    assert!(text.contains("simulation report (3 days)"));
    assert!(text.contains("probes:"));
    assert_eq!(text.lines().filter(|l| l.contains("minted:")).count(), 3);
}

#[test]
fn unknown_or_hostile_scenarios_are_errors() {
    for city in ["atlantis", "../etc/passwd", "", "a/b"] {
        let err = run(bundle(), &hu(), &SimScenario::new(city, 1)).unwrap_err();
        assert!(
            matches!(err, EconomyStubError::Scenario(_)),
            "{city}: {err}"
        );
    }
}

#[test]
fn zero_days_is_an_empty_report() {
    let report = budapest(0);
    assert_eq!(report.daily().len(), 0);
}

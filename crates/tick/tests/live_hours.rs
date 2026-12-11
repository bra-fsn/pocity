//! Runs real city-hours through the whole pipeline against Postgres.
//!
//! The run commits, so point `DATABASE_URL` (the `terra_app` role) at a scratch
//! database with the migrations applied and a `registry.cities` row for
//! city 37244: `cargo test -p terra-tick --test live_hours -- --ignored`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use terra_core::cel::CompiledBundle;
use terra_core::config::Bundle;
use terra_core::domain::GameHour;
use terra_core::reality::RealitySnapshot;
use terra_tick::store::Db;
use terra_tick::{HourOutcome, JobEnv, WeatherSample, run_city_hour};
use uuid::Uuid;

const CITY: i64 = 37_244;

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database; commits rows"]
#[allow(clippy::too_many_lines)]
async fn two_game_days_run_and_the_ledger_stays_balanced() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let db = Arc::new(Db::connect(&url, 4).await.expect("connect"));
    let pool = db.pool().clone();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
    let raw = Bundle::load_dir(&dir).expect("config");
    let config = Arc::new(CompiledBundle::compile(&raw).expect("compile"));

    let ids: Vec<Uuid> = (1..=4_u128)
        .map(|n| Uuid::from_u128(0x7200_0000 + n))
        .collect();
    for (n, id) in ids.iter().enumerate() {
        sqlx::query(
            "insert into game.accounts (account_id, email, display_name)
             values ($1, $2, $3) on conflict do nothing",
        )
        .bind(id)
        .bind(format!("live-{n}@live.test"))
        .bind(format!("Live {n}"))
        .execute(&pool)
        .await
        .expect("account");
        let plot = format!("w88800{n}");
        sqlx::query(
            "insert into game.holdings
                (plot_id, owner, status, city_id, geom_frozen, acquired_at, acquired_price)
             values ($1, $2, 'owned', $3,
                     ST_Multi(ST_MakeEnvelope(19.04, 47.5, 19.041, 47.501, 4326)), now(), 1000)
             on conflict do nothing",
        )
        .bind(&plot)
        .bind(id)
        .bind(CITY)
        .execute(&pool)
        .await
        .expect("holding");
        sqlx::query(
            "insert into game.avatars
                (account_id, city_id, lon, lat, home_plot_id, housing, profession,
                 needs, daily_budget)
             values ($1, $2, 19.0405, 47.5005, $3, 'owner', 'clerk',
                     '{\"food\":0.5,\"rest\":0.8,\"fun\":0.6}'::jsonb, 5000)
             on conflict do nothing",
        )
        .bind(id)
        .bind(CITY)
        .bind(&plot)
        .execute(&pool)
        .await
        .expect("avatar");
        sqlx::query(
            "select game.post_tx('starter_grant', $1, null, $2, null, '{}'::jsonb, $3, $4)",
        )
        .bind(Uuid::from_u128(0x7300_0000 + n as u128))
        .bind(CITY)
        .bind(vec!["system:mint".to_owned(), format!("player:{id}")])
        .bind(vec![-100_000_i64, 100_000_i64])
        .execute(&pool)
        .await
        .expect("fund wallet");
    }
    sqlx::query(
        "insert into game.businesses (business_id, plot_id, owner, city_id, category, name_parts)
         values ($1, 'w888000', $2, $3, 'cafe', '{}'::jsonb) on conflict do nothing",
    )
    .bind(Uuid::from_u128(0x7400_0001))
    .bind(ids[0])
    .bind(CITY)
    .execute(&pool)
    .await
    .expect("business");

    let supply_before: i64 = sqlx::query_scalar("select game.coin_supply()")
        .fetch_one(&pool)
        .await
        .expect("supply");
    let cafe = raw
        .businesses
        .categories
        .get("cafe")
        .expect("cafe category")
        .clone();
    let env = JobEnv {
        db: Arc::clone(&db),
        config: Arc::clone(&config),
        city_levers: None,
        reality: Arc::new(RealitySnapshot::sample()),
        weather: WeatherSample::clear(),
        nats: None,
        s3: None,
        pois: Vec::new(),
    };
    let start = Utc
        .with_ymd_and_hms(2026, 3, 2, 0, 0, 0)
        .single()
        .expect("start");
    for step in 0..48 {
        let hour = GameHour::containing(start + chrono::TimeDelta::hours(step));
        match run_city_hour(&env, CITY, hour).await {
            Ok(HourOutcome::Done { .. } | HourOutcome::Skipped) => {}
            Err(err) => panic!("hour {step} failed: {err:?}"),
        }
    }

    let done: i64 = sqlx::query_scalar(
        "select count(*) from game.tick_runs where city_id = $1 and status = 'done' and hour >= $2",
    )
    .bind(CITY)
    .bind(start)
    .fetch_one(&pool)
    .await
    .expect("runs");
    assert_eq!(done, 48);
    let unbalanced: i64 = sqlx::query_scalar(
        "select count(*) from (select tx_id from game.ledger_entries group by tx_id having sum(amount) <> 0) t",
    )
    .fetch_one(&pool)
    .await
    .expect("balance check");
    assert_eq!(unbalanced, 0, "every ledger transaction sums to zero");
    let supply_after: i64 = sqlx::query_scalar("select game.coin_supply()")
        .fetch_one(&pool)
        .await
        .expect("supply");
    assert!(
        supply_after >= 0,
        "supply stayed sane: {supply_before} -> {supply_after}"
    );

    // Sales stay inside the capacity BALANCE.md derives. A cafe seats
    // `capacity_per_m2_per_hour` customers per m2 per hour (0.14, so 16.8 in a
    // 120 m2 cafe) at `base_ticket` (6 coins): at most 0.84 coins per m2 per
    // hour at the standard price, times the price index (about 1 after two days).
    let area_m2: f64 = sqlx::query_scalar(
        "select ST_Area(geom_frozen::geography)::float8 from game.holdings where plot_id = 'w888000'",
    )
    .fetch_one(&pool)
    .await
    .expect("business area");
    let per_m2_hour = cafe.capacity_per_m2_per_hour * cafe.base_ticket;
    assert!(
        (per_m2_hour - 0.84).abs() < 1e-9,
        "BALANCE.md says 0.84 coins per m2 per hour, config gives {per_m2_hour}"
    );
    let bound_hour = area_m2 * per_m2_hour * 1.01;
    let sales: Vec<(chrono::DateTime<Utc>, i64)> = sqlx::query_as(
        "select t.tick_hour, e.amount
           from game.ledger_entries e join game.ledger_tx t using (tx_id)
          where t.kind = 'npc_sale_revenue' and t.city_id = $1 and t.tick_hour >= $2 and e.amount > 0",
    )
    .bind(CITY)
    .bind(start)
    .fetch_all(&pool)
    .await
    .expect("sales");
    assert!(
        !sales.is_empty(),
        "the cafe sold something in its open hours"
    );
    for (hour, centi) in &sales {
        #[allow(clippy::cast_precision_loss)]
        let coins = *centi as f64 / 100.0;
        assert!(
            coins <= bound_hour,
            "{hour}: {coins} coins in one hour exceeds {bound_hour:.2} ({area_m2:.0} m2 x {per_m2_hour} x 1.01)"
        );
    }
    #[allow(clippy::cast_precision_loss)]
    let total: f64 = sales
        .iter()
        .map(|(_, centi)| *centi as f64 / 100.0)
        .sum::<f64>();
    assert!(
        total <= bound_hour * 9.0 * 2.0,
        "{total} coins over two days is more than nine open hours a day at capacity"
    );
}

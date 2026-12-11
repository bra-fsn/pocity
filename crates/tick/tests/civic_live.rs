//! Drives the civic stage through an election, a proposal and a runner-up
//! against Postgres. Each hour commits; the test cleans its rows up.
//!
//! `DATABASE_URL=... cargo test -p terra-tick --test civic_live -- --ignored`

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use chrono::{TimeZone, Timelike, Utc};
use terra_core::cel::CompiledBundle;
use terra_core::domain::CityId;
use terra_tick::stages::civic::Civic;
use terra_tick::{CityCtx, CityEvent, Stage};
use uuid::Uuid;

/// Builds a `CityCtx` around a live transaction for one hour of the civic stage.
fn live_ctx(
    tx: terra_tick::Tx,
    bundle: &std::sync::Arc<CompiledBundle>,
    city: i64,
    hour: chrono::DateTime<Utc>,
) -> CityCtx {
    use terra_tick::{CityFacts, CityMetrics, LocalTime, WeatherSample};
    let tz: chrono_tz::Tz = "Europe/Budapest".parse().expect("tz");
    let local = hour.with_timezone(&tz);
    let facts = CityFacts {
        id: CityId::new(city),
        name: "Civic test".to_owned(),
        country: "HU".to_owned(),
        tz: "Europe/Budapest".to_owned(),
        lon: 19.04,
        lat: 47.5,
        population: 1000.0,
        area_km2: 10.0,
        members: 0,
        price_index: 1.0,
        wage_index: 1.0,
        vacancy_rate: 0.05,
        property_tax_rate: 0.006,
        sales_tax_rate: 0.08,
        city_id: CityId::new(city),
        budget: serde_json::json!({}),
        budget_effects: serde_json::json!({}),
    };
    let weather = WeatherSample::clear();
    let metrics = CityMetrics::empty(&facts, &weather);
    CityCtx {
        tx,
        config: std::sync::Arc::clone(bundle),
        city_levers: None,
        hour: terra_core::domain::GameHour::containing(hour),
        local: LocalTime {
            hour: u8::try_from(local.hour()).expect("hour"),
            weekday: 1,
            date: local.date_naive(),
            daily: local.hour() == 0,
            is_holiday: false,
        },
        city: facts,
        reality: std::sync::Arc::new(terra_core::reality::RealitySnapshot::sample()),
        weather,
        avatars: Vec::new(),
        departed: Vec::new(),
        businesses: Vec::new(),
        places: Vec::new(),
        npc_competitors: std::collections::HashMap::new(),
        player_customers: std::collections::HashMap::new(),
        avatar_visits: std::collections::HashMap::new(),
        player_spend: std::collections::HashMap::new(),
        frozen_plots: std::collections::HashSet::new(),
        wallets: std::collections::HashMap::new(),
        familiarity: std::collections::HashMap::new(),
        stamps: std::collections::HashMap::new(),
        choices: std::collections::HashMap::new(),
        friendships: std::collections::HashMap::new(),
        home_centroids: std::collections::HashMap::new(),
        metrics,
        ledger: terra_tick::ledger::LedgerBatch::default(),
        diary: Vec::new(),
        notify: terra_tick::ctx::NotifyQueue::default(),
        events: Vec::new(),
        wallet_changed: std::collections::HashSet::new(),
        charge_seq: std::collections::HashMap::new(),
        deposit_touched: Vec::new(),
        inserted_notices: Vec::new(),
        claim_lost: std::sync::Arc::default(),
        nats: None,
        s3: None,
    }
}

/// Runs the civic stage for `hour` in its own committed transaction.
async fn run_live(
    pool: &sqlx::PgPool,
    bundle: &std::sync::Arc<CompiledBundle>,
    city: i64,
    hour: chrono::DateTime<Utc>,
) -> (Vec<CityEvent>, usize) {
    let tx = terra_db::Tx::from_transaction(pool.begin().await.expect("tx"));
    let mut ctx = live_ctx(tx, bundle, city, hour);
    Civic.run(&mut ctx).await.expect("civic stage");
    let notices = ctx.notify.as_slice().len();
    let events = ctx.events.clone();
    ctx.tx.commit().await.expect("commit");
    (events, notices)
}

async fn cleanup(pool: &sqlx::PgPool, city: i64, ids: &[Uuid]) {
    for sql in [
        "delete from game.votes where proposal_id in (select proposal_id from game.proposals where city_id = $1)",
        "delete from game.proposals where city_id = $1",
        "delete from game.ballots where election_id in (select election_id from game.elections where city_id = $1)",
        "delete from game.candidates where election_id in (select election_id from game.elections where city_id = $1)",
        "delete from game.elections where city_id = $1",
        "delete from game.council_members where city_id = $1",
        "delete from game.holdings where city_id = $1",
        "delete from game.city_state where city_id = $1",
        "delete from game.active_cities where city_id = $1",
    ] {
        let _ = sqlx::query(sql).bind(city).execute(pool).await;
    }
    for id in ids {
        let _ = sqlx::query("delete from game.notifications where account_id = $1")
            .bind(id)
            .execute(pool)
            .await;
        let _ = sqlx::query("delete from game.accounts where account_id = $1")
            .bind(id)
            .execute(pool)
            .await;
    }
}

/// The three acceptance steps against a live Postgres, rolled back at the end.
///
/// Needs `DATABASE_URL` (the `terra_app` role) with the migrations applied.
/// `cargo test -p terra-tick -- --ignored`.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
#[allow(clippy::too_many_lines)]
async fn drive_election_proposal_and_runner_up() {
    const CITY: i64 = 990_037;
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .expect("postgres");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
    let raw = terra_core::config::Bundle::load_dir(&dir).expect("config");
    let bundle = std::sync::Arc::new(CompiledBundle::compile(&raw).expect("compile"));
    let at = |y, m, d, h| {
        Utc.with_ymd_and_hms(y, m, d, h, 0, 0)
            .single()
            .expect("hour")
    };

    let ids: Vec<Uuid> = (1..=5_u128)
        .map(|n| Uuid::from_u128(0x7000_0000 + n))
        .collect();
    cleanup(&pool, CITY, &ids).await;
    sqlx::query(
        "insert into game.city_state
            (city_id, members, property_tax_rate, sales_tax_rate, inactivity_n, npc_council)
         values ($1, 0, 0.006, 0.08, 5, true)",
    )
    .bind(CITY)
    .execute(&pool)
    .await
    .expect("city state");
    for (n, id) in ids.iter().enumerate() {
        sqlx::query(
            "insert into game.accounts (account_id, email, display_name) values ($1, $2, $3)",
        )
        .bind(id)
        .bind(format!("civic-{n}@civic.test"))
        .bind(format!("Civic {n}"))
        .execute(&pool)
        .await
        .expect("account");
        sqlx::query(
            "insert into game.holdings
                (plot_id, owner, status, city_id, geom_frozen, acquired_at, acquired_price)
             values ($1, $2, 'owned', $3,
                     ST_Multi(ST_MakeEnvelope(19.0, 47.5, 19.001, 47.501, 4326)), now(), 1000)",
        )
        .bind(format!("w99900{n}"))
        .bind(id)
        .bind(CITY)
        .execute(&pool)
        .await
        .expect("holding");
    }

    // Notice opens at local midnight on the HU notice day (CEST, UTC+2).
    let (_, notices) = run_live(&pool, &bundle, CITY, at(2026, 9, 6, 22)).await;
    assert!(notices >= 1, "election_notice goes to members");
    let phase: String = sqlx::query_scalar("select phase from game.elections where city_id = $1")
        .bind(CITY)
        .fetch_one(&pool)
        .await
        .expect("election row");
    assert_eq!(phase, "notice");
    let members: i32 = sqlx::query_scalar("select members from game.city_state where city_id = $1")
        .bind(CITY)
        .fetch_one(&pool)
        .await
        .expect("members");
    assert_eq!(members, 5);

    let (_, _) = run_live(&pool, &bundle, CITY, at(2026, 9, 20, 22)).await;
    let election: Uuid =
        sqlx::query_scalar("select election_id from game.elections where city_id = $1")
            .bind(CITY)
            .fetch_one(&pool)
            .await
            .expect("election id");
    let phase: String =
        sqlx::query_scalar("select phase from game.elections where election_id = $1")
            .bind(election)
            .fetch_one(&pool)
            .await
            .expect("phase");
    assert_eq!(phase, "candidacy");

    for id in &ids[..4] {
        sqlx::query("insert into game.candidates (election_id, account_id) values ($1, $2)")
            .bind(election)
            .bind(id)
            .execute(&pool)
            .await
            .expect("candidate");
    }
    // Account 0 gets two ballots, account 1 and 2 one each, account 3 none.
    for (voter, candidate) in [(0, 0), (4, 0), (1, 1), (2, 2)] {
        sqlx::query("insert into game.ballots (election_id, voter, candidate) values ($1, $2, $3)")
            .bind(election)
            .bind(ids[voter])
            .bind(ids[candidate])
            .execute(&pool)
            .await
            .expect("ballot");
    }

    let (_, _) = run_live(&pool, &bundle, CITY, at(2026, 9, 27, 22)).await;
    let phase: String =
        sqlx::query_scalar("select phase from game.elections where election_id = $1")
            .bind(election)
            .fetch_one(&pool)
            .await
            .expect("phase");
    assert_eq!(phase, "voting");

    let (events, _) = run_live(&pool, &bundle, CITY, at(2026, 9, 30, 22)).await;
    assert!(events.iter().any(|event| event.kind == "election_result"));
    let council: Vec<Uuid> = sqlx::query_scalar(
        "select account_id from game.council_members where city_id = $1 order by account_id",
    )
    .bind(CITY)
    .fetch_all(&pool)
    .await
    .expect("council");
    assert_eq!(council, vec![ids[0], ids[1], ids[2]]);
    let npc: bool =
        sqlx::query_scalar("select npc_council from game.city_state where city_id = $1")
            .bind(CITY)
            .fetch_one(&pool)
            .await
            .expect("npc");
    assert!(!npc);

    // A passing proposal changes the property tax lever.
    let proposal = Uuid::from_u128(0x7100_0001);
    sqlx::query(
        "insert into game.proposals (proposal_id, city_id, proposer, lever, value, opens_at, closes_at)
         values ($1, $2, $3, 'property_tax_rate', '0.01'::jsonb, $4, $5)",
    )
    .bind(proposal)
    .bind(CITY)
    .bind(ids[0])
    .bind(at(2026, 10, 2, 0))
    .bind(at(2026, 10, 5, 10))
    .execute(&pool)
    .await
    .expect("proposal");
    for id in &ids[..3] {
        sqlx::query("insert into game.votes (proposal_id, account_id, yes) values ($1, $2, true)")
            .bind(proposal)
            .bind(id)
            .execute(&pool)
            .await
            .expect("vote");
    }
    let (events, notices) = run_live(&pool, &bundle, CITY, at(2026, 10, 5, 10)).await;
    assert!(events.iter().any(|event| event.kind == "proposal_result"));
    assert!(notices >= 1);
    let status: String =
        sqlx::query_scalar("select status from game.proposals where proposal_id = $1")
            .bind(proposal)
            .fetch_one(&pool)
            .await
            .expect("status");
    assert_eq!(status, "passed");
    let rate: f64 =
        sqlx::query_scalar("select property_tax_rate from game.city_state where city_id = $1")
            .bind(CITY)
            .fetch_one(&pool)
            .await
            .expect("rate");
    assert!((rate - 0.01).abs() < 1e-12);

    // A councillor who misses votes is removed and the runner-up is seated.
    sqlx::query("update game.city_state set inactivity_n = 2 where city_id = $1")
        .bind(CITY)
        .execute(&pool)
        .await
        .expect("inactivity");
    sqlx::query(
        "update game.council_members set missed_votes = 1 where city_id = $1 and account_id = $2",
    )
    .bind(CITY)
    .bind(ids[0])
    .execute(&pool)
    .await
    .expect("missed");
    let sales = Uuid::from_u128(0x7100_0002);
    sqlx::query(
        "insert into game.proposals (proposal_id, city_id, proposer, lever, value, opens_at, closes_at)
         values ($1, $2, $3, 'sales_tax_rate', '0.1'::jsonb, $4, $5)",
    )
    .bind(sales)
    .bind(CITY)
    .bind(ids[1])
    .bind(at(2026, 10, 6, 0))
    .bind(at(2026, 10, 8, 10))
    .execute(&pool)
    .await
    .expect("sales proposal");
    sqlx::query("insert into game.votes (proposal_id, account_id, yes) values ($1, $2, true)")
        .bind(sales)
        .bind(ids[1])
        .execute(&pool)
        .await
        .expect("vote");
    let (_, _) = run_live(&pool, &bundle, CITY, at(2026, 10, 8, 10)).await;
    let council: Vec<Uuid> = sqlx::query_scalar(
        "select account_id from game.council_members where city_id = $1 order by account_id",
    )
    .bind(CITY)
    .fetch_all(&pool)
    .await
    .expect("council");
    assert!(!council.contains(&ids[0]), "inactive councillor removed");
    assert!(council.contains(&ids[3]), "runner-up seated");
    assert_eq!(council.len(), 3);

    cleanup(&pool, CITY, &ids).await;
}

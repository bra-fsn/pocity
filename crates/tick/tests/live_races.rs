//! City-hours against Postgres while "the api" changes the same rows.
//!
//! Needs `DATABASE_URL` on a scratch database with the migrations and the
//! registry fixture (cities 1000001 and 1244004):
//! `cargo test -p terra-tick --test live_races -- --ignored --test-threads=1`.
//! Every test uses fresh ids, so a rerun does not collide with old rows.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use std::sync::Arc;

use chrono::{DateTime, TimeZone, Utc};
use sqlx::PgPool;
use terra_core::cel::CompiledBundle;
use terra_core::config::Bundle;
use terra_core::domain::{AccountId, Coins, GameHour, LedgerAccount, LedgerKind, PlotId};
use terra_core::reality::RealitySnapshot;
use terra_tick::store::{self, Db};
use terra_tick::{JobEnv, WeatherSample, probe_city_hour, run_city_hour};
use uuid::Uuid;

const TESTVILLE: i64 = 1_000_001;
const BUDAPEST: i64 = 1_244_004;

struct Rig {
    db: Arc<Db>,
    pool: PgPool,
    env: JobEnv,
}

async fn rig() -> Rig {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let db = Arc::new(Db::connect(&url, 6).await.expect("connect"));
    let pool = db.pool().clone();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
    let raw = Bundle::load_dir(&dir).expect("config");
    let config = Arc::new(CompiledBundle::compile(&raw).expect("compile"));
    let env = JobEnv {
        db: Arc::clone(&db),
        config,
        city_levers: None,
        reality: Arc::new(RealitySnapshot::sample()),
        weather: WeatherSample::clear(),
        nats: None,
        s3: None,
        pois: Vec::new(),
    };
    Rig { db, pool, env }
}

fn fresh_plot() -> String {
    // `w` plus digits, like an OSM way id.
    let n = Uuid::now_v7().as_u128() & 0x3fff_ffff_ffff_ffff;
    format!("w{n}")
}

async fn account(pool: &PgPool) -> AccountId {
    let id = Uuid::now_v7();
    sqlx::query("insert into game.accounts (account_id, email, display_name) values ($1, $2, $3)")
        .bind(id)
        .bind(format!("{id}@race.test"))
        .bind("Race")
        .execute(pool)
        .await
        .expect("account");
    AccountId::from_uuid(id)
}

async fn holding(pool: &PgPool, plot: &str, owner: AccountId, city: i64, status: &str) {
    sqlx::query(
        "insert into game.holdings
            (plot_id, owner, status, city_id, geom_frozen, acquired_at, acquired_price, damage)
         values ($1, $2, $3, $4,
                 ST_Multi(ST_MakeEnvelope(19.04, 47.5, 19.041, 47.501, 4326)), now(), 100000, 0.2)",
    )
    .bind(plot)
    .bind(owner.as_uuid())
    .bind(status)
    .bind(city)
    .execute(pool)
    .await
    .expect("holding");
}

async fn avatar(pool: &PgPool, who: AccountId, city: i64, home: Option<&str>, housing: &str) {
    sqlx::query(
        "insert into game.avatars
            (account_id, city_id, lon, lat, home_plot_id, housing, profession, needs, daily_budget)
         values ($1, $2, 19.0405, 47.5005, $3, $4, 'clerk',
                 '{\"food\":50.0,\"rest\":80.0,\"fun\":60.0}'::jsonb, 5000)",
    )
    .bind(who.as_uuid())
    .bind(city)
    .bind(home)
    .bind(housing)
    .execute(pool)
    .await
    .expect("avatar");
}

/// Mints `centi` into `to` through the ledger.
async fn fund(pool: &PgPool, to: LedgerAccount, centi: i64, kind: LedgerKind) {
    let mut tx = terra_db::Tx::from_transaction(pool.begin().await.expect("tx"));
    terra_db::ledger::post(
        &mut tx,
        kind,
        Some(Uuid::now_v7()),
        None,
        None,
        None,
        &serde_json::json!({}),
        &[
            (LedgerAccount::Mint, Coins::from_centi(-centi)),
            (to, Coins::from_centi(centi)),
        ],
    )
    .await
    .expect("fund");
    tx.commit().await.expect("commit");
}

async fn balance(pool: &PgPool, account: &str) -> i64 {
    sqlx::query_scalar("select coalesce((select balance from game.balances where account = $1), 0)")
        .bind(account)
        .fetch_one(pool)
        .await
        .expect("balance")
}

/// A trip the api booked: a valid `TravelState`.
fn booked_trip() -> serde_json::Value {
    serde_json::json!({
        "from": [19.04, 47.5],
        "to": [16.37, 48.21],
        "to_city": 1_244_004,
        "mode": "train",
        "depart": "2027-03-09T10:30:00Z",
        "arrive": "2027-03-09T14:30:00Z",
    })
}

/// A game hour nobody has run yet: a random day in 2027-2060 and a local
/// hour between 01 and 23 (not a daily-work hour in the UTC test city).
fn fresh_hour() -> GameHour {
    let r = Uuid::now_v7().as_u128();
    let day = i64::try_from(r % 12_000).unwrap();
    let hour = i64::try_from(1 + (r >> 20) % 23).unwrap();
    GameHour::containing(
        Utc.with_ymd_and_hms(2027, 3, 1, 0, 0, 0)
            .single()
            .expect("base")
            + chrono::TimeDelta::days(day)
            + chrono::TimeDelta::hours(hour),
    )
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn api_changes_made_after_the_tick_loaded_survive_its_writes() {
    let rig = rig().await;
    let pool = &rig.pool;
    let owner = account(pool).await;
    let buyer = account(pool).await;
    let sold = fresh_plot();
    let damaged = fresh_plot();
    let home = fresh_plot();
    let other_home = fresh_plot();
    holding(pool, &sold, owner, TESTVILLE, "owned").await;
    holding(pool, &damaged, owner, TESTVILLE, "owned").await;
    holding(pool, &home, owner, TESTVILLE, "owned").await;
    holding(pool, &other_home, owner, TESTVILLE, "owned").await;
    let traveller = account(pool).await;
    let renter = account(pool).await;
    avatar(pool, traveller, TESTVILLE, None, "homeless").await;
    avatar(pool, renter, TESTVILLE, Some(&home), "renter").await;

    // The tick loads its copy.
    let mut tx = rig.db.begin().await.expect("begin");
    let city = terra_core::domain::CityId::new(TESTVILLE);
    let holdings = terra_db::tick_world::holdings(&mut tx, city)
        .await
        .expect("holdings");
    let loaded = |plot: &str| {
        holdings
            .iter()
            .find(|row| row.plot_id == plot)
            .expect("row")
            .clone()
    };
    let avatars = store::load_avatars(&mut tx, TESTVILLE)
        .await
        .expect("avatars");
    let loaded_avatar = |who: AccountId| {
        avatars
            .iter()
            .find(|row| row.account_id == who)
            .expect("avatar")
            .clone()
    };

    // Meanwhile the api sells a plot, repairs another, books a paid trip, feeds
    // one avatar and moves another into a bought home.
    sqlx::query("update game.holdings set owner = $2 where plot_id = $1")
        .bind(&sold)
        .bind(buyer.as_uuid())
        .execute(pool)
        .await
        .expect("sale");
    sqlx::query("update game.holdings set damage = 0 where plot_id = $1")
        .bind(&damaged)
        .execute(pool)
        .await
        .expect("repair");
    sqlx::query(
        "update game.avatars set travel = $2::jsonb,
                needs = '{\"food\":90.0,\"rest\":80.0,\"fun\":60.0}'::jsonb
         where account_id = $1",
    )
    .bind(traveller.as_uuid())
    .bind(booked_trip().to_string())
    .execute(pool)
    .await
    .expect("trip");
    sqlx::query(
        "update game.avatars set housing = 'owner', home_plot_id = $2 where account_id = $1",
    )
    .bind(renter.as_uuid())
    .bind(&other_home)
    .execute(pool)
    .await
    .expect("move");

    // The tick writes what its stages decided from the old copy.
    let before = loaded(&sold);
    let change = terra_db::tick_world::HoldingChange {
        plot_id: sold.clone(),
        owner_before: before.owner,
        status_before: before.status.clone(),
        condition_delta: 0.0,
        damage_delta: 0.0,
        tax_arrears_delta: 700,
        status: Some("bankrupt".to_owned()),
        insured: None,
        arrears_since: Some(Some(Utc::now())),
        bankrupt_since: None,
        fire_sale_price: None,
        verify: false,
    };
    assert!(
        !terra_db::tick_world::write_holding_change(&mut tx, &change)
            .await
            .expect("write"),
        "the sold plot is skipped"
    );
    let before = loaded(&damaged);
    let change = terra_db::tick_world::HoldingChange {
        plot_id: damaged.clone(),
        owner_before: before.owner,
        status_before: before.status.clone(),
        condition_delta: 0.0,
        damage_delta: 0.1,
        tax_arrears_delta: 0,
        status: None,
        insured: None,
        arrears_since: None,
        bankrupt_since: None,
        fire_sale_price: None,
        verify: false,
    };
    assert!(
        terra_db::tick_world::write_holding_change(&mut tx, &change)
            .await
            .expect("write")
    );

    let mut moved = loaded_avatar(traveller);
    moved.lon += 0.001;
    moved.needs.food -= 1.0;
    store::write_avatar(&mut tx, &moved)
        .await
        .expect("avatar write");
    let mut evicted = loaded_avatar(renter);
    evicted.housing = terra_core::domain::Housing::Homeless;
    evicted.home_plot_id = None;
    store::write_avatar(&mut tx, &evicted)
        .await
        .expect("avatar write");
    tx.commit().await.expect("commit");

    let row: (Option<Uuid>, String, i64) =
        sqlx::query_as("select owner, status, tax_arrears from game.holdings where plot_id = $1")
            .bind(&sold)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(
        row,
        (Some(buyer.as_uuid()), "owned".to_owned(), 0),
        "ownership change kept"
    );
    let damage: f32 = sqlx::query_scalar("select damage from game.holdings where plot_id = $1")
        .bind(&damaged)
        .fetch_one(pool)
        .await
        .unwrap();
    assert!(
        (damage - 0.1).abs() < 1e-6,
        "repair kept, decay applied on top: {damage}"
    );
    let (travel, food, lon): (Option<serde_json::Value>, f64, f64) = sqlx::query_as(
        "select travel, (needs->>'food')::float8, lon from game.avatars where account_id = $1",
    )
    .bind(traveller.as_uuid())
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(travel, Some(booked_trip()), "paid trip kept");
    assert!(
        (food - 89.0).abs() < 1e-4,
        "needs move by the tick's delta: {food}"
    );
    assert!(
        (lon - 19.0405).abs() < 1e-9,
        "position write skipped while a trip is booked"
    );
    let (housing, home_plot): (String, Option<String>) =
        sqlx::query_as("select housing, home_plot_id from game.avatars where account_id = $1")
            .bind(renter.as_uuid())
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(
        (housing.as_str(), home_plot.as_deref()),
        ("owner", Some(other_home.as_str()))
    );
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn an_underfunded_bid_is_voided_and_the_hour_completes() {
    let rig = rig().await;
    let pool = &rig.pool;
    let former = account(pool).await;
    let rich = account(pool).await;
    let broke = account(pool).await;
    let plot = fresh_plot();
    holding(pool, &plot, former, TESTVILLE, "bankrupt").await;
    sqlx::query("update game.holdings set fire_sale_price = 1000, bankrupt_since = now() where plot_id = $1")
        .bind(&plot)
        .execute(pool)
        .await
        .unwrap();
    let hour = fresh_hour();
    let auction = Uuid::now_v7();
    sqlx::query(
        "insert into game.auctions (auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at, status)
         values ($1, $2, $3, 'fire_sale', 1000, $4, $5, 'open')",
    )
    .bind(auction)
    .bind(&plot)
    .bind(TESTVILLE)
    .bind(hour.start() - chrono::TimeDelta::days(3))
    .bind(hour.start())
    .execute(pool)
    .await
    .unwrap();
    // `broke` bid more but its escrow was pulled away; `rich` bid less and is covered.
    fund(
        pool,
        LedgerAccount::Escrow(rich),
        1_500,
        LedgerKind::BidEscrow,
    )
    .await;
    for (who, amount) in [(broke, 2_000_i64), (rich, 1_500)] {
        sqlx::query("insert into game.bids (auction_id, bidder, amount) values ($1, $2, $3)")
            .bind(auction)
            .bind(who.as_uuid())
            .bind(amount)
            .execute(pool)
            .await
            .unwrap();
    }
    // A second auction whose plot no longer exists: its bids are refunded.
    let ghost_plot = fresh_plot();
    let ghost = Uuid::now_v7();
    let ghost_bidder = account(pool).await;
    sqlx::query(
        "insert into game.auctions (auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at, status)
         values ($1, $2, $3, 'fire_sale', 1000, $4, $5, 'open')",
    )
    .bind(ghost)
    .bind(&ghost_plot)
    .bind(TESTVILLE)
    .bind(hour.start() - chrono::TimeDelta::days(3))
    .bind(hour.start())
    .execute(pool)
    .await
    .unwrap();
    fund(
        pool,
        LedgerAccount::Escrow(ghost_bidder),
        700,
        LedgerKind::BidEscrow,
    )
    .await;
    sqlx::query("insert into game.bids (auction_id, bidder, amount) values ($1, $2, 700)")
        .bind(ghost)
        .bind(ghost_bidder.as_uuid())
        .execute(pool)
        .await
        .unwrap();

    // Determinism: two probes of the same city-hour write the same things.
    let first = probe_city_hour(&rig.env, TESTVILLE, hour)
        .await
        .expect("probe");
    let second = probe_city_hour(&rig.env, TESTVILLE, hour)
        .await
        .expect("probe again");
    assert_eq!(
        first, second,
        "a city-hour is a pure function of the database"
    );

    run_city_hour(&rig.env, TESTVILLE, hour)
        .await
        .expect("the hour completes");

    let (owner, status): (Option<Uuid>, String) =
        sqlx::query_as("select owner, status from game.holdings where plot_id = $1")
            .bind(&plot)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(owner, Some(rich.as_uuid()), "the covered bid wins");
    assert_eq!(status, "owned");
    let voided: i64 =
        sqlx::query_scalar("select count(*) from game.bids where auction_id = $1 and bidder = $2")
            .bind(auction)
            .bind(broke.as_uuid())
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(voided, 0, "the under-funded bid is gone");
    let settled: String =
        sqlx::query_scalar("select status from game.auctions where auction_id = $1")
            .bind(auction)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(settled, "settled");
    assert_eq!(
        balance(pool, &format!("escrow:{rich}")).await,
        0,
        "winner's escrow paid out"
    );
    let ghost_status: String =
        sqlx::query_scalar("select status from game.auctions where auction_id = $1")
            .bind(ghost)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(ghost_status, "cancelled");
    assert_eq!(balance(pool, &format!("escrow:{ghost_bidder}")).await, 0);
    assert_eq!(
        balance(pool, &format!("player:{ghost_bidder}")).await,
        700,
        "bid refunded"
    );
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn deposit_interest_is_paid_once_per_account_and_hour() {
    let rig = rig().await;
    let pool = &rig.pool;
    let saver = account(pool).await;
    // The avatar lives in Testville and owns a plot in Budapest.
    avatar(pool, saver, TESTVILLE, None, "homeless").await;
    let plot = fresh_plot();
    holding(pool, &plot, saver, BUDAPEST, "owned").await;
    sqlx::query("insert into game.deposits (account_id, amount, apr) values ($1, 0, 0.05)")
        .bind(saver.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    fund(
        pool,
        LedgerAccount::Deposit(saver),
        1_000_000,
        LedgerKind::Deposit,
    )
    .await;

    let hour = fresh_hour();
    run_city_hour(&rig.env, BUDAPEST, hour)
        .await
        .expect("budapest");
    run_city_hour(&rig.env, TESTVILLE, hour)
        .await
        .expect("testville");
    let account_key = format!("deposit:{saver}");
    let paid: i64 = sqlx::query_scalar(
        "select count(*) from game.ledger_tx t
          where t.kind = 'deposit_interest' and t.tick_hour = $1
            and exists (select 1 from game.ledger_entries e where e.tx_id = t.tx_id and e.account = $2)",
    )
    .bind(hour.start())
    .bind(&account_key)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(paid, 1, "one interest payment, not one per city");
    let amount: i64 = sqlx::query_scalar("select amount from game.deposits where account_id = $1")
        .bind(saver.as_uuid())
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(
        amount,
        balance(pool, &account_key).await,
        "the mirror follows the ledger"
    );
    assert!(amount > 1_000_000);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn claim_heartbeat_keeps_a_running_hour_from_being_taken_over() {
    let rig = rig().await;
    let hour = fresh_hour().start();
    let city = 900_000_000 + i64::try_from(Uuid::now_v7().as_u128() % 90_000_000).unwrap();
    let first = match store::claim_run(&rig.db, city, hour).await.unwrap() {
        store::Claim::Own(token) => token,
        other => panic!("expected to own the hour, got {other:?}"),
    };
    sqlx::query("update game.tick_runs set started_at = now() - interval '11 minutes' where city_id = $1 and hour = $2")
        .bind(city)
        .bind(hour)
        .execute(&rig.pool)
        .await
        .unwrap();
    assert!(store::heartbeat(&rig.db, city, hour, first).await.unwrap());
    assert_eq!(
        store::claim_run(&rig.db, city, hour).await.unwrap(),
        store::Claim::Busy,
        "a refreshed claim is not stale"
    );
    sqlx::query("update game.tick_runs set started_at = now() - interval '11 minutes' where city_id = $1 and hour = $2")
        .bind(city)
        .bind(hour)
        .execute(&rig.pool)
        .await
        .unwrap();
    let second = match store::claim_run(&rig.db, city, hour).await.unwrap() {
        store::Claim::Own(token) => token,
        other => panic!("a claim without a heartbeat is taken over, got {other:?}"),
    };
    assert_ne!(first, second, "the takeover has a token of its own");
    assert!(
        !store::heartbeat(&rig.db, city, hour, first).await.unwrap(),
        "the old owner learns it lost the claim"
    );
    // The old owner cannot finish the hour any more; the new one can.
    let mut tx = rig.db.begin().await.unwrap();
    assert!(store::mark_done(&mut tx, city, hour, first).await.is_err());
    tx.rollback().await.unwrap();
    let mut tx = rig.db.begin().await.unwrap();
    store::mark_done(&mut tx, city, hour, second).await.unwrap();
    tx.commit().await.unwrap();
    let _ = (PlotId::new("w1"), DateTime::<Utc>::MIN_UTC);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn a_batched_group_that_overdraws_fails_and_nothing_is_trimmed() {
    let rig = rig().await;
    let pool = &rig.pool;
    let tenant = account(pool).await;
    let landlord = account(pool).await;
    fund(
        pool,
        LedgerAccount::Player(tenant),
        100,
        LedgerKind::StarterGrant,
    )
    .await;
    let hour = fresh_hour();
    let mut batch = terra_tick::LedgerBatch::new();
    batch.add(
        LedgerKind::Rent,
        "",
        LedgerAccount::Player(tenant),
        Coins::from_centi(-500),
    );
    batch.add(
        LedgerKind::Rent,
        "",
        LedgerAccount::Player(landlord),
        Coins::from_centi(500),
    );
    let mut tx = rig.db.begin().await.expect("begin");
    let err = batch
        .post(&mut tx, "rent", TESTVILLE, hour.start())
        .await
        .expect_err("an overdraft is an error, not a smaller charge");
    assert!(format!("{err:#}").contains("insufficient"), "{err:#}");
    tx.rollback().await.expect("rollback");
    assert_eq!(balance(pool, &format!("player:{tenant}")).await, 100);
    assert_eq!(balance(pool, &format!("player:{landlord}")).await, 0);
}

// ---------------------------------------------------------------------------
// Per-item charges (28c items 2, 3, 4, 7)
// ---------------------------------------------------------------------------

/// `n` consecutive local days at local hour 0 of the UTC test city: the hours
/// that run the daily work (rent, tax, mortgages, bankruptcy).
fn daily_hours(n: i64) -> Vec<GameHour> {
    let r = Uuid::now_v7().as_u128();
    let day = i64::try_from(r % 10_000).unwrap();
    (0..n)
        .map(|offset| {
            GameHour::containing(
                Utc.with_ymd_and_hms(2027, 3, 1, 0, 0, 0)
                    .single()
                    .expect("base")
                    + chrono::TimeDelta::days(day + offset),
            )
        })
        .collect()
}

/// A plot owned by `owner` in the test city, worth `value` centi-coins.
async fn plot_worth(pool: &PgPool, owner: AccountId, value: i64) -> String {
    let plot = fresh_plot();
    holding(pool, &plot, owner, TESTVILLE, "owned").await;
    sqlx::query("update game.holdings set acquired_price = $2, damage = 0 where plot_id = $1")
        .bind(&plot)
        .bind(value)
        .execute(pool)
        .await
        .unwrap();
    plot
}

async fn occupied_rental(
    pool: &PgPool,
    plot: &str,
    landlord: AccountId,
    tenant: AccountId,
    rent: i64,
) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into game.rentals
            (rental_id, plot_id, city_id, landlord, tenant, rent_per_day, area_m2, status, started_at)
         values ($1, $2, $3, $4, $5, $6, 40, 'occupied', now())",
    )
    .bind(id)
    .bind(plot)
    .bind(TESTVILLE)
    .bind(landlord.as_uuid())
    .bind(tenant.as_uuid())
    .bind(rent)
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn rental_row(pool: &PgPool, id: Uuid) -> (String, i16, Option<Uuid>) {
    sqlx::query_as("select status, failed_days, tenant from game.rentals where rental_id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// How many ledger transactions of `kind` touch `account`.
async fn tx_count(pool: &PgPool, account: &str, kind: &str) -> i64 {
    sqlx::query_scalar(
        "select count(*) from game.ledger_entries e join game.ledger_tx t using (tx_id)
         where e.account = $1 and t.kind = $2",
    )
    .bind(account)
    .bind(kind)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Moves coins between two accounts the way the api does, committed.
async fn move_coins(pool: &PgPool, from: LedgerAccount, to: LedgerAccount, centi: i64) {
    let mut tx = terra_db::Tx::from_transaction(pool.begin().await.expect("tx"));
    terra_db::ledger::post(
        &mut tx,
        LedgerKind::Deposit,
        Some(Uuid::now_v7()),
        None,
        None,
        None,
        &serde_json::json!({}),
        &[
            (from, Coins::from_centi(-centi)),
            (to, Coins::from_centi(centi)),
        ],
    )
    .await
    .expect("move");
    tx.commit().await.expect("commit");
}

fn race(stage: &'static str, hook: impl std::future::Future<Output = ()> + Send + 'static) {
    terra_tick::race::install_once(stage, move || Box::pin(hook));
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn unpaid_rent_counts_failed_days_and_evicts_on_schedule() {
    let rig = rig().await;
    let pool = &rig.pool;
    let landlord = account(pool).await;
    let tenant = account(pool).await;
    let plot = plot_worth(pool, landlord, 1_000).await;
    avatar(pool, tenant, TESTVILLE, Some(&plot), "renter").await;
    let rental = occupied_rental(pool, &plot, landlord, tenant, 5_000).await;
    fund(
        pool,
        LedgerAccount::Player(tenant),
        1_000,
        LedgerKind::StarterGrant,
    )
    .await;
    let days = daily_hours(3);
    for (n, hour) in days.iter().enumerate() {
        run_city_hour(&rig.env, TESTVILLE, *hour)
            .await
            .expect("the hour completes");
        let (status, failed, tenant_now) = rental_row(pool, rental).await;
        if n < 2 {
            assert_eq!(status, "occupied");
            assert_eq!(i64::from(failed), i64::try_from(n).unwrap() + 1);
            assert_eq!(tenant_now, Some(tenant.as_uuid()));
        } else {
            assert_eq!(status, "ended", "evicted after the third failed day");
            assert_eq!(tenant_now, None);
        }
    }
    assert_eq!(
        tx_count(pool, &format!("player:{landlord}"), "rent").await,
        0,
        "no rent moved"
    );
    let housing: String =
        sqlx::query_scalar("select housing from game.avatars where account_id = $1")
            .bind(tenant.as_uuid())
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(housing, "homeless");
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn a_wallet_moved_to_deposit_mid_stage_forgives_nothing() {
    let rig = rig().await;
    let pool = &rig.pool;
    let landlord = account(pool).await;
    let tenant = account(pool).await;
    let plot = plot_worth(pool, landlord, 1_000).await;
    let rental = occupied_rental(pool, &plot, landlord, tenant, 5_000).await;
    fund(
        pool,
        LedgerAccount::Player(tenant),
        5_000,
        LedgerKind::StarterGrant,
    )
    .await;
    // The wallet covers the rent when the stage reads it. Before the stage
    // posts, the tenant moves most of it into the bank.
    let shuffle_pool = pool.clone();
    race("rent", async move {
        move_coins(
            &shuffle_pool,
            LedgerAccount::Player(tenant),
            LedgerAccount::Deposit(tenant),
            4_000,
        )
        .await;
    });
    let hour = daily_hours(1)[0];
    run_city_hour(&rig.env, TESTVILLE, hour)
        .await
        .expect("one payer does not fail the hour");
    terra_tick::race::clear();
    let (status, failed, _) = rental_row(pool, rental).await;
    assert_eq!(status, "occupied");
    assert_eq!(failed, 1, "the day is missed, not forgiven");
    assert_eq!(tx_count(pool, &format!("player:{tenant}"), "rent").await, 0);
    assert_eq!(balance(pool, &format!("player:{tenant}")).await, 1_000);
    assert_eq!(balance(pool, &format!("player:{landlord}")).await, 0);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn a_partial_mortgage_payment_misses_the_day_and_underpaid_tax_goes_to_arrears() {
    let rig = rig().await;
    let pool = &rig.pool;
    let debtor = account(pool).await;
    let owner = account(pool).await;
    // The mortgaged plot is so cheap its tax rounds to nothing.
    let cheap = plot_worth(pool, debtor, 1_000).await;
    let mortgage = Uuid::now_v7();
    sqlx::query(
        "insert into game.mortgages
            (mortgage_id, account_id, plot_id, principal, balance, apr, payment_per_day)
         values ($1, $2, $3, 50000, 50000, 0, 1000)",
    )
    .bind(mortgage)
    .bind(debtor.as_uuid())
    .bind(&cheap)
    .execute(pool)
    .await
    .unwrap();
    fund(
        pool,
        LedgerAccount::Player(debtor),
        600,
        LedgerKind::StarterGrant,
    )
    .await;
    // 36 500 000 centi at 0.6 % a year is 600 a day; the wallet holds 400.
    let dear = plot_worth(pool, owner, 36_500_000).await;
    fund(
        pool,
        LedgerAccount::Player(owner),
        400,
        LedgerKind::StarterGrant,
    )
    .await;
    let hour = daily_hours(1)[0];
    run_city_hour(&rig.env, TESTVILLE, hour)
        .await
        .expect("the hour completes");
    let (balance_left, missed, status): (i64, i16, String) = sqlx::query_as(
        "select balance, missed_days, status from game.mortgages where mortgage_id = $1",
    )
    .bind(mortgage)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(
        (balance_left, missed, status.as_str()),
        (50_000, 1, "active")
    );
    assert_eq!(
        balance(pool, &format!("player:{debtor}")).await,
        600,
        "a part of the instalment is not taken"
    );
    let (arrears, since): (i64, Option<chrono::DateTime<Utc>>) =
        sqlx::query_as("select tax_arrears, arrears_since from game.holdings where plot_id = $1")
            .bind(&dear)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(arrears, 200, "what the wallet could not pay is owed");
    assert!(since.is_some(), "the grace clock runs");
    assert_eq!(balance(pool, &format!("player:{owner}")).await, 0);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn rent_is_not_charged_when_the_tenant_left_after_the_stage_loaded() {
    let rig = rig().await;
    let pool = &rig.pool;
    let landlord = account(pool).await;
    let tenant = account(pool).await;
    let plot = plot_worth(pool, landlord, 1_000).await;
    let rental = occupied_rental(pool, &plot, landlord, tenant, 5_000).await;
    fund(
        pool,
        LedgerAccount::Player(tenant),
        9_000,
        LedgerKind::StarterGrant,
    )
    .await;
    let api = pool.clone();
    race("rent", async move {
        sqlx::query("update game.rentals set status = 'ended', tenant = null where rental_id = $1")
            .bind(rental)
            .execute(&api)
            .await
            .unwrap();
    });
    run_city_hour(&rig.env, TESTVILLE, daily_hours(1)[0])
        .await
        .expect("hour");
    terra_tick::race::clear();
    assert_eq!(tx_count(pool, &format!("player:{tenant}"), "rent").await, 0);
    assert_eq!(balance(pool, &format!("player:{tenant}")).await, 9_000);
    assert_eq!(
        rental_row(pool, rental).await.0,
        "ended",
        "the api's change stands"
    );
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn a_mortgage_repaid_mid_hour_is_not_charged() {
    let rig = rig().await;
    let pool = &rig.pool;
    let debtor = account(pool).await;
    let cheap = plot_worth(pool, debtor, 1_000).await;
    let mortgage = Uuid::now_v7();
    sqlx::query(
        "insert into game.mortgages
            (mortgage_id, account_id, plot_id, principal, balance, apr, payment_per_day)
         values ($1, $2, $3, 50000, 50000, 0, 1000)",
    )
    .bind(mortgage)
    .bind(debtor.as_uuid())
    .bind(&cheap)
    .execute(pool)
    .await
    .unwrap();
    fund(
        pool,
        LedgerAccount::Player(debtor),
        5_000,
        LedgerKind::StarterGrant,
    )
    .await;
    let api = pool.clone();
    race("bank", async move {
        sqlx::query("update game.mortgages set status = 'repaid' where mortgage_id = $1")
            .bind(mortgage)
            .execute(&api)
            .await
            .unwrap();
    });
    run_city_hour(&rig.env, TESTVILLE, daily_hours(1)[0])
        .await
        .expect("hour");
    terra_tick::race::clear();
    assert_eq!(
        tx_count(pool, &format!("player:{debtor}"), "mortgage_payment").await,
        0
    );
    assert_eq!(balance(pool, &format!("player:{debtor}")).await, 5_000);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn property_tax_is_not_charged_to_a_seller_after_the_plot_was_sold() {
    let rig = rig().await;
    let pool = &rig.pool;
    let seller = account(pool).await;
    let buyer = account(pool).await;
    let sold = plot_worth(pool, seller, 36_500_000).await;
    fund(
        pool,
        LedgerAccount::Player(seller),
        9_000,
        LedgerKind::StarterGrant,
    )
    .await;
    let api = pool.clone();
    let plot = sold.clone();
    race("tax", async move {
        sqlx::query("update game.holdings set owner = $2 where plot_id = $1")
            .bind(&plot)
            .bind(buyer.as_uuid())
            .execute(&api)
            .await
            .unwrap();
    });
    run_city_hour(&rig.env, TESTVILLE, daily_hours(1)[0])
        .await
        .expect("hour");
    terra_tick::race::clear();
    assert_eq!(
        tx_count(pool, &format!("player:{seller}"), "property_tax").await,
        0
    );
    assert_eq!(
        tx_count(pool, &format!("player:{seller}"), "upkeep").await,
        0
    );
    assert_eq!(balance(pool, &format!("player:{seller}")).await, 9_000);
}

/// A fire sale of a plot that no longer exists: every bid is refunded, each in
/// its own transaction. One bidder empties their escrow after the stage read
/// it; the other refund is exact and the hour completes.
#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn a_bid_refund_that_cannot_be_paid_does_not_touch_the_other_refunds() {
    let rig = rig().await;
    let pool = &rig.pool;
    let hour = fresh_hour();
    let ghost_plot = fresh_plot();
    let ghost = Uuid::now_v7();
    sqlx::query(
        "insert into game.auctions (auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at, status)
         values ($1, $2, $3, 'fire_sale', 1000, $4, $5, 'open')",
    )
    .bind(ghost)
    .bind(&ghost_plot)
    .bind(TESTVILLE)
    .bind(hour.start() - chrono::TimeDelta::days(3))
    .bind(hour.start())
    .execute(pool)
    .await
    .unwrap();
    let steady = account(pool).await;
    let drained = account(pool).await;
    for (who, amount) in [(steady, 700_i64), (drained, 900)] {
        fund(
            pool,
            LedgerAccount::Escrow(who),
            amount,
            LedgerKind::BidEscrow,
        )
        .await;
        sqlx::query("insert into game.bids (auction_id, bidder, amount) values ($1, $2, $3)")
            .bind(ghost)
            .bind(who.as_uuid())
            .bind(amount)
            .execute(pool)
            .await
            .unwrap();
    }
    let api = pool.clone();
    race("auctions", async move {
        // The bidder takes 600 of the 900 back before the stage posts.
        move_coins(
            &api,
            LedgerAccount::Escrow(drained),
            LedgerAccount::Player(drained),
            600,
        )
        .await;
    });
    run_city_hour(&rig.env, TESTVILLE, hour)
        .await
        .expect("the hour completes");
    terra_tick::race::clear();
    assert_eq!(
        balance(pool, &format!("player:{steady}")).await,
        700,
        "exact"
    );
    assert_eq!(balance(pool, &format!("escrow:{steady}")).await, 0);
    assert_eq!(
        balance(pool, &format!("player:{drained}")).await,
        900,
        "the 600 they took plus the 300 that was left"
    );
    assert_eq!(balance(pool, &format!("escrow:{drained}")).await, 0);
    assert_eq!(
        tx_count(pool, &format!("escrow:{steady}"), "bid_refund").await,
        1
    );
    let status: String =
        sqlx::query_scalar("select status from game.auctions where auction_id = $1")
            .bind(ghost)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(status, "cancelled");
}

/// Sets up a bankrupt plot with an expired fire sale and two funded bids.
async fn fire_sale(
    pool: &PgPool,
    hour: GameHour,
    first: (AccountId, i64),
    second: (AccountId, i64),
) -> (String, Uuid, AccountId) {
    let former = account(pool).await;
    let plot = fresh_plot();
    holding(pool, &plot, former, TESTVILLE, "bankrupt").await;
    sqlx::query("update game.holdings set fire_sale_price = 1000, bankrupt_since = now() where plot_id = $1")
        .bind(&plot)
        .execute(pool)
        .await
        .unwrap();
    let auction = Uuid::now_v7();
    sqlx::query(
        "insert into game.auctions (auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at, status)
         values ($1, $2, $3, 'fire_sale', 1000, $4, $5, 'open')",
    )
    .bind(auction)
    .bind(&plot)
    .bind(TESTVILLE)
    .bind(hour.start() - chrono::TimeDelta::days(3))
    .bind(hour.start())
    .execute(pool)
    .await
    .unwrap();
    for (who, amount) in [first, second] {
        fund(
            pool,
            LedgerAccount::Escrow(who),
            amount,
            LedgerKind::BidEscrow,
        )
        .await;
        sqlx::query("insert into game.bids (auction_id, bidder, amount) values ($1, $2, $3)")
            .bind(auction)
            .bind(who.as_uuid())
            .bind(amount)
            .execute(pool)
            .await
            .unwrap();
    }
    (plot, auction, former)
}

async fn plot_owner(pool: &PgPool, plot: &str) -> (Option<Uuid>, String) {
    sqlx::query_as("select owner, status from game.holdings where plot_id = $1")
        .bind(plot)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn a_fire_sale_whose_winner_is_gone_goes_to_the_next_bid() {
    let rig = rig().await;
    let pool = &rig.pool;
    let hour = fresh_hour();
    let high = account(pool).await;
    let low = account(pool).await;
    let (plot, auction, former) = fire_sale(pool, hour, (high, 2_000), (low, 1_500)).await;
    let api = pool.clone();
    race("auctions", async move {
        // The high bidder starts over: bid dropped, escrow burned.
        sqlx::query("delete from game.bids where auction_id = $1 and bidder = $2")
            .bind(auction)
            .bind(high.as_uuid())
            .execute(&api)
            .await
            .unwrap();
        move_coins(
            &api,
            LedgerAccount::Escrow(high),
            LedgerAccount::Burn,
            2_000,
        )
        .await;
    });
    run_city_hour(&rig.env, TESTVILLE, hour)
        .await
        .expect("hour");
    terra_tick::race::clear();
    let (owner, status) = plot_owner(pool, &plot).await;
    assert_eq!(owner, Some(low.as_uuid()), "the next bid wins");
    assert_eq!(status, "owned");
    assert_eq!(
        balance(pool, &format!("escrow:{low}")).await,
        0,
        "paid the bid"
    );
    assert_eq!(balance(pool, &format!("escrow:{former}")).await, 1_500);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn a_fire_sale_whose_every_bid_is_gone_hands_the_plot_to_nobody() {
    let rig = rig().await;
    let pool = &rig.pool;
    let hour = fresh_hour();
    let high = account(pool).await;
    let low = account(pool).await;
    let (plot, auction, former) = fire_sale(pool, hour, (high, 2_000), (low, 1_500)).await;
    let api = pool.clone();
    race("auctions", async move {
        for who in [high, low] {
            sqlx::query("delete from game.bids where auction_id = $1 and bidder = $2")
                .bind(auction)
                .bind(who.as_uuid())
                .execute(&api)
                .await
                .unwrap();
        }
        move_coins(
            &api,
            LedgerAccount::Escrow(high),
            LedgerAccount::Burn,
            2_000,
        )
        .await;
        move_coins(&api, LedgerAccount::Escrow(low), LedgerAccount::Burn, 1_500).await;
    });
    run_city_hour(&rig.env, TESTVILLE, hour)
        .await
        .expect("hour");
    terra_tick::race::clear();
    let (owner, status) = plot_owner(pool, &plot).await;
    assert_eq!(owner, Some(former.as_uuid()), "never handed over unpaid");
    assert_eq!(status, "bankrupt");
    let auction_status: String =
        sqlx::query_scalar("select status from game.auctions where auction_id = $1")
            .bind(auction)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(
        auction_status, "open",
        "the sale stays open without a bidder"
    );
    assert_eq!(balance(pool, &format!("escrow:{former}")).await, 0);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL on a scratch database"]
async fn a_winning_escrow_drawn_down_mid_stage_voids_that_bid() {
    let rig = rig().await;
    let pool = &rig.pool;
    let hour = fresh_hour();
    let high = account(pool).await;
    let low = account(pool).await;
    let (plot, _auction, _former) = fire_sale(pool, hour, (high, 2_000), (low, 1_500)).await;
    let api = pool.clone();
    race("auctions", async move {
        // The bid row stays, the escrow behind it goes (a withdrawal).
        move_coins(
            &api,
            LedgerAccount::Escrow(high),
            LedgerAccount::Player(high),
            1_800,
        )
        .await;
    });
    run_city_hour(&rig.env, TESTVILLE, hour)
        .await
        .expect("hour");
    terra_tick::race::clear();
    let (owner, _) = plot_owner(pool, &plot).await;
    assert_eq!(owner, Some(low.as_uuid()));
    assert_eq!(
        balance(pool, &format!("player:{high}")).await,
        1_800,
        "kept what they took"
    );
}

//! Rolled-back checks against the running database.
//!
//! These tests are ignored so `cargo test` stays offline. `make test-db`
//! passes `--ignored` and `DATABASE_URL`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation
)]

use std::f64::consts::PI;

use chrono::Utc;
use serde_json::json;
use terra_core::domain::{
    AccountId, AuctionId, AuctionKind, CityId, Coins, LedgerAccount, LedgerKind, PlotId, RentalId,
    RentalStatus, TxId,
};
use terra_db::market::Bid;
use terra_db::{
    BBox, Db, DbError, accounts, holdings, ledger, market, registry, rentals, snapshot,
};
use uuid::Uuid;

fn database_url() -> String {
    std::env::var("DATABASE_URL").expect("DATABASE_URL")
}

async fn connect() -> Db {
    Db::connect(&database_url(), 2).await.expect("connect")
}

fn account_id() -> AccountId {
    AccountId::from_uuid(Uuid::now_v7())
}

#[tokio::test]
#[ignore = "needs DATABASE_URL"]
#[allow(clippy::too_many_lines)]
async fn ledger_posts_transfer_overdraft_idempotency_and_deposit() {
    let db = connect().await;
    let mut tx = db.tx().await.expect("tx");
    let id = account_id();
    let email = format!("{id}@ledger.test");
    accounts::create_account(&mut tx, id, &email, "ledger", "en")
        .await
        .expect("account");

    let supply_before = ledger::coin_supply(&mut tx).await.expect("supply before");
    let meta = json!({});
    let idem = Uuid::now_v7();
    let player = LedgerAccount::Player(id);
    let deposit = LedgerAccount::Deposit(id);
    let grant = ledger::post(
        &mut tx,
        LedgerKind::StarterGrant,
        Some(idem),
        None,
        None,
        None,
        &meta,
        &[
            (LedgerAccount::Mint, Coins::from_centi(-1_000)),
            (player, Coins::from_centi(1_000)),
        ],
    )
    .await
    .expect("grant");
    let again = ledger::post(
        &mut tx,
        LedgerKind::StarterGrant,
        Some(idem),
        None,
        None,
        None,
        &meta,
        &[
            (LedgerAccount::Mint, Coins::from_centi(-1_000)),
            (player, Coins::from_centi(1_000)),
        ],
    )
    .await
    .expect("replay");
    assert_eq!(grant, again);
    assert_eq!(
        ledger::balance(&mut tx, &player).await.expect("bal"),
        Coins::from_centi(1_000)
    );
    assert_eq!(
        ledger::coin_supply(&mut tx).await.expect("supply").centi() - supply_before.centi(),
        1_000
    );

    let overdraft = ledger::transfer(
        &mut tx,
        player,
        LedgerAccount::Burn,
        Coins::from_centi(1_001),
        LedgerKind::NpcPurchase,
        None,
        None,
        None,
        None,
        &meta,
    )
    .await;
    assert!(matches!(overdraft, Err(DbError::InsufficientFunds)));
    assert_eq!(
        ledger::balance(&mut tx, &player).await.expect("still"),
        Coins::from_centi(1_000)
    );

    ledger::transfer(
        &mut tx,
        player,
        deposit,
        Coins::from_centi(400),
        LedgerKind::Deposit,
        None,
        None,
        None,
        None,
        &meta,
    )
    .await
    .expect("deposit");
    assert_eq!(
        ledger::balance(&mut tx, &player).await.expect("player"),
        Coins::from_centi(600)
    );
    assert_eq!(
        ledger::balance(&mut tx, &deposit)
            .await
            .expect("deposit bal"),
        Coins::from_centi(400)
    );
    assert_eq!(
        ledger::coin_supply(&mut tx).await.expect("supply").centi() - supply_before.centi(),
        1_000
    );

    let deposit_overdraft = ledger::transfer(
        &mut tx,
        deposit,
        player,
        Coins::from_centi(401),
        LedgerKind::Withdrawal,
        None,
        None,
        None,
        None,
        &meta,
    )
    .await;
    assert!(matches!(deposit_overdraft, Err(DbError::InsufficientFunds)));

    ledger::transfer(
        &mut tx,
        player,
        LedgerAccount::Burn,
        Coins::from_centi(200),
        LedgerKind::NpcPurchase,
        None,
        None,
        None,
        None,
        &meta,
    )
    .await
    .expect("burn");
    assert_eq!(
        ledger::coin_supply(&mut tx).await.expect("supply").centi() - supply_before.centi(),
        800
    );

    let unbalanced = ledger::post(
        &mut tx,
        LedgerKind::Wage,
        None,
        None,
        None,
        None,
        &meta,
        &[(player, Coins::from_centi(10))],
    )
    .await;
    assert!(matches!(unbalanced, Err(DbError::Unbalanced)));
    let _ = TxId::from_uuid(grant.as_uuid());
}

#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn auction_bid_upsert_keeps_one_row() {
    let db = connect().await;
    let mut tx = db.tx().await.expect("tx");
    let bidder = account_id();
    let email = format!("{bidder}@auction.test");
    accounts::create_account(&mut tx, bidder, &email, "bidder", "en")
        .await
        .expect("account");
    let auction_id = AuctionId::from_uuid(Uuid::now_v7());
    let plot = PlotId::new("w1").expect("plot");
    let now = Utc::now();
    market::open_auction(
        &mut tx,
        auction_id,
        &plot,
        CityId::new(1),
        AuctionKind::FireSale,
        Coins::from_centi(100),
        now,
        now + chrono::Duration::hours(1),
    )
    .await
    .expect("auction");
    market::upsert_bid(&mut tx, auction_id, bidder, Coins::from_centi(150), now)
        .await
        .expect("bid");
    market::upsert_bid(&mut tx, auction_id, bidder, Coins::from_centi(250), now)
        .await
        .expect("raise");
    let bids: Vec<Bid> = market::top_bids(&mut tx, auction_id, 10)
        .await
        .expect("bids");
    assert_eq!(bids.len(), 1);
    assert_eq!(bids[0].amount, Coins::from_centi(250));
    assert_eq!(bids[0].bidder, bidder);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn tile_math_matches_postgres_and_a_ring_simplifies() {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url())
        .await
        .expect("pool");
    let lon = 19.0402_f64;
    let lat = 47.4979_f64;
    let (x, y): (i32, i32) = sqlx::query_as(
        "select floor(($1 + 180.0) / 360.0 * 16384.0)::int,
                floor((
                    1.0 - ln(
                        (1.0 + sin(radians($2))) / (1.0 - sin(radians($2)))
                    ) / (2.0 * pi())
                ) / 2.0 * 16384.0)::int",
    )
    .bind(lon)
    .bind(lat)
    .fetch_one(&pool)
    .await
    .expect("tile");
    assert_eq!((x, y), (tile_x(lon), tile_y(lat)));
    assert_eq!(snapshot::TILE_ZOOM, 14);
    assert_eq!(snapshot::TILE_COUNT, 16_384);

    let ring: serde_json::Value = sqlx::query_scalar(
        "with b as (
             select ST_GeomFromText(
                 'MULTIPOLYGON(((19 47, 19.01 47, 19.01 47.01, 19 47.01, 19 47)))',
                 4326
             ) as geom
         ),
         dumped as (
             select (ST_Dump(b.geom)).geom as poly from b
         ),
         largest as (
             select poly from dumped order by ST_Area(poly) desc limit 1
         ),
         simplified as (
             select ST_Transform(
                 ST_SimplifyPreserveTopology(ST_Transform(ST_ExteriorRing(poly), 3857), 1.0),
                 4326
             ) as line
             from largest
         ),
         pts as (
             select d.geom, d.path[1] as ord, count(*) over () as n
             from simplified, lateral ST_DumpPoints(simplified.line) as d
         )
         select jsonb_agg(jsonb_build_array(ST_X(pts.geom), ST_Y(pts.geom)) order by pts.ord)
         from pts
         where pts.n <= 64
            or pts.ord = 1
            or pts.ord = pts.n
            or ((pts.ord - 1) % greatest(1, ceil((pts.n - 1)::numeric / 63)::int)) = 0",
    )
    .fetch_one(&pool)
    .await
    .expect("ring");
    let points = ring.as_array().expect("array");
    assert!(points.len() >= 4, "ring {ring}");
    assert!(points.len() <= 64);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL"]
#[allow(clippy::too_many_lines)]
async fn registry_holding_cluster_and_building_at_when_loaded() {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url())
        .await
        .expect("pool");
    let relation: Option<String> =
        sqlx::query_scalar("select to_regclass('registry.buildings')::text")
            .fetch_one(&pool)
            .await
            .expect("regclass");
    if relation.is_none() {
        eprintln!("skip: registry.buildings is not loaded");
        return;
    }
    let count: i64 = sqlx::query_scalar("select count(*)::bigint from registry.buildings")
        .fetch_one(&pool)
        .await
        .expect("count");
    if count == 0 {
        eprintln!("skip: registry.buildings is empty");
        return;
    }

    let db = connect().await;
    let mut tx = db.tx().await.expect("tx");
    let tile = snapshot::game_plots_in_tile(&mut tx, 0, 0)
        .await
        .expect("tile sql");
    let _ = tile;
    snapshot::residential_buildings_in_tile(&mut tx, tile_x(19.04), tile_y(47.49), 5)
        .await
        .expect("residential sql");

    let sample: Option<(String, i64, f64, f64)> = sqlx::query_as(
        "select b.plot_id, b.city_id,
                ST_X(ST_PointOnSurface(b.geom))::float8,
                ST_Y(ST_PointOnSurface(b.geom))::float8
         from registry.buildings as b
         where b.city_id is not null
           and not exists (
               select 1 from game.holdings as h where h.plot_id = b.plot_id
           )
         order by b.area_m2
         limit 1",
    )
    .fetch_optional(&pool)
    .await
    .expect("sample");
    let Some((plot_text, city, lon, lat)) = sample else {
        eprintln!("skip: every building is already held or has no city");
        return;
    };
    let plot = PlotId::new(plot_text).expect("plot id");
    let owner = account_id();
    let email = format!("{owner}@holding.test");
    accounts::create_account(&mut tx, owner, &email, "owner", "en")
        .await
        .expect("owner");
    let holding =
        holdings::insert_from_registry(&mut tx, &plot, owner, Coins::from_centi(1_000), Utc::now())
            .await
            .expect("holding");
    assert!(!holding.frozen);
    assert_eq!(holding.plot_id, plot);

    let rental = rentals::create(
        &mut tx,
        RentalId::from_uuid(Uuid::now_v7()),
        &plot,
        CityId::new(city),
        Some(owner),
        Coins::from_centi(50),
        40.0,
        1,
        RentalStatus::Listed,
    )
    .await
    .expect("rental");
    let _ = rental;
    let clusters = rentals::cluster_in_bbox(
        &mut tx,
        BBox::new(lon - 0.05, lat - 0.05, lon + 0.05, lat + 0.05),
        0.02,
        None,
        None,
    )
    .await
    .expect("cluster");
    assert!(clusters.iter().any(|cell| cell.count >= 1));

    let at = registry::building_at(&mut tx, lon, lat)
        .await
        .expect("building_at");
    let found = at.expect("a building contains the surface point");
    let smallest: String = sqlx::query_scalar(
        "select plot_id from registry.buildings
         where ST_Contains(geom, ST_SetSRID(ST_MakePoint($1, $2), 4326))
         order by area_m2 asc
         limit 1",
    )
    .bind(lon)
    .bind(lat)
    .fetch_one(&pool)
    .await
    .expect("smallest");
    assert_eq!(found.plot_id.as_str(), smallest);
}

fn tile_x(lon: f64) -> i32 {
    ((lon + 180.0) / 360.0 * 16384.0).floor() as i32
}

fn tile_y(lat: f64) -> i32 {
    let lat = lat.clamp(-85.051_128_78, 85.051_128_78);
    let mercator = (1.0
        - ((1.0 + lat.to_radians().sin()) / (1.0 - lat.to_radians().sin())).ln() / (2.0 * PI))
        / 2.0;
    (mercator * 16384.0).floor() as i32
}

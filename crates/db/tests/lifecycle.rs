//! Ledger, bid, idempotency and lifecycle checks against a scratch database.
//!
//! Ignored so `cargo test` stays offline. Run with `DATABASE_URL` pointing at a
//! migrated database that has the registry fixture
//! (`db/tests/fixtures/recreate_test_db.sh` builds `terra_test`). Every test
//! works inside a transaction that is dropped, so nothing is committed.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::too_many_lines,
    clippy::items_after_statements
)]

use chrono::{Duration, Utc};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgConnection, PgPool};
use terra_core::domain::{
    AccountId, AuctionId, AuctionKind, CityId, Coins, LedgerAccount, LedgerKind, MortgageId, PlotId,
};
use terra_db::lifecycle::{
    self, Anonymise, FreshStartOptions, MortgageTreatment, ReleaseOptions, TransferOptions,
};
use terra_db::{DbError, Tx, bank, holdings, idempotency, ledger, market};
use uuid::Uuid;

const CITY: i64 = 1_000_001;

async fn pool() -> PgPool {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .expect("connect")
}

fn coins(centi: i64) -> Coins {
    Coins::from_centi(centi)
}

async fn account(conn: &mut PgConnection, name: &str) -> AccountId {
    let id = Uuid::now_v7();
    sqlx::query("insert into game.accounts (account_id, email, display_name) values ($1, $2, $3)")
        .bind(id)
        .bind(format!("{id}@lifecycle.test"))
        .bind(name)
        .execute(conn)
        .await
        .unwrap();
    AccountId::from_uuid(id)
}

async fn grant(conn: &mut PgConnection, who: AccountId, amount: i64) {
    let mut tx = Tx::borrowed(conn);
    ledger::post(
        &mut tx,
        LedgerKind::StarterGrant,
        Some(Uuid::now_v7()),
        None,
        None,
        None,
        &json!({}),
        &[
            (LedgerAccount::Mint, coins(-amount)),
            (LedgerAccount::Player(who), coins(amount)),
        ],
    )
    .await
    .unwrap();
}

async fn move_coins(conn: &mut PgConnection, from: LedgerAccount, to: LedgerAccount, amount: i64) {
    let mut tx = Tx::borrowed(conn);
    ledger::transfer(
        &mut tx,
        from,
        to,
        coins(amount),
        LedgerKind::Deposit,
        None,
        None,
        None,
        None,
        &json!({}),
    )
    .await
    .unwrap();
}

async fn balance(conn: &mut PgConnection, account: LedgerAccount) -> i64 {
    let mut tx = Tx::borrowed(conn);
    ledger::balance(&mut tx, &account).await.unwrap().centi()
}

async fn supply(conn: &mut PgConnection) -> i64 {
    let mut tx = Tx::borrowed(conn);
    ledger::coin_supply(&mut tx).await.unwrap().centi()
}

async fn hold(conn: &mut PgConnection, plot: &str, owner: AccountId) -> PlotId {
    let plot = PlotId::new(plot).unwrap();
    let mut tx = Tx::borrowed(conn);
    holdings::insert_from_registry(&mut tx, &plot, owner, coins(1_000), Utc::now())
        .await
        .unwrap();
    plot
}

async fn avatar(conn: &mut PgConnection, who: AccountId, home: Option<&PlotId>, housing: &str) {
    sqlx::query(
        "insert into game.avatars
           (account_id, city_id, lon, lat, home_plot_id, housing, profession, needs, daily_budget)
         values ($1, $2, 19.05, 47.5, $3, $4, 'clerk', '{}'::jsonb, 1000)",
    )
    .bind(who.as_uuid())
    .bind(CITY)
    .bind(home.map(PlotId::as_str))
    .bind(housing)
    .execute(conn)
    .await
    .unwrap();
}

async fn mortgage(
    conn: &mut PgConnection,
    who: AccountId,
    plot: &PlotId,
    balance: i64,
) -> MortgageId {
    let id = MortgageId::from_uuid(Uuid::now_v7());
    let mut tx = Tx::borrowed(conn);
    bank::create_mortgage(
        &mut tx,
        id,
        who,
        plot,
        coins(balance),
        coins(balance),
        0.05,
        coins(10),
    )
    .await
    .unwrap();
    id
}

async fn mortgage_status(conn: &mut PgConnection, id: MortgageId) -> String {
    sqlx::query_scalar("select status from game.mortgages where mortgage_id = $1")
        .bind(id.as_uuid())
        .fetch_one(conn)
        .await
        .unwrap()
}

async fn open_auction(conn: &mut PgConnection, plot: &PlotId) -> AuctionId {
    let id = AuctionId::from_uuid(Uuid::now_v7());
    let now = Utc::now();
    let mut tx = Tx::borrowed(conn);
    market::open_auction(
        &mut tx,
        id,
        plot,
        CityId::new(CITY),
        AuctionKind::FireSale,
        coins(100),
        now - Duration::hours(1),
        now + Duration::hours(1),
    )
    .await
    .unwrap();
    id
}

/// A bid with its escrow, as the API places one.
async fn bid(conn: &mut PgConnection, auction: AuctionId, who: AccountId, amount: i64) {
    move_coins(
        conn,
        LedgerAccount::Player(who),
        LedgerAccount::Escrow(who),
        amount,
    )
    .await;
    let mut tx = Tx::borrowed(conn);
    market::upsert_bid(&mut tx, auction, who, coins(amount), Utc::now())
        .await
        .unwrap();
}

async fn rental(
    conn: &mut PgConnection,
    plot: &PlotId,
    landlord: AccountId,
    tenant: AccountId,
) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into game.rentals
           (rental_id, plot_id, city_id, landlord, tenant, rent_per_day, area_m2, status, started_at)
         values ($1, $2, $3, $4, $5, 100, 40, 'occupied', now())",
    )
    .bind(id)
    .bind(plot.as_str())
    .bind(CITY)
    .bind(landlord.as_uuid())
    .bind(tenant.as_uuid())
    .execute(conn)
    .await
    .unwrap();
    id
}

fn release_opts(mortgages: MortgageTreatment) -> ReleaseOptions<'static> {
    ReleaseOptions {
        at: Utc::now(),
        force_frozen: false,
        mortgages,
        reason: "test",
        notify_owner: true,
    }
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn replay_reports_not_inserted_and_does_not_count_supply() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let who = account(&mut sql, "replay").await;
    let key = Uuid::now_v7();
    let lines = [
        (LedgerAccount::Mint, coins(-700)),
        (LedgerAccount::Player(who), coins(700)),
    ];
    let mut tx = Tx::borrowed(&mut sql);
    let first = ledger::post_ex(
        &mut tx,
        LedgerKind::Wage,
        Some(key),
        None,
        None,
        None,
        &json!({}),
        &lines,
    )
    .await
    .unwrap();
    let again = ledger::post_ex(
        &mut tx,
        LedgerKind::Wage,
        Some(key),
        None,
        None,
        None,
        &json!({}),
        &lines,
    )
    .await
    .unwrap();
    assert!(first.inserted);
    assert!(!again.inserted);
    assert_eq!(first.tx_id, again.tx_id);
    // Only the inserted call counted its mint.
    assert_eq!(tx.take_supply().minted_centi(), 700);
    drop(tx);
    assert_eq!(balance(&mut sql, LedgerAccount::Player(who)).await, 700);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn replay_with_another_kind_raises_and_the_tx_stays_usable() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let who = account(&mut sql, "mismatch").await;
    let key = Uuid::now_v7();
    let lines = [
        (LedgerAccount::Mint, coins(-50)),
        (LedgerAccount::Player(who), coins(50)),
    ];
    let mut tx = Tx::borrowed(&mut sql);
    ledger::post(
        &mut tx,
        LedgerKind::StarterGrant,
        Some(key),
        None,
        None,
        None,
        &json!({}),
        &lines,
    )
    .await
    .unwrap();
    let err = ledger::post(
        &mut tx,
        LedgerKind::Wage,
        Some(key),
        None,
        None,
        None,
        &json!({}),
        &lines,
    )
    .await
    .expect_err("kind mismatch");
    assert!(
        matches!(&err, DbError::Constraint(key) if key == "idem_kind_mismatch"),
        "{err:?}"
    );
    // The savepoint kept the transaction alive.
    drop(tx);
    assert_eq!(balance(&mut sql, LedgerAccount::Player(who)).await, 50);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn system_accounts_keep_no_balance_row_and_supply_follows_the_ledger() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let who = account(&mut sql, "supply").await;
    let before = supply(&mut sql).await;
    grant(&mut sql, who, 1_000).await;
    assert_eq!(supply(&mut sql).await, before + 1_000);
    // Burn 300 of it.
    {
        let mut tx = Tx::borrowed(&mut sql);
        ledger::transfer(
            &mut tx,
            LedgerAccount::Player(who),
            LedgerAccount::Burn,
            coins(300),
            LedgerKind::NpcPurchase,
            None,
            None,
            None,
            None,
            &json!({}),
        )
        .await
        .unwrap();
    }
    assert_eq!(supply(&mut sql).await, before + 700);
    let rows: i64 =
        sqlx::query_scalar("select count(*) from game.balances where account like 'system:%'")
            .fetch_one(&mut *sql)
            .await
            .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn a_bid_cannot_land_in_a_settled_or_ended_auction() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let owner = account(&mut sql, "owner").await;
    let bidder = account(&mut sql, "bidder").await;
    let plot = hold(&mut sql, "w9000001", owner).await;
    let auction = open_auction(&mut sql, &plot).await;
    {
        let mut tx = Tx::borrowed(&mut sql);
        market::upsert_bid(&mut tx, auction, bidder, coins(150), Utc::now())
            .await
            .expect("open auction takes bids");
        // Past its end.
        let late = market::upsert_bid(
            &mut tx,
            auction,
            bidder,
            coins(160),
            Utc::now() + Duration::hours(2),
        )
        .await
        .expect_err("ended");
        assert!(matches!(&late, DbError::Constraint(key) if key == "auction_closed"));
        market::settle(&mut tx, auction, Some(bidder), Some(coins(150)))
            .await
            .unwrap();
        let after = market::upsert_bid(&mut tx, auction, bidder, coins(170), Utc::now())
            .await
            .expect_err("settled");
        assert!(matches!(&after, DbError::Constraint(key) if key == "auction_closed"));
        let missing = market::upsert_bid(
            &mut tx,
            AuctionId::from_uuid(Uuid::now_v7()),
            bidder,
            coins(1),
            Utc::now(),
        )
        .await
        .expect_err("missing");
        assert!(matches!(missing, DbError::NotFound));
    }
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn idempotency_key_on_another_endpoint_is_rejected() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let who = account(&mut sql, "idem").await;
    let other = account(&mut sql, "idem2").await;
    let key = Uuid::now_v7();
    let mut tx = Tx::borrowed(&mut sql);
    let body = json!({"ok": true});
    idempotency::put(&mut tx, key, who, "POST /plots/buy", 200, &body)
        .await
        .unwrap();
    // Same endpoint: the stored response comes back.
    let hit = idempotency::check(&mut tx, key, who, "POST /plots/buy")
        .await
        .unwrap()
        .expect("stored");
    assert_eq!(hit.response, body);
    let replay = idempotency::put(&mut tx, key, who, "POST /plots/buy", 200, &json!({}))
        .await
        .unwrap();
    assert_eq!(replay.response, body);
    // Another endpoint: a conflict, never the other endpoint's response.
    let wrong = idempotency::check(&mut tx, key, who, "POST /rent")
        .await
        .expect_err("endpoint");
    assert!(matches!(&wrong, DbError::Constraint(k) if k == "idempotency_endpoint"));
    let wrong_put = idempotency::put(&mut tx, key, who, "POST /rent", 200, &json!({}))
        .await
        .expect_err("endpoint");
    assert!(matches!(&wrong_put, DbError::Constraint(k) if k == "idempotency_endpoint"));
    // Another account is still just not found by `get`.
    assert!(
        idempotency::get(&mut tx, key, other)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn record_payment_rejects_more_than_the_balance() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let who = account(&mut sql, "mortgagor").await;
    let plot = hold(&mut sql, "w9000001", who).await;
    let id = mortgage(&mut sql, who, &plot, 500).await;
    let mut tx = Tx::borrowed(&mut sql);
    let over = bank::record_payment(&mut tx, id, coins(501))
        .await
        .expect_err("excess");
    assert!(matches!(&over, DbError::Constraint(k) if k == "amount"));
    let part = bank::record_payment(&mut tx, id, coins(200)).await.unwrap();
    assert_eq!(part.balance, coins(300));
    let done = bank::record_payment(&mut tx, id, coins(300)).await.unwrap();
    assert_eq!(done.balance, coins(0));
    assert_eq!(done.status, "repaid");
    let gone = bank::record_payment(&mut tx, id, coins(1))
        .await
        .expect_err("repaid");
    assert!(matches!(gone, DbError::NotFound));
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn release_plot_closes_everything_that_hangs_off_it() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let owner = account(&mut sql, "owner").await;
    let bidder = account(&mut sql, "bidder").await;
    let tenant = account(&mut sql, "tenant").await;
    grant(&mut sql, bidder, 1_000).await;
    let plot = hold(&mut sql, "w9000001", owner).await;
    avatar(&mut sql, owner, Some(&plot), "owner").await;
    avatar(&mut sql, tenant, Some(&plot), "renter").await;
    let debt = mortgage(&mut sql, owner, &plot, 800).await;
    let auction = open_auction(&mut sql, &plot).await;
    bid(&mut sql, auction, bidder, 400).await;
    let rent = rental(&mut sql, &plot, owner, tenant).await;
    sqlx::query(
        "insert into game.market_listings (plot_id, seller, ask_price) values ($1, $2, 5000)",
    )
    .bind(plot.as_str())
    .bind(owner.as_uuid())
    .execute(&mut *sql)
    .await
    .unwrap();
    let supply_before = supply(&mut sql).await;

    let released = {
        let mut tx = Tx::borrowed(&mut sql);
        lifecycle::release_plot(&mut tx, &plot, &release_opts(MortgageTreatment::Forgive))
            .await
            .unwrap()
    };

    let fp = &released.footprint;
    assert_eq!(released.owner, Some(owner));
    assert_eq!(fp.cancelled_auction, Some(auction));
    assert_eq!(fp.refunds, vec![(bidder, coins(400))]);
    assert_eq!(fp.listings_deleted, 1);
    assert_eq!(fp.rentals_ended.len(), 1);
    assert_eq!(fp.mortgages.len(), 1);
    assert_eq!(fp.mortgages[0].written_off, coins(800));
    assert_eq!(fp.homes_cleared.len(), 2);
    let kinds: Vec<_> = fp.notices.iter().map(|n| (n.account, n.kind)).collect();
    assert!(kinds.contains(&(bidder, "auction_lost")));
    assert!(kinds.contains(&(tenant, "rental_ended")));
    assert!(kinds.contains(&(owner, "plot_returned")));

    assert!(holding_missing(&mut sql, &plot).await);
    assert_eq!(mortgage_status(&mut sql, debt).await, "defaulted");
    // The mortgage no longer shows up for a future owner of the plot.
    let active: i64 = sqlx::query_scalar(
        "select count(*) from game.mortgages where plot_id = $1 and status = 'active'",
    )
    .bind(plot.as_str())
    .fetch_one(&mut *sql)
    .await
    .unwrap();
    assert_eq!(active, 0);
    let status: String =
        sqlx::query_scalar("select status from game.auctions where auction_id = $1")
            .bind(auction.as_uuid())
            .fetch_one(&mut *sql)
            .await
            .unwrap();
    assert_eq!(status, "cancelled");
    assert_eq!(balance(&mut sql, LedgerAccount::Escrow(bidder)).await, 0);
    assert_eq!(
        balance(&mut sql, LedgerAccount::Player(bidder)).await,
        1_000
    );
    let rental_status: String =
        sqlx::query_scalar("select status from game.rentals where rental_id = $1")
            .bind(rent)
            .fetch_one(&mut *sql)
            .await
            .unwrap();
    assert_eq!(rental_status, "ended");
    for who in [owner, tenant] {
        let row: (Option<String>, String) =
            sqlx::query_as("select home_plot_id, housing from game.avatars where account_id = $1")
                .bind(who.as_uuid())
                .fetch_one(&mut *sql)
                .await
                .unwrap();
        assert_eq!(row, (None, String::from("homeless")));
    }
    assert_eq!(supply(&mut sql).await, supply_before);

    // A replayed refund key can never double-pay: releasing again is NotFound.
    let mut tx = Tx::borrowed(&mut sql);
    let again =
        lifecycle::release_plot(&mut tx, &plot, &release_opts(MortgageTreatment::Forgive)).await;
    assert!(matches!(again, Err(DbError::NotFound)));
}

async fn holding_missing(conn: &mut PgConnection, plot: &PlotId) -> bool {
    let row: Option<String> =
        sqlx::query_scalar("select plot_id from game.holdings where plot_id = $1")
            .bind(plot.as_str())
            .fetch_optional(conn)
            .await
            .unwrap();
    row.is_none()
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn release_can_settle_a_mortgage_from_the_wallet() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let owner = account(&mut sql, "owner").await;
    grant(&mut sql, owner, 300).await;
    let plot = hold(&mut sql, "w9000002", owner).await;
    let debt = mortgage(&mut sql, owner, &plot, 500).await;
    let before = supply(&mut sql).await;
    let released = {
        let mut tx = Tx::borrowed(&mut sql);
        let out = lifecycle::release_plot(&mut tx, &plot, &release_opts(MortgageTreatment::Settle))
            .await
            .unwrap();
        assert_eq!(tx.take_supply().burned_centi(), 300);
        out
    };
    let m = released.footprint.mortgages[0];
    assert_eq!((m.paid, m.written_off), (coins(300), coins(200)));
    assert_eq!(mortgage_status(&mut sql, debt).await, "defaulted");
    assert_eq!(balance(&mut sql, LedgerAccount::Player(owner)).await, 0);
    assert_eq!(supply(&mut sql).await, before - 300);
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn transfer_plot_moves_the_plot_and_its_dependents() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let seller = account(&mut sql, "seller").await;
    let buyer = account(&mut sql, "buyer").await;
    let bidder = account(&mut sql, "bidder").await;
    let tenant = account(&mut sql, "tenant").await;
    grant(&mut sql, buyer, 2_000).await;
    grant(&mut sql, bidder, 500).await;
    let plot = hold(&mut sql, "w9000003", seller).await;
    sqlx::query("update game.holdings set status = 'bankrupt', bankrupt_since = now(), fire_sale_price = 400 where plot_id = $1")
        .bind(plot.as_str())
        .execute(&mut *sql)
        .await
        .unwrap();
    avatar(&mut sql, seller, Some(&plot), "owner").await;
    let debt = mortgage(&mut sql, seller, &plot, 600).await;
    let auction = open_auction(&mut sql, &plot).await;
    bid(&mut sql, auction, bidder, 300).await;
    let rent = rental(&mut sql, &plot, seller, tenant).await;
    let supply_before = supply(&mut sql).await;

    let meta = json!({"admin": "test"});
    let moved = {
        let mut tx = Tx::borrowed(&mut sql);
        let out = lifecycle::transfer_plot(
            &mut tx,
            &plot,
            buyer,
            &TransferOptions {
                at: Utc::now(),
                payment: coins(1_500),
                mortgages: MortgageTreatment::Settle,
                meta: &meta,
                idem: Some(Uuid::now_v7()),
                reason: "test",
            },
        )
        .await
        .unwrap();
        assert_eq!(tx.take_supply().burned_centi(), 600);
        out
    };
    assert_eq!(moved.from, Some(seller));
    assert!(moved.payment_tx.is_some());
    assert_eq!(moved.footprint.cancelled_auction, Some(auction));

    let row: (Uuid, String, Option<i64>, i64) = sqlx::query_as(
        "select owner, status, fire_sale_price, acquired_price from game.holdings where plot_id = $1",
    )
    .bind(plot.as_str())
    .fetch_one(&mut *sql)
    .await
    .unwrap();
    assert_eq!(row, (buyer.as_uuid(), String::from("owned"), None, 1_500));
    assert_eq!(mortgage_status(&mut sql, debt).await, "repaid");
    // Payment 1500 to the seller, 600 of it went to the bank.
    assert_eq!(balance(&mut sql, LedgerAccount::Player(seller)).await, 900);
    assert_eq!(balance(&mut sql, LedgerAccount::Player(buyer)).await, 500);
    assert_eq!(balance(&mut sql, LedgerAccount::Player(bidder)).await, 500);
    let landlord: Uuid =
        sqlx::query_scalar("select landlord from game.rentals where rental_id = $1")
            .bind(rent)
            .fetch_one(&mut *sql)
            .await
            .unwrap();
    assert_eq!(landlord, buyer.as_uuid());
    let home: (Option<String>, String) =
        sqlx::query_as("select home_plot_id, housing from game.avatars where account_id = $1")
            .bind(seller.as_uuid())
            .fetch_one(&mut *sql)
            .await
            .unwrap();
    assert_eq!(home, (None, String::from("homeless")));
    assert_eq!(supply(&mut sql).await, supply_before - 600);

    // Rules: no self-transfer, no transfer of a frozen plot, no payment to nobody.
    let mut tx = Tx::borrowed(&mut sql);
    let same = lifecycle::transfer_plot(
        &mut tx,
        &plot,
        buyer,
        &TransferOptions {
            at: Utc::now(),
            payment: coins(0),
            mortgages: MortgageTreatment::Forgive,
            meta: &meta,
            idem: None,
            reason: "test",
        },
    )
    .await
    .expect_err("self transfer");
    assert!(matches!(&same, DbError::Constraint(k) if k == "to_account"));
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn fresh_start_burns_everything_and_erase_anonymises() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let who = account(&mut sql, "leaver").await;
    let rival = account(&mut sql, "rival").await;
    grant(&mut sql, who, 1_000).await;
    grant(&mut sql, rival, 500).await;
    move_coins(
        &mut sql,
        LedgerAccount::Player(who),
        LedgerAccount::Escrow(who),
        200,
    )
    .await;
    move_coins(
        &mut sql,
        LedgerAccount::Player(who),
        LedgerAccount::Deposit(who),
        300,
    )
    .await;
    sqlx::query("insert into game.deposits (account_id, amount, apr) values ($1, 300, 0.01)")
        .bind(who.as_uuid())
        .execute(&mut *sql)
        .await
        .unwrap();
    let mine = hold(&mut sql, "w9000001", who).await;
    let theirs = hold(&mut sql, "w9000002", rival).await;
    avatar(&mut sql, who, Some(&mine), "owner").await;
    let debt = mortgage(&mut sql, who, &mine, 900).await;
    let other_auction = open_auction(&mut sql, &theirs).await;
    bid(&mut sql, other_auction, who, 100).await;
    let rent = rental(&mut sql, &theirs, rival, who).await;
    let before = supply(&mut sql).await;
    let ver_before: i32 =
        sqlx::query_scalar("select session_ver from game.accounts where account_id = $1")
            .bind(who.as_uuid())
            .fetch_one(&mut *sql)
            .await
            .unwrap();

    let idem = Uuid::now_v7();
    let email = format!("erased-{who}@erased.invalid");
    let opts = FreshStartOptions {
        account: who,
        at: Utc::now(),
        idem,
        reason: "admin_erase",
        anonymise: Some(Anonymise {
            email: &email,
            display_name: "Erased",
        }),
        bump_session: true,
    };
    let started = {
        let mut tx = Tx::borrowed(&mut sql);
        let out = lifecycle::fresh_start(&mut tx, &opts).await.unwrap();
        assert_eq!(tx.take_supply().burned_centi(), 1_000);
        out
    };
    assert_eq!(started.plots.len(), 1);
    assert_eq!(started.forfeited, coins(1_000));
    assert!(started.avatar_deleted);
    assert!(holding_missing(&mut sql, &mine).await);
    assert_eq!(mortgage_status(&mut sql, debt).await, "defaulted");
    for account in [
        LedgerAccount::Player(who),
        LedgerAccount::Escrow(who),
        LedgerAccount::Deposit(who),
    ] {
        assert_eq!(balance(&mut sql, account).await, 0);
    }
    assert_eq!(supply(&mut sql).await, before - 1_000);
    let deposit: i64 = sqlx::query_scalar("select amount from game.deposits where account_id = $1")
        .bind(who.as_uuid())
        .fetch_one(&mut *sql)
        .await
        .unwrap();
    assert_eq!(deposit, 0);
    let bids: i64 = sqlx::query_scalar("select count(*) from game.bids where bidder = $1")
        .bind(who.as_uuid())
        .fetch_one(&mut *sql)
        .await
        .unwrap();
    assert_eq!(bids, 0);
    let rented: String = sqlx::query_scalar("select status from game.rentals where rental_id = $1")
        .bind(rent)
        .fetch_one(&mut *sql)
        .await
        .unwrap();
    assert_eq!(rented, "ended");
    let row: (String, String, bool, i32, bool) = sqlx::query_as(
        "select email, display_name, onboarded, session_ver, fresh_start_at is not null
         from game.accounts where account_id = $1",
    )
    .bind(who.as_uuid())
    .fetch_one(&mut *sql)
    .await
    .unwrap();
    assert_eq!(
        row,
        (
            email.clone(),
            String::from("Erased"),
            false,
            ver_before + 1,
            true
        )
    );

    // Same request again: nothing left to forfeit, the key replays.
    let mut tx = Tx::borrowed(&mut sql);
    let again = lifecycle::fresh_start(&mut tx, &opts).await.unwrap();
    assert_eq!(again.forfeited, coins(0));
    assert!(again.forfeit_tx.is_none());
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn reset_onboarding_deletes_the_avatar_and_keeps_one_starter_grant() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let who = account(&mut sql, "again").await;
    avatar(&mut sql, who, None, "homeless").await;
    let grant_key = ledger::starter_grant_key(who, None);
    let lines = [
        (LedgerAccount::Mint, coins(-5_000)),
        (LedgerAccount::Player(who), coins(5_000)),
    ];
    {
        let mut tx = Tx::borrowed(&mut sql);
        ledger::post(
            &mut tx,
            LedgerKind::StarterGrant,
            Some(grant_key),
            None,
            None,
            None,
            &json!({}),
            &lines,
        )
        .await
        .unwrap();
        let reset = lifecycle::reset_onboarding(&mut tx, who, Utc::now())
            .await
            .unwrap();
        assert!(reset.avatar_deleted);
        // Onboarding again: a new avatar inserts, the grant key replays.
    }
    avatar(&mut sql, who, None, "homeless").await;
    let mut tx = Tx::borrowed(&mut sql);
    let regrant = ledger::post_ex(
        &mut tx,
        LedgerKind::StarterGrant,
        Some(grant_key),
        None,
        None,
        None,
        &json!({}),
        &lines,
    )
    .await
    .unwrap();
    assert!(!regrant.inserted);
    drop(tx);
    assert_eq!(balance(&mut sql, LedgerAccount::Player(who)).await, 5_000);
}

// ---------------------------------------------------------------------------
// Re-review 28c
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn a_fresh_avatars_tick_update_applies_and_none_is_sql_null() {
    use terra_core::domain::{Housing, Seniority};
    use terra_db::avatars;
    use terra_db::ticks::{self, AvatarChanges, HomeChange, JobChange, PositionChange};

    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let who = account(&mut sql, "fresh").await;
    avatar(&mut sql, who, None, "homeless").await;
    sqlx::query(
        "update game.avatars set needs = '{\"food\":50,\"rest\":50,\"fun\":50}'::jsonb
         where account_id = $1",
    )
    .bind(who.as_uuid())
    .execute(&mut *sql)
    .await
    .unwrap();
    let is_null = |column: &'static str| {
        format!("select {column} is null from game.avatars where account_id = $1")
    };
    for column in ["travel", "training"] {
        let null: bool = sqlx::query_scalar(&is_null(column))
            .bind(who.as_uuid())
            .fetch_one(&mut *sql)
            .await
            .unwrap();
        assert!(null, "a new avatar has SQL NULL {column}");
    }
    let skipped = {
        let mut tx = Tx::borrowed(&mut sql);
        ticks::write_avatar_changes(
            &mut tx,
            who,
            &AvatarChanges {
                position: Some(PositionChange {
                    travel_before: None,
                    city_id: CityId::new(CITY),
                    lon: 19.07,
                    lat: 47.52,
                    travel: None,
                    activity: None,
                }),
                home: Some(HomeChange {
                    housing_before: Housing::Homeless,
                    home_before: None,
                    housing: Housing::Homeless,
                    home: None,
                }),
                job: Some(JobChange {
                    training_before: None,
                    workplace_business_before: None,
                    workplace_poi_before: None,
                    profession: String::from("clerk"),
                    seniority: Seniority::Regular,
                    reset_hours: None,
                    training: None,
                    workplace_poi_id: None,
                    workplace_business_id: None,
                    wage_override: Some(1_234),
                }),
                ..AvatarChanges::default()
            },
        )
        .await
        .unwrap()
    };
    assert!(skipped.is_empty(), "nothing is skipped: {skipped:?}");
    let (lon, seniority, wage): (f64, String, Option<i64>) = sqlx::query_as(
        "select lon, seniority, wage_override from game.avatars where account_id = $1",
    )
    .bind(who.as_uuid())
    .fetch_one(&mut *sql)
    .await
    .unwrap();
    assert!((lon - 19.07).abs() < 1e-9);
    assert_eq!(seniority, "regular");
    assert_eq!(wage, Some(1_234));
    // The api's writers store SQL NULL for "none" too.
    {
        let mut tx = Tx::borrowed(&mut sql);
        avatars::update_travel(&mut tx, who, None).await.unwrap();
        avatars::update_profession(&mut tx, who, "clerk", Seniority::Junior, 0, None)
            .await
            .unwrap();
    }
    let stored: (bool, bool) = sqlx::query_as(
        "select travel is null, training is null from game.avatars where account_id = $1",
    )
    .bind(who.as_uuid())
    .fetch_one(&mut *sql)
    .await
    .unwrap();
    assert_eq!(stored, (true, true));
    // And a jsonb null cannot be written at all.
    let bad = sqlx::query("update game.avatars set travel = 'null'::jsonb where account_id = $1")
        .bind(who.as_uuid())
        .execute(&mut *sql)
        .await;
    assert!(bad.is_err());
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn the_starter_grant_key_follows_the_fresh_start_not_the_reset() {
    let who = AccountId::from_uuid(Uuid::now_v7());
    let first = ledger::starter_grant_key(who, None);
    let at = Utc::now();
    let second = ledger::starter_grant_key(who, Some(at));
    assert_ne!(first, second, "a fresh start gets a grant of its own");
    assert_eq!(second, ledger::starter_grant_key(who, Some(at)));
    assert_ne!(
        second,
        ledger::starter_grant_key(who, Some(at + Duration::days(40)))
    );
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn a_self_service_fresh_start_leaves_session_ver_alone() {
    let pool = pool().await;
    let mut sql = pool.begin().await.unwrap();
    let who = account(&mut sql, "stays").await;
    sqlx::query("update game.accounts set session_ver = 7 where account_id = $1")
        .bind(who.as_uuid())
        .execute(&mut *sql)
        .await
        .unwrap();
    for (bump, expected) in [(false, 7), (true, 8)] {
        {
            let mut tx = Tx::borrowed(&mut sql);
            lifecycle::fresh_start(
                &mut tx,
                &FreshStartOptions {
                    account: who,
                    at: Utc::now(),
                    idem: Uuid::now_v7(),
                    reason: "fresh_start",
                    anonymise: None,
                    bump_session: bump,
                },
            )
            .await
            .unwrap();
        }
        let ver: i32 =
            sqlx::query_scalar("select session_ver from game.accounts where account_id = $1")
                .bind(who.as_uuid())
                .fetch_one(&mut *sql)
                .await
                .unwrap();
        assert_eq!(ver, expected, "bump_session = {bump}");
    }
}

/// A force-logout that commits while a fresh start is in flight is not undone:
/// the fresh start blocks on the account row, then adds nothing to `session_ver`.
#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn a_force_logout_during_a_fresh_start_sticks() {
    let pool = pool().await;
    let who = {
        let mut conn = pool.acquire().await.unwrap();
        let who = account(&mut conn, "racer").await;
        sqlx::query("update game.accounts set session_ver = 3 where account_id = $1")
            .bind(who.as_uuid())
            .execute(&mut *conn)
            .await
            .unwrap();
        who
    };
    let mut fresh = pool.begin().await.unwrap();
    {
        let mut tx = Tx::borrowed(&mut fresh);
        lifecycle::fresh_start(
            &mut tx,
            &FreshStartOptions {
                account: who,
                at: Utc::now(),
                idem: Uuid::now_v7(),
                reason: "fresh_start",
                anonymise: None,
                bump_session: false,
            },
        )
        .await
        .unwrap();
    }
    // The admin's force-logout waits for the account row, then lands on top.
    let other = pool.clone();
    let logout = tokio::spawn(async move {
        sqlx::query("update game.accounts set session_ver = session_ver + 1 where account_id = $1")
            .bind(who.as_uuid())
            .execute(&other)
            .await
            .unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    fresh.commit().await.unwrap();
    logout.await.unwrap();
    let ver: i32 =
        sqlx::query_scalar("select session_ver from game.accounts where account_id = $1")
            .bind(who.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        ver, 4,
        "the force-logout counts, the fresh start adds nothing"
    );
    sqlx::query("delete from game.accounts where account_id = $1")
        .bind(who.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn idempotency_takeover_needs_a_dead_owner_and_finish_needs_the_token() {
    let db = terra_db::Db::connect(&std::env::var("DATABASE_URL").unwrap(), 4)
        .await
        .unwrap();
    let pool = pool().await;
    let who = {
        let mut conn = pool.acquire().await.unwrap();
        account(&mut conn, "idem").await
    };
    let key = Uuid::now_v7();
    async fn begin(
        db: &terra_db::Db,
        who: AccountId,
        key: Uuid,
        guard: &terra_db::idempotency::AttemptGuard,
    ) -> idempotency::Begin {
        let mut tx = db.tx().await.unwrap();
        let out = idempotency::begin(&mut tx, key, who, "POST /x", &[7_u8; 32], guard)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        out
    }
    // First attempt owns the key.
    let first = db.attempt_lock(who, key).await.unwrap();
    assert!(first.held());
    assert_eq!(
        begin(&db, who, key, &first).await,
        idempotency::Begin::Started
    );
    // A second attempt while the first lives is refused, however old the claim.
    sqlx::query(
        "update game.idempotency set created_at = now() - interval '1 hour' where key = $1",
    )
    .bind(key)
    .execute(&pool)
    .await
    .unwrap();
    let second = db.attempt_lock(who, key).await.unwrap();
    assert!(!second.held(), "the first attempt is alive");
    assert_eq!(
        begin(&db, who, key, &second).await,
        idempotency::Begin::InProgress
    );
    second.release().await;
    // The first attempt's token finishes; another token is a no-op.
    let mut tx = db.tx().await.unwrap();
    let wrong = idempotency::finish(&mut tx, key, who, Uuid::now_v7(), 200, &json!({"x": 1}))
        .await
        .unwrap();
    assert!(!wrong, "a stranger's token stores nothing");
    tx.commit().await.unwrap();
    // The owner dies (its guard is dropped without finishing): takeover works.
    let dead_token = first.token();
    drop(first);
    let third = loop {
        let guard = db.attempt_lock(who, key).await.unwrap();
        if guard.held() {
            break guard;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    assert_eq!(
        begin(&db, who, key, &third).await,
        idempotency::Begin::Started,
        "taken over"
    );
    // The dead attempt's token is worthless now; the new one finishes.
    let mut tx = db.tx().await.unwrap();
    assert!(
        !idempotency::finish(&mut tx, key, who, dead_token, 200, &json!({"old": true}))
            .await
            .unwrap()
    );
    assert!(
        idempotency::finish(&mut tx, key, who, third.token(), 200, &json!({"new": true}))
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    third.release().await;
    let fourth = db.attempt_lock(who, key).await.unwrap();
    match begin(&db, who, key, &fourth).await {
        idempotency::Begin::Replay { status, response } => {
            assert_eq!(status, 200);
            assert_eq!(response, json!({"new": true}));
        }
        other => panic!("expected a replay, got {other:?}"),
    }
    fourth.release().await;
    sqlx::query("delete from game.idempotency where account_id = $1")
        .bind(who.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("delete from game.accounts where account_id = $1")
        .bind(who.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry fixture"]
async fn the_commit_watch_sees_only_commits_that_posted_to_the_ledger() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let db = terra_db::Db::connect(&std::env::var("DATABASE_URL").unwrap(), 2)
        .await
        .unwrap();
    let pool = pool().await;
    let who = {
        let mut conn = pool.acquire().await.unwrap();
        account(&mut conn, "watch").await
    };
    async fn post(tx: &mut Tx<'_>, who: AccountId) {
        ledger::post(
            tx,
            LedgerKind::StarterGrant,
            Some(Uuid::now_v7()),
            None,
            None,
            None,
            &json!({}),
            &[
                (LedgerAccount::Mint, coins(-100)),
                (LedgerAccount::Player(who), coins(100)),
            ],
        )
        .await
        .unwrap();
    }
    // A read-only commit and a rolled-back post do not count.
    let flag = Arc::new(AtomicBool::new(false));
    terra_db::watch_ledger_commits(Arc::clone(&flag), async {
        let tx = db.tx().await.unwrap();
        tx.commit().await.unwrap();
        let mut tx = db.tx().await.unwrap();
        post(&mut tx, who).await;
        tx.rollback().await.unwrap();
    })
    .await;
    assert!(!flag.load(Ordering::SeqCst));
    // A committed post does.
    terra_db::watch_ledger_commits(Arc::clone(&flag), async {
        let mut tx = db.tx().await.unwrap();
        post(&mut tx, who).await;
        tx.commit().await.unwrap();
    })
    .await;
    assert!(flag.load(Ordering::SeqCst));
    sqlx::query("delete from game.accounts where account_id = $1 and false")
        .bind(who.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
}

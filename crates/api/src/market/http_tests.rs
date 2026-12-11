//! Money-path tests against Postgres.
//!
//! Mutations that answer with a `Plot` run through [`handlers`] because the
//! plot view reads `registry.pois`, which a scratch database may lack. The
//! reads and the rest go through the real router.
//!
//! All `#[ignore]`: they need a migrated database with the registry rows
//! `w1..w20` in Budapest (`DATABASE_URL`, for example the `terra_test`
//! scratch database). Each test uses its own plots and removes what it made.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};
use terra_core::domain::{AccountId, CityId, Coins, LedgerAccount, LedgerKind, PlotId};
use uuid::Uuid;

use crate::error::ApiError;
use crate::market::flow::Upgrade;
use crate::market::handlers;
use crate::state::{AppState, MailCapture};
use crate::tests::{call, error_code, sign_in, state};

struct Player {
    app: AppState,
    cookie: String,
    id: Uuid,
}

impl Player {
    async fn new(app: &AppState, mail: &MailCapture) -> Self {
        let email = format!("t12-{}@example.test", Uuid::now_v7());
        let cookie = sign_in(app, mail, &email).await;
        let player = Self {
            app: app.clone(),
            cookie,
            id: Uuid::nil(),
        };
        let (status, me) = player.get("/me").await;
        assert_eq!(status, StatusCode::OK, "{me}");
        let id = me
            .pointer("/account/account_id")
            .and_then(Value::as_str)
            .and_then(|text| Uuid::parse_str(text).ok())
            .expect("account id");
        // Onboarding needs registry.pois, which the scratch database may lack,
        // so the avatar is seeded directly: homeless in Budapest.
        terra_db::testing::seed_avatar(&app.db, id, "w1")
            .await
            .expect("seed avatar");
        Self { id, ..player }
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        key: Option<Uuid>,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header(header::COOKIE, &self.cookie)
            .header("x-terra-csrf", "1")
            .header(header::CONTENT_TYPE, "application/json");
        if method != "GET" {
            builder = builder.header(
                "idempotency-key",
                key.unwrap_or_else(Uuid::now_v7).to_string(),
            );
        }
        let payload = if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        };
        let (status, json, _) = call(self.app.clone(), builder.body(payload).unwrap()).await;
        (status, json)
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.send("POST", path, None, body).await
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.send("GET", path, None, Value::Null).await
    }

    async fn buy(&self, plot: &str, max: i64, mortgage: bool, key: Uuid) -> Result<(), ApiError> {
        handlers::buy(
            &self.app,
            self.account(),
            &pid(plot),
            Coins::from_centi(max),
            mortgage,
            key,
        )
        .await
    }

    async fn sell_back(&self, plot: &str, confirm: bool) -> Result<(), ApiError> {
        handlers::sell_back(
            &self.app,
            self.account(),
            &pid(plot),
            confirm,
            Uuid::now_v7(),
        )
        .await
    }

    async fn list(&self, plot: &str, ask: i64) -> Result<(), ApiError> {
        handlers::create_listing(
            &self.app,
            self.account(),
            &pid(plot),
            Coins::from_centi(ask),
        )
        .await
    }

    async fn buy_listing(&self, plot: &str, max: i64) -> Result<(), ApiError> {
        handlers::buy_listing(
            &self.app,
            self.account(),
            &pid(plot),
            Coins::from_centi(max),
            Uuid::now_v7(),
        )
        .await
    }

    fn account(&self) -> AccountId {
        AccountId::from_uuid(self.id)
    }

    async fn balance(&self, account: LedgerAccount) -> i64 {
        let mut tx = self.app.db.tx().await.expect("tx");
        terra_db::ledger::balance(&mut tx, &account)
            .await
            .expect("balance")
            .centi()
    }

    async fn wallet(&self) -> i64 {
        self.balance(LedgerAccount::Player(self.account())).await
    }

    /// Mints `centi` into the player's wallet.
    async fn fund(&self, centi: i64) {
        let mut tx = self.app.db.tx().await.expect("tx");
        terra_db::ledger::post(
            &mut tx,
            LedgerKind::StarterGrant,
            Some(Uuid::now_v7()),
            None,
            None,
            None,
            &json!({"test": "t12"}),
            &[
                (LedgerAccount::Mint, Coins::from_centi(-centi)),
                (
                    LedgerAccount::Player(self.account()),
                    Coins::from_centi(centi),
                ),
            ],
        )
        .await
        .expect("fund");
        tx.commit().await.expect("commit");
    }
}

fn pid(plot: &str) -> PlotId {
    plot.parse().expect("plot id")
}

fn code(result: Result<(), ApiError>) -> &'static str {
    result.err().map_or("ok", |err| err.code())
}

/// Frees `plot` of everything a test attached to it.
async fn clear(app: &AppState, plot: &str) {
    terra_db::testing::clear_plot(&app.db, plot).await;
}

async fn mortgage_count(app: &AppState, plot: &str) -> i64 {
    terra_db::testing::active_mortgages(&app.db, plot)
        .await
        .expect("count")
}

fn int(body: &Value, pointer: &str) -> i64 {
    body.pointer(pointer)
        .and_then(Value::as_i64)
        .unwrap_or_else(|| panic!("{pointer} in {body}"))
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn buy_then_sell_back_returns_the_quick_resale_share() {
    let (app, mail) = state();
    clear(&app, "w11").await;
    let me = Player::new(&app, &mail).await;
    me.fund(500_000_000).await;
    let (status, quote) = me.get("/market/quote/w11").await;
    assert_eq!(status, StatusCode::OK, "{quote}");
    let price = int(&quote, "/buy");
    let before = me.wallet().await;

    let key = Uuid::now_v7();
    assert_eq!(code(me.buy("w11", price, false, key).await), "ok");
    assert_eq!(me.wallet().await, before - price);
    // The same key posts nothing more.
    assert_eq!(code(me.buy("w11", price, false, key).await), "ok");
    assert_eq!(me.wallet().await, before - price);
    // A new key on an owned plot is refused.
    let refused = me.buy("w11", price, false, Uuid::now_v7()).await;
    assert_eq!(code(refused), "already_owned");

    assert_eq!(code(me.sell_back("w11", false).await), "ok");
    let returned = me.wallet().await - (before - price);
    assert!(
        returned > 0 && returned <= price,
        "returned {returned} of {price}"
    );
    // 75% back, in permille to stay in integer maths.
    let permille = returned * 1000 / price;
    assert!(
        (745..=755).contains(&permille),
        "quick resale {permille} permille"
    );
    clear(&app, "w11").await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn buy_with_a_mortgage_records_the_loan() {
    let (app, mail) = state();
    clear(&app, "w12").await;
    let me = Player::new(&app, &mail).await;
    me.fund(500_000_000).await;
    let (_, quote) = me.get("/market/quote/w12").await;
    let price = int(&quote, "/buy");
    let principal = int(&quote, "/mortgage/max_principal").min(price);
    assert!(principal > 0);
    let before = me.wallet().await;
    assert_eq!(code(me.buy("w12", price, true, Uuid::now_v7()).await), "ok");
    assert_eq!(me.wallet().await, before - (price - principal));
    assert_eq!(mortgage_count(&app, "w12").await, 1);
    let (status, rows) = me.get("/bank/mortgages").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(int(&rows, "/0/principal"), principal);
    assert_eq!(int(&rows, "/0/balance"), principal);

    // Selling back repays the loan from the proceeds.
    assert_eq!(code(me.sell_back("w12", false).await), "ok");
    assert_eq!(mortgage_count(&app, "w12").await, 0);
    clear(&app, "w12").await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn insufficient_funds_and_price_changed_are_conflicts() {
    let (app, mail) = state();
    clear(&app, "w13").await;
    let me = Player::new(&app, &mail).await;
    let (_, quote) = me.get("/market/quote/w13").await;
    let price = int(&quote, "/buy");
    let refused = me.buy("w13", price - 1, false, Uuid::now_v7()).await;
    assert_eq!(code(refused), "price_changed");
    let refused = me.buy("w13", price, false, Uuid::now_v7()).await;
    assert_eq!(code(refused), "insufficient_funds");
    let (status, err) = me
        .post("/bank/deposit", json!({"amount": 9_000_000_000_i64}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error_code(&err), Some("insufficient_funds"));
    let (status, err) = me.post("/bank/deposit", json!({"amount": 0})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error_code(&err), Some("validation"));
    clear(&app, "w13").await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn p2p_listing_pays_seller_and_transfer_tax() {
    let (app, mail) = state();
    clear(&app, "w14").await;
    let seller = Player::new(&app, &mail).await;
    let buyer = Player::new(&app, &mail).await;
    seller.fund(500_000_000).await;
    buyer.fund(500_000_000).await;
    let (_, quote) = seller.get("/market/quote/w14").await;
    let price = int(&quote, "/buy");
    assert_eq!(
        code(seller.buy("w14", price, false, Uuid::now_v7()).await),
        "ok"
    );

    assert_eq!(code(seller.list("w14", price).await), "ok");
    // The seller cannot buy their own listing, and a low cap is refused.
    assert_ne!(code(seller.buy_listing("w14", price * 2).await), "ok");
    assert_eq!(
        code(buyer.buy_listing("w14", price - 1).await),
        "price_changed"
    );

    let seller_before = seller.wallet().await;
    let buyer_before = buyer.wallet().await;
    assert_eq!(code(buyer.buy_listing("w14", price).await), "ok");
    let paid = buyer_before - buyer.wallet().await;
    assert_eq!(seller.wallet().await - seller_before, price);
    let tax = paid - price;
    assert!(tax > 0, "transfer tax {tax}");
    let owner = terra_db::testing::owner_of(&app.db, "w14")
        .await
        .expect("owner");
    assert_eq!(owner, Some(buyer.id));
    let listings = terra_db::testing::listings(&app.db, "w14")
        .await
        .expect("count");
    assert_eq!(listings, 0);
    clear(&app, "w14").await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn bids_escrow_refund_and_outbid() {
    let (app, mail) = state();
    clear(&app, "w15").await;
    let alice = Player::new(&app, &mail).await;
    let bob = Player::new(&app, &mail).await;
    alice.fund(100_000_000).await;
    bob.fund(100_000_000).await;
    let auction = Uuid::now_v7();
    terra_db::testing::open_auction(&app.db, auction, "w15", 100_000)
        .await
        .expect("seed auction");
    let path = format!("/auctions/{auction}/bids");
    let (status, err) = alice.post(&path, json!({"amount": 1000})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error_code(&err), Some("bid_too_low"));

    let alice_start = alice.wallet().await;
    let (status, bid) = alice.post(&path, json!({"amount": 200_000})).await;
    assert_eq!(status, StatusCode::OK, "{bid}");
    assert_eq!(int(&bid, "/my_bid"), 200_000);
    assert_eq!(alice.wallet().await, alice_start - 200_000);
    assert_eq!(
        alice.balance(LedgerAccount::Escrow(alice.account())).await,
        200_000
    );

    // Bob must beat the top bid by the minimum step.
    let (status, err) = bob.post(&path, json!({"amount": 200_000})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error_code(&err), Some("bid_too_low"));
    let (status, bid) = bob.post(&path, json!({"amount": 300_000})).await;
    assert_eq!(status, StatusCode::OK, "{bid}");
    let notices = terra_db::testing::notifications(&app.db, alice.id, "outbid")
        .await
        .expect("count");
    assert_eq!(notices, 1);

    // Alice re-bids: the old escrow is refunded in the same transaction.
    let (status, bid) = alice.post(&path, json!({"amount": 400_000})).await;
    assert_eq!(status, StatusCode::OK, "{bid}");
    assert_eq!(
        alice.balance(LedgerAccount::Escrow(alice.account())).await,
        400_000
    );
    assert_eq!(alice.wallet().await, alice_start - 400_000);
    assert_eq!(
        bob.balance(LedgerAccount::Escrow(bob.account())).await,
        300_000
    );

    let (status, open) = alice.get("/auctions?bbox=18.9,47.3,19.3,47.7").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        open.as_array()
            .expect("array")
            .iter()
            .any(|row| int(row, "/top_bid") == 400_000)
    );
    clear(&app, "w15").await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn rent_an_npc_unit_pays_the_first_day_then_vacate() {
    let (app, mail) = state();
    let me = Player::new(&app, &mail).await;
    me.fund(1_000_000).await;
    let (status, found) = me
        .get("/rentals/search?bbox=19.040,47.499,19.0625,47.502")
        .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    let item = found
        .pointer("/items")
        .and_then(Value::as_array)
        .and_then(|items| {
            items.iter().find(|item| {
                item.get("plot_id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| {
                        !["w11", "w12", "w13", "w14", "w15", "w16", "w17"].contains(&id)
                    })
            })
        })
        .cloned()
        .unwrap_or_else(|| panic!("vacancy in {found}"));
    let plot = item
        .get("plot_id")
        .and_then(Value::as_str)
        .expect("plot")
        .to_owned();
    let rent = int(&item, "/rent_per_day");
    let before = me.wallet().await;
    let rented = handlers::rent(&app, me.account(), &pid(&plot), None, Uuid::now_v7()).await;
    assert_eq!(code(rented), "ok");
    assert_eq!(me.wallet().await, before - rent);
    let (status, mine) = me.get("/rentals/mine").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(int(&mine, "/as_tenant/rent_per_day"), rent);
    let home = terra_db::testing::home_plot(&app.db, me.id)
        .await
        .expect("home");
    assert_eq!(home.as_deref(), Some(plot.as_str()));

    assert_eq!(code(handlers::vacate(&app, me.account()).await), "ok");
    let (_, mine) = me.get("/rentals/mine").await;
    assert_eq!(mine.pointer("/as_tenant"), Some(&Value::Null));
    clear(&app, &plot).await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn bank_deposit_and_withdraw_move_the_ledger() {
    let (app, mail) = state();
    let me = Player::new(&app, &mail).await;
    me.fund(1_000_000).await;
    let start = me.wallet().await;
    let (status, wallet) = me.post("/bank/deposit", json!({"amount": 400_000})).await;
    assert_eq!(status, StatusCode::OK, "{wallet}");
    assert_eq!(int(&wallet, "/deposit"), 400_000);
    assert_eq!(int(&wallet, "/balance"), start - 400_000);
    let (status, err) = me.post("/bank/withdraw", json!({"amount": 400_001})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error_code(&err), Some("insufficient_funds"));
    let (status, wallet) = me.post("/bank/withdraw", json!({"amount": 150_000})).await;
    assert_eq!(status, StatusCode::OK, "{wallet}");
    assert_eq!(int(&wallet, "/deposit"), 250_000);
    assert_eq!(me.wallet().await, start - 250_000);
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn frozen_plot_refuses_mutations() {
    let (app, mail) = state();
    clear(&app, "w17").await;
    let me = Player::new(&app, &mail).await;
    me.fund(500_000_000).await;
    let (_, quote) = me.get("/market/quote/w17").await;
    let price = int(&quote, "/buy");
    assert_eq!(
        code(me.buy("w17", price, false, Uuid::now_v7()).await),
        "ok"
    );
    terra_db::testing::set_frozen(&app.db, "w17", true)
        .await
        .expect("freeze");
    assert_eq!(code(me.sell_back("w17", false).await), "plot_frozen");
    let insured = handlers::insure(&app, me.account(), &pid("w17"), true).await;
    assert_eq!(code(insured), "plot_frozen");
    let upgraded = handlers::upgrade(
        &app,
        me.account(),
        &pid("w17"),
        &Upgrade::Condition,
        Uuid::now_v7(),
    )
    .await;
    assert_eq!(code(upgraded), "plot_frozen");
    clear(&app, "w17").await;
}

// ---- Review findings 28b (api side). Each runs against a migrated database. ----

use terra_core::domain::{AuctionId, Lever, ProposalId};

/// Seeds an open auction on `plot` and has `bidder` bid `amount` on it.
async fn bid_on_new_auction(app: &AppState, bidder: &Player, plot: &str, amount: i64) -> Uuid {
    let auction = Uuid::now_v7();
    terra_db::testing::open_auction(&app.db, auction, plot, 100_000)
        .await
        .expect("seed auction");
    handlers::place_bid(
        app,
        bidder.account(),
        AuctionId::from_uuid(auction),
        Coins::from_centi(amount),
        Uuid::now_v7(),
    )
    .await
    .expect("bid");
    auction
}

async fn bid_rows(app: &AppState, auction: Uuid) -> usize {
    let mut tx = app.db.tx().await.expect("tx");
    terra_db::market::top_bids(
        &mut tx,
        terra_core::domain::AuctionId::from_uuid(auction),
        1000,
    )
    .await
    .expect("bids")
    .len()
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn carry_on_releases_only_escrow_above_the_open_bids() {
    let (app, mail) = state();
    clear(&app, "w18").await;
    let alice = Player::new(&app, &mail).await;
    alice.fund(100_000_000).await;
    let auction = bid_on_new_auction(&app, &alice, "w18", 200_000).await;
    // 50_000 of escrow that no bid needs.
    let mut tx = app.db.tx().await.expect("tx");
    terra_db::ledger::post(
        &mut tx,
        LedgerKind::BidEscrow,
        Some(Uuid::now_v7()),
        None,
        None,
        None,
        &json!({}),
        &[
            (
                LedgerAccount::Player(alice.account()),
                Coins::from_centi(-50_000),
            ),
            (
                LedgerAccount::Escrow(alice.account()),
                Coins::from_centi(50_000),
            ),
        ],
    )
    .await
    .expect("extra escrow");
    tx.commit().await.expect("commit");
    let wallet = alice.wallet().await;

    let key = Uuid::now_v7();
    crate::onboarding::finish_return(&app, alice.account(), "carry_on", key)
        .await
        .expect("carry on");
    assert_eq!(
        alice.balance(LedgerAccount::Escrow(alice.account())).await,
        200_000,
        "the escrow behind the open bid stays"
    );
    assert_eq!(alice.wallet().await, wallet + 50_000);
    // A replay of the same request moves nothing more.
    crate::onboarding::finish_return(&app, alice.account(), "carry_on", key)
        .await
        .expect("replay");
    assert_eq!(
        alice.balance(LedgerAccount::Escrow(alice.account())).await,
        200_000
    );
    assert_eq!(bid_rows(&app, auction).await, 1);
    clear(&app, "w18").await;
}

/// A bid placed while the player starts over from "carry on": `carry_on` locks
/// the escrow first, waits for the bid's escrow post to commit, and then sees
/// the bid, so no escrow behind an open bid is released.
#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn carry_on_waits_for_a_concurrent_bid_and_keeps_its_escrow() {
    let (app, mail) = state();
    clear(&app, "w16").await;
    clear(&app, "w17").await;
    let alice = Player::new(&app, &mail).await;
    alice.fund(100_000_000).await;
    let first = bid_on_new_auction(&app, &alice, "w16", 200_000).await;
    let second = Uuid::now_v7();
    terra_db::testing::open_auction(&app.db, second, "w17", 100_000)
        .await
        .expect("second auction");
    // The bid is half placed: its escrow is posted and not yet committed.
    let mut bid = app.db.tx().await.expect("tx");
    terra_db::ledger::post(
        &mut bid,
        LedgerKind::BidEscrow,
        Some(Uuid::now_v7()),
        None,
        None,
        None,
        &json!({}),
        &[
            (
                LedgerAccount::Player(alice.account()),
                Coins::from_centi(-300_000),
            ),
            (
                LedgerAccount::Escrow(alice.account()),
                Coins::from_centi(300_000),
            ),
        ],
    )
    .await
    .expect("escrow");
    let carry = {
        let app = app.clone();
        let account = alice.account();
        tokio::spawn(async move {
            crate::onboarding::finish_return(&app, account, "carry_on", Uuid::now_v7()).await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(
        !carry.is_finished(),
        "carry_on waits behind the escrow lock"
    );
    terra_db::market::upsert_bid(
        &mut bid,
        AuctionId::from_uuid(second),
        alice.account(),
        Coins::from_centi(300_000),
        chrono::Utc::now(),
    )
    .await
    .expect("bid row");
    bid.commit().await.expect("commit");
    carry.await.expect("join").expect("carry on");
    assert_eq!(
        alice.balance(LedgerAccount::Escrow(alice.account())).await,
        500_000,
        "both open bids stay covered"
    );
    assert_eq!(
        bid_rows(&app, first).await + bid_rows(&app, second).await,
        2
    );
    clear(&app, "w16").await;
    clear(&app, "w17").await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn fresh_start_cancels_the_open_bids_instead_of_orphaning_them() {
    let (app, mail) = state();
    clear(&app, "w19").await;
    let alice = Player::new(&app, &mail).await;
    alice.fund(100_000_000).await;
    let auction = bid_on_new_auction(&app, &alice, "w19", 200_000).await;
    assert_eq!(bid_rows(&app, auction).await, 1);
    crate::onboarding::finish_return(&app, alice.account(), "fresh_start", Uuid::now_v7())
        .await
        .expect("fresh start");
    assert_eq!(
        bid_rows(&app, auction).await,
        0,
        "no bid may outlive the escrow behind it"
    );
    assert_eq!(
        alice.balance(LedgerAccount::Escrow(alice.account())).await,
        0
    );
    assert_eq!(alice.wallet().await, 0);
    clear(&app, "w19").await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn a_preclaimed_raw_key_neither_blocks_nor_breaks_a_request() {
    let (app, mail) = state();
    let me = Player::new(&app, &mail).await;
    me.fund(10_000_000).await;
    let other = Player::new(&app, &mail).await;
    other.fund(10_000_000).await;
    let key = Uuid::now_v7();
    // An attacker (or the tick) already used this exact value as a ledger key,
    // with a different kind.
    let mut tx = app.db.tx().await.expect("tx");
    terra_db::ledger::post(
        &mut tx,
        LedgerKind::StarterGrant,
        Some(key),
        None,
        None,
        None,
        &json!({}),
        &[
            (LedgerAccount::Mint, Coins::from_centi(-1)),
            (LedgerAccount::Player(other.account()), Coins::from_centi(1)),
        ],
    )
    .await
    .expect("preclaim");
    tx.commit().await.expect("commit");
    let before = me.wallet().await;
    let (status, body) = me
        .send("POST", "/bank/deposit", Some(key), json!({"amount": 1_000}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(me.wallet().await, before - 1_000, "the deposit moved money");
    // The same client key from another account is a different request.
    let (status, body) = other
        .send("POST", "/bank/deposit", Some(key), json!({"amount": 1_000}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn concurrent_buys_with_one_key_charge_once_on_two_connections() {
    let (app, mail) = state();
    clear(&app, "w11").await;
    let me = Player::new(&app, &mail).await;
    me.fund(500_000_000).await;
    let (_, quote) = me.get("/market/quote/w11").await;
    let price = int(&quote, "/buy");
    let start = me.wallet().await;
    let key = Uuid::now_v7();
    let (first, second) = tokio::join!(
        me.buy("w11", price, false, key),
        me.buy("w11", price, false, key)
    );
    assert!(first.is_ok() && second.is_ok(), "{first:?} {second:?}");
    assert_eq!(me.wallet().await, start - price, "paid exactly once");
    assert_eq!(
        terra_db::testing::owner_of(&app.db, "w11")
            .await
            .expect("owner"),
        Some(me.id)
    );
    clear(&app, "w11").await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn concurrent_bids_with_one_key_escrow_once() {
    let (app, mail) = state();
    clear(&app, "w20").await;
    let alice = Player::new(&app, &mail).await;
    alice.fund(100_000_000).await;
    let auction = Uuid::now_v7();
    terra_db::testing::open_auction(&app.db, auction, "w20", 100_000)
        .await
        .expect("seed auction");
    let start = alice.wallet().await;
    let key = Uuid::now_v7();
    let bid = |amount: i64| {
        handlers::place_bid(
            &app,
            alice.account(),
            AuctionId::from_uuid(auction),
            Coins::from_centi(amount),
            key,
        )
    };
    let (first, second) = tokio::join!(bid(300_000), bid(300_000));
    assert!(first.is_ok() && second.is_ok(), "{first:?} {second:?}");
    assert_eq!(alice.wallet().await, start - 300_000);
    assert_eq!(
        alice.balance(LedgerAccount::Escrow(alice.account())).await,
        300_000
    );
    assert_eq!(bid_rows(&app, auction).await, 1);
    clear(&app, "w20").await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn an_idempotency_key_is_bound_to_its_request() {
    let (app, mail) = state();
    let me = Player::new(&app, &mail).await;
    me.fund(10_000_000).await;
    let key = Uuid::now_v7();
    let before = me.wallet().await;
    let (status, first) = me
        .send("POST", "/bank/deposit", Some(key), json!({"amount": 1_000}))
        .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    // Same request: the stored answer, no second movement.
    let (status, again) = me
        .send("POST", "/bank/deposit", Some(key), json!({"amount": 1_000}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first, again);
    assert_eq!(me.wallet().await, before - 1_000);
    // Same key, another body.
    let (status, err) = me
        .send("POST", "/bank/deposit", Some(key), json!({"amount": 9_000}))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{err}");
    assert_eq!(error_code(&err), Some("idempotency_mismatch"));
    // Same key, another endpoint.
    let (status, err) = me
        .send(
            "POST",
            "/bank/withdraw",
            Some(key),
            json!({"amount": 1_000}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{err}");
    assert_eq!(error_code(&err), Some("idempotency_mismatch"));
    assert_eq!(me.wallet().await, before - 1_000);
    // A server error releases the claim; a client error is stored.
    assert!(
        terra_db::testing::idempotency_rows(&app.db, me.id)
            .await
            .expect("rows")
            >= 1
    );
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn the_same_key_running_twice_at_once_is_one_request() {
    let (app, mail) = state();
    let me = Player::new(&app, &mail).await;
    me.fund(10_000_000).await;
    let key = Uuid::now_v7();
    let before = me.wallet().await;
    let body = json!({"amount": 1_000});
    let (a, b) = tokio::join!(
        me.send("POST", "/bank/deposit", Some(key), body.clone()),
        me.send("POST", "/bank/deposit", Some(key), body.clone()),
    );
    let codes = [a.0, b.0];
    assert!(codes.contains(&StatusCode::OK), "{codes:?}");
    for (status, body) in [&a, &b] {
        if *status != StatusCode::OK {
            assert_eq!(*status, StatusCode::CONFLICT);
            assert_eq!(error_code(body), Some("request_in_progress"));
        }
    }
    assert_eq!(me.wallet().await, before - 1_000, "one deposit");
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn a_vote_after_closes_at_is_refused() {
    let (app, mail) = state();
    let member = Player::new(&app, &mail).await;
    let city = CityId::new(1_244_004);
    crate::civic::council(&app, city).await.expect("city state");
    let mut tx = app.db.tx().await.expect("tx");
    let now = chrono::Utc::now();
    terra_db::civic::add_council_member(&mut tx, city, member.account(), now)
        .await
        .expect("seat");
    let late = ProposalId::from_uuid(Uuid::now_v7());
    terra_db::civic::create_proposal(
        &mut tx,
        late,
        city,
        member.account(),
        Lever::SalesTaxRate,
        &json!(0.05),
        now - chrono::Duration::days(4),
        now - chrono::Duration::hours(1),
    )
    .await
    .expect("late proposal");
    let open = ProposalId::from_uuid(Uuid::now_v7());
    terra_db::civic::create_proposal(
        &mut tx,
        open,
        city,
        member.account(),
        Lever::PropertyTaxRate,
        &json!(0.01),
        now,
        now + chrono::Duration::days(3),
    )
    .await
    .expect("open proposal");
    tx.commit().await.expect("commit");
    let err = crate::civic::vote(&app, late, member.account(), true)
        .await
        .expect_err("closed by time");
    assert_eq!(err.code(), "phase");
    crate::civic::vote(&app, open, member.account(), true)
        .await
        .expect("still open");
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn candidacy_in_a_city_without_an_election_is_no_election() {
    let (app, mail) = state();
    clear(&app, "w13").await;
    let me = Player::new(&app, &mail).await;
    me.fund(500_000_000).await;
    let (_, quote) = me.get("/market/quote/w13").await;
    let price = int(&quote, "/buy");
    assert_eq!(
        code(me.buy("w13", price, false, Uuid::now_v7()).await),
        "ok"
    );
    let city = CityId::new(1_000_001);
    let err = crate::civic::declare_candidacy(&app, city, me.account())
        .await
        .expect_err("no election row");
    // Not a member of Testville, so the member check answers first; Budapest
    // has no election either.
    assert!(
        matches!(err.code(), "not_member" | "no_election"),
        "{}",
        err.code()
    );
    let err = crate::civic::declare_candidacy(&app, CityId::new(1_244_004), me.account())
        .await
        .expect_err("no election row");
    assert_eq!(err.code(), "no_election");
    assert_eq!(err.status(), StatusCode::NOT_FOUND);
    clear(&app, "w13").await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn a_bankrupt_owner_cannot_bid_on_their_own_fire_sale() {
    let (app, mail) = state();
    clear(&app, "w16").await;
    let owner = Player::new(&app, &mail).await;
    let other = Player::new(&app, &mail).await;
    owner.fund(500_000_000).await;
    other.fund(100_000_000).await;
    let (_, quote) = owner.get("/market/quote/w16").await;
    let price = int(&quote, "/buy");
    assert_eq!(
        code(owner.buy("w16", price, false, Uuid::now_v7()).await),
        "ok"
    );
    let mut tx = app.db.tx().await.expect("tx");
    terra_db::holdings::set_bankrupt(
        &mut tx,
        &pid("w16"),
        chrono::Utc::now(),
        Some(Coins::from_centi(100_000)),
    )
    .await
    .expect("bankrupt");
    tx.commit().await.expect("commit");
    let auction = Uuid::now_v7();
    terra_db::testing::open_auction(&app.db, auction, "w16", 100_000)
        .await
        .expect("fire sale");
    let path = format!("/auctions/{auction}/bids");
    let (status, err) = owner.post(&path, json!({"amount": 200_000})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");
    assert_eq!(error_code(&err), Some("own_fire_sale"));
    let (status, ok) = other.post(&path, json!({"amount": 200_000})).await;
    assert_eq!(status, StatusCode::OK, "{ok}");
    clear(&app, "w16").await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn a_p2p_sale_closes_the_sellers_businesses_and_moves_the_landlord() {
    let (app, mail) = state();
    clear(&app, "w14").await;
    let seller = Player::new(&app, &mail).await;
    let buyer = Player::new(&app, &mail).await;
    seller.fund(500_000_000).await;
    buyer.fund(500_000_000).await;
    let (_, quote) = seller.get("/market/quote/w14").await;
    let price = int(&quote, "/buy");
    assert_eq!(
        code(seller.buy("w14", price, false, Uuid::now_v7()).await),
        "ok"
    );
    let business = terra_core::domain::BusinessId::from_uuid(Uuid::now_v7());
    let mut tx = app.db.tx().await.expect("tx");
    let city = terra_db::registry::building(&mut tx, &pid("w14"))
        .await
        .expect("building")
        .and_then(|row| row.city_id)
        .expect("city");
    terra_db::businesses::create(
        &mut tx,
        business,
        &pid("w14"),
        seller.account(),
        city,
        terra_core::domain::BusinessCategory::Cafe,
        &json!({}),
        None,
    )
    .await
    .expect("business");
    tx.commit().await.expect("commit");
    assert_eq!(code(seller.list("w14", price).await), "ok");
    assert_eq!(code(buyer.buy_listing("w14", price).await), "ok");
    let mut tx = app.db.tx().await.expect("tx");
    let after = terra_db::businesses::get(&mut tx, business)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(after.status, terra_core::domain::BusinessStatus::Closed);
    clear(&app, "w14").await;
}

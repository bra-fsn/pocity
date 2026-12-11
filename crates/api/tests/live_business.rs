//! Business and avatar routes against Postgres.
//!
//! The unit tests swap the business store for an in-memory world, so the
//! `terra-db` adapter is only built in the library proper. These tests run it
//! through the real router. `#[ignore]`: they need `DATABASE_URL` (the
//! `terra_test` scratch database) with the registry rows `w1..w20`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use terra_api::AppState;
use terra_api::state::MailCapture;
use terra_core::domain::{AccountId, Coins, LedgerAccount, LedgerKind};
use tower::ServiceExt;
use uuid::Uuid;

fn database_url() -> String {
    std::env::var("DATABASE_URL").expect("DATABASE_URL")
}

async fn call(
    app: &AppState,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    key: Option<Uuid>,
    body: Value,
) -> (StatusCode, Value, String) {
    let mut builder = Request::builder()
        .method(method)
        .uri(format!("/api/v1{path}"))
        .header("x-terra-csrf", "1")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    if method != "GET" && !path.starts_with("/auth/") {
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
    let response = terra_api::app(app.clone())
        .oneshot(builder.body(payload).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json, set_cookie)
}

struct Player {
    app: AppState,
    cookie: String,
    id: Uuid,
}

impl Player {
    async fn new(app: &AppState, mail: &MailCapture) -> Self {
        let email = format!("live-{}@example.test", Uuid::now_v7());
        let (status, _, _) = call(
            app,
            "POST",
            "/auth/magic-link",
            None,
            None,
            json!({"email": email, "locale": "en"}),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let messages = mail.messages();
        let token = messages
            .last()
            .expect("mail")
            .body
            .split("token=")
            .nth(1)
            .and_then(|rest| rest.split('&').next())
            .expect("token")
            .to_owned();
        let response = terra_api::app(app.clone())
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/auth/callback?token={token}&locale=en"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .expect("cookie")
            .to_owned();
        let (_, me, _) = call(app, "GET", "/me", Some(&cookie), None, Value::Null).await;
        let id = me
            .pointer("/account/account_id")
            .and_then(Value::as_str)
            .and_then(|text| Uuid::parse_str(text).ok())
            .expect("account id");
        terra_db::testing::seed_avatar(&app.db, id, "w1")
            .await
            .expect("avatar");
        Self {
            app: app.clone(),
            cookie,
            id,
        }
    }

    async fn fund(&self, centi: i64) {
        let account = AccountId::from_uuid(self.id);
        let mut tx = self.app.db.tx().await.unwrap();
        terra_db::ledger::post(
            &mut tx,
            LedgerKind::StarterGrant,
            Some(Uuid::now_v7()),
            None,
            None,
            None,
            &json!({}),
            &[
                (LedgerAccount::Mint, Coins::from_centi(-centi)),
                (LedgerAccount::Player(account), Coins::from_centi(centi)),
            ],
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }

    async fn wallet(&self) -> i64 {
        let mut tx = self.app.db.tx().await.unwrap();
        terra_db::ledger::balance(
            &mut tx,
            &LedgerAccount::Player(AccountId::from_uuid(self.id)),
        )
        .await
        .unwrap()
        .centi()
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let (status, json, _) = call(&self.app, "POST", path, Some(&self.cookie), None, body).await;
        (status, json)
    }
}

fn app() -> (AppState, MailCapture) {
    let mail = MailCapture::default();
    let app = AppState::for_tests(&database_url(), mail.clone()).expect("state");
    (app, mail)
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry rows w1..w20"]
async fn concurrent_travel_requests_pay_one_fare() {
    let (app, mail) = app();
    let me = Player::new(&app, &mail).await;
    me.fund(10_000_000).await;
    let start = me.wallet().await;
    let body = json!({"to_city_id": 1_000_001, "mode": "bus"});
    // Two different keys: only the avatar row lock keeps the second one out.
    let (a, b) = tokio::join!(
        me.post("/avatar/travel", body.clone()),
        me.post("/avatar/travel", body.clone()),
    );
    let ok = [a.0, b.0].iter().filter(|s| **s == StatusCode::OK).count();
    assert_eq!(ok, 1, "{a:?} {b:?}");
    let loser = if a.0 == StatusCode::OK { &b } else { &a };
    assert_eq!(loser.0, StatusCode::CONFLICT, "{loser:?}");
    let spent = start - me.wallet().await;
    assert!(spent > 0, "the fare was charged");
    // The same request again with its own key is refused while travelling.
    let (status, _) = me.post("/avatar/travel", body).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(start - me.wallet().await, spent, "no second fare");
}

#[tokio::test]
#[ignore = "needs DATABASE_URL and the registry rows w1..w20"]
async fn travel_with_a_replayed_key_pays_once() {
    let (app, mail) = app();
    let me = Player::new(&app, &mail).await;
    me.fund(10_000_000).await;
    let start = me.wallet().await;
    let key = Uuid::now_v7();
    let body = json!({"to_city_id": 1_000_001, "mode": "bus"});
    let (first, ..) = call(
        &app,
        "POST",
        "/avatar/travel",
        Some(&me.cookie),
        Some(key),
        body.clone(),
    )
    .await;
    let (second, ..) = call(
        &app,
        "POST",
        "/avatar/travel",
        Some(&me.cookie),
        Some(key),
        body,
    )
    .await;
    assert_eq!(first, StatusCode::OK);
    assert_eq!(
        second,
        StatusCode::OK,
        "a replay answers with the stored response"
    );
    let spent = start - me.wallet().await;
    assert!(spent > 0);
}

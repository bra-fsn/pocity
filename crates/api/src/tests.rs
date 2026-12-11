//! Router tests. Database cases are `#[ignore]` and need `DATABASE_URL`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use uuid::Uuid;

use crate::state::{AppState, MailCapture};
use crate::store;

pub(crate) fn database_url() -> String {
    let raw = std::env::var("DATABASE_URL").unwrap_or_else(|_| {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.env"))
            .unwrap_or_default();
        text.lines()
            .find_map(|line| {
                let rest = line.trim().strip_prefix("DATABASE_URL=")?;
                Some(rest.trim_matches('"').to_owned())
            })
            .unwrap_or_else(|| String::from("postgres://terra_app:terra_app@127.0.0.1:5432/terra"))
    });
    raw.replace("@postgres:", "@127.0.0.1:")
        .replace("@postgres/", "@127.0.0.1/")
}

pub(crate) fn state() -> (AppState, MailCapture) {
    let mail = MailCapture::default();
    let app = AppState::for_tests(&database_url(), mail.clone()).expect("test state");
    (app, mail)
}

pub(crate) async fn call(app: AppState, request: Request<Body>) -> (StatusCode, Value, String) {
    let response = crate::app(app).oneshot(request).await.expect("oneshot");
    let status = response.status();
    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, json, cookie)
}

pub(crate) fn error_code(body: &Value) -> Option<&str> {
    body.pointer("/error/code").and_then(Value::as_str)
}

#[tokio::test]
async fn missing_session_is_unauthorized() {
    let (app, _) = state();
    let (status, body, _) = call(
        app,
        Request::builder()
            .uri("/api/v1/me")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(error_code(&body), Some("unauthorized"));
    assert_eq!(
        body.pointer("/error/key").and_then(Value::as_str),
        Some("err.unauthorized")
    );
}

#[tokio::test]
async fn csrf_rejects_a_mutation() {
    let (app, _) = state();
    let (status, body, _) = call(
        app,
        Request::builder()
            .method("POST")
            .uri("/api/v1/auth/magic-link")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"email":"a@example.com","locale":"en"}"#))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(error_code(&body), Some("forbidden"));
    assert_eq!(
        body.pointer("/error/key").and_then(Value::as_str),
        Some("err.forbidden")
    );
}

#[tokio::test]
async fn validation_error_names_the_field() {
    let (app, _) = state();
    let (status, body, _) = call(
        app,
        Request::builder()
            .method("POST")
            .uri("/api/v1/auth/magic-link")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-terra-csrf", "1")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error_code(&body), Some("validation"));
    assert_eq!(
        body.pointer("/error/params/field").and_then(Value::as_str),
        Some("body")
    );
}

#[tokio::test]
async fn rate_limit_returns_429() {
    let (app, _) = state();
    let mut saw_limit = false;
    for _ in 0..15 {
        let (status, body, _) = call(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/magic-link")
                .header("x-real-ip", "203.0.113.10")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            assert_eq!(error_code(&body), Some("rate_limited"));
            assert!(body.pointer("/error/params/retry_after").is_some());
            saw_limit = true;
            break;
        }
    }
    assert!(saw_limit, "burst of 10 should reject the later posts");
}

#[tokio::test]
#[ignore = "needs the compose database"]
async fn idempotent_replay_returns_the_stored_body() {
    let (app, mail) = state();
    let cookie = sign_in(
        &app,
        &mail,
        &format!("t11-replay-{}@example.com", Uuid::now_v7()),
    )
    .await;
    let key = Uuid::now_v7();
    let body = onboarding_body(19.0408, 47.4979);
    let first = post_onboarding(app.clone(), &cookie, key, &body).await;
    let second = post_onboarding(app, &cookie, key, &body).await;
    assert_eq!(first.0, second.0);
    assert_eq!(first.1, second.1);
    assert_ne!(first.0, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
#[ignore = "needs the compose database and the city registry"]
async fn magic_link_then_homeless_onboarding() {
    let (app, mail) = state();
    let email = format!("t11-{}@example.com", Uuid::now_v7());
    let cookie = sign_in(&app, &mail, &email).await;
    let (status, me, _) = call(
        app.clone(),
        Request::builder()
            .uri("/api/v1/me")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me.get("onboarded").and_then(Value::as_bool), Some(false));
    let (status, onboarded, _) = post_onboarding(
        app.clone(),
        &cookie,
        Uuid::now_v7(),
        &onboarding_body(19.0408, 47.4979),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{onboarded}");
    let grant = app
        .config
        .current()
        .bundle()
        .economy
        .starter_grant_coins()
        .expect("starter grant")
        .centi();
    assert_eq!(
        onboarded.pointer("/wallet/balance").and_then(Value::as_i64),
        Some(grant)
    );
    assert!(onboarded.pointer("/avatar/workplace").is_some());
    assert_ne!(
        onboarded.pointer("/avatar/workplace"),
        Some(&Value::Null),
        "barista in Budapest should find a cafe"
    );
    let account = me
        .pointer("/account/account_id")
        .and_then(Value::as_str)
        .expect("account");
    cleanup(&app, account).await;
}

pub(crate) fn onboarding_body(lon: f64, lat: f64) -> String {
    format!(
        r#"{{"name_parts":{{"adj":"sunny","noun":"bear"}},"profession":"barista","hobbies":["reading"],"lon":{lon},"lat":{lat},"home":{{"type":"homeless"}}}}"#
    )
}

pub(crate) async fn sign_in(app: &AppState, mail: &MailCapture, email: &str) -> String {
    let (status, _, _) = call(
        app.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/v1/auth/magic-link")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-terra-csrf", "1")
            .header("x-real-ip", email)
            .body(Body::from(format!(
                r#"{{"email":"{email}","locale":"en"}}"#
            )))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let messages = mail.messages();
    let body = &messages.last().expect("captured mail").body;
    let token = body
        .split("token=")
        .nth(1)
        .and_then(|rest| rest.split('&').next())
        .expect("token in mail");
    let (status, _, cookie) = call(
        app.clone(),
        Request::builder()
            .uri(format!("/api/v1/auth/callback?token={token}&locale=en"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    cookie.split(';').next().expect("cookie").to_owned()
}

async fn post_onboarding(
    app: AppState,
    cookie: &str,
    key: Uuid,
    body: &str,
) -> (StatusCode, Value, String) {
    call(
        app,
        Request::builder()
            .method("POST")
            .uri("/api/v1/onboarding")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, cookie)
            .header("x-terra-csrf", "1")
            .header("idempotency-key", key.to_string())
            .body(Body::from(body.to_owned()))
            .unwrap(),
    )
    .await
}

async fn cleanup(app: &AppState, account: &str) {
    let Ok(id) = Uuid::parse_str(account) else {
        return;
    };
    terra_db::testing::cleanup_avatar(&app.db, id).await;
    let _ = Duration::from_millis(1);
    let _ = store::schema_ready(&app.db).await;
}

fn magic_link_request(body: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/api/v1/auth/magic-link")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-terra-csrf", "1")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn magic_link_rejects_a_foreign_next() {
    let (app, mail) = state();
    for next in [
        "https://evil.example/",
        "//evil.example",
        "/admin/",
        "/\\\\evil.example",
    ] {
        let body = serde_json::json!({"email": "a@example.com", "locale": "en", "next": next});
        let (status, body, _) = call(app.clone(), magic_link_request(&body.to_string())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{next}");
        assert_eq!(error_code(&body), Some("validation"));
        assert_eq!(
            body.pointer("/error/params/field").and_then(Value::as_str),
            Some("next")
        );
    }
    assert!(mail.messages().is_empty());
}

#[tokio::test]
#[ignore = "needs a database with the login_tokens.next migration"]
async fn magic_link_callback_redirects_to_next() {
    let (app, mail) = state();
    for (next, expect) in [
        (Some("/business/"), "/business/"),
        (Some("/?plot=x"), "/?plot=x"),
        (None, "/"),
    ] {
        let email = format!("next-{}@example.com", Uuid::now_v7());
        let mut body = serde_json::json!({"email": email, "locale": "en"});
        if let Some(next) = next {
            body["next"] = next.into();
        }
        let (status, _, _) = call(app.clone(), magic_link_request(&body.to_string())).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let messages = mail.messages();
        let text = &messages.last().unwrap().body;
        let token = text
            .split("token=")
            .nth(1)
            .and_then(|rest| rest.split(['&', '\n', ' ']).next())
            .unwrap();
        let response = crate::app(app.clone())
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/auth/callback?token={token}&locale=en"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FOUND);
        let location = response.headers().get(header::LOCATION).unwrap();
        assert_eq!(location.to_str().unwrap(), expect);
    }
}

async fn account_of(app: &AppState, cookie: &str) -> Uuid {
    let (_, me, _) = call(
        app.clone(),
        Request::builder()
            .uri("/api/v1/me")
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    me.pointer("/account/account_id")
        .and_then(Value::as_str)
        .and_then(|text| Uuid::parse_str(text).ok())
        .expect("account id")
}

async fn credit(app: &AppState, account: Uuid, centi: i64) {
    use terra_core::domain::{AccountId, Coins, LedgerAccount, LedgerKind};
    let mut tx = app.db.tx().await.expect("tx");
    terra_db::ledger::post(
        &mut tx,
        LedgerKind::StarterGrant,
        Some(Uuid::now_v7()),
        None,
        None,
        None,
        &serde_json::json!({}),
        &[
            (LedgerAccount::Mint, Coins::from_centi(-centi)),
            (
                LedgerAccount::Player(AccountId::from_uuid(account)),
                Coins::from_centi(centi),
            ),
        ],
    )
    .await
    .expect("credit");
    tx.commit().await.expect("commit");
}

fn onboarding_with(home: &str) -> String {
    format!(
        r#"{{"name_parts":{{"adj":"sunny","noun":"bear"}},"profession":"barista","hobbies":["reading"],"lon":19.0408,"lat":47.4979,"home":{home}}}"#
    )
}

fn wallet_of(body: &Value) -> i64 {
    body.pointer("/wallet/balance")
        .and_then(Value::as_i64)
        .expect("wallet balance")
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn onboarding_with_rent_posts_the_grant_first_and_replays_cleanly() {
    let (app, mail) = state();
    let email = format!("t28-rent-{}@example.com", Uuid::now_v7());
    let cookie = sign_in(&app, &mail, &email).await;
    let account = account_of(&app, &cookie).await;
    let grant = app
        .config
        .current()
        .bundle()
        .economy
        .starter_grant_coins()
        .expect("grant")
        .centi();
    // Not every apartment has a vacant unit today: take the first that does.
    let mut found = None;
    for number in 1..=10 {
        let key = Uuid::now_v7();
        let body = onboarding_with(&format!(r#"{{"type":"rent","plot_id":"w{number}"}}"#));
        let (status, first, _) = post_onboarding(app.clone(), &cookie, key, &body).await;
        if status == StatusCode::OK {
            found = Some((key, body, first, format!("w{number}")));
            break;
        }
        assert_eq!(error_code(&first), Some("not_for_sale"), "{first}");
    }
    let (key, body, first, plot) = found.expect("one apartment has a vacant unit");
    let after_rent = wallet_of(&first);
    assert!(
        after_rent < grant && after_rent > 0,
        "rent came out of the grant"
    );
    assert_eq!(
        first.pointer("/avatar/housing"),
        Some(&Value::from("renter"))
    );
    // The same request again: the stored answer, one grant, one rent.
    let (status, second, _) = post_onboarding(app.clone(), &cookie, key, &body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first, second);
    let mut tx = app.db.tx().await.expect("tx");
    let entries = terra_db::ledger::entries_for(
        &mut tx,
        &terra_core::domain::LedgerAccount::Player(terra_core::domain::AccountId::from_uuid(
            account,
        )),
        None,
        50,
    )
    .await
    .expect("entries");
    let grants = entries
        .iter()
        .filter(|row| row.kind == terra_core::domain::LedgerKind::StarterGrant)
        .count();
    assert_eq!(grants, 1);
    cleanup_home(&app, &plot, account).await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn onboarding_with_buy_works_and_a_reset_mints_no_second_grant() {
    let (app, mail) = state();
    let email = format!("t28-buy-{}@example.com", Uuid::now_v7());
    let cookie = sign_in(&app, &mail, &email).await;
    let account = account_of(&app, &cookie).await;
    terra_db::testing::clear_plot(&app.db, "w12").await;
    let grant = app
        .config
        .current()
        .bundle()
        .economy
        .starter_grant_coins()
        .expect("grant")
        .centi();
    credit(&app, account, 500_000_000).await;
    let body = onboarding_with(r#"{"type":"buy","plot_id":"w12","mortgage":false}"#);
    let (status, done, _) = post_onboarding(app.clone(), &cookie, Uuid::now_v7(), &body).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done.pointer("/avatar/housing"), Some(&Value::from("owner")));
    assert!(wallet_of(&done) < 500_000_000 + grant);
    assert_eq!(
        terra_db::testing::owner_of(&app.db, "w12")
            .await
            .expect("owner"),
        Some(account)
    );
    // Reset onboarding, then go through it again as a homeless player: the
    // grant is keyed per account, so the wallet does not grow by another one.
    let wallet_before = wallet_of(&done);
    let mut tx = app.db.tx().await.expect("tx");
    terra_db::lifecycle::reset_onboarding(
        &mut tx,
        terra_core::domain::AccountId::from_uuid(account),
        chrono::Utc::now(),
    )
    .await
    .expect("reset");
    tx.commit().await.expect("commit");
    let (status, again, _) = post_onboarding(
        app.clone(),
        &cookie,
        Uuid::now_v7(),
        &onboarding_with(r#"{"type":"homeless"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(wallet_of(&again), wallet_before, "no second starter grant");
    terra_db::testing::clear_plot(&app.db, "w12").await;
    cleanup_home(&app, "w12", account).await;
}

#[tokio::test]
#[ignore = "needs a migrated database with the w* registry rows"]
async fn a_fresh_start_gets_a_new_grant_so_the_next_onboarding_can_rent() {
    use terra_core::domain::{AccountId, LedgerAccount, LedgerKind};

    let (app, mail) = state();
    let email = format!("t28c-fresh-{}@example.com", Uuid::now_v7());
    let cookie = sign_in(&app, &mail, &email).await;
    let account = account_of(&app, &cookie).await;
    let grant = app
        .config
        .current()
        .bundle()
        .economy
        .starter_grant_coins()
        .expect("grant")
        .centi();
    let (status, first, _) = post_onboarding(
        app.clone(),
        &cookie,
        Uuid::now_v7(),
        &onboarding_with(r#"{"type":"homeless"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(wallet_of(&first), grant);
    // Start over: the wallet is burned, the session stays.
    crate::onboarding::finish_return(
        &app,
        AccountId::from_uuid(account),
        "fresh_start",
        Uuid::now_v7(),
    )
    .await
    .expect("fresh start");
    let mut rented = None;
    for number in 1..=10 {
        let body = onboarding_with(&format!(r#"{{"type":"rent","plot_id":"w{number}"}}"#));
        let (status, again, _) = post_onboarding(app.clone(), &cookie, Uuid::now_v7(), &body).await;
        if status == StatusCode::OK {
            rented = Some((again, format!("w{number}")));
            break;
        }
        assert_eq!(error_code(&again), Some("not_for_sale"), "{again}");
    }
    let (again, plot) = rented.expect("one apartment has a vacant unit");
    let wallet = wallet_of(&again);
    assert!(
        wallet > 0 && wallet < grant,
        "rent came out of a new grant: {wallet}"
    );
    let mut tx = app.db.tx().await.expect("tx");
    let entries = terra_db::ledger::entries_for(
        &mut tx,
        &LedgerAccount::Player(AccountId::from_uuid(account)),
        None,
        50,
    )
    .await
    .expect("entries");
    let grants = entries
        .iter()
        .filter(|row| row.kind == LedgerKind::StarterGrant)
        .count();
    assert_eq!(grants, 2, "one grant per life");
    cleanup_home(&app, &plot, account).await;
}

async fn cleanup_home(app: &AppState, plot: &str, account: Uuid) {
    terra_db::testing::clear_plot(&app.db, plot).await;
    cleanup(app, &account.to_string()).await;
}

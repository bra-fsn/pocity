//! Market, auction, rental, holding, and bank routes.
//!
//! Paths from the API contract, all behind a session:
//! - `GET /market/quote/{plot_id}`
//! - `POST /market/buy`
//! - `POST /market/sell-back`
//! - `POST /market/listings`
//! - `DELETE /market/listings/{plot_id}`
//! - `POST /market/listings/{plot_id}/buy`
//! - `GET /auctions`
//! - `POST /auctions/{id}/bids`
//! - `GET /rentals/search`
//! - `POST /rentals/rent`
//! - `POST /rentals/vacate`
//! - `POST /rentals/list`
//! - `DELETE /rentals/{rental_id}`
//! - `POST /holdings/{plot_id}/upgrade`
//! - `POST /holdings/{plot_id}/repair`
//! - `POST /holdings/{plot_id}/insurance`
//! - `POST /bank/deposit`
//! - `POST /bank/withdraw`
//! - `GET /holdings`
//! - `GET /rentals/mine`
//! - `GET /bank/mortgages`
//! - `GET /market/buyable`

use std::str::FromStr;

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::Value;
use terra_core::domain::{AccountId, AuctionId, Coins, PlotId, RentalId};

use crate::error::ApiError;
use crate::extract::{IdempotencyKey, Session, ValidJson};
use crate::market::flow::Upgrade;
use crate::market::handlers;
use crate::market::model::{
    AuctionBody, BBox, BidBody, BuyableBody, HoldingBody, ListedUnits, MortgageRowBody, MyRentals,
    QuoteBody, RentalSearch, WalletBody,
};
use crate::market::rules::parse_bbox;
use crate::state::AppState;
use crate::views;

/// Market routes.
pub fn router() -> Router<AppState> {
    use axum::routing::{delete, get, post};
    Router::new()
        .route("/market/quote/{plot_id}", get(quote))
        .route("/market/buy", post(buy))
        .route("/market/sell-back", post(sell_back))
        .route("/market/listings", post(create_listing))
        .route("/market/listings/{plot_id}", delete(delete_listing))
        .route("/market/listings/{plot_id}/buy", post(buy_listing))
        .route("/auctions", get(auctions))
        .route("/auctions/{id}/bids", post(bid))
        .route("/rentals/search", get(search))
        .route("/rentals/rent", post(rent))
        .route("/rentals/vacate", post(vacate))
        .route("/rentals/list", post(list_units))
        .route("/rentals/{rental_id}", delete(delete_rental))
        .route("/holdings/{plot_id}/upgrade", post(upgrade))
        .route("/holdings/{plot_id}/repair", post(repair))
        .route("/holdings/{plot_id}/insurance", post(insurance))
        .route("/bank/deposit", post(deposit))
        .route("/bank/withdraw", post(withdraw))
        .route("/holdings", get(holdings))
        .route("/rentals/mine", get(my_rentals))
        .route("/bank/mortgages", get(mortgages))
        .route("/market/buyable", get(buyable))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BuyBody {
    plot_id: String,
    max_price: i64,
    #[serde(default)]
    mortgage: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SellBackBody {
    plot_id: String,
    #[serde(default)]
    confirm_homeless: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListingBody {
    plot_id: String,
    ask_price: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MaxPriceBody {
    max_price: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AmountBody {
    amount: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RentBody {
    plot_id: String,
    rental_id: Option<RentalId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RentListBody {
    plot_id: String,
    rent_per_day: i64,
    units: Option<u32>,
}

#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum UpgradeKind {
    Condition,
    Style,
    Floor,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpgradeBody {
    kind: UpgradeKind,
    style_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InsuranceBody {
    on: bool,
}

#[derive(Debug, Deserialize)]
struct BoxQuery {
    bbox: Option<String>,
    max_price: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct SearchQuery {
    bbox: Option<String>,
    max_rent: Option<i64>,
    min_area: Option<f64>,
    #[serde(default)]
    near_work: bool,
}

fn plot(raw: &str, field: &str) -> Result<PlotId, ApiError> {
    PlotId::from_str(raw).map_err(|_| ApiError::validation(field))
}

fn bbox(raw: Option<&str>) -> Result<BBox, ApiError> {
    raw.and_then(parse_bbox)
        .ok_or_else(|| ApiError::validation("bbox"))
}

fn positive(centi: i64, field: &str) -> Result<Coins, ApiError> {
    if centi <= 0 {
        return Err(ApiError::validation(field));
    }
    Ok(Coins::from_centi(centi))
}

async fn plot_json(state: &AppState, plot_id: &PlotId) -> Result<Json<Value>, ApiError> {
    Ok(Json(views::plot_view(state, plot_id.as_ref()).await?))
}

async fn me_json(state: &AppState, account: AccountId) -> Result<Json<Value>, ApiError> {
    Ok(Json(views::me_view(state, account).await?))
}

async fn quote(
    State(state): State<AppState>,
    _session: Session,
    Path(plot_id): Path<String>,
) -> Result<Json<QuoteBody>, ApiError> {
    Ok(Json(
        handlers::quote(&state, &plot(&plot_id, "plot_id")?).await?,
    ))
}

async fn buy(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<BuyBody>,
) -> Result<Json<Value>, ApiError> {
    let plot_id = plot(&body.plot_id, "plot_id")?;
    handlers::buy(
        &state,
        session.account_id,
        &plot_id,
        Coins::from_centi(body.max_price),
        body.mortgage,
        idem.0,
    )
    .await?;
    plot_json(&state, &plot_id).await
}

async fn sell_back(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<SellBackBody>,
) -> Result<Json<Value>, ApiError> {
    let plot_id = plot(&body.plot_id, "plot_id")?;
    handlers::sell_back(
        &state,
        session.account_id,
        &plot_id,
        body.confirm_homeless,
        idem.0,
    )
    .await?;
    plot_json(&state, &plot_id).await
}

async fn create_listing(
    State(state): State<AppState>,
    session: Session,
    ValidJson(body): ValidJson<ListingBody>,
) -> Result<Json<Value>, ApiError> {
    let plot_id = plot(&body.plot_id, "plot_id")?;
    let ask = positive(body.ask_price, "ask_price")?;
    handlers::create_listing(&state, session.account_id, &plot_id, ask).await?;
    plot_json(&state, &plot_id).await
}

async fn delete_listing(
    State(state): State<AppState>,
    session: Session,
    Path(plot_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    handlers::delete_listing(&state, session.account_id, &plot(&plot_id, "plot_id")?).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn buy_listing(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    Path(plot_id): Path<String>,
    ValidJson(body): ValidJson<MaxPriceBody>,
) -> Result<Json<Value>, ApiError> {
    let plot_id = plot(&plot_id, "plot_id")?;
    handlers::buy_listing(
        &state,
        session.account_id,
        &plot_id,
        Coins::from_centi(body.max_price),
        idem.0,
    )
    .await?;
    plot_json(&state, &plot_id).await
}

async fn auctions(
    State(state): State<AppState>,
    _session: Session,
    Query(query): Query<BoxQuery>,
) -> Result<Json<Vec<AuctionBody>>, ApiError> {
    Ok(Json(
        handlers::auctions(&state, bbox(query.bbox.as_deref())?).await?,
    ))
}

async fn bid(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    Path(id): Path<String>,
    ValidJson(body): ValidJson<AmountBody>,
) -> Result<Json<BidBody>, ApiError> {
    let auction = AuctionId::from_str(&id).map_err(|_| ApiError::validation("id"))?;
    let amount = positive(body.amount, "amount")?;
    Ok(Json(
        handlers::place_bid(&state, session.account_id, auction, amount, idem.0).await?,
    ))
}

async fn search(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<SearchQuery>,
) -> Result<Json<RentalSearch>, ApiError> {
    let area = bbox(query.bbox.as_deref())?;
    Ok(Json(
        handlers::search(
            &state,
            session.account_id,
            area,
            query.max_rent.map(Coins::from_centi),
            query.min_area,
            query.near_work,
        )
        .await?,
    ))
}

async fn rent(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<RentBody>,
) -> Result<Json<Value>, ApiError> {
    let plot_id = plot(&body.plot_id, "plot_id")?;
    handlers::rent(&state, session.account_id, &plot_id, body.rental_id, idem.0).await?;
    me_json(&state, session.account_id).await
}

async fn vacate(State(state): State<AppState>, session: Session) -> Result<Json<Value>, ApiError> {
    handlers::vacate(&state, session.account_id).await?;
    me_json(&state, session.account_id).await
}

async fn list_units(
    State(state): State<AppState>,
    session: Session,
    ValidJson(body): ValidJson<RentListBody>,
) -> Result<Json<ListedUnits>, ApiError> {
    let plot_id = plot(&body.plot_id, "plot_id")?;
    let rent = positive(body.rent_per_day, "rent_per_day")?;
    if body.units == Some(0) {
        return Err(ApiError::validation("units"));
    }
    Ok(Json(
        handlers::list_units(&state, session.account_id, &plot_id, rent, body.units).await?,
    ))
}

async fn delete_rental(
    State(state): State<AppState>,
    session: Session,
    Path(rental_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = RentalId::from_str(&rental_id).map_err(|_| ApiError::validation("rental_id"))?;
    handlers::delete_rental(&state, session.account_id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn upgrade(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    Path(plot_id): Path<String>,
    ValidJson(body): ValidJson<UpgradeBody>,
) -> Result<Json<Value>, ApiError> {
    let plot_id = plot(&plot_id, "plot_id")?;
    let kind = match body.kind {
        UpgradeKind::Condition => Upgrade::Condition,
        UpgradeKind::Floor => Upgrade::Floor,
        UpgradeKind::Style => Upgrade::Style(
            body.style_id
                .filter(|id| !id.is_empty())
                .ok_or_else(|| ApiError::validation("style_id"))?,
        ),
    };
    handlers::upgrade(&state, session.account_id, &plot_id, &kind, idem.0).await?;
    plot_json(&state, &plot_id).await
}

async fn repair(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    Path(plot_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let plot_id = plot(&plot_id, "plot_id")?;
    handlers::repair(&state, session.account_id, &plot_id, idem.0).await?;
    plot_json(&state, &plot_id).await
}

async fn insurance(
    State(state): State<AppState>,
    session: Session,
    Path(plot_id): Path<String>,
    ValidJson(body): ValidJson<InsuranceBody>,
) -> Result<Json<Value>, ApiError> {
    let plot_id = plot(&plot_id, "plot_id")?;
    handlers::insure(&state, session.account_id, &plot_id, body.on).await?;
    plot_json(&state, &plot_id).await
}

async fn deposit(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<AmountBody>,
) -> Result<Json<WalletBody>, ApiError> {
    let amount = positive(body.amount, "amount")?;
    Ok(Json(
        handlers::bank(&state, session.account_id, amount, true, idem.0).await?,
    ))
}

async fn withdraw(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<AmountBody>,
) -> Result<Json<WalletBody>, ApiError> {
    let amount = positive(body.amount, "amount")?;
    Ok(Json(
        handlers::bank(&state, session.account_id, amount, false, idem.0).await?,
    ))
}

async fn holdings(
    State(state): State<AppState>,
    session: Session,
) -> Result<Json<Vec<HoldingBody>>, ApiError> {
    Ok(Json(handlers::holdings(&state, session.account_id).await?))
}

async fn my_rentals(
    State(state): State<AppState>,
    session: Session,
) -> Result<Json<MyRentals>, ApiError> {
    Ok(Json(
        handlers::my_rentals(&state, session.account_id).await?,
    ))
}

async fn mortgages(
    State(state): State<AppState>,
    session: Session,
) -> Result<Json<Vec<MortgageRowBody>>, ApiError> {
    Ok(Json(handlers::mortgages(&state, session.account_id).await?))
}

async fn buyable(
    State(state): State<AppState>,
    _session: Session,
    Query(query): Query<BoxQuery>,
) -> Result<Json<Vec<BuyableBody>>, ApiError> {
    Ok(Json(
        handlers::buyable(
            &state,
            bbox(query.bbox.as_deref())?,
            query.max_price.map(Coins::from_centi),
        )
        .await?,
    ))
}

//! JSON builders shared by the world, account, and later route modules.
//!
//! A plot merges the registry building, game rows, and the price quote.
//! NPC vacancy is computed here until `terra_core::economy::npc_plot_state`
//! exists.

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use terra_core::domain::{
    AccountId, Activity, CityId, Coins, PlotId, PlotKind, PlotStatus, PoiId, Seniority,
};
use terra_core::reality::RealitySnapshot;

use crate::error::ApiError;
use crate::pricing::{self, CityInput, PlotInput};
use crate::state::AppState;
use crate::store::{self, DbError};
use terra_db::{businesses, cities, holdings, market, reality, registry, rentals};

/// `GET /world/plot-at` and `GET /world/plot/{id}`.
///
/// # Errors
///
/// Returns [`ApiError::NotFound`] when the building is missing, and
/// [`ApiError::Internal`] when a formula fails.
pub async fn plot_view(state: &AppState, plot_id: &str) -> Result<Value, ApiError> {
    let plot_id = PlotId::new(plot_id).map_err(|_| ApiError::NotFound)?;
    let building = state
        .db
        .with_conn(async |tx| registry::building(tx, &plot_id).await)
        .await?
        .ok_or(ApiError::NotFound)?;
    assemble_plot(state, building).await
}

/// Point-in-polygon plot.
///
/// # Errors
///
/// Returns [`ApiError::NotFound`] when no building contains the point.
pub async fn plot_at(state: &AppState, lon: f64, lat: f64) -> Result<Value, ApiError> {
    let building = state
        .db
        .with_conn(async |tx| registry::building_at(tx, lon, lat).await)
        .await?
        .ok_or(ApiError::NotFound)?;
    assemble_plot(state, building).await
}

/// `GET /me`.
///
/// # Errors
///
/// Returns [`ApiError`] when the account or its rows cannot be read.
pub async fn me_view(state: &AppState, account: AccountId) -> Result<Value, ApiError> {
    let row = store::require_account(&state.db, account).await?;
    // A trip past its arrive time is completed before the avatar is read.
    match crate::avatar::settle(state, account).await {
        Ok(()) | Err(ApiError::NotFound) => {}
        Err(err) => return Err(err),
    }
    let wallet = wallet(state, account).await?;
    let avatar_row = avatar_of(state, account).await?;
    let avatar = match &avatar_row {
        Some(avatar) => Some(avatar_json(state, avatar).await?),
        None => None,
    };
    let holdings = holdings_json(state, account).await?;
    let businesses = businesses_json(state, account).await?;
    let away = away_summary(state, &row, wallet.escrow, &holdings, avatar_row.as_ref()).await?;
    Ok(json!({
        "account": {
            "account_id": row.account_id.as_uuid(),
            "display_name": row.display_name,
            "locale": row.locale,
            "created_at": row.created_at,
        },
        "onboarded": row.onboarded,
        "wallet": {
            "balance": wallet.balance,
            "escrow": wallet.escrow,
            "deposit": wallet.deposit,
        },
        "avatar": avatar,
        "holdings": holdings,
        "businesses": businesses,
        "away_summary": away,
    }))
}

/// `GET /me/away-summary`, always the object, even when `/me` would hide it.
///
/// # Errors
///
/// Returns [`ApiError`] when the account cannot be read.
pub async fn away_summary_view(state: &AppState, account: AccountId) -> Result<Value, ApiError> {
    let row = store::require_account(&state.db, account).await?;
    let wallet = wallet(state, account).await?;
    let avatar_row = avatar_of(state, account).await?;
    let holdings = holdings_json(state, account).await?;
    let since = row.last_seen_at.unwrap_or(row.created_at);
    build_away(state, account, since)
        .await
        .map(|body| body.json(wallet.escrow, &holdings, avatar_row.as_ref()))
}

/// City JSON, creating `city_state` the first time the city is touched.
///
/// # Errors
///
/// Returns [`ApiError::NotFound`] when the city is not in the registry.
pub async fn city_view(state: &AppState, city_id: i64) -> Result<Value, ApiError> {
    let city_id = CityId::new(city_id);
    let city = state
        .db
        .with_conn(async |tx| registry::city(tx, city_id).await)
        .await?
        .ok_or(ApiError::NotFound)?;
    ensure_city(state, &city).await?;
    let stored = city_state_of(state, city.city_id).await?;
    city_json(state, &city, stored.as_ref()).await
}

/// City containing a point.
///
/// # Errors
///
/// Returns [`ApiError::NotFound`] when the point is outside every city.
pub async fn city_at(state: &AppState, lon: f64, lat: f64) -> Result<Value, ApiError> {
    let city = state
        .db
        .with_conn(async |tx| registry::city_at(tx, lon, lat).await)
        .await?
        .ok_or(ApiError::NotFound)?;
    ensure_city(state, &city).await?;
    let stored = city_state_of(state, city.city_id).await?;
    city_json(state, &city, stored.as_ref()).await
}

/// Creates the city row from config defaults.
///
/// # Errors
///
/// Returns [`ApiError`] when the insert fails.
pub async fn ensure_city(state: &AppState, city: &registry::City) -> Result<(), ApiError> {
    let defaults = crate::civic::city_defaults(state.config.current().bundle());
    let city_id = city.city_id;
    state
        .db
        .with_conn(async |tx| cities::ensure_state(tx, city_id, &defaults).await)
        .await?;
    Ok(())
}

async fn city_state_of(
    state: &AppState,
    city_id: CityId,
) -> Result<Option<cities::CityState>, ApiError> {
    Ok(state
        .db
        .with_conn(async |tx| cities::state(tx, city_id).await)
        .await?)
}

async fn avatar_of(
    state: &AppState,
    account: AccountId,
) -> Result<Option<terra_db::avatars::Avatar>, ApiError> {
    Ok(state
        .db
        .with_conn(async |tx| terra_db::avatars::get(tx, account).await)
        .await?)
}

/// Reality snapshot for a country, or the Hungary sample when none is stored.
pub async fn reality_for(state: &AppState, country: &str) -> RealitySnapshot {
    let country = country.trim();
    match state
        .db
        .with_conn(async |tx| reality::latest_snapshot(tx, country).await)
        .await
    {
        Ok(Some(row)) => match serde_json::from_value(row.data) {
            Ok(snapshot) => snapshot,
            Err(err) => {
                tracing::warn!(error = %err, country, "reality snapshot did not parse");
                RealitySnapshot::sample()
            }
        },
        Ok(None) => {
            tracing::debug!(country, "no reality snapshot; using the sample");
            RealitySnapshot::sample()
        }
        Err(err) => {
            tracing::warn!(error = %err, country, "reality snapshot read");
            RealitySnapshot::sample()
        }
    }
}

async fn wallet(state: &AppState, account: AccountId) -> Result<store::Wallet, ApiError> {
    Ok(store::wallet(&state.db, account).await?)
}

/// Everything a plot view reads besides the building and the price formula.
struct PlotReads {
    holding: Option<holdings::Holding>,
    pois: Vec<registry::Poi>,
    businesses: Vec<businesses::Business>,
    listing: Option<market::MarketListing>,
    auction: Option<market::OpenAuction>,
    rental: Option<rentals::Rental>,
    city: Option<registry::City>,
    city_state: Option<cities::CityState>,
}

#[allow(clippy::too_many_lines)] // one scenario per test
async fn assemble_plot(state: &AppState, building: registry::Building) -> Result<Value, ApiError> {
    let plot_id = building.plot_id.clone();
    let city_id = building.city_id;
    let kind = building.kind;
    let reads = state
        .db
        .with_conn(async |tx| -> Result<PlotReads, DbError> {
            let holding = holdings::get(tx, &plot_id).await?;
            let pois = registry::pois_for_plot(tx, &plot_id).await?;
            let businesses = businesses::open_on_plot(tx, &plot_id).await?;
            let listing = market::listing(tx, &plot_id).await?;
            let auction = market::open_for_plot(tx, &plot_id).await?;
            let rental = rentals::units_for_plot(tx, &plot_id)
                .await?
                .into_iter()
                .next();
            let (city, city_state) = match city_id {
                Some(id) => (registry::city(tx, id).await?, cities::state(tx, id).await?),
                None => (None, None),
            };
            Ok(PlotReads {
                holding,
                pois,
                businesses,
                listing,
                auction,
                rental,
                city,
                city_state,
            })
        })
        .await?;
    let PlotReads {
        holding,
        pois,
        businesses,
        listing,
        auction,
        rental,
        city: city_row,
        city_state,
    } = reads;
    let population = city_row.as_ref().map_or(10_000.0, |city| {
        pricing::population_for_size(city.population, city.area_km2)
    });
    let config = state.config.current();
    let mut city_input = CityInput::from_bundle(&config, population);
    if let Some(stored) = &city_state {
        city_input = city_input.overlay(stored);
    }
    let center = city_row
        .as_ref()
        .map_or((building.lon, building.lat), |city| (city.lon, city.lat));
    let distance = pricing::haversine_km(building.lon, building.lat, center.0, center.1);
    let tz = city_row.as_ref().map_or("UTC", |city| city.tz.as_str());
    let country = city_row.as_ref().map_or("HU", |city| city.country.trim());
    let reality = reality_for(state, country).await;
    let civic = kind == PlotKind::Civic || building.civic_kind.is_some();
    let status = if let Some(holding) = &holding {
        holding.status
    } else if civic {
        PlotStatus::Public
    } else {
        PlotStatus::Npc
    };
    let npc = status == PlotStatus::Npc;
    let levels = building.levels.map_or(1.0, f64::from);
    let input = PlotInput {
        plot_id: plot_id.clone(),
        kind,
        area_m2: f64::from(building.area_m2),
        height_m: building.height_m.map_or(0.0, f64::from),
        levels,
        condition: holding.as_ref().map_or(1.0, |row| f64::from(row.condition)),
        damage: holding.as_ref().map_or(0.0, |row| f64::from(row.damage)),
        floors_added: holding
            .as_ref()
            .map_or(0.0, |row| f64::from(row.floors_added)),
        quality_level: holding
            .as_ref()
            .map_or(0.0, |row| f64::from(row.quality_level)),
        slope_deg: building.slope_deg.map_or(0.0, f64::from),
        distance_to_center_km: distance,
        acquired_at: holding.as_ref().map(|row| row.acquired_at),
        npc,
    };
    let quote = pricing::quote_plot(
        &config,
        &input,
        &city_input,
        &reality,
        state.now(),
        pricing::local_date(state.now(), tz),
    )?;
    let owner = match holding.as_ref().and_then(|row| row.owner) {
        Some(owner) => {
            let name = display_name_of(state, owner).await?;
            Some(json!({ "account_id": owner, "display_name": name }))
        }
        None => None,
    };
    let taken: std::collections::HashSet<&str> = businesses
        .iter()
        .filter_map(|row| row.origin_poi_id.as_ref().map(PoiId::as_str))
        .collect();
    let mut business_json = Vec::new();
    for poi in &pois {
        if taken.contains(poi.poi_id.as_str()) {
            continue;
        }
        if poi.category.is_none() && poi.civic_kind.is_none() {
            continue;
        }
        business_json.push(json!({
            "poi_id": poi.poi_id,
            "name": poi.name,
            "category": poi.category.map(|c| c.to_string()).or_else(|| poi.civic_kind.map(|k| k.to_string())),
            "npc": true,
        }));
    }
    for business in &businesses {
        let name = display_name_of(state, business.owner).await?;
        business_json.push(json!({
            "business_id": business.business_id,
            "name_parts": business.name_parts,
            "category": business.category,
            "npc": false,
            "owner": { "account_id": business.owner, "display_name": name },
        }));
    }
    let quote_json = if matches!(status, PlotStatus::Npc | PlotStatus::Owned) {
        Some(json!({
            "buy": quote.buy,
            "sell_back": quote.sell_back,
            "rent_per_day": quote.rent_per_day,
        }))
    } else {
        None
    };
    let rental_json = if let Some(rental) = rental {
        Some(json!({
            "rental_id": rental.rental_id,
            "rent_per_day": rental.rent_per_day.centi(),
            "status": rental.status,
        }))
    } else if quote.vacant_units > 0 && npc {
        let unit = pricing::unit_rent(
            quote.rent_per_day,
            input.area_m2,
            input.levels,
            config.bundle().housing.unit_area_m2,
        );
        Some(json!({
            "rental_id": Value::Null,
            "rent_per_day": unit,
            "status": "listed",
        }))
    } else {
        None
    };
    let bankrupt = holding.as_ref().and_then(|row| {
        if row.status != PlotStatus::Bankrupt {
            return None;
        }
        Some(json!({
            "since": row.bankrupt_since,
            "fire_sale_price": row.fire_sale_price.map(Coins::centi),
            "auction_id": auction.as_ref().map(|row| row.auction.auction_id),
        }))
    });
    Ok(json!({
        "plot_id": plot_id.as_str(),
        "city_id": building.city_id.map(CityId::get),
        "kind": kind.as_str(),
        "status": status.as_str(),
        "area_m2": f64::from(building.area_m2),
        "height_m": building.height_m,
        "levels": building.levels,
        "address": building.address,
        "slope_deg": building.slope_deg,
        "buildable": building.buildable.unwrap_or(false),
        "category": building.category,
        "civic_kind": building.civic_kind,
        "businesses": business_json,
        "owner": owner,
        "value": quote.value,
        "quote": quote_json,
        "condition": quote.condition,
        "damage": input.damage,
        "insured": holding.as_ref().is_some_and(|row| row.insured),
        "bankrupt": bankrupt,
        "listing": listing.map(|row| json!({ "ask_price": row.ask_price.centi() })),
        "auction": auction.map(|row| json!({
            "auction_id": row.auction.auction_id,
            "min_bid": row.auction.min_bid.centi(),
            "top_bid": row.top_bid.map(Coins::centi),
            "ends_at": row.auction.ends_at,
        })),
        "rental": rental_json,
    }))
}

async fn holdings_json(state: &AppState, owner: AccountId) -> Result<Vec<Value>, ApiError> {
    let rows = state
        .db
        .with_conn(async |tx| holdings::by_owner(tx, owner).await)
        .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let value = plot_value_of(state, &row.plot_id).await.unwrap_or(0);
        out.push(json!({
            "plot_id": row.plot_id,
            "status": row.status,
            "value": value,
        }));
    }
    Ok(out)
}

async fn plot_value_of(state: &AppState, plot_id: &PlotId) -> Result<i64, ApiError> {
    let Some(building) = state
        .db
        .with_conn(async |tx| registry::building(tx, plot_id).await)
        .await?
    else {
        return Ok(0);
    };
    let view = assemble_plot(state, building).await?;
    Ok(view.get("value").and_then(Value::as_i64).unwrap_or(0))
}

async fn businesses_json(state: &AppState, owner: AccountId) -> Result<Vec<Value>, ApiError> {
    let rows = state
        .db
        .with_conn(async |tx| businesses::open_of_owner(tx, owner).await)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            json!({
                "business_id": row.business_id,
                "plot_id": row.plot_id,
                "category": row.category,
            })
        })
        .collect())
}

async fn display_name_of(state: &AppState, account: AccountId) -> Result<String, ApiError> {
    let names = state
        .db
        .with_conn(async |tx| terra_db::accounts::display_names(tx, &[account]).await)
        .await?;
    Ok(names
        .into_iter()
        .next()
        .map(|(_, name)| name)
        .unwrap_or_default())
}

async fn avatar_json(state: &AppState, row: &terra_db::avatars::Avatar) -> Result<Value, ApiError> {
    let needs = row.needs.0;
    let config = state.config.current();
    let mood = pricing::mood(
        &config,
        f64::from(needs.food),
        f64::from(needs.rest),
        f64::from(needs.fun),
    )?;
    let workplace = workplace_json(state, row.workplace_poi_id.as_ref()).await?;
    let activity = Activity::from_stored(&row.activity).map_err(ApiError::internal)?;
    let training = row.training().map_err(ApiError::internal)?;
    let travel = row.travel().map_err(ApiError::internal)?;
    Ok(json!({
        "city_id": row.city_id.get(),
        "lon": row.lon,
        "lat": row.lat,
        "housing": row.housing,
        "home_plot_id": row.home_plot_id,
        "profession": row.profession,
        "seniority": row.seniority,
        "hours_worked": row.hours_worked,
        "training": training,
        "workplace": workplace,
        "needs": needs,
        "mood": mood,
        "traits": row.traits.0,
        "hobbies": row.hobbies,
        "daily_budget": row.daily_budget.centi(),
        "activity": activity,
        "travel": travel,
        "server_now": state.clock.now(),
        "clock_rate": state.clock.acceleration(),
    }))
}

async fn workplace_json(
    state: &AppState,
    poi_id: Option<&PoiId>,
) -> Result<Option<Value>, ApiError> {
    let Some(poi_id) = poi_id else {
        return Ok(None);
    };
    if let Some(poi) = state
        .db
        .with_conn(async |tx| registry::poi(tx, poi_id).await)
        .await?
    {
        return Ok(Some(json!({
            "poi_id": poi.poi_id,
            "name": poi.name,
            "category": poi
                .category
                .map(|c| c.to_string())
                .or_else(|| poi.civic_kind.map(|k| k.to_string())),
        })));
    }
    let as_plot = PlotId::new(poi_id.as_str()).ok();
    if let Some(plot) = &as_plot
        && let Some(building) = state
            .db
            .with_conn(async |tx| registry::building(tx, plot).await)
            .await?
    {
        return Ok(Some(json!({
            "poi_id": poi_id,
            "name": building.address,
            "category": building.category,
        })));
    }
    Ok(Some(json!({
        "poi_id": poi_id,
        "name": Value::Null,
        "category": Value::Null,
    })))
}

async fn away_summary(
    state: &AppState,
    account: &store::accounts::Account,
    escrow: i64,
    holdings: &[Value],
    avatar: Option<&terra_db::avatars::Avatar>,
) -> Result<Option<Value>, ApiError> {
    let Some(seen) = account.last_seen_at else {
        return Ok(None);
    };
    if state.now().signed_duration_since(seen) < chrono::Duration::days(7) {
        return Ok(None);
    }
    let body = build_away(state, account.account_id, seen).await?;
    let sold = body.sold.len();
    let demolished = body.demolished.len();
    if sold > 0 || demolished > 0 || escrow > 0 || body.bankrupt {
        Ok(Some(body.json(escrow, holdings, avatar)))
    } else {
        Ok(None)
    }
}

struct AwayBody {
    since: DateTime<Utc>,
    sold: Vec<Value>,
    demolished: Vec<Value>,
    bankrupt: bool,
}

impl AwayBody {
    fn json(
        &self,
        escrow: i64,
        holdings: &[Value],
        avatar: Option<&terra_db::avatars::Avatar>,
    ) -> Value {
        json!({
            "since": self.since,
            "sold": self.sold,
            "demolished": self.demolished,
            "escrow": escrow,
            "holdings": holdings,
            "avatar_city": avatar.map(|row| row.city_id.get()),
        })
    }
}

async fn build_away(
    state: &AppState,
    account: AccountId,
    since: DateTime<Utc>,
) -> Result<AwayBody, ApiError> {
    let notes = state
        .db
        .with_conn(async |tx| store::away_notifications(tx, account, since).await)
        .await?;
    let mut sold = Vec::new();
    let mut demolished = Vec::new();
    let mut bankrupt = false;
    for note in notes {
        match note.kind.as_str() {
            "bankrupt" => bankrupt = true,
            "fire_sale_sold" => {
                if let Some(item) = note_sale(&note.payload, "fire_sale") {
                    sold.push(item);
                }
            }
            "demolished" => {
                if let Some(item) = note_sale(&note.payload, "demolished") {
                    demolished.push(item);
                }
            }
            _ => {}
        }
    }
    let player = terra_core::domain::LedgerAccount::Player(account);
    for (plot_id, kind, price) in store::sales_since(&state.db, &player, since).await? {
        if sold
            .iter()
            .any(|item| item.get("plot_id").and_then(Value::as_str) == Some(plot_id.as_str()))
        {
            continue;
        }
        sold.push(json!({ "plot_id": plot_id, "price": price, "kind": kind }));
    }
    Ok(AwayBody {
        since,
        sold,
        demolished,
        bankrupt,
    })
}

fn note_sale(payload: &Value, kind: &str) -> Option<Value> {
    let plot_id = payload.get("plot_id")?.as_str()?.to_owned();
    let price = payload.get("price").and_then(Value::as_i64).unwrap_or(0);
    Some(json!({ "plot_id": plot_id, "price": price, "kind": kind }))
}

/// Starter-grant size, in centi-coins.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when the config amount is not a coin value.
pub fn starter_grant(state: &AppState) -> Result<Coins, ApiError> {
    state
        .config
        .current()
        .bundle()
        .economy
        .starter_grant_coins()
        .map_err(ApiError::internal)
}

/// Daily budget: `bond.budget.default_share_of_wage` of eight hours at the starting wage.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when the wage or the share is not finite.
pub fn daily_budget(
    state: &AppState,
    major: &str,
    reality: &RealitySnapshot,
    wage_index: f64,
) -> Result<Coins, ApiError> {
    let wage = pricing::hourly_wage(
        &state.config.current(),
        major,
        Seniority::Junior,
        reality,
        wage_index,
        1.0,
    )?;
    let share = state
        .config
        .current()
        .bundle()
        .bond
        .budget
        .default_share_of_wage;
    wage.checked_mul_f64(share * 8.0)
        .map_err(ApiError::internal)
}

/// Wage hint for the professions endpoint.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when the wage is not finite.
pub fn wage_hint(
    state: &AppState,
    major: &str,
    reality: &RealitySnapshot,
    wage_index: f64,
) -> Result<i64, ApiError> {
    let wage = pricing::hourly_wage(
        &state.config.current(),
        major,
        Seniority::Junior,
        reality,
        wage_index,
        1.0,
    )?;
    Ok(wage.centi())
}

async fn city_json(
    state: &AppState,
    city: &registry::City,
    stored: Option<&cities::CityState>,
) -> Result<Value, ApiError> {
    let config = state.config.current();
    let defaults = CityInput::from_bundle(
        &config,
        pricing::population_for_size(city.population, city.area_km2),
    );
    let input = stored.map_or(defaults, |row| {
        CityInput::from_bundle(
            &config,
            pricing::population_for_size(city.population, city.area_km2),
        )
        .overlay(row)
    });
    let city_id = city.city_id;
    let council = state
        .db
        .with_conn(async |tx| terra_db::civic::council(tx, city_id).await)
        .await?;
    let members: Vec<Value> = council
        .into_iter()
        .map(|member| {
            json!({
                "account_id": member.account_id,
                "display_name": member.display_name,
                "since": member.since,
                "missed_votes": i32::from(member.missed_votes),
            })
        })
        .collect();
    Ok(json!({
        "city_id": city.city_id.get(),
        "name": city.name,
        "names": city.names,
        "country": city.country.trim(),
        "tz": city.tz,
        "population": city.population,
        "members": stored.map_or(0, |row| row.members),
        "rules": {
            "property_tax_rate": input.property_tax_rate,
            "sales_tax_rate": input.sales_tax_rate,
            "zoning": stored.map_or(json!({}), |row| row.zoning.clone()),
            "inactivity_n": stored.map_or(i32::try_from(config.bundle().civic.levers.inactivity_n.default).unwrap_or(5), |row| i32::from(row.inactivity_n)),
            "budget": stored.map_or(json!({}), |row| row.budget.clone()),
        },
        "council": members,
        "npc_council": stored.is_none_or(|row| row.npc_council),
        "price_index": input.price_index,
        "local_time": pricing::local_rfc3339(state.now(), &city.tz),
    }))
}

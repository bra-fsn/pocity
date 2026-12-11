//! First session: name, profession, home, workplace, and the starter grant.
//!
//! The avatar row is inserted homeless at the city centre before rent or buy.
//! Those calls pass `onboarding: true`. Until T12 lands they return
//! `not_implemented`, and this transaction rolls back.

use std::collections::BTreeMap;

use serde_json::json;
use terra_core::domain::{
    AccountId, CityId, Coins, Hobby, Housing, LedgerAccount, LedgerKind, Needs, PlotId, PoiId,
    RentalId, Workplace, parse_workplace,
};
use terra_core::ids::plot_seed;
use terra_db::ledger::{self, derive_key, starter_grant_key};
use terra_db::lifecycle::{self, FreshStartOptions};
use uuid::Uuid;

use crate::error::ApiError;
use crate::events;
use crate::market;
use crate::state::AppState;
use crate::store;
use crate::views;

/// Body of `POST /onboarding`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OnboardingRequest {
    /// Display-name part ids.
    pub name_parts: BTreeMap<String, String>,
    /// Profession id.
    pub profession: String,
    /// Hobby ids.
    pub hobbies: Vec<String>,
    /// Longitude the player was looking at.
    pub lon: f64,
    /// Latitude the player was looking at.
    pub lat: f64,
    /// How they will live.
    pub home: HomeChoice,
}

/// Home choice.
#[derive(Debug, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum HomeChoice {
    /// Sleep rough at the city centre.
    Homeless,
    /// Rent a unit.
    Rent {
        /// Existing rental, when the client picked one.
        #[serde(default)]
        rental_id: Option<Uuid>,
        /// Plot.
        plot_id: String,
    },
    /// Buy the building.
    Buy {
        /// Plot.
        plot_id: String,
        /// Whether to take a mortgage.
        mortgage: bool,
    },
}

/// Runs onboarding for an account that is not onboarded yet.
///
/// # Errors
///
/// Returns [`ApiError`] for validation, a missing city, a second onboarding,
/// or `not_implemented` when rent or buy is still a stub.
#[allow(clippy::too_many_lines)] // one scenario per flow
pub(crate) async fn run(
    state: &AppState,
    account: AccountId,
    body: OnboardingRequest,
    idem: Uuid,
) -> Result<serde_json::Value, ApiError> {
    validate_point(body.lon, body.lat)?;
    let existing = store::require_account(&state.db, account).await?;
    if existing.onboarded {
        return Err(ApiError::Conflict);
    }
    let config = state.config.current();
    let display =
        crate::auth::render_name_parts(&config.bundle().names, &existing.locale, &body.name_parts)?;
    let profession = config
        .bundle()
        .professions
        .list
        .iter()
        .find(|row| row.id == body.profession)
        .ok_or_else(|| ApiError::validation("profession"))?
        .clone();
    let hobbies = parse_hobbies(&config, &body.hobbies)?;
    let (lon, lat) = (body.lon, body.lat);
    let city = state
        .db
        .with_conn(async |tx| store::registry::city_at(tx, lon, lat).await)
        .await?
        .ok_or(ApiError::NotFound)?;
    views::ensure_city(state, &city).await?;
    let reality = views::reality_for(state, city.country.trim()).await;
    let city_id = city.city_id;
    let stored = state
        .db
        .with_conn(async |tx| store::cities::state(tx, city_id).await)
        .await?;
    let wage_index = stored.as_ref().map_or(1.0, |row| row.wage_index);
    let budget = views::daily_budget(state, &profession.major, &reality, wage_index)?;
    let needs = Needs {
        food: 80.0,
        rest: 80.0,
        fun: 80.0,
    };
    let mut tx = state.db.tx().await?;
    store::avatars::insert(
        &mut tx,
        &store::avatars::NewAvatar {
            account_id: account,
            city_id,
            lon: city.lon,
            lat: city.lat,
            housing: Housing::Homeless,
            profession: profession.id.clone(),
            needs,
            hobbies,
            daily_budget: budget,
            workplace_poi_id: None,
        },
    )
    .await?;
    // The grant comes first: renting or buying spends it. It is keyed on the
    // account and its last fresh start: an onboarding that is reset and
    // repeated replays the first grant instead of minting another, while one
    // after a fresh start gets a grant of its own.
    let grant = views::starter_grant(state)?;
    if grant.centi() > 0 {
        ledger::post_ex(
            &mut tx,
            LedgerKind::StarterGrant,
            Some(starter_grant_key(account, existing.fresh_start_at)),
            None,
            Some(city_id),
            None,
            &json!({}),
            &[
                (LedgerAccount::Mint, negate(grant)?),
                (LedgerAccount::Player(account), grant),
            ],
        )
        .await?;
    }
    match &body.home {
        HomeChoice::Homeless => {}
        HomeChoice::Rent { rental_id, plot_id } => {
            let plot = PlotId::new(plot_id.clone()).map_err(|_| ApiError::validation("plot_id"))?;
            let rental = rental_id.map(RentalId::from_uuid);
            market::rent_home(state, &mut tx, account, &plot, rental, idem, true).await?;
        }
        HomeChoice::Buy { plot_id, mortgage } => {
            let plot = PlotId::new(plot_id.clone()).map_err(|_| ApiError::validation("plot_id"))?;
            market::buy_plot(state, &mut tx, account, &plot, None, *mortgage, idem, true).await?;
        }
    }
    let workplace = nearest_workplace(
        state,
        &profession.workplaces,
        city.lon,
        city.lat,
        city.city_id,
    )
    .await?;
    store::avatars::update_workplace(&mut tx, account, workplace.as_ref(), None, None).await?;
    store::accounts::set_profile(&mut tx, account, &display, true).await?;
    store::cities::mark_active(&mut tx, city_id).await?;
    tx.commit().await?;
    let me = views::me_view(state, account).await?;
    events::player_state(
        state,
        account,
        json!({
            "wallet": me.get("wallet").cloned().unwrap_or(json!({})),
            "avatar": me.get("avatar").cloned().unwrap_or(json!(null)),
        }),
    )
    .await;
    Ok(me)
}

fn negate(amount: Coins) -> Result<Coins, ApiError> {
    Coins::from_centi(0)
        .checked_sub(amount)
        .map_err(ApiError::internal)
}

fn validate_point(lon: f64, lat: f64) -> Result<(), ApiError> {
    if !lon.is_finite() || !(-180.0..=180.0).contains(&lon) {
        return Err(ApiError::validation("lon"));
    }
    if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
        return Err(ApiError::validation("lat"));
    }
    Ok(())
}

fn parse_hobbies(
    config: &terra_core::cel::CompiledBundle,
    hobbies: &[String],
) -> Result<Vec<Hobby>, ApiError> {
    let max = usize::try_from(config.bundle().bond.max_hobbies).unwrap_or(0);
    if hobbies.len() > max {
        return Err(ApiError::validation("hobbies"));
    }
    let mut out = Vec::new();
    for hobby in hobbies {
        let parsed: Hobby = hobby.parse().map_err(|_| ApiError::validation("hobbies"))?;
        if !out.contains(&parsed) {
            out.push(parsed);
        }
    }
    Ok(out)
}

async fn nearest_workplace(
    state: &AppState,
    workplaces: &[String],
    lon: f64,
    lat: f64,
    city_id: CityId,
) -> Result<Option<PoiId>, ApiError> {
    let mut categories = Vec::new();
    let mut civic = Vec::new();
    let mut office = false;
    for place in workplaces {
        match parse_workplace(place) {
            Ok(Workplace::Business(category)) => categories.push(category),
            Ok(Workplace::Civic(kind)) => civic.push(kind),
            Ok(Workplace::Office) => office = true,
            Err(_) => return Err(ApiError::validation("profession")),
        }
    }
    let filter = store::PoiFilter {
        categories: &categories,
        civic_kinds: &civic,
    };
    let mut best: Option<(f64, u64, PoiId)> = None;
    let pois = state
        .db
        .with_conn(async |tx| store::registry::nearest_pois(tx, lon, lat, filter).await)
        .await?;
    for poi in pois {
        let seed = plot_seed_of(
            poi.plot_id
                .as_ref()
                .map_or(poi.poi_id.as_str(), PlotId::as_str),
        );
        consider(&mut best, poi.dist_m, seed, poi.poi_id);
    }
    if office {
        let offices = state
            .db
            .with_conn(async |tx| store::registry::office_candidates(tx, lon, lat, city_id).await)
            .await?;
        for office in offices {
            let seed = plot_seed_of(office.plot_id.as_str());
            if let Ok(id) = PoiId::new(office.plot_id.as_str()) {
                consider(&mut best, office.dist_m, seed, id);
            }
        }
    }
    Ok(best.map(|(_, _, id)| id))
}

fn plot_seed_of(id: &str) -> u64 {
    PlotId::new(id).map_or(u64::MAX, |id| plot_seed(&id))
}

fn consider(best: &mut Option<(f64, u64, PoiId)>, dist: f64, seed: u64, id: PoiId) {
    let replace = match best {
        None => true,
        Some((best_dist, best_seed, _)) => {
            dist < *best_dist || ((dist - *best_dist).abs() < 0.5 && seed < *best_seed)
        }
    };
    if replace {
        *best = Some((dist, seed, id));
    }
}

/// Fresh start or carry-on after a long absence.
///
/// # Errors
///
/// Returns [`ApiError::Cooldown`] when a fresh start is too soon, and
/// [`ApiError`] on a ledger failure.
pub(crate) async fn finish_return(
    state: &AppState,
    account: AccountId,
    choice: &str,
    idem: Uuid,
) -> Result<(), ApiError> {
    match choice {
        "carry_on" => carry_on(state, account, idem).await,
        "fresh_start" => fresh_start(state, account, idem).await,
        _ => Err(ApiError::validation("choice")),
    }
}

async fn carry_on(state: &AppState, account: AccountId, idem: Uuid) -> Result<(), ApiError> {
    let escrow_account = LedgerAccount::Escrow(account);
    let mut tx = state.db.tx().await?;
    // Escrow behind an open bid is not the player's to take back: the tick
    // settles the auction out of it. A bid posts its escrow before it inserts
    // the bid row, so lock the escrow balance first: a bid placed meanwhile
    // waits here (and then tops the escrow up again), and one that already
    // posted is committed, hence visible to the read below.
    ledger::lock_balances(&mut tx, &[escrow_account]).await?;
    let bids = store::market::open_bid_total(&mut tx, account.as_uuid()).await?;
    let escrow = ledger::balance(&mut tx, &escrow_account).await?.centi();
    let free = escrow.saturating_sub(bids);
    if free > 0 {
        let amount = Coins::from_centi(free);
        ledger::post_ex(
            &mut tx,
            LedgerKind::EscrowRelease,
            Some(derive_key(idem, LedgerKind::EscrowRelease.as_str())),
            None,
            None,
            None,
            &json!({}),
            &[
                (escrow_account, negate(amount)?),
                (LedgerAccount::Player(account), amount),
            ],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn fresh_start(state: &AppState, account: AccountId, idem: Uuid) -> Result<(), ApiError> {
    let row = store::require_account(&state.db, account).await?;
    let days = i64::from(
        state
            .config
            .current()
            .bundle()
            .economy
            .bankruptcy
            .fresh_start_cooldown_days,
    );
    if let Some(previous) = row.fresh_start_at {
        let ready = previous + chrono::Duration::days(days);
        if state.now() < ready {
            return Err(ApiError::Cooldown);
        }
    }
    let now = state.now();
    let mut tx = state.db.tx().await?;
    // One implementation of "start over": plots go back with their auctions
    // cancelled and bids refunded, mortgages and rentals end, the rest burns.
    lifecycle::fresh_start(
        &mut tx,
        &FreshStartOptions {
            account,
            at: now,
            idem: derive_key(idem, LedgerKind::FreshStartForfeit.as_str()),
            reason: "fresh_start",
            anonymise: None,
            // The player who asked for this keeps their session, and a
            // force-logout made meanwhile is not undone by writing back a
            // `session_ver` read before this transaction.
            bump_session: false,
        },
    )
    .await?;
    tx.commit().await?;
    state.sessions.invalidate(account.as_uuid());
    Ok(())
}

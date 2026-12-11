//! Council, proposal, and election services.
//!
//! Reads and writes go through [`crate::store::civic`]. Lever values are checked with
//! `terra_core::economy::civic::validate_lever` before a proposal is stored.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use serde_json::Value;
use terra_core::config::Bundle;
use terra_core::config_watch::CityLevers;
use terra_core::domain::{AccountId, CityId, ElectionId, ElectionPhase, Lever, ProposalId};
use terra_core::economy::civic::resident_long_enough;
use uuid::Uuid;

use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Tx;
use crate::store::civic_api as db;
use crate::store::{cities, civic as canon};

/// `{account_id, display_name}`.
#[derive(Debug, Serialize)]
pub struct Person {
    /// Account that owns the name.
    pub account_id: AccountId,
    /// Approved display name, or an empty string when the row has none.
    pub display_name: String,
}

/// `GET /city/{id}/council`.
#[derive(Debug, Serialize)]
pub struct CouncilView {
    /// Current councillors. Empty while an NPC council is in office.
    pub members: Vec<CouncilMemberView>,
    /// True until a completed election seats a player council.
    pub npc_council: bool,
    /// Missed votes that remove a councillor.
    pub inactivity_n: i32,
}

/// One row of [`CouncilView::members`].
#[derive(Debug, Serialize)]
pub struct CouncilMemberView {
    /// Councillor.
    pub account_id: AccountId,
    /// Approved display name.
    pub display_name: String,
    /// When the seat was taken.
    pub since: DateTime<Utc>,
    /// Consecutive missed votes since the last vote.
    pub missed_votes: i32,
}

/// One proposal, with the live tally.
#[derive(Debug, Serialize)]
pub struct ProposalView {
    /// Proposal id.
    pub proposal_id: ProposalId,
    /// City the proposal belongs to.
    pub city_id: CityId,
    /// Councillor who opened it.
    pub proposer: Person,
    /// Lever the proposal would change.
    pub lever: Lever,
    /// JSON value checked against the lever bounds.
    pub value: Value,
    /// `open`, `passed`, or `rejected`.
    pub status: String,
    /// When the proposal opened.
    pub opens_at: DateTime<Utc>,
    /// When the tick will close it.
    pub closes_at: DateTime<Utc>,
    /// Yes votes.
    pub yes: i64,
    /// No votes. Abstentions are not included.
    pub no: i64,
    /// Seats on the council right now. Abstentions count against this.
    pub council_size: i64,
    /// The caller's vote, if they have one.
    pub my_vote: Option<bool>,
}

/// `GET /city/{id}/election`, or `null` when the city has never had one.
#[derive(Debug, Serialize)]
pub struct ElectionView {
    /// Election id.
    pub election_id: ElectionId,
    /// `notice`, `candidacy`, `voting`, or `closed`.
    pub phase: ElectionPhase,
    /// Local midnight when notice starts, in UTC.
    pub notice_at: DateTime<Utc>,
    /// Local midnight when candidacy starts, in UTC.
    pub candidacy_at: DateTime<Utc>,
    /// Local midnight when voting starts, in UTC.
    pub voting_at: DateTime<Utc>,
    /// Local midnight of the election day, in UTC.
    pub closes_at: DateTime<Utc>,
    /// Candidates. `votes` is present only after the election closes.
    pub candidates: Vec<CandidateView>,
    /// The caller's current choice, if they have voted.
    pub my_ballot: Option<AccountId>,
}

/// One candidate on [`ElectionView`].
#[derive(Debug, Serialize)]
pub struct CandidateView {
    /// Candidate account.
    pub account_id: AccountId,
    /// Approved display name.
    pub display_name: String,
    /// Votes. Omitted until the election is closed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub votes: Option<i64>,
}

/// Council, NPC flag, and inactivity limit.
///
/// # Errors
///
/// [`ApiError::NotFound`] when the city is not in the registry.
pub async fn council(state: &AppState, city: CityId) -> Result<CouncilView, ApiError> {
    let mut tx = begin(state).await?;
    let flags = ensure(state, &mut tx, city).await?;
    let seats = canon::council(&mut tx, city).await?;
    tx.commit().await?;
    let mut members: Vec<CouncilMemberView> = seats
        .into_iter()
        .map(|seat| CouncilMemberView {
            account_id: seat.account_id,
            display_name: seat.display_name,
            since: seat.since,
            missed_votes: i32::from(seat.missed_votes),
        })
        .collect();
    members.sort_by(|left, right| {
        left.since
            .cmp(&right.since)
            .then(left.account_id.cmp(&right.account_id))
    });
    Ok(CouncilView {
        members,
        npc_council: flags.npc_council,
        inactivity_n: i32::from(flags.inactivity_n),
    })
}

/// Proposals for `city`, optionally filtered by `open`, `passed`, or `rejected`.
///
/// # Errors
///
/// [`ApiError::Validation`] when `status` is not one of those three words.
pub async fn proposals(
    state: &AppState,
    city: CityId,
    status: Option<&str>,
    caller: Option<AccountId>,
) -> Result<Vec<ProposalView>, ApiError> {
    let status = normalize_status(status)?;
    let mut tx = begin(state).await?;
    let _flags = ensure(state, &mut tx, city).await?;
    let council_size = count_i64(canon::council(&mut tx, city).await?.len())?;
    let rows = canon::list_proposals(&mut tx, city, status.as_deref()).await?;
    let mut views = Vec::with_capacity(rows.len());
    for row in rows {
        views.push(proposal_view(&mut tx, &row, council_size, caller).await?);
    }
    tx.commit().await?;
    Ok(views)
}

/// Opens a proposal. The caller must sit on the council.
///
/// # Errors
///
/// [`ApiError::NotCouncil`] when the caller has no seat, [`ApiError::Validation`]
/// when the lever or value is out of bounds, and [`ApiError::Conflict`] when
/// that lever already has an open proposal.
pub async fn propose(
    state: &AppState,
    city: CityId,
    caller: AccountId,
    lever_name: &str,
    value: Value,
) -> Result<ProposalView, ApiError> {
    require_civic(state)?;
    let lever = lever_name.parse::<Lever>().map_err(|_| invalid("lever"))?;
    let compiled = state.config.current();
    terra_core::economy::civic::validate_lever(lever, &value, compiled.bundle())
        .map_err(|_| invalid("value"))?;
    let now = state.now();
    let days = i64::from(compiled.bundle().civic.proposal.duration_days);
    let closes_at = now
        .checked_add_signed(TimeDelta::days(days))
        .ok_or_else(|| ApiError::internal("proposal close is out of range"))?;
    let mut tx = begin(state).await?;
    let _flags = ensure(state, &mut tx, city).await?;
    require_council(&mut tx, city, caller).await?;
    if canon::open_proposal_for_lever(&mut tx, city, lever)
        .await?
        .is_some()
    {
        return Err(ApiError::Conflict);
    }
    let proposal_id = ProposalId::from_uuid(Uuid::now_v7());
    let row = canon::create_proposal(
        &mut tx,
        proposal_id,
        city,
        caller,
        lever,
        &value,
        now,
        closes_at,
    )
    .await?;
    let council_size = count_i64(canon::council(&mut tx, city).await?.len())?;
    let view = proposal_view(&mut tx, &row, council_size, Some(caller)).await?;
    tx.commit().await?;
    tracing::info!(city_id = city.get(), %caller, %proposal_id, %lever, "proposal opened");
    Ok(view)
}

/// Casts or changes the caller's vote on an open proposal.
///
/// # Errors
///
/// [`ApiError::NotCouncil`] when the caller has no seat on the proposal's
/// city, and [`ApiError::Phase`] when the proposal is no longer open.
pub async fn vote(
    state: &AppState,
    proposal_id: ProposalId,
    caller: AccountId,
    yes: bool,
) -> Result<ProposalView, ApiError> {
    require_civic(state)?;
    let now = state.now();
    let mut tx = begin(state).await?;
    let row = canon::get_proposal(&mut tx, proposal_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    // The tick closes proposals on its schedule; a vote after `closes_at` must
    // not slip in before it does.
    if row.status != "open" || row.closes_at <= now {
        return Err(ApiError::Phase);
    }
    let city = row.city_id;
    require_council(&mut tx, city, caller).await?;
    canon::vote_upsert(&mut tx, proposal_id, caller, yes).await?;
    let council_size = count_i64(canon::council(&mut tx, city).await?.len())?;
    let view = proposal_view(&mut tx, &row, council_size, Some(caller)).await?;
    tx.commit().await?;
    tracing::info!(%proposal_id, %caller, yes, "proposal vote");
    Ok(view)
}

/// The city's current election, or the previous one when the next has not opened.
///
/// # Errors
///
/// [`ApiError::NotFound`] when the city is not in the registry.
pub async fn election(
    state: &AppState,
    city: CityId,
    caller: Option<AccountId>,
) -> Result<Option<ElectionView>, ApiError> {
    let mut tx = begin(state).await?;
    let zone = zone(&mut tx, city).await?;
    let today = local_today(state.now(), &zone.tz)?;
    let Some(row) = current_election(&mut tx, city, today.year()).await? else {
        tx.commit().await?;
        return Ok(None);
    };
    let view = election_view(&mut tx, &row, caller).await?;
    tx.commit().await?;
    Ok(Some(view))
}

/// Registers the caller as a candidate. Members only, during candidacy.
///
/// # Errors
///
/// [`ApiError::NotMember`] when the caller owns nothing in the city,
/// [`ApiError::NoElection`] when the city has no election row, and
/// [`ApiError::Phase`] outside candidacy.
pub async fn declare_candidacy(
    state: &AppState,
    city: CityId,
    caller: AccountId,
) -> Result<(), ApiError> {
    require_civic(state)?;
    let mut tx = begin(state).await?;
    let zone = zone(&mut tx, city).await?;
    require_member(&mut tx, city, caller).await?;
    let election = require_election(&mut tx, city, &zone.tz, state.now()).await?;
    if election.phase != ElectionPhase::Candidacy {
        return Err(ApiError::Phase);
    }
    let _inserted = canon::add_candidate(&mut tx, election.election_id, caller).await?;
    tx.commit().await?;
    tracing::info!(city_id = city.get(), %caller, "candidacy");
    Ok(())
}

/// Casts or changes the caller's ballot.
///
/// # Errors
///
/// [`ApiError::NoElection`] when the city has no election row,
/// [`ApiError::NotMember`], [`ApiError::Phase`], or [`ApiError::Validation`]
/// when residency is short or the candidate is not in this election.
pub async fn cast_ballot(
    state: &AppState,
    city: CityId,
    caller: AccountId,
    candidate: AccountId,
) -> Result<(), ApiError> {
    require_civic(state)?;
    let mut tx = begin(state).await?;
    let zone = zone(&mut tx, city).await?;
    let now = state.now();
    let election = require_election(&mut tx, city, &zone.tz, now).await?;
    if election.phase != ElectionPhase::Voting {
        return Err(ApiError::Phase);
    }
    let required = state
        .config
        .current()
        .bundle()
        .civic
        .election
        .residency_days_to_vote;
    let Some(since) = canon::resident_since(&mut tx, caller, city).await? else {
        return Err(ApiError::NotMember);
    };
    if !resident_long_enough(since, now, required) {
        return Err(invalid("residency"));
    }
    if !db::is_candidate(&mut tx, election.election_id.as_uuid(), candidate.as_uuid()).await? {
        return Err(invalid("candidate"));
    }
    canon::ballot_upsert(&mut tx, election.election_id, caller, candidate).await?;
    tx.commit().await?;
    tracing::info!(city_id = city.get(), %caller, %candidate, "ballot");
    Ok(())
}

struct Zone {
    tz: String,
}

async fn begin(state: &AppState) -> Result<Tx<'_>, ApiError> {
    state.db.tx().await.map_err(ApiError::from)
}

async fn ensure(
    state: &AppState,
    tx: &mut Tx<'_>,
    city: CityId,
) -> Result<cities::CityState, ApiError> {
    let _ = zone(tx, city).await?;
    let bundle = state.config.current();
    Ok(cities::ensure_state(tx, city, &city_defaults(bundle.bundle())).await?)
}

/// The values a city's `city_state` row starts with: the config's default
/// taxes and budget, an NPC council, and no zoning.
pub(crate) fn city_defaults(bundle: &Bundle) -> cities::CityDefaults {
    let levers = npc_levers(bundle);
    cities::CityDefaults {
        property_tax_rate: levers.property_tax_rate,
        sales_tax_rate: levers.sales_tax_rate,
        inactivity_n: i16::try_from(levers.inactivity_n).unwrap_or(i16::MAX),
        vacancy_rate: bundle.housing.vacancy.base_rate,
        budget: serde_json::to_value(&levers.budget).unwrap_or_else(|_| serde_json::json!({})),
        zoning: serde_json::json!({}),
        npc_council: true,
    }
}

fn npc_levers(bundle: &Bundle) -> CityLevers {
    CityLevers {
        property_tax_rate: bundle.economy.default_taxes.property_rate_per_year,
        sales_tax_rate: bundle.economy.default_taxes.sales_rate,
        zoning: BTreeMap::new(),
        inactivity_n: bundle.civic.levers.inactivity_n.default,
        budget: default_budget(
            &bundle.civic.levers.budget.items,
            bundle.civic.levers.budget.sum,
        ),
    }
}

fn default_budget(items: &[String], sum: f64) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    let Ok(count) = u16::try_from(items.len()) else {
        return out;
    };
    if count == 0 || !sum.is_finite() {
        return out;
    }
    let share = sum / f64::from(count);
    let mut running = 0.0;
    for (index, item) in items.iter().enumerate() {
        let value = if index + 1 == items.len() {
            sum - running
        } else {
            share
        };
        running += value;
        out.insert(item.clone(), value);
    }
    out
}

async fn zone(tx: &mut Tx<'_>, city: CityId) -> Result<Zone, ApiError> {
    let tz = db::city_tz(tx, city.get())
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(Zone { tz })
}

async fn names(tx: &mut Tx<'_>, ids: &[AccountId]) -> Result<HashMap<AccountId, String>, ApiError> {
    let pairs = terra_db::accounts::display_names(tx, ids).await?;
    Ok(pairs.into_iter().collect())
}

/// The caller owns at least one plot in `city`.
async fn require_member(tx: &mut Tx<'_>, city: CityId, account: AccountId) -> Result<(), ApiError> {
    match canon::resident_since(tx, account, city).await? {
        Some(_) => Ok(()),
        None => Err(ApiError::NotMember),
    }
}

async fn require_council(
    tx: &mut Tx<'_>,
    city: CityId,
    account: AccountId,
) -> Result<(), ApiError> {
    let seats = canon::council(tx, city).await?;
    if seats.iter().any(|seat| seat.account_id == account) {
        Ok(())
    } else {
        Err(ApiError::NotCouncil)
    }
}

async fn proposal_view(
    tx: &mut Tx<'_>,
    row: &canon::Proposal,
    council_size: i64,
    caller: Option<AccountId>,
) -> Result<ProposalView, ApiError> {
    let canon::Tally { yes, no } = canon::tally(tx, row.proposal_id).await?;
    let my_vote = match caller {
        Some(account) => canon::get_vote(tx, row.proposal_id, account)
            .await?
            .map(|vote| vote.yes),
        None => None,
    };
    let proposer = row.proposer;
    let names = names(tx, &[proposer]).await?;
    let lever = row.lever;
    Ok(ProposalView {
        proposal_id: row.proposal_id,
        city_id: row.city_id,
        proposer: Person {
            account_id: proposer,
            display_name: names.get(&proposer).cloned().unwrap_or_default(),
        },
        lever,
        value: row.value.clone(),
        status: row.status.clone(),
        opens_at: row.opens_at,
        closes_at: row.closes_at,
        yes,
        no,
        council_size,
        my_vote,
    })
}

async fn election_view(
    tx: &mut Tx<'_>,
    row: &canon::Election,
    caller: Option<AccountId>,
) -> Result<ElectionView, ApiError> {
    let phase = row.phase;
    let ranked = canon::candidates_ranked(tx, row.election_id).await?;
    let show_votes = phase == ElectionPhase::Closed;
    let candidates = ranked
        .into_iter()
        .map(|candidate| CandidateView {
            account_id: candidate.account_id,
            display_name: candidate.display_name,
            votes: show_votes.then_some(candidate.votes),
        })
        .collect();
    let my_ballot = match caller {
        Some(account) => canon::get_ballot(tx, row.election_id, account)
            .await?
            .map(|ballot| ballot.candidate),
        None => None,
    };
    Ok(ElectionView {
        election_id: row.election_id,
        phase,
        notice_at: row.notice_at,
        candidacy_at: row.candidacy_at,
        voting_at: row.voting_at,
        closes_at: row.closes_at,
        candidates,
        my_ballot,
    })
}

/// This year's election, or last year's when this year's has not opened.
async fn current_election(
    tx: &mut Tx<'_>,
    city: CityId,
    year: i32,
) -> Result<Option<canon::Election>, ApiError> {
    if let Some(row) = canon::election_for_year(tx, city, year).await? {
        return Ok(Some(row));
    }
    Ok(canon::election_for_year(tx, city, year - 1).await?)
}

async fn require_election(
    tx: &mut Tx<'_>,
    city: CityId,
    tz: &str,
    now: DateTime<Utc>,
) -> Result<canon::Election, ApiError> {
    let today = local_today(now, tz)?;
    current_election(tx, city, today.year())
        .await?
        .ok_or(ApiError::NoElection)
}

fn count_i64(count: usize) -> Result<i64, ApiError> {
    i64::try_from(count).map_err(|_| ApiError::internal("council size"))
}

fn normalize_status(status: Option<&str>) -> Result<Option<String>, ApiError> {
    match status.map(str::trim).filter(|value| !value.is_empty()) {
        None => Ok(None),
        Some(value @ ("open" | "passed" | "rejected")) => Ok(Some(value.to_owned())),
        Some(_) => Err(invalid("status")),
    }
}

fn require_civic(state: &AppState) -> Result<(), ApiError> {
    if state.config.current().bundle().features.flags.civic {
        Ok(())
    } else {
        Err(ApiError::NotImplemented)
    }
}

fn local_today(now: DateTime<Utc>, tz_name: &str) -> Result<NaiveDate, ApiError> {
    let tz: Tz = tz_name
        .parse()
        .map_err(|_| ApiError::internal("registry time zone is invalid"))?;
    Ok(now.with_timezone(&tz).date_naive())
}

fn invalid(field: &str) -> ApiError {
    ApiError::validation(field)
}

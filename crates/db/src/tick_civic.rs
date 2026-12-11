//! Civic statements of the tick's council stage.
//!
//! The api uses [`crate::civic`]; the tick needs a few statements with
//! tick-specific shapes (it reads an election row without the join to
//! accounts, replaces a council wholesale, and fails loudly when a row it
//! expects is missing).

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::Row;
use terra_core::domain::{AccountId, CityId, ElectionId, ElectionPhase, ProposalId};
use uuid::Uuid;

use crate::Tx;
use crate::error::{DbError, map_sql};

fn q(sql: &str) -> sqlx::query::Query<'_, sqlx::Postgres, sqlx::postgres::PgArguments> {
    sqlx::query(sql)
}

fn g<T>(row: &sqlx::postgres::PgRow, name: &str) -> Result<T, DbError>
where
    T: for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    row.try_get(name).map_err(map_sql)
}

/// Refreshes `city_state.members` from the owned holdings and returns the
/// members, ordered by account id.
///
/// # Errors
///
/// [`DbError::NotFound`] when the city has no state row.
pub async fn refresh_members(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<AccountId>, DbError> {
    let members = crate::cities::members(tx, city).await?;
    let count = i32::try_from(members.len()).map_err(|_| DbError::Constraint("members".into()))?;
    let done = q("update game.city_state set members = $2, updated_at = now() where city_id = $1")
        .bind(city.get())
        .bind(count)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(members)
}

/// True when an open proposal of the city has closed by `now`.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn proposals_due(
    tx: &mut Tx<'_>,
    city: CityId,
    now: DateTime<Utc>,
) -> Result<bool, DbError> {
    g::<bool>(
        &q("select exists(select 1 from game.proposals
                          where city_id = $1 and status = 'open' and closes_at <= $2)")
        .bind(city.get())
        .bind(now)
        .fetch_one(tx.as_executor())
        .await
        .map_err(map_sql)?,
        "exists",
    )
}

/// The lever columns of `city_state`.
#[derive(Debug, Clone)]
pub struct CouncilState {
    /// Council is the NPC one.
    pub npc: bool,
    /// Property tax.
    pub property_tax_rate: f64,
    /// Sales tax.
    pub sales_tax_rate: f64,
    /// Zoning JSON.
    pub zoning: Value,
    /// Inactivity limit.
    pub inactivity_n: i16,
    /// Budget JSON.
    pub budget: Value,
}

/// Loads the lever columns.
///
/// # Errors
///
/// [`DbError::NotFound`] when the city has no state row.
pub async fn council_state(tx: &mut Tx<'_>, city: CityId) -> Result<CouncilState, DbError> {
    let row = q(
        "select npc_council, property_tax_rate, sales_tax_rate, zoning, inactivity_n, budget
                 from game.city_state where city_id = $1",
    )
    .bind(city.get())
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?
    .ok_or(DbError::NotFound)?;
    Ok(CouncilState {
        npc: g(&row, "npc_council")?,
        property_tax_rate: g(&row, "property_tax_rate")?,
        sales_tax_rate: g(&row, "sales_tax_rate")?,
        zoning: g(&row, "zoning")?,
        inactivity_n: g(&row, "inactivity_n")?,
        budget: g(&row, "budget")?,
    })
}

/// One councillor.
#[derive(Debug, Clone)]
pub struct SeatRow {
    /// Account.
    pub account: AccountId,
    /// Since.
    pub since: DateTime<Utc>,
    /// Missed votes.
    pub missed: i16,
}

/// The council, ordered by seniority.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn council(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<SeatRow>, DbError> {
    let rows = q(
        "select account_id, since, missed_votes from game.council_members
                  where city_id = $1 order by since, account_id",
    )
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(SeatRow {
                account: AccountId::from_uuid(g(row, "account_id")?),
                since: g(row, "since")?,
                missed: g(row, "missed_votes")?,
            })
        })
        .collect()
}

/// An election row.
#[derive(Debug, Clone)]
pub struct ElectionLoad {
    /// Id.
    pub id: ElectionId,
    /// Phase text.
    pub phase: String,
    /// Notice start.
    pub notice_at: DateTime<Utc>,
    /// Candidacy start.
    pub candidacy_at: DateTime<Utc>,
    /// Voting start.
    pub voting_at: DateTime<Utc>,
    /// Close.
    pub closes_at: DateTime<Utc>,
}

/// Elections of the city, newest notice first.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn elections(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<ElectionLoad>, DbError> {
    let rows = q(
        "select election_id, phase, notice_at, candidacy_at, voting_at, closes_at
                  from game.elections where city_id = $1 order by notice_at desc",
    )
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(ElectionLoad {
                id: ElectionId::from_uuid(g(row, "election_id")?),
                phase: g(row, "phase")?,
                notice_at: g(row, "notice_at")?,
                candidacy_at: g(row, "candidacy_at")?,
                voting_at: g(row, "voting_at")?,
                closes_at: g(row, "closes_at")?,
            })
        })
        .collect()
}

/// A candidate with the votes cast for them.
#[derive(Debug, Clone)]
pub struct CandidateRow {
    /// Account.
    pub account: AccountId,
    /// Ballots.
    pub votes: i64,
    /// Registration time.
    pub at: DateTime<Utc>,
}

/// Candidates ranked by votes, then earliest registration, then account id.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn candidates(
    tx: &mut Tx<'_>,
    election: ElectionId,
) -> Result<Vec<CandidateRow>, DbError> {
    let rows = q(
        "select c.account_id, count(b.voter)::bigint as votes, c.created_at as candidacy_at
         from game.candidates as c
         left join game.ballots as b
           on b.election_id = c.election_id and b.candidate = c.account_id
         where c.election_id = $1
         group by c.account_id, c.created_at
         order by votes desc, c.created_at asc, c.account_id asc",
    )
    .bind(election.as_uuid())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(CandidateRow {
                account: AccountId::from_uuid(g(row, "account_id")?),
                votes: g(row, "votes")?,
                at: g(row, "candidacy_at")?,
            })
        })
        .collect()
}

/// An open proposal with its tally.
#[derive(Debug, Clone)]
pub struct ProposalRow {
    /// Id.
    pub id: ProposalId,
    /// Lever text.
    pub lever: String,
    /// Proposed value.
    pub value: Value,
    /// Status text.
    pub status: String,
    /// Close.
    pub closes_at: DateTime<Utc>,
    /// Votes as `(voter, yes)`.
    pub votes: Vec<(AccountId, bool)>,
}

/// Open proposals of the city, with their votes.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn open_proposals(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<ProposalRow>, DbError> {
    let rows = q(
        "select proposal_id, lever, value, status, closes_at from game.proposals
                  where city_id = $1 and status = 'open'
                  order by closes_at, proposal_id",
    )
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let id: Uuid = g(row, "proposal_id")?;
        let votes = q(
            "select account_id, yes from game.votes where proposal_id = $1
                       order by account_id",
        )
        .bind(id)
        .fetch_all(tx.as_executor())
        .await
        .map_err(map_sql)?;
        let votes = votes
            .iter()
            .map(|vote| {
                Ok((
                    AccountId::from_uuid(g(vote, "account_id")?),
                    g(vote, "yes")?,
                ))
            })
            .collect::<Result<Vec<_>, DbError>>()?;
        out.push(ProposalRow {
            id: ProposalId::from_uuid(id),
            lever: g(row, "lever")?,
            value: g(row, "value")?,
            status: g(row, "status")?,
            closes_at: g(row, "closes_at")?,
            votes,
        });
    }
    Ok(out)
}

/// Sets an election's phase.
///
/// # Errors
///
/// [`DbError::NotFound`] when the election is missing.
pub async fn set_phase(
    tx: &mut Tx<'_>,
    id: ElectionId,
    phase: ElectionPhase,
) -> Result<(), DbError> {
    let done = q("update game.elections set phase = $2 where election_id = $1")
        .bind(id.as_uuid())
        .bind(phase.as_str())
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Inserts an election in phase `notice`.
///
/// # Errors
///
/// [`DbError::Constraint`] on a duplicate.
pub async fn insert_election(
    tx: &mut Tx<'_>,
    id: ElectionId,
    city: CityId,
    notice_at: DateTime<Utc>,
    candidacy_at: DateTime<Utc>,
    voting_at: DateTime<Utc>,
    closes_at: DateTime<Utc>,
) -> Result<(), DbError> {
    q("insert into game.elections
          (election_id, city_id, phase, notice_at, candidacy_at, voting_at, closes_at)
       values ($1, $2, $3, $4, $5, $6, $7)")
    .bind(id.as_uuid())
    .bind(city.get())
    .bind(ElectionPhase::Notice.as_str())
    .bind(notice_at)
    .bind(candidacy_at)
    .bind(voting_at)
    .bind(closes_at)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Deletes the whole council.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn clear_council(tx: &mut Tx<'_>, city: CityId) -> Result<(), DbError> {
    q("delete from game.council_members where city_id = $1")
        .bind(city.get())
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    Ok(())
}

/// Sets a proposal's status.
///
/// # Errors
///
/// [`DbError::NotFound`] when the proposal is missing.
pub async fn set_proposal_status(
    tx: &mut Tx<'_>,
    id: ProposalId,
    status: &str,
) -> Result<(), DbError> {
    let done = q("update game.proposals set status = $2 where proposal_id = $1")
        .bind(id.as_uuid())
        .bind(status)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Sets the NPC-council flag.
///
/// # Errors
///
/// [`DbError::NotFound`] when the city has no state row.
pub async fn set_npc(tx: &mut Tx<'_>, city: CityId, npc: bool) -> Result<(), DbError> {
    let done =
        q("update game.city_state set npc_council = $2, updated_at = now() where city_id = $1")
            .bind(city.get())
            .bind(npc)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Writes every lever column of `city_state`.
///
/// # Errors
///
/// [`DbError::NotFound`] when the city has no state row.
pub async fn write_levers(
    tx: &mut Tx<'_>,
    city: CityId,
    property_tax_rate: f64,
    sales_tax_rate: f64,
    zoning: &Value,
    inactivity_n: i16,
    npc: bool,
    budget: &Value,
) -> Result<(), DbError> {
    let done = q("update game.city_state set
            property_tax_rate = $2, sales_tax_rate = $3, zoning = $4,
            inactivity_n = $5, npc_council = $6, budget = $7, updated_at = now()
         where city_id = $1")
    .bind(city.get())
    .bind(property_tax_rate)
    .bind(sales_tax_rate)
    .bind(zoning)
    .bind(inactivity_n)
    .bind(npc)
    .bind(budget)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// The NPC-council flag.
///
/// # Errors
///
/// [`DbError::NotFound`] when the city has no state row.
pub async fn npc_flag(tx: &mut Tx<'_>, city: CityId) -> Result<bool, DbError> {
    q("select npc_council from game.city_state where city_id = $1")
        .bind(city.get())
        .fetch_optional(tx.as_executor())
        .await
        .map_err(map_sql)?
        .map(|row| g::<bool>(&row, "npc_council"))
        .transpose()?
        .ok_or(DbError::NotFound)
}

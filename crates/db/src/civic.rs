//! Councils, proposals, votes, elections, candidates, and ballots.

use crate::encode::row;
use chrono::{DateTime, Utc};
use serde_json::Value;
use terra_core::domain::{AccountId, CityId, ElectionId, ElectionPhase, Lever, ProposalId};

use crate::Tx;
use crate::error::{DbError, map_sql};

/// One `game.council_members` row, with the member's display name.
#[derive(Debug, Clone)]
pub struct CouncilMember {
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `since`.
    pub since: DateTime<Utc>,
    /// Column `missed_votes`.
    pub missed_votes: i16,
    /// `accounts.display_name`.
    pub display_name: String,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(CouncilMember {
    city_id,
    account_id,
    since,
    missed_votes,
    display_name,
    created_at
});

/// One `game.proposals` row.
#[derive(Debug, Clone)]
pub struct Proposal {
    /// Column `proposal_id`.
    pub proposal_id: ProposalId,
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `proposer`.
    pub proposer: AccountId,
    /// Column `lever`.
    pub lever: Lever,
    /// Column `value`.
    pub value: Value,
    /// Column `status`: `open`, `passed`, or `rejected`.
    pub status: String,
    /// Column `opens_at`.
    pub opens_at: DateTime<Utc>,
    /// Column `closes_at`.
    pub closes_at: DateTime<Utc>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(Proposal {
    proposal_id,
    city_id,
    proposer,
    lever,
    value,
    status,
    opens_at,
    closes_at,
    created_at
});

/// Yes and no counts. Councillors who did not vote are not included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    /// Votes with `yes = true`.
    pub yes: i64,
    /// Votes with `yes = false`.
    pub no: i64,
}

/// One `game.votes` row.
#[derive(Debug, Clone, Copy)]
pub struct Vote {
    /// Column `proposal_id`.
    pub proposal_id: ProposalId,
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `yes`.
    pub yes: bool,
}

row!(Vote {
    proposal_id,
    account_id,
    yes
});

/// One `game.elections` row.
#[derive(Debug, Clone)]
pub struct Election {
    /// Column `election_id`.
    pub election_id: ElectionId,
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `phase`.
    pub phase: ElectionPhase,
    /// Column `notice_at`.
    pub notice_at: DateTime<Utc>,
    /// Column `candidacy_at`.
    pub candidacy_at: DateTime<Utc>,
    /// Column `voting_at`.
    pub voting_at: DateTime<Utc>,
    /// Column `closes_at`.
    pub closes_at: DateTime<Utc>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(Election {
    election_id,
    city_id,
    phase,
    notice_at,
    candidacy_at,
    voting_at,
    closes_at,
    created_at
});

/// A candidate ordered by votes, then earliest candidacy, then account id.
#[derive(Debug, Clone)]
pub struct RankedCandidate {
    /// Column `account_id`.
    pub account_id: AccountId,
    /// `accounts.display_name`.
    pub display_name: String,
    /// Ballots cast for this candidate.
    pub votes: i64,
    /// `candidates.created_at`, used as the candidacy time.
    pub candidacy_at: DateTime<Utc>,
}

row!(RankedCandidate {
    account_id,
    display_name,
    votes,
    candidacy_at
});

/// One `game.ballots` row.
#[derive(Debug, Clone, Copy)]
pub struct Ballot {
    /// Column `election_id`.
    pub election_id: ElectionId,
    /// Column `voter`.
    pub voter: AccountId,
    /// Column `candidate`.
    pub candidate: AccountId,
}

row!(Ballot {
    election_id,
    voter,
    candidate
});

/// Cities where the account owns a holding with status `owned`.
///
/// Reads `game.holdings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn members_of(tx: &mut Tx<'_>, account: AccountId) -> Result<Vec<CityId>, DbError> {
    let ids: Vec<i64> = crate::encode::query_scalar(
        "select distinct city_id from game.holdings
         where owner = $1 and status = 'owned'
         order by city_id",
    )
    .bind(account)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(ids.into_iter().map(CityId::new).collect())
}

/// Earliest `acquired_at` of the account's current owned holdings in the city.
///
/// Reads `game.holdings`. Does not lock. `None` means the account is not a resident.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn resident_since(
    tx: &mut Tx<'_>,
    account: AccountId,
    city_id: CityId,
) -> Result<Option<DateTime<Utc>>, DbError> {
    crate::encode::query_scalar(
        "select min(acquired_at) from game.holdings
         where owner = $1 and city_id = $2 and status = 'owned'",
    )
    .bind(account)
    .bind(city_id)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Council members, with display names.
///
/// Reads `game.council_members` and `game.accounts`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn council(tx: &mut Tx<'_>, city_id: CityId) -> Result<Vec<CouncilMember>, DbError> {
    crate::encode::query_as(
        "select c.city_id, c.account_id, c.since, c.missed_votes, a.display_name, c.created_at
         from game.council_members as c
         join game.accounts as a on a.account_id = c.account_id
         where c.city_id = $1
         order by c.since, c.account_id",
    )
    .bind(city_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Adds a councillor. An existing seat is left unchanged.
///
/// Writes `game.council_members`. Does not lock an existing row (`do nothing`).
/// Returns whether this call inserted the row.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the account does not exist.
pub async fn add_council_member(
    tx: &mut Tx<'_>,
    city_id: CityId,
    account: AccountId,
    since: DateTime<Utc>,
) -> Result<bool, DbError> {
    let inserted: Option<i32> = crate::encode::query_scalar(
        "insert into game.council_members (city_id, account_id, since)
         values ($1, $2, $3)
         on conflict (city_id, account_id) do nothing
         returning 1",
    )
    .bind(city_id)
    .bind(account)
    .bind(since)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(inserted.is_some())
}

/// Removes a councillor. Returns whether a row was deleted.
///
/// Writes `game.council_members`. Locks the member row.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn remove_council_member(
    tx: &mut Tx<'_>,
    city_id: CityId,
    account: AccountId,
) -> Result<bool, DbError> {
    let result = crate::encode::query(
        "delete from game.council_members where city_id = $1 and account_id = $2",
    )
    .bind(city_id)
    .bind(account)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(result.rows_affected() > 0)
}

/// Adds one to `missed_votes` and returns the new count.
///
/// Writes `game.council_members`. Locks the member row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the account is not on the council.
pub async fn inc_missed_votes(
    tx: &mut Tx<'_>,
    city_id: CityId,
    account: AccountId,
) -> Result<i16, DbError> {
    let missed: Option<i16> = crate::encode::query_scalar(
        "update game.council_members
         set missed_votes = missed_votes + 1
         where city_id = $1 and account_id = $2
         returning missed_votes",
    )
    .bind(city_id)
    .bind(account)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    missed.ok_or(DbError::NotFound)
}

/// Sets `missed_votes` to zero.
///
/// Writes `game.council_members`. Locks the member row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the account is not on the council.
pub async fn reset_missed_votes(
    tx: &mut Tx<'_>,
    city_id: CityId,
    account: AccountId,
) -> Result<(), DbError> {
    let result = crate::encode::query(
        "update game.council_members set missed_votes = 0
         where city_id = $1 and account_id = $2",
    )
    .bind(city_id)
    .bind(account)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

/// Inserts a proposal.
///
/// Writes `game.proposals`. Does not lock. The caller checks
/// [`open_proposal_for_lever`] first; there is no unique index on an open lever.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the proposer does not exist.
pub async fn create_proposal(
    tx: &mut Tx<'_>,
    proposal_id: ProposalId,
    city_id: CityId,
    proposer: AccountId,
    lever: Lever,
    value: &Value,
    opens_at: DateTime<Utc>,
    closes_at: DateTime<Utc>,
) -> Result<Proposal, DbError> {
    crate::encode::query_as(
        "insert into game.proposals
            (proposal_id, city_id, proposer, lever, value, opens_at, closes_at)
         values ($1, $2, $3, $4, $5, $6, $7)
         returning proposal_id, city_id, proposer, lever, value, status, opens_at, closes_at, created_at",
    )
    .bind(proposal_id)
    .bind(city_id)
    .bind(proposer)
    .bind(lever)
    .bind(value)
    .bind(opens_at)
    .bind(closes_at)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One proposal.
///
/// Reads `game.proposals`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get_proposal(
    tx: &mut Tx<'_>,
    proposal_id: ProposalId,
) -> Result<Option<Proposal>, DbError> {
    crate::encode::query_as(
        "select proposal_id, city_id, proposer, lever, value, status, opens_at, closes_at, created_at
         from game.proposals where proposal_id = $1",
    )
    .bind(proposal_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Proposals in a city. `status` `None` returns every status.
///
/// Reads `game.proposals`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn list_proposals(
    tx: &mut Tx<'_>,
    city_id: CityId,
    status: Option<&str>,
) -> Result<Vec<Proposal>, DbError> {
    crate::encode::query_as(
        "select proposal_id, city_id, proposer, lever, value, status, opens_at, closes_at, created_at
         from game.proposals
         where city_id = $1 and ($2::text is null or status = $2)
         order by opens_at desc, proposal_id",
    )
    .bind(city_id)
    .bind(status)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Open proposals whose `closes_at` is at or before `before`.
///
/// Reads `game.proposals`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn proposals_closing(
    tx: &mut Tx<'_>,
    before: DateTime<Utc>,
) -> Result<Vec<Proposal>, DbError> {
    crate::encode::query_as(
        "select proposal_id, city_id, proposer, lever, value, status, opens_at, closes_at, created_at
         from game.proposals
         where status = 'open' and closes_at <= $1
         order by closes_at, proposal_id",
    )
    .bind(before)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// The open proposal for a lever in a city, if there is one.
///
/// Reads `game.proposals`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn open_proposal_for_lever(
    tx: &mut Tx<'_>,
    city_id: CityId,
    lever: Lever,
) -> Result<Option<Proposal>, DbError> {
    crate::encode::query_as(
        "select proposal_id, city_id, proposer, lever, value, status, opens_at, closes_at, created_at
         from game.proposals
         where city_id = $1 and lever = $2 and status = 'open'
         limit 1",
    )
    .bind(city_id)
    .bind(lever)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Sets `status` to `passed` or `rejected` (or any other allowed value).
///
/// Writes `game.proposals`. Locks the proposal row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] or [`DbError::Constraint`] on a bad status.
pub async fn set_proposal_status(
    tx: &mut Tx<'_>,
    proposal_id: ProposalId,
    status: &str,
) -> Result<(), DbError> {
    let result =
        crate::encode::query("update game.proposals set status = $2 where proposal_id = $1")
            .bind(proposal_id)
            .bind(status)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?;
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

/// Yes and no totals.
///
/// Reads `game.votes`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn tally(tx: &mut Tx<'_>, proposal_id: ProposalId) -> Result<Tally, DbError> {
    let (yes, no): (i64, i64) = crate::encode::query_as(
        "select count(*) filter (where yes)::bigint,
                count(*) filter (where not yes)::bigint
         from game.votes
         where proposal_id = $1",
    )
    .bind(proposal_id)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(Tally { yes, no })
}

/// Inserts or replaces a councillor's vote.
///
/// Writes `game.votes`. Locks the vote row on conflict.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the proposal or account is missing.
pub async fn vote_upsert(
    tx: &mut Tx<'_>,
    proposal_id: ProposalId,
    account: AccountId,
    yes: bool,
) -> Result<(), DbError> {
    crate::encode::query(
        "insert into game.votes (proposal_id, account_id, yes)
         values ($1, $2, $3)
         on conflict (proposal_id, account_id) do update set yes = excluded.yes",
    )
    .bind(proposal_id)
    .bind(account)
    .bind(yes)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// The caller's vote, if they have cast one.
///
/// Reads `game.votes`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get_vote(
    tx: &mut Tx<'_>,
    proposal_id: ProposalId,
    account: AccountId,
) -> Result<Option<Vote>, DbError> {
    crate::encode::query_as(
        "select proposal_id, account_id, yes from game.votes
         where proposal_id = $1 and account_id = $2",
    )
    .bind(proposal_id)
    .bind(account)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Inserts an election.
///
/// Writes `game.elections`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn create_election(
    tx: &mut Tx<'_>,
    election_id: ElectionId,
    city_id: CityId,
    phase: ElectionPhase,
    notice_at: DateTime<Utc>,
    candidacy_at: DateTime<Utc>,
    voting_at: DateTime<Utc>,
    closes_at: DateTime<Utc>,
) -> Result<Election, DbError> {
    crate::encode::query_as(
        "insert into game.elections
            (election_id, city_id, phase, notice_at, candidacy_at, voting_at, closes_at)
         values ($1, $2, $3, $4, $5, $6, $7)
         returning election_id, city_id, phase, notice_at, candidacy_at, voting_at, closes_at, created_at",
    )
    .bind(election_id)
    .bind(city_id)
    .bind(phase)
    .bind(notice_at)
    .bind(candidacy_at)
    .bind(voting_at)
    .bind(closes_at)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One election.
///
/// Reads `game.elections`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get_election(
    tx: &mut Tx<'_>,
    election_id: ElectionId,
) -> Result<Option<Election>, DbError> {
    crate::encode::query_as(
        "select election_id, city_id, phase, notice_at, candidacy_at, voting_at, closes_at, created_at
         from game.elections where election_id = $1",
    )
    .bind(election_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// The election whose `notice_at` falls in `year` (UTC).
///
/// Reads `game.elections`. Does not lock. When several match, the latest notice wins.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn election_for_year(
    tx: &mut Tx<'_>,
    city_id: CityId,
    year: i32,
) -> Result<Option<Election>, DbError> {
    crate::encode::query_as(
        "select election_id, city_id, phase, notice_at, candidacy_at, voting_at, closes_at, created_at
         from game.elections
         where city_id = $1
           and extract(year from notice_at at time zone 'UTC')::int = $2
         order by notice_at desc
         limit 1",
    )
    .bind(city_id)
    .bind(year)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Sets the phase.
///
/// Writes `game.elections`. Locks the election row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the election is missing.
pub async fn set_election_phase(
    tx: &mut Tx<'_>,
    election_id: ElectionId,
    phase: ElectionPhase,
) -> Result<(), DbError> {
    let result =
        crate::encode::query("update game.elections set phase = $2 where election_id = $1")
            .bind(election_id)
            .bind(phase)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?;
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

/// Adds a candidate. A repeat is a no-op and returns false.
///
/// Writes `game.candidates`. Does not lock an existing row.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the election or account is missing.
pub async fn add_candidate(
    tx: &mut Tx<'_>,
    election_id: ElectionId,
    account: AccountId,
) -> Result<bool, DbError> {
    let inserted: Option<i32> = crate::encode::query_scalar(
        "insert into game.candidates (election_id, account_id)
         values ($1, $2)
         on conflict (election_id, account_id) do nothing
         returning 1",
    )
    .bind(election_id)
    .bind(account)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(inserted.is_some())
}

/// Candidates ordered by votes, then earliest `created_at`, then account id.
///
/// Reads `game.candidates`, `game.ballots`, and `game.accounts`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn candidates_ranked(
    tx: &mut Tx<'_>,
    election_id: ElectionId,
) -> Result<Vec<RankedCandidate>, DbError> {
    crate::encode::query_as(
        "select c.account_id, a.display_name,
                count(b.voter)::bigint as votes,
                c.created_at as candidacy_at
         from game.candidates as c
         join game.accounts as a on a.account_id = c.account_id
         left join game.ballots as b
           on b.election_id = c.election_id and b.candidate = c.account_id
         where c.election_id = $1
         group by c.account_id, a.display_name, c.created_at
         order by votes desc, c.created_at asc, c.account_id asc",
    )
    .bind(election_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Inserts or replaces a ballot. The candidate must already be nominated.
///
/// Writes `game.ballots`. Locks the ballot row on conflict.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the candidate is not in the election.
pub async fn ballot_upsert(
    tx: &mut Tx<'_>,
    election_id: ElectionId,
    voter: AccountId,
    candidate: AccountId,
) -> Result<(), DbError> {
    crate::encode::query(
        "insert into game.ballots (election_id, voter, candidate)
         values ($1, $2, $3)
         on conflict (election_id, voter) do update set candidate = excluded.candidate",
    )
    .bind(election_id)
    .bind(voter)
    .bind(candidate)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// The voter's ballot, if they have one.
///
/// Reads `game.ballots`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get_ballot(
    tx: &mut Tx<'_>,
    election_id: ElectionId,
    voter: AccountId,
) -> Result<Option<Ballot>, DbError> {
    crate::encode::query_as(
        "select election_id, voter, candidate from game.ballots
         where election_id = $1 and voter = $2",
    )
    .bind(election_id)
    .bind(voter)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

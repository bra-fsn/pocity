//! Accounts, magic-link tokens, and session version.
//!
//! Do not log emails or token hashes.

use crate::encode::row;
use chrono::{DateTime, Utc};
use terra_core::domain::AccountId;

use crate::Tx;
use crate::error::{DbError, map_sql};

/// One `game.accounts` row.
///
/// `email` is here because it is a column. Do not log it.
#[derive(Debug, Clone)]
pub struct Account {
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `email`. Do not log this.
    pub email: String,
    /// Column `display_name`.
    pub display_name: String,
    /// Column `locale`.
    pub locale: String,
    /// Column `status`: `active` or `suspended`.
    pub status: String,
    /// Column `session_ver`. The JWT `ver` claim.
    pub session_ver: i32,
    /// Column `onboarded`.
    pub onboarded: bool,
    /// Column `last_seen_at`.
    pub last_seen_at: Option<DateTime<Utc>>,
    /// Column `fresh_start_at`.
    pub fresh_start_at: Option<DateTime<Utc>>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(Account {
    account_id,
    email,
    display_name,
    locale,
    status,
    session_ver,
    onboarded,
    last_seen_at,
    fresh_start_at,
    created_at
});

/// One `game.login_tokens` row.
///
/// `token_hash` and `email` must not be logged.
#[derive(Debug, Clone)]
pub struct LoginToken {
    /// Column `token_hash`, sha256 of the emailed token.
    pub token_hash: Vec<u8>,
    /// Column `account_id`. Null until the first login creates the account.
    pub account_id: Option<AccountId>,
    /// Column `email`. Do not log this.
    pub email: String,
    /// Column `expires_at`.
    pub expires_at: DateTime<Utc>,
    /// Column `next`: the validated redirect target after login.
    pub next: Option<String>,
    /// Column `used_at`.
    pub used_at: Option<DateTime<Utc>>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(LoginToken {
    token_hash,
    account_id,
    email,
    expires_at,
    next,
    used_at,
    created_at
});

/// Email and account returned by [`consume_login_token`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsumedToken {
    /// The address the link was sent to.
    pub email: String,
    /// Set when this address already has an account.
    pub account_id: Option<AccountId>,
    /// The validated redirect target stored with the token.
    pub next: Option<String>,
}

/// The fields the session extractor caches.
#[derive(Debug, Clone)]
pub struct SessionRow {
    /// Column `session_ver`.
    pub session_ver: i32,
    /// Column `status`: `active` or `suspended`.
    pub status: String,
    /// Column `last_seen_at`.
    pub last_seen_at: Option<DateTime<Utc>>,
}

row!(SessionRow {
    session_ver,
    status,
    last_seen_at
});

const ACCOUNT_COLS: &str = "\
account_id, email::text as email, display_name, locale, status, session_ver, onboarded,
last_seen_at, fresh_start_at, created_at";

/// Inserts a magic-link hash.
///
/// Writes `game.login_tokens`. Does not lock an existing row.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when `token_hash` is already stored.
pub async fn create_login_token(
    tx: &mut Tx<'_>,
    token_hash: &[u8],
    email: &str,
    account_id: Option<AccountId>,
    expires_at: DateTime<Utc>,
    next: Option<&str>,
) -> Result<(), DbError> {
    crate::encode::query(
        "insert into game.login_tokens (token_hash, account_id, email, expires_at, next)
         values ($1, $2, $3, $4, $5)",
    )
    .bind(token_hash)
    .bind(account_id)
    .bind(email)
    .bind(expires_at)
    .bind(next)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Marks a live token used and returns its email and account.
///
/// Writes `game.login_tokens`. The `update` locks the token row. A second
/// call, or an expired token, is [`DbError::NotFound`].
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the token is unknown, used, or expired.
pub async fn consume_login_token(
    tx: &mut Tx<'_>,
    token_hash: &[u8],
    now: DateTime<Utc>,
) -> Result<ConsumedToken, DbError> {
    let row: Option<ConsumedRow> = crate::encode::query_as(
        "update game.login_tokens
         set used_at = $2
         where token_hash = $1 and used_at is null and expires_at > $2
         returning email::text, account_id, next",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let Some(row) = row else {
        return Err(DbError::NotFound);
    };
    Ok(ConsumedToken {
        email: row.email,
        account_id: row.account_id,
        next: row.next,
    })
}

/// Attaches an account to a token after the first login creates it.
///
/// Writes `game.login_tokens`. Does not lock beyond the row update.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the hash is unknown.
pub async fn set_token_account(
    tx: &mut Tx<'_>,
    token_hash: &[u8],
    account_id: AccountId,
) -> Result<(), DbError> {
    let result =
        crate::encode::query("update game.login_tokens set account_id = $2 where token_hash = $1")
            .bind(token_hash)
            .bind(account_id)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?;
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

/// How many links this email received after `since`.
///
/// Reads `game.login_tokens`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn count_login_tokens_since(
    tx: &mut Tx<'_>,
    email: &str,
    since: DateTime<Utc>,
) -> Result<i64, DbError> {
    crate::encode::query_scalar(
        "select count(*)::bigint from game.login_tokens
         where email = $1 and created_at > $2",
    )
    .bind(email)
    .bind(since)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Inserts an account. The caller supplies a `UUIDv7`.
///
/// Writes `game.accounts`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the email is already registered.
pub async fn create_account(
    tx: &mut Tx<'_>,
    account_id: AccountId,
    email: &str,
    display_name: &str,
    locale: &str,
) -> Result<Account, DbError> {
    crate::encode::query_as::<Account>(&format!(
        "insert into game.accounts (account_id, email, display_name, locale)
         values ($1, $2, $3, $4)
         returning {ACCOUNT_COLS}"
    ))
    .bind(account_id)
    .bind(email)
    .bind(display_name)
    .bind(locale)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One account by id.
///
/// Reads `game.accounts`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn account(tx: &mut Tx<'_>, id: AccountId) -> Result<Option<Account>, DbError> {
    crate::encode::query_as::<Account>(&format!(
        "select {ACCOUNT_COLS} from game.accounts where account_id = $1"
    ))
    .bind(id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One account by email. The comparison is case-insensitive (`citext`).
///
/// Reads `game.accounts`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn account_by_email(tx: &mut Tx<'_>, email: &str) -> Result<Option<Account>, DbError> {
    crate::encode::query_as::<Account>(&format!(
        "select {ACCOUNT_COLS} from game.accounts where email = $1"
    ))
    .bind(email)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Moves `last_seen_at` forward when it is older than five minutes.
///
/// Writes `game.accounts`. A recent timestamp, or an unknown account, is left
/// alone and is not an error.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn touch_last_seen(
    tx: &mut Tx<'_>,
    id: AccountId,
    at: DateTime<Utc>,
) -> Result<(), DbError> {
    crate::encode::query(
        "update game.accounts
         set last_seen_at = $2
         where account_id = $1
           and (last_seen_at is null or last_seen_at <= $2 - interval '5 minutes')",
    )
    .bind(id)
    .bind(at)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Sets `fresh_start_at` to the start of the cooldown.
///
/// Writes `game.accounts`. Locks the account row for the update.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the account does not exist.
pub async fn set_fresh_start(
    tx: &mut Tx<'_>,
    id: AccountId,
    at: DateTime<Utc>,
) -> Result<(), DbError> {
    one(
        crate::encode::query("update game.accounts set fresh_start_at = $2 where account_id = $1")
            .bind(id)
            .bind(at)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?,
    )
}

/// Increments `session_ver` and returns the new value.
///
/// Writes `game.accounts`. Locks the account row for the update.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the account does not exist.
pub async fn bump_session_ver(tx: &mut Tx<'_>, id: AccountId) -> Result<i32, DbError> {
    let ver: Option<i32> = crate::encode::query_scalar(
        "update game.accounts
         set session_ver = session_ver + 1
         where account_id = $1
         returning session_ver",
    )
    .bind(id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    ver.ok_or(DbError::NotFound)
}

/// Current `session_ver`, if the account exists.
///
/// Reads `game.accounts`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn session_ver(tx: &mut Tx<'_>, id: AccountId) -> Result<Option<i32>, DbError> {
    crate::encode::query_scalar("select session_ver from game.accounts where account_id = $1")
        .bind(id)
        .fetch_optional(tx.as_executor())
        .await
        .map_err(map_sql)
}

/// Sets `onboarded`.
///
/// Writes `game.accounts`. Locks the account row for the update.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the account does not exist.
pub async fn set_onboarded(tx: &mut Tx<'_>, id: AccountId, onboarded: bool) -> Result<(), DbError> {
    one(
        crate::encode::query("update game.accounts set onboarded = $2 where account_id = $1")
            .bind(id)
            .bind(onboarded)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?,
    )
}

/// Sets `display_name`.
///
/// Writes `game.accounts`. Locks the account row for the update.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the account does not exist.
pub async fn set_display_name(
    tx: &mut Tx<'_>,
    id: AccountId,
    display_name: &str,
) -> Result<(), DbError> {
    one(
        crate::encode::query("update game.accounts set display_name = $2 where account_id = $1")
            .bind(id)
            .bind(display_name)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?,
    )
}

/// Sets the display name and the onboarded flag together.
///
/// Writes `game.accounts`. An unknown account is not an error.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn set_profile(
    tx: &mut Tx<'_>,
    id: AccountId,
    display_name: &str,
    onboarded: bool,
) -> Result<(), DbError> {
    crate::encode::query(
        "update game.accounts set display_name = $2, onboarded = $3 where account_id = $1",
    )
    .bind(id)
    .bind(display_name)
    .bind(onboarded)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Session version, status and last-seen time of one account.
///
/// Reads `game.accounts`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the id is unknown.
pub async fn session_row(tx: &mut Tx<'_>, id: AccountId) -> Result<SessionRow, DbError> {
    let row: Option<SessionRow> = crate::encode::query_as(
        "select session_ver, status, last_seen_at from game.accounts where account_id = $1",
    )
    .bind(id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    row.ok_or(DbError::NotFound)
}

/// Accounts seen at or after `since`.
///
/// Reads `game.accounts`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn players_seen_since(tx: &mut Tx<'_>, since: DateTime<Utc>) -> Result<i64, DbError> {
    crate::encode::query_scalar(
        "select count(*)::bigint from game.accounts where last_seen_at >= $1",
    )
    .bind(since)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Sets `session_ver` back to `ver`. A fresh start bumps it (logging every
/// session out); the player who asked for it keeps theirs.
///
/// Writes `game.accounts`. An unknown account is not an error.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn set_session_ver(tx: &mut Tx<'_>, id: AccountId, ver: i32) -> Result<(), DbError> {
    crate::encode::query("update game.accounts set session_ver = $2 where account_id = $1")
        .bind(id)
        .bind(ver)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    Ok(())
}

/// Display names for the given accounts. Missing ids are omitted.
///
/// Reads `game.accounts`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn display_names(
    tx: &mut Tx<'_>,
    ids: &[AccountId],
) -> Result<Vec<(AccountId, String)>, DbError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<NameRow> = crate::encode::query_as(
        "select account_id, display_name from game.accounts where account_id = any($1)",
    )
    .bind(ids)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(rows
        .into_iter()
        .map(|row| (row.account_id, row.display_name))
        .collect())
}

struct ConsumedRow {
    email: String,
    account_id: Option<AccountId>,
    next: Option<String>,
}

row!(ConsumedRow {
    email,
    account_id,
    next
});

struct NameRow {
    account_id: AccountId,
    display_name: String,
}

row!(NameRow {
    account_id,
    display_name
});

#[allow(clippy::needless_pass_by_value, reason = "used as a `map` callback")]
fn one(result: sqlx::postgres::PgQueryResult) -> Result<(), DbError> {
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

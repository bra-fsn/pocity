//! Errors returned by repository calls.

use thiserror::Error;

/// A failure from the database layer.
///
/// Display text is a lowercase key. Callers map it to an API error; they do
/// not show it to players.
#[derive(Debug, Error)]
pub enum DbError {
    /// The row the caller asked for is not there.
    #[error("not found")]
    NotFound,
    /// Serialization failure (`40001`), a deadlock (`40P01`), or a lock wait
    /// that hit `lock_timeout` (`55P03`). The transaction (or savepoint) was
    /// rolled back; the caller may retry.
    #[error("conflict")]
    Conflict,
    /// `game.post_tx` raised `insufficient_funds`.
    ///
    /// `player:`, `escrow:`, and `deposit:` balances cannot go below zero.
    #[error("insufficient funds")]
    InsufficientFunds,
    /// The ledger lines do not sum to zero, or `game.post_tx` raised
    /// `unbalanced_tx`.
    #[error("unbalanced")]
    Unbalanced,
    /// A check, foreign key, unique violation, or a game rule such as
    /// `plot_frozen`. The string is a key, not a sentence.
    #[error("constraint {0}")]
    Constraint(String),
    /// Any other `sqlx` error.
    #[error(transparent)]
    Sql(sqlx::Error),
}

/// Maps a driver error onto [`DbError`].
pub(crate) fn map_sql(err: sqlx::Error) -> DbError {
    if matches!(err, sqlx::Error::RowNotFound) {
        return DbError::NotFound;
    }
    let classified = err.as_database_error().and_then(|db| {
        let code = db.code().map(std::borrow::Cow::into_owned);
        let message = db.message().to_owned();
        let constraint = db.constraint().map(str::to_owned);
        classify(code.as_deref(), &message, constraint.as_deref())
    });
    classified.unwrap_or(DbError::Sql(err))
}

/// Rejects a negative SQL `limit`.
pub(crate) fn nonneg_limit(limit: i64) -> Result<i64, DbError> {
    if limit < 0 {
        Err(DbError::Constraint("limit".to_owned()))
    } else {
        Ok(limit)
    }
}

/// Classifies a Postgres error from its `SQLSTATE`, message, and constraint.
pub(crate) fn classify(
    code: Option<&str>,
    message: &str,
    constraint: Option<&str>,
) -> Option<DbError> {
    if matches!(code, Some("40001" | "40P01" | "55P03")) {
        return Some(DbError::Conflict);
    }
    if message.contains("insufficient_funds") {
        return Some(DbError::InsufficientFunds);
    }
    if message.contains("unbalanced") {
        return Some(DbError::Unbalanced);
    }
    match code {
        Some("23505" | "23503" | "23514" | "23502" | "23P01" | "P0001") => {
            let key = constraint.unwrap_or(message);
            Some(DbError::Constraint(key.to_owned()))
        }
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{DbError, classify};

    #[test]
    fn serialization_and_deadlock_are_conflicts() {
        assert!(matches!(
            classify(Some("40001"), "could not serialize access", None),
            Some(DbError::Conflict)
        ));
        assert!(matches!(
            classify(Some("40P01"), "deadlock detected", None),
            Some(DbError::Conflict)
        ));
        assert!(matches!(
            classify(
                Some("55P03"),
                "canceling statement due to lock timeout",
                None
            ),
            Some(DbError::Conflict)
        ));
    }

    #[test]
    fn ledger_exceptions_win_over_the_generic_raise() {
        assert!(matches!(
            classify(Some("P0001"), "insufficient_funds", None),
            Some(DbError::InsufficientFunds)
        ));
        assert!(matches!(
            classify(Some("P0001"), "unbalanced_tx", None),
            Some(DbError::Unbalanced)
        ));
        assert!(matches!(
            classify(Some("P0001"), "purge_old requires a timestamp", None),
            Some(DbError::Constraint(message)) if message == "purge_old requires a timestamp"
        ));
    }

    #[test]
    fn unique_violations_keep_the_constraint_name() {
        assert!(matches!(
            classify(Some("23505"), "duplicate key", Some("accounts_email_key")),
            Some(DbError::Constraint(name)) if name == "accounts_email_key"
        ));
        assert!(classify(Some("42P01"), "missing relation", None).is_none());
    }
}

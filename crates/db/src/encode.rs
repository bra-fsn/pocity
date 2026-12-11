//! Bind and decode domain values without implementing `sqlx` traits for them.
//!
//! `sqlx::Type` is a foreign trait and the domain newtypes live in `terra-core`,
//! so this crate cannot implement it for those types. [`Arg`] turns a domain
//! value into the primitive Postgres stores. [`Col`] reads that primitive back.
//! The public row structs still carry the domain types.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::encode::Encode;
use sqlx::postgres::{PgArguments, PgRow};
use sqlx::types::Json;
use sqlx::{Decode, FromRow, Postgres, Row, Type};
use terra_core::domain::{
    AccountId, AuctionId, AuctionKind, AuctionStatus, BusinessCategory, BusinessId, BusinessStatus,
    CityId, CivicKind, Coins, DailySlot, ElectionId, ElectionPhase, HazardKind, Hobby, Housing,
    LedgerAccount, LedgerKind, Lever, MortgageId, OpeningHours, PlotId, PlotKind, PlotStatus,
    PoiId, PriceLevel, ProposalId, RentalId, RentalStatus, Seniority, TxId,
};
use uuid::Uuid;

use crate::error::DbError;

/// Reads one column into `Self`.
pub(crate) trait Col: Sized {
    /// Decodes the named column.
    fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error>;
}

fn bad_col(name: &str, err: impl std::error::Error + Send + Sync + 'static) -> sqlx::Error {
    sqlx::Error::ColumnDecode {
        index: name.to_owned(),
        source: Box::new(err),
    }
}

macro_rules! col_decode {
    ($($ty:ty),* $(,)?) => {$(
        impl Col for $ty {
            fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
                row.try_get(name)
            }
        }
    )*};
}

col_decode!(
    i16,
    i32,
    i64,
    f32,
    f64,
    bool,
    String,
    Uuid,
    DateTime<Utc>,
    NaiveDate,
    Vec<u8>,
    Vec<String>,
    Option<i16>,
    Option<i32>,
    Option<i64>,
    Option<f32>,
    Option<f64>,
    Option<bool>,
    Option<String>,
    Option<Uuid>,
    Option<DateTime<Utc>>,
    Option<NaiveDate>,
    Option<Value>,
    Json<terra_core::domain::Needs>,
    Json<terra_core::domain::Traits>,
);

/// A SQL `null` in a `jsonb` column reads as `Value::Null`, so a nullable
/// column (`training`, `travel`) needs no `Option` in the row struct.
impl Col for Value {
    fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
        Ok(row
            .try_get::<Option<Value>, _>(name)?
            .unwrap_or(Value::Null))
    }
}

macro_rules! col_uuid {
    ($($ty:ty),* $(,)?) => {$(
        impl Col for $ty {
            fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
                let id: Uuid = row.try_get(name)?;
                Ok(<$ty>::from_uuid(id))
            }
        }

        impl Col for Option<$ty> {
            fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
                let id: Option<Uuid> = row.try_get(name)?;
                Ok(id.map(<$ty>::from_uuid))
            }
        }
    )*};
}

col_uuid!(
    AccountId, BusinessId, AuctionId, RentalId, MortgageId, ProposalId, ElectionId, TxId,
);

impl Col for CityId {
    fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
        let id: i64 = row.try_get(name)?;
        Ok(Self::new(id))
    }
}

impl Col for Option<CityId> {
    fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
        let id: Option<i64> = row.try_get(name)?;
        Ok(id.map(CityId::new))
    }
}

impl Col for Coins {
    fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
        let centi: i64 = row.try_get(name)?;
        Ok(Self::from_centi(centi))
    }
}

impl Col for Option<Coins> {
    fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
        let centi: Option<i64> = row.try_get(name)?;
        Ok(centi.map(Coins::from_centi))
    }
}

macro_rules! col_text_id {
    ($ty:ty, $new:path) => {
        impl Col for $ty {
            fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
                let text: String = row.try_get(name)?;
                $new(text).map_err(|err| bad_col(name, err))
            }
        }

        impl Col for Option<$ty> {
            fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
                let text: Option<String> = row.try_get(name)?;
                text.map(|text| $new(text).map_err(|err| bad_col(name, err)))
                    .transpose()
            }
        }
    };
}

col_text_id!(PlotId, PlotId::new);
col_text_id!(PoiId, PoiId::new);

macro_rules! col_text {
    ($($ty:ty),* $(,)?) => {$(
        impl Col for $ty {
            fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
                let text: String = row.try_get(name)?;
                text.parse().map_err(|err| bad_col(name, err))
            }
        }

        impl Col for Option<$ty> {
            fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
                let text: Option<String> = row.try_get(name)?;
                text.map(|text| text.parse().map_err(|err| bad_col(name, err)))
                    .transpose()
            }
        }
    )*};
}

col_text!(
    PlotStatus,
    PlotKind,
    CivicKind,
    PriceLevel,
    OpeningHours,
    Housing,
    Seniority,
    Hobby,
    RentalStatus,
    AuctionKind,
    AuctionStatus,
    BusinessStatus,
    DailySlot,
    HazardKind,
    ElectionPhase,
    Lever,
    LedgerAccount,
    LedgerKind,
);

/// Registry rows whose `category` is not a category this build knows.
static UNKNOWN_CATEGORIES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many registry categories were read as unknown since the process started.
#[must_use]
pub fn unknown_categories_seen() -> u64 {
    UNKNOWN_CATEGORIES.load(std::sync::atomic::Ordering::Relaxed)
}

/// Decodes a stored category. The registry is built from
/// `config/businesses.yaml`, which can gain a category before the code does:
/// an unknown one reads as no category (counted in
/// `terra_registry_unknown_category_total`) instead of failing the query.
pub(crate) fn category_or_none(text: Option<&str>) -> Option<BusinessCategory> {
    let text = text?;
    if let Ok(category) = text.parse() {
        return Some(category);
    }
    UNKNOWN_CATEGORIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    metrics::counter!("terra_registry_unknown_category_total").increment(1);
    tracing::debug!(category = text, "unknown registry category read as none");
    None
}

impl Col for Option<BusinessCategory> {
    fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
        let text: Option<String> = row.try_get(name)?;
        Ok(category_or_none(text.as_deref()))
    }
}

impl Col for BusinessCategory {
    fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
        let text: String = row.try_get(name)?;
        text.parse().map_err(|err| bad_col(name, err))
    }
}

impl Col for Vec<Hobby> {
    fn col(row: &PgRow, name: &str) -> Result<Self, sqlx::Error> {
        let texts: Vec<String> = row.try_get(name)?;
        texts
            .into_iter()
            .map(|text| text.parse().map_err(|err| bad_col(name, err)))
            .collect()
    }
}

/// A value that can be sent as one Postgres parameter.
pub(crate) trait Arg<'q> {
    /// Appends the parameter.
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q;
}

/// Query builder that accepts an [`Arg`].
pub(crate) trait BindArg<'q>: Sized {
    /// Binds one already-encoded value.
    fn put<T>(self, value: T) -> Self
    where
        T: Encode<'q, Postgres> + Type<Postgres> + Send + 'q;
}

macro_rules! arg_value {
    ($($ty:ty),* $(,)?) => {$(
        impl<'q> Arg<'q> for $ty {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self)
            }
        }

        impl<'q> Arg<'q> for &'q $ty {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self)
            }
        }
    )*};
}

arg_value!(
    i16,
    i32,
    i64,
    f32,
    f64,
    bool,
    String,
    Uuid,
    DateTime<Utc>,
    NaiveDate,
    Value,
    Vec<u8>,
    Vec<String>,
    Vec<i64>,
    Vec<Uuid>,
    Vec<Value>,
    Vec<i32>,
    Option<i16>,
    Option<i32>,
    Option<i64>,
    Option<f32>,
    Option<f64>,
    Option<bool>,
    Option<String>,
    Option<Uuid>,
    Option<DateTime<Utc>>,
    Option<NaiveDate>,
    Option<Value>,
);

impl<'q> Arg<'q> for &'q str {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self)
    }
}

impl<'q> Arg<'q> for Option<&'q str> {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self)
    }
}

impl<'q> Arg<'q> for &'q [u8] {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self)
    }
}

impl<'q> Arg<'q> for &'q [String] {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self)
    }
}

impl<'q> Arg<'q> for &'q [i64] {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self)
    }
}

impl<'q> Arg<'q> for &'q [Uuid] {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self)
    }
}

impl<'q> Arg<'q> for &'q [Value] {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self)
    }
}

impl<'q> Arg<'q> for &'q [Hobby] {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(
            self.iter()
                .map(|hobby| hobby.as_str().to_owned())
                .collect::<Vec<_>>(),
        )
    }
}

impl<'q, T> Arg<'q> for Json<T>
where
    T: Serialize + Send + Sync + 'q,
{
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self)
    }
}

macro_rules! arg_uuid {
    ($($ty:ty),* $(,)?) => {$(
        impl<'q> Arg<'q> for $ty {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self.as_uuid())
            }
        }

        impl<'q> Arg<'q> for &'q $ty {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self.as_uuid())
            }
        }

        impl<'q> Arg<'q> for Option<$ty> {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self.map(<$ty>::as_uuid))
            }
        }

        impl<'q> Arg<'q> for &'q [$ty] {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self.iter().copied().map(<$ty>::as_uuid).collect::<Vec<_>>())
            }
        }

        impl<'q> Arg<'q> for &'q Vec<$ty> {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self.iter().copied().map(<$ty>::as_uuid).collect::<Vec<_>>())
            }
        }
    )*};
}

arg_uuid!(
    AccountId, BusinessId, AuctionId, RentalId, MortgageId, ProposalId, ElectionId, TxId,
);

impl<'q> Arg<'q> for CityId {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self.get())
    }
}

impl<'q> Arg<'q> for &'q CityId {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self.get())
    }
}

impl<'q> Arg<'q> for Option<CityId> {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self.map(CityId::get))
    }
}

impl<'q> Arg<'q> for Coins {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self.centi())
    }
}

impl<'q> Arg<'q> for &'q Coins {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self.centi())
    }
}

impl<'q> Arg<'q> for Option<Coins> {
    fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
        query.put(self.map(Coins::centi))
    }
}

macro_rules! arg_text_id {
    ($ty:ty) => {
        impl<'q> Arg<'q> for $ty {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self.as_str().to_owned())
            }
        }

        impl<'q> Arg<'q> for &'q $ty {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self.as_str())
            }
        }

        impl<'q> Arg<'q> for Option<$ty> {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self.map(|id| id.as_str().to_owned()))
            }
        }

        impl<'q> Arg<'q> for Option<&'q $ty> {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self.map(|id| id.as_str()))
            }
        }

        impl<'q> Arg<'q> for &'q [$ty] {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(
                    self.iter()
                        .map(|id| id.as_str().to_owned())
                        .collect::<Vec<_>>(),
                )
            }
        }

        impl<'q> Arg<'q> for &'q Vec<$ty> {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(
                    self.iter()
                        .map(|id| id.as_str().to_owned())
                        .collect::<Vec<_>>(),
                )
            }
        }
    };
}

arg_text_id!(PlotId);
arg_text_id!(PoiId);

macro_rules! arg_enum {
    ($($ty:ty),* $(,)?) => {$(
        impl<'q> Arg<'q> for $ty {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self.as_str())
            }
        }

        impl<'q> Arg<'q> for Option<$ty> {
            fn apply<Q: BindArg<'q>>(self, query: Q) -> Q {
                query.put(self.map(|value| value.as_str().to_owned()))
            }
        }
    )*};
}

arg_enum!(
    PlotStatus,
    PlotKind,
    BusinessCategory,
    CivicKind,
    PriceLevel,
    OpeningHours,
    Housing,
    Seniority,
    Hobby,
    RentalStatus,
    AuctionKind,
    AuctionStatus,
    BusinessStatus,
    DailySlot,
    HazardKind,
    ElectionPhase,
    Lever,
    LedgerKind,
);

/// Statement with no row mapping.
#[must_use]
pub(crate) struct Statement<'q> {
    inner: sqlx::query::Query<'q, Postgres, PgArguments>,
}

/// Rows mapped with [`FromRow`].
#[must_use]
pub(crate) struct Rows<'q, O> {
    inner: sqlx::query::QueryAs<'q, Postgres, O, PgArguments>,
}

/// One decoded column.
#[must_use]
pub(crate) struct Scalar<'q, O> {
    inner: sqlx::query::QueryScalar<'q, Postgres, O, PgArguments>,
}

/// Starts a statement.
pub(crate) fn query(sql: &str) -> Statement<'_> {
    Statement {
        inner: sqlx::query(sql),
    }
}

/// Starts a row query.
pub(crate) fn query_as<O>(sql: &str) -> Rows<'_, O>
where
    O: for<'r> FromRow<'r, PgRow>,
{
    Rows {
        inner: sqlx::query_as(sql),
    }
}

/// Starts a single-column query.
pub(crate) fn query_scalar<O>(sql: &str) -> Scalar<'_, O>
where
    O: for<'r> Decode<'r, Postgres> + Type<Postgres>,
{
    Scalar {
        inner: sqlx::query_scalar(sql),
    }
}

impl<'q> BindArg<'q> for Statement<'q> {
    fn put<T>(self, value: T) -> Self
    where
        T: Encode<'q, Postgres> + Type<Postgres> + Send + 'q,
    {
        Self {
            inner: self.inner.bind(value),
        }
    }
}

impl<'q, O> BindArg<'q> for Rows<'q, O> {
    fn put<T>(self, value: T) -> Self
    where
        T: Encode<'q, Postgres> + Type<Postgres> + Send + 'q,
    {
        Self {
            inner: self.inner.bind(value),
        }
    }
}

impl<'q, O> BindArg<'q> for Scalar<'q, O> {
    fn put<T>(self, value: T) -> Self
    where
        T: Encode<'q, Postgres> + Type<Postgres> + Send + 'q,
    {
        Self {
            inner: self.inner.bind(value),
        }
    }
}

impl<'q> Statement<'q> {
    /// Binds one argument.
    pub(crate) fn bind(self, value: impl Arg<'q>) -> Self {
        value.apply(self)
    }

    /// Runs the statement.
    pub(crate) async fn execute<'e, E>(
        self,
        executor: E,
    ) -> Result<sqlx::postgres::PgQueryResult, sqlx::Error>
    where
        E: sqlx::Executor<'e, Database = Postgres>,
    {
        self.inner.execute(executor).await
    }
}

impl<'q, O> Rows<'q, O> {
    /// Binds one argument.
    pub(crate) fn bind(self, value: impl Arg<'q>) -> Self {
        value.apply(self)
    }

    /// Reads every row.
    pub(crate) async fn fetch_all<'e, E>(self, executor: E) -> Result<Vec<O>, sqlx::Error>
    where
        E: sqlx::Executor<'e, Database = Postgres>,
        O: Send + Unpin + for<'r> FromRow<'r, PgRow>,
    {
        self.inner.fetch_all(executor).await
    }

    /// Reads one row.
    pub(crate) async fn fetch_one<'e, E>(self, executor: E) -> Result<O, sqlx::Error>
    where
        E: sqlx::Executor<'e, Database = Postgres>,
        O: Send + Unpin + for<'r> FromRow<'r, PgRow>,
    {
        self.inner.fetch_one(executor).await
    }

    /// Reads one row, or `None` when the query returns nothing.
    pub(crate) async fn fetch_optional<'e, E>(self, executor: E) -> Result<Option<O>, sqlx::Error>
    where
        E: sqlx::Executor<'e, Database = Postgres>,
        O: Send + Unpin + for<'r> FromRow<'r, PgRow>,
    {
        self.inner.fetch_optional(executor).await
    }

    /// Streams rows. The stream borrows the executor.
    pub(crate) fn fetch<'e, E>(
        self,
        executor: E,
    ) -> impl futures::Stream<Item = Result<O, sqlx::Error>> + Send + 'e
    where
        'q: 'e,
        E: sqlx::Executor<'e, Database = Postgres> + 'e,
        O: Send + Unpin + for<'r> FromRow<'r, PgRow> + 'e,
    {
        self.inner.fetch(executor)
    }
}

impl<'q, O> Scalar<'q, O> {
    /// Binds one argument.
    pub(crate) fn bind(self, value: impl Arg<'q>) -> Self {
        value.apply(self)
    }

    /// Reads the column.
    pub(crate) async fn fetch_one<'e, E>(self, executor: E) -> Result<O, sqlx::Error>
    where
        E: sqlx::Executor<'e, Database = Postgres>,
        O: Send + Unpin + for<'r> Decode<'r, Postgres> + Type<Postgres>,
    {
        self.inner.fetch_one(executor).await
    }

    /// Reads the column, or `None` when the query returns nothing.
    pub(crate) async fn fetch_optional<'e, E>(self, executor: E) -> Result<Option<O>, sqlx::Error>
    where
        E: sqlx::Executor<'e, Database = Postgres>,
        O: Send + Unpin + for<'r> Decode<'r, Postgres> + Type<Postgres>,
    {
        self.inner.fetch_optional(executor).await
    }

    /// Reads every value.
    pub(crate) async fn fetch_all<'e, E>(self, executor: E) -> Result<Vec<O>, sqlx::Error>
    where
        E: sqlx::Executor<'e, Database = Postgres>,
        O: Send + Unpin + for<'r> Decode<'r, Postgres> + Type<Postgres>,
    {
        self.inner.fetch_all(executor).await
    }
}

/// Parses a plot id loaded as `text`.
pub(crate) fn parse_plot(text: String) -> Result<PlotId, DbError> {
    PlotId::new(text).map_err(|err| DbError::Sql(sqlx::Error::Decode(Box::new(err))))
}

macro_rules! row {
    ($name:ident { $($field:ident),+ $(,)? }) => {
        impl<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> for $name {
            fn from_row(row: &'r sqlx::postgres::PgRow) -> Result<Self, sqlx::Error> {
                Ok(Self {
                    $($field: $crate::encode::Col::col(row, stringify!($field))?,)+
                })
            }
        }
    };
}

pub(crate) use row;

#[cfg(test)]
mod tests {
    use terra_core::domain::BusinessCategory;

    use super::{category_or_none, unknown_categories_seen};

    #[test]
    fn an_unknown_registry_category_reads_as_none_and_is_counted() {
        let before = unknown_categories_seen();
        assert_eq!(category_or_none(None), None);
        assert_eq!(
            category_or_none(Some("cafe")),
            Some(BusinessCategory::Cafe),
            "a known category still decodes"
        );
        assert_eq!(unknown_categories_seen(), before);
        assert_eq!(category_or_none(Some("axe_throwing_lounge")), None);
        assert_eq!(unknown_categories_seen(), before + 1);
    }
}

//! SQLite integer columns that hold unsigned counters.

use crate::error::DbError;

/// Stores an unsigned counter in an SQLite integer column.
pub(crate) fn to_sql_int(value: u64, what: &str) -> Result<i64, DbError> {
    i64::try_from(value)
        .map_err(|_| DbError::InvalidOpLog(format!("{what} {value} does not fit SQLite's range")))
}

/// Reads an SQLite integer column that holds an unsigned counter.
pub(crate) fn from_sql_int(value: i64, column: &str) -> Result<u64, DbError> {
    u64::try_from(value).map_err(|_| DbError::InvalidOpLog(format!("{column} {value} is negative")))
}

//! Sanitized, structured causes for PostgreSQL failures (SEC-001, OPS-008).
//!
//! Adapters erase `sqlx::Error` into the payload-free `StorageError`, so the cause is
//! logged here, where the error is still in hand. `sqlx::Error`'s `Display` is never
//! logged: database errors echo server messages such as
//! `invalid input syntax for type uuid: "<bound value>"`, and protocol, encode and
//! decode errors can carry row or parameter data. Only a fixed kind and, for database
//! errors, the five-character SQLSTATE are recorded.

use crate::modules::uow::StorageError;

/// Tracing target for storage failure causes.
pub const TARGET: &str = "relay::storage";

/// Fixed, value-free classification of a `sqlx::Error`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbFailureKind {
    /// No pooled connection became free within the acquire timeout.
    PoolTimeout,
    /// The pool was closed (shutdown).
    PoolClosed,
    /// The server returned an error; see the SQLSTATE.
    Database,
    /// Socket-level failure talking to the server.
    Io,
    Tls,
    Protocol,
    RowNotFound,
    Decode,
    Encode,
    Configuration,
    WorkerCrashed,
    Transaction,
    Other,
}

impl DbFailureKind {
    /// Classifies `err` without reading any of its text.
    pub fn of(err: &sqlx::Error) -> Self {
        use sqlx::Error as E;
        match err {
            E::PoolTimedOut => Self::PoolTimeout,
            E::PoolClosed => Self::PoolClosed,
            E::Database(_) => Self::Database,
            E::Io(_) => Self::Io,
            E::Tls(_) => Self::Tls,
            E::Protocol(_) => Self::Protocol,
            E::RowNotFound => Self::RowNotFound,
            E::TypeNotFound { .. }
            | E::ColumnIndexOutOfBounds { .. }
            | E::ColumnNotFound(_)
            | E::ColumnDecode { .. }
            | E::Decode(_) => Self::Decode,
            E::Encode(_) => Self::Encode,
            E::Configuration(_) | E::InvalidArgument(_) | E::ConfigFile(_) => Self::Configuration,
            E::WorkerCrashed => Self::WorkerCrashed,
            E::InvalidSavePointStatement | E::BeginFailed => Self::Transaction,
            _ => Self::Other,
        }
    }

    /// Stable log value.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PoolTimeout => "pool_timeout",
            Self::PoolClosed => "pool_closed",
            Self::Database => "database",
            Self::Io => "io",
            Self::Tls => "tls",
            Self::Protocol => "protocol",
            Self::RowNotFound => "row_not_found",
            Self::Decode => "decode",
            Self::Encode => "encode",
            Self::Configuration => "configuration",
            Self::WorkerCrashed => "worker_crashed",
            Self::Transaction => "transaction",
            Self::Other => "other",
        }
    }
}

/// The SQLSTATE of a database error, only when it has the standard five-character
/// alphanumeric shape (a class and condition code, never a value).
pub fn sqlstate(err: &sqlx::Error) -> Option<String> {
    let sqlx::Error::Database(db) = err else {
        return None;
    };
    let code = db.code()?;
    (code.len() == 5 && code.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| code.into_owned())
}

/// Logs the sanitized cause of a failed storage `operation` (a fixed name such as
/// `session_is_active`) at warn level under [`TARGET`].
pub fn log_storage_failure(operation: &'static str, err: &sqlx::Error) {
    let kind = DbFailureKind::of(err);
    let sqlstate = sqlstate(err);
    tracing::warn!(
        target: TARGET,
        operation,
        kind = kind.as_str(),
        sqlstate = sqlstate.as_deref(),
        "storage operation failed"
    );
}

/// `map_err` adapter: logs the sanitized cause of `operation`, then erases it to
/// [`StorageError`].
pub fn storage_error(operation: &'static str) -> impl FnOnce(sqlx::Error) -> StorageError {
    move |err| {
        log_storage_failure(operation, &err);
        StorageError
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_without_reading_text() {
        assert_eq!(
            DbFailureKind::of(&sqlx::Error::PoolTimedOut),
            DbFailureKind::PoolTimeout
        );
        assert_eq!(
            DbFailureKind::of(&sqlx::Error::PoolClosed),
            DbFailureKind::PoolClosed
        );
        assert_eq!(
            DbFailureKind::of(&sqlx::Error::Protocol("p".into())),
            DbFailureKind::Protocol
        );
        assert_eq!(
            DbFailureKind::of(&sqlx::Error::ColumnNotFound("c".into())),
            DbFailureKind::Decode
        );
        assert_eq!(
            DbFailureKind::of(&sqlx::Error::Io(std::io::Error::from(
                std::io::ErrorKind::ConnectionReset
            ))),
            DbFailureKind::Io
        );
        assert_eq!(DbFailureKind::PoolTimeout.as_str(), "pool_timeout");
        assert_eq!(sqlstate(&sqlx::Error::PoolTimedOut), None);
    }
}

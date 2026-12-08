//! Typed error enum for the users module (BE-044, SEC-001).

use thiserror::Error;

use crate::modules::uow::StorageError;

/// Validation and persistence failures for user identity and credentials.
///
/// Messages state the rule without echoing caller input (SEC-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum UsersError {
    #[error("handle must be 3-32 characters of a-z, 0-9 or _")]
    InvalidHandle,
    #[error(
        "email must be at most 254 bytes in local@domain format with a dot in domain and no whitespace"
    )]
    InvalidEmail,
    #[error("password must be at least 10 characters")]
    PasswordTooShort,
    #[error("password must be at most 128 characters")]
    PasswordTooLong,
    #[error("handle is already taken")]
    HandleTaken,
    #[error(transparent)]
    Storage(#[from] StorageError),
}

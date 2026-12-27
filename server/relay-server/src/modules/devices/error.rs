//! Devices module error types (BE-044).

use thiserror::Error;

use crate::modules::uow::StorageError;

/// Errors returned by device validation, policy checks, and persistence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DevicesError {
    #[error("unknown device platform")]
    UnknownPlatform,
    #[error("invalid device name")]
    InvalidName,
    #[error("maximum active device limit reached")]
    LimitReached,
    #[error("device not found")]
    NotFound,
    #[error("inactive session")]
    Inactive,
    #[error("push address collision")]
    PushCollision,
    #[error(transparent)]
    Storage(#[from] StorageError),
}

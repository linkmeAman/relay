//! Devices module error types (BE-044).

use thiserror::Error;

/// Errors returned by device validation and policy checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DevicesError {
    #[error("unknown device platform")]
    UnknownPlatform,
    #[error("invalid device name")]
    InvalidName,
    #[error("maximum active device limit reached")]
    LimitReached,
    #[error("device not found")]
    NotFound,
}

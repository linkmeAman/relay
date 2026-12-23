//! Receipts module error types (BE-044, SEC-001).

use relay_domain::EventSeq;
use thiserror::Error;

use crate::modules::{devices::InactiveCause, uow::StorageError};

/// Errors returned by delivery acknowledgement and read marker processing (`BE-023`, `BE-024`, `PRO-040`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ReceiptsError {
    #[error("invalid acknowledgement cursor")]
    InvalidCursor,
    #[error("read position is above the conversation head")]
    InvalidReadSequence,
    /// Same answer for an unknown conversation and for a caller who is not a member (`SEC-014`).
    #[error("conversation not found")]
    NotFound,
    #[error("sync cursor expired; reset required")]
    ResetRequired { head: EventSeq },
    #[error("caller is not active")]
    Inactive(InactiveCause),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

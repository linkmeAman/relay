//! Sync module error types (BE-044, SEC-001).

use relay_domain::EventSeq;
use thiserror::Error;

use crate::modules::uow::StorageError;

/// Errors returned by event-type parsing, sync cursor paging, and persistence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum SyncError {
    #[error("unknown event type")]
    UnknownEventType,
    #[error("sync cursor expired; reset required")]
    ResetRequired { head: EventSeq },
    #[error(transparent)]
    Storage(#[from] StorageError),
}

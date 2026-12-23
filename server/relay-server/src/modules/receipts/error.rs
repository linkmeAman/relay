//! Receipts module error types (BE-044, SEC-001).

use relay_domain::EventSeq;
use thiserror::Error;

use crate::modules::uow::StorageError;

/// Errors returned by delivery acknowledgement processing (`BE-023`, `PRO-040`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ReceiptsError {
    #[error("invalid acknowledgement cursor")]
    InvalidCursor,
    #[error("sync cursor expired; reset required")]
    ResetRequired { head: EventSeq },
    #[error("calling device is not active")]
    DeviceInactive,
    #[error(transparent)]
    Storage(#[from] StorageError),
}

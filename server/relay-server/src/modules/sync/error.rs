//! Sync module error types (BE-044, SEC-001).

use relay_domain::EventSeq;
use thiserror::Error;

use crate::modules::uow::StorageError;

/// Why a stored event has no wire form (`ADR-056`). It never carries the stored value (`SEC-001`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum UnrepresentableReason {
    #[error("unknown event type")]
    UnknownEventType,
    #[error("missing conversation id")]
    MissingConversation,
}

impl UnrepresentableReason {
    /// Fixed name for logs.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnknownEventType => "unknown_event_type",
            Self::MissingConversation => "missing_conversation_id",
        }
    }
}

/// Errors returned by event-type parsing, sync cursor paging, and persistence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum SyncError {
    /// The first stored event of a page that has no wire form. `SyncService::page` turns it into
    /// `ResetRequired` or `CounterBehindEvent`.
    #[error("stored event cannot be sent: {reason}")]
    Unrepresentable {
        event_seq: EventSeq,
        reason: UnrepresentableReason,
    },
    /// The user's counter is lower than a stored event, so no head is safe to reset to. The data
    /// needs repair (`ADR-056`).
    #[error("event counter is behind a stored event")]
    CounterBehindEvent,
    #[error("sync cursor expired; reset required")]
    ResetRequired { head: EventSeq },
    #[error(transparent)]
    Storage(#[from] StorageError),
}

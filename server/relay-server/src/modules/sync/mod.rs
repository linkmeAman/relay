//! Sync module public facade: per-user event log and cursor paging (ARC-019, ARC-020, ADR-015).

mod error;
mod model;
mod ports;
mod service;

pub use error::{SyncError, UnrepresentableReason};
pub use model::{CursorBounds, EventPage, EventType, NewUserEvent, UserEvent};
pub use ports::{
    CleanupEvents, DeletionCounterRepository, RemovalEvents, SyncReceiptRepository, SyncRepository,
};
pub use service::{MAX_PAGE_LIMIT, RESET_THRESHOLD, SyncService};

pub use ports::RemainingEvents;

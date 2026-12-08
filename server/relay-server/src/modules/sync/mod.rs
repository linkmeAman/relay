//! Sync module public facade: per-user event log and cursor paging (ARC-019, ARC-020, ADR-015).

mod error;
mod model;
mod ports;
mod service;

pub use error::SyncError;
pub use model::{EventPage, EventType, NewUserEvent, UserEvent};
pub use ports::SyncRepository;
pub use service::{MAX_PAGE_LIMIT, RESET_THRESHOLD, SyncService};

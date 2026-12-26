//! One-chat cleanup for deleted authors (ADR-062).
mod error;
mod model;
mod ports;
mod service;

pub use error::CleanupError;
pub use model::Remaining;
pub use ports::{RemainingPushAttempts, RemovalPushAttempts};
pub use service::{ChatCleanupService, nothing_left, remove_access_in, remove_events_in};

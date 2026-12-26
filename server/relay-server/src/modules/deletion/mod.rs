//! One-chat cleanup for deleted authors (ADR-062).
mod account;
mod error;
mod model;
mod ports;
mod service;
mod worker;

pub use account::{AccountDeletionService, DeletionOutcome};
pub use error::CleanupError;
pub use model::Remaining;
pub use ports::{DeletionJobs, RemainingPushAttempts, RemovalMatching, RemovalPushAttempts};
pub use service::{ChatCleanupService, nothing_left, remove_access_in, remove_events_in};
pub use worker::{DeletionMetrics, DeletionWorker, create_job_in};

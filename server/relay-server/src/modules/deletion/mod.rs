//! One-chat cleanup for deleted authors (ADR-062).
mod error;
mod model;
mod ports;
mod service;

pub use error::CleanupError;
pub use service::ChatCleanupService;

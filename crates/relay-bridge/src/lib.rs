//! Thin, guarded Flutter facade. Only generated FRB glue may use unsafe code.
/// Coarse account commands and credential-safe DTOs for the platform adapter.
pub mod api;
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod frb_generated;
mod handler;
/// Scheduling integration used by generated FRB dispatchers.
pub use handler::FLUTTER_RUST_BRIDGE_HANDLER;

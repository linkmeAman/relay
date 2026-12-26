//! Relay server library: composition root, configuration, transport, modules and adapters (ARC-019..ARC-025).
pub mod bootstrap;
pub mod commands;
pub mod config;
pub mod infrastructure;
pub mod modules;
pub mod observability;
pub mod rate_limit;
pub mod taste_engine;
pub mod telemetry;
pub mod transport;

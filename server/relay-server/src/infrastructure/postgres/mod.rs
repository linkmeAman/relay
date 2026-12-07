//! PostgreSQL connection pool and embedded forward-only migration runner (BE-040, BE-041).

use std::time::Duration;

use sqlx::{
    PgPool,
    migrate::{MigrateError, Migrator},
    postgres::PgPoolOptions,
};

use crate::config::DatabaseConfig;

/// Fixed connection acquisition timeout for the PostgreSQL pool.
pub const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

/// Embedded SQLx migrations owned by `server/relay-server/migrations/` (BE-040).
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Connects a `PgPool` using validated startup configuration.
pub async fn connect_pool(config: &DatabaseConfig) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(config.max_connections)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect(config.url())
        .await
}

/// Applies pending embedded migrations idempotently (BE-041).
pub async fn run_migrations(pool: &PgPool) -> Result<(), MigrateError> {
    MIGRATOR.run(pool).await
}

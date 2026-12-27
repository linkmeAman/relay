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

/// Transaction type passed through module ports (ARC-024).
pub type PgTx = sqlx::Transaction<'static, sqlx::Postgres>;

/// Waits for the exclusive transaction advisory lock `key`, held until commit or rollback.
pub(super) async fn advisory_xact_lock(tx: &mut PgTx, key: i64) -> Result<(), sqlx::Error> {
    sqlx::query_scalar!("SELECT pg_advisory_xact_lock($1::bigint)", key)
        .fetch_one(&mut **tx)
        .await?;
    Ok(())
}

/// PostgreSQL implementation of the shared unit-of-work port.
#[derive(Clone)]
pub struct PgUnitOfWork {
    pool: PgPool,
}

impl PgUnitOfWork {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl crate::modules::uow::UnitOfWork for PgUnitOfWork {
    type Tx = PgTx;

    async fn begin(&self) -> Result<PgTx, crate::modules::uow::StorageError> {
        // Explicit, because a database or role default can be stricter. Every statement must see
        // the newest commits: the sync head reread (`ADR-056`) and the services that read after
        // they waited for a lock rely on it.
        self.pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await
            .map_err(failure::storage_error("uow_begin"))
    }

    async fn commit(&self, tx: PgTx) -> Result<(), crate::modules::uow::StorageError> {
        tx.commit()
            .await
            .map_err(failure::storage_error("uow_commit"))
    }
}

pub mod auth;
pub mod deletion_jobs;
pub mod deletion_matching;
pub mod devices;
pub mod email_codes;
pub mod failure;
pub mod ports;
pub mod users;

mod contact_stops;
pub mod conversations;
pub mod messaging;
pub mod outbox;
pub mod push_attempts;
pub mod push_handover;
pub mod receipts;
pub mod sync;

mod chat_reports;
pub mod taste;
mod taste_answers;
pub mod taste_introductions;
mod taste_pictures;
mod taste_removal;
mod taste_reports;
pub mod taste_rounds;

// A small cap keeps matching work from exhausting ordinary traffic's connections.
const MATCHING_MAX_CONNECTIONS: u32 = 3;
// Fail promptly when all matching connections are occupied.
const MATCHING_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(1);
// Bound query work and locks held by idle matching transactions.
const MATCHING_STATEMENT_TIMEOUT: &str = "5s";
const MATCHING_IDLE_TIMEOUT: &str = "5s";

/// Isolated, bounded connections for matching work (ADR-065).
pub async fn connect_matching_pool(config: &DatabaseConfig) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(MATCHING_MAX_CONNECTIONS)
        .acquire_timeout(MATCHING_ACQUIRE_TIMEOUT)
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query!(
                    "SELECT set_config('statement_timeout', $1, false)",
                    MATCHING_STATEMENT_TIMEOUT
                )
                .fetch_one(&mut *connection)
                .await?;
                sqlx::query!(
                    "SELECT set_config('idle_in_transaction_session_timeout', $1, false)",
                    MATCHING_IDLE_TIMEOUT
                )
                .fetch_one(&mut *connection)
                .await?;
                Ok(())
            })
        })
        .connect(config.url())
        .await
}

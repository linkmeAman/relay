//! Helpers shared by server integration tests.

use relay_domain::{DeviceId, UserId};
use sqlx::{PgExecutor, PgPool};
use std::sync::{
    LazyLock,
    atomic::{AtomicU64, Ordering},
};
use time::OffsetDateTime;
use uuid::Uuid;

/// The safety poll interval in nanoseconds. A connection's first poll starts at its device id
/// modulo this interval (`ADR-057`).
const POLL_INTERVAL: u128 = 15_000_000_000;

/// A new device id with a 14-second first poll phase.
///
/// Rounding a new `now_v7` for each id is not enough: ids made in the same millisecond are about
/// 2^32 apart, so they can round to the same value. The base is therefore fixed once per process
/// and each id is a different number of whole intervals above it.
#[allow(dead_code)]
pub fn late_poll_device_id() -> DeviceId {
    static BASE: LazyLock<u128> = LazyLock::new(|| Uuid::now_v7().as_u128() / POLL_INTERVAL);
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let intervals = *BASE + u128::from(NEXT.fetch_add(1, Ordering::Relaxed));
    DeviceId(Uuid::from_u128(intervals * POLL_INTERVAL + 14_000_000_000))
}

#[allow(dead_code)]
async fn set_user_deleted<'e>(
    executor: impl PgExecutor<'e>,
    user_id: UserId,
    deleted_at: Option<OffsetDateTime>,
) -> Result<(), sqlx::Error> {
    // The later deletion migration changes this helper to clear email and password_hash too.
    sqlx::query("UPDATE users SET deleted_at = COALESCE($2, now()) WHERE id = $1")
        .bind(user_id.0)
        .bind(deleted_at)
        .execute(executor)
        .await?;
    Ok(())
}

/// Marks a user deleted in test setup (`ADR-062`).
/// The later deletion migration changes this helper to clear `email` and `password_hash` too.
#[allow(dead_code)]
pub async fn delete_user<'e>(
    executor: impl PgExecutor<'e>,
    user_id: UserId,
) -> Result<(), sqlx::Error> {
    set_user_deleted(executor, user_id, None).await
}

/// Marks a user deleted at an explicit timestamp in test setup (`ADR-062`).
/// The later deletion migration changes this helper to clear `email` and `password_hash` too.
#[allow(dead_code)]
pub async fn delete_user_at<'e>(
    executor: impl PgExecutor<'e>,
    user_id: UserId,
    deleted_at: OffsetDateTime,
) -> Result<(), sqlx::Error> {
    set_user_deleted(executor, user_id, Some(deleted_at)).await
}

/// Marks a user deleted by case-insensitive email lookup in test setup (`ADR-062`).
#[allow(dead_code)]
pub async fn delete_user_by_email(pool: &PgPool, email: &str) -> Result<(), sqlx::Error> {
    let user_id: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE lower(email) = lower($1)")
        .bind(email)
        .fetch_one(pool)
        .await?;
    delete_user(pool, UserId(user_id)).await
}

/// Clears `deleted_at` so a test can reuse an existing user row (`ADR-062`).
/// The later deletion migration updates this helper when `email` and `password_hash` are cleared.
#[allow(dead_code)]
pub async fn undelete_user<'e>(
    executor: impl PgExecutor<'e>,
    user_id: UserId,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE users SET deleted_at = NULL WHERE id = $1")
        .bind(user_id.0)
        .execute(executor)
        .await?;
    Ok(())
}

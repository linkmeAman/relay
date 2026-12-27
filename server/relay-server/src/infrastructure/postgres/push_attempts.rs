//! PostgreSQL owner of push-attempt removal until a push module exists.
use crate::{
    infrastructure::{
        outbox::publisher::{OutboxMetrics, POLL},
        postgres::{PgTx, failure::storage_error},
    },
    modules::{
        deletion::{RemainingPushAttempts, RemovalPushAttempts},
        uow::StorageError,
    },
};
use relay_domain::UserId;
use time::OffsetDateTime;

/// The database switch and the time of its first activation.
pub struct PushDeliveryState {
    pub enabled: bool,
    pub started_at: Option<OffsetDateTime>,
}

pub struct PgPushControl(pub sqlx::PgPool);

impl PgPushControl {
    pub async fn state(&self) -> Result<PushDeliveryState, StorageError> {
        let row =
            sqlx::query!("SELECT enabled, started_at FROM push_delivery_control WHERE singleton")
                .fetch_one(&self.0)
                .await
                .map_err(storage_error("push.control_read"))?;
        Ok(PushDeliveryState {
            enabled: row.enabled,
            started_at: row.started_at,
        })
    }

    pub async fn set_enabled(&self, enabled: bool) -> Result<PushDeliveryState, StorageError> {
        let row = sqlx::query!("UPDATE push_delivery_control SET enabled = $1, started_at = CASE WHEN $1 THEN COALESCE(started_at, clock_timestamp()) ELSE started_at END WHERE singleton RETURNING enabled, started_at", enabled)
            .fetch_one(&self.0).await.map_err(storage_error("push.control_update"))?;
        Ok(PushDeliveryState {
            enabled: row.enabled,
            started_at: row.started_at,
        })
    }

    pub async fn oldest_due_ms(&self) -> Result<i64, StorageError> {
        let age = sqlx::query_scalar!(r#"WITH instant AS MATERIALIZED (SELECT clock_timestamp() AS now) SELECT COALESCE((EXTRACT(EPOCH FROM (instant.now - a.next_attempt)) * 1000)::bigint, 0) AS "age!" FROM push_delivery_control c CROSS JOIN instant LEFT JOIN LATERAL (SELECT next_attempt FROM push_attempts WHERE c.enabled AND state = 'waiting' AND next_attempt <= instant.now ORDER BY next_attempt, id LIMIT 1) a ON true WHERE c.singleton"#)
            .fetch_one(&self.0).await.map_err(storage_error("push.age"))?;
        Ok(age)
    }

    pub async fn delete_final_batch(&self, limit: i64) -> Result<u64, StorageError> {
        let result = sqlx::query!("WITH victims AS (SELECT id FROM push_attempts WHERE finalized_at < clock_timestamp() - interval '7 days' ORDER BY finalized_at, id LIMIT $1 FOR UPDATE SKIP LOCKED) DELETE FROM push_attempts a USING victims v WHERE a.id = v.id", limit)
            .execute(&self.0).await.map_err(storage_error("push.retention"))?;
        Ok(result.rows_affected())
    }
}

/// Refresh the due age until the server stops, preserving the last value on error.
pub async fn refresh_push_age(
    control: PgPushControl,
    metrics: std::sync::Arc<crate::observability::ServerMetrics>,
    cancel: tokio_util::sync::CancellationToken,
) {
    let mut age = tokio::time::interval(POLL);
    age.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return,
            _ = age.tick() => {
                let result = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return,
                    result = control.oldest_due_ms() => result,
                };
                match result {
                    Ok(ms) => metrics.push_age(ms),
                    Err(err) => {
                        metrics.outbox().batch_failed();
                        tracing::warn!(target: "relay::outbox", error = %err, "push age query failed");
                    }
                }
            }
        }
    }
}

/// Prune final attempts until the server stops.
pub async fn maintain_push(
    control: PgPushControl,
    metrics: std::sync::Arc<crate::observability::ServerMetrics>,
    cancel: tokio_util::sync::CancellationToken,
) {
    let mut cleanup = tokio::time::interval(std::time::Duration::from_secs(3600));
    cleanup.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return,
            _ = cleanup.tick() => {
                let mut deleted = 0;
                let ok = loop {
                    let result = tokio::select! {
                        biased;
                        _ = cancel.cancelled() => return,
                        result = control.delete_final_batch(1000) => result,
                    };
                    match result {
                        Ok(n) => { deleted += n; if n < 1000 { break true; } }
                        Err(_) => { tracing::warn!(target: "relay::outbox", "push retention failed"); break false; }
                    }
                };
                metrics.push_cleanup(deleted, ok);
            }
        }
    }
}

pub struct PgRemovalPushAttempts;

impl RemovalPushAttempts<PgTx> for PgRemovalPushAttempts {
    async fn remove_settled(
        &self,
        tx: &mut PgTx,
        user: UserId,
        now: OffsetDateTime,
    ) -> Result<bool, StorageError> {
        // Skip held rows to avoid waiting on a worker that may need a device lock.
        let rows = sqlx::query!(r#"SELECT p.id, (p.state = 'sending' AND p.claim_until > $2) AS "running!" FROM push_attempts p WHERE p.user_id = $1 ORDER BY p.id FOR UPDATE OF p SKIP LOCKED"#, user.0, now)
            .fetch_all(&mut **tx).await.map_err(storage_error("push.removal_lock"))?;
        if rows.iter().any(|row| row.running) {
            return Ok(true);
        }
        let ids: Vec<_> = rows.into_iter().map(|row| row.id).collect();
        sqlx::query!("DELETE FROM push_attempts WHERE id = ANY($1)", &ids)
            .execute(&mut **tx)
            .await
            .map_err(storage_error("push.remove"))?;
        let row = sqlx::query!(
            r#"SELECT EXISTS (SELECT 1 FROM push_attempts p WHERE p.user_id = $1) AS "present!""#,
            user.0
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("push.remaining"))?;
        Ok(row.present)
    }
}

impl RemainingPushAttempts<PgTx> for PgRemovalPushAttempts {
    async fn remaining(&self, tx: &mut PgTx, user: UserId) -> Result<bool, StorageError> {
        let row = sqlx::query!(
            r#"SELECT EXISTS (SELECT 1 FROM push_attempts WHERE user_id = $1) AS "present!""#,
            user.0
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("removal.remaining"))?;
        Ok(row.present)
    }
}

//! PostgreSQL push handover: one job per transaction (ADR-059, BE-017, BE-018).
use super::{PgTx, failure::storage_error};
use crate::infrastructure::outbox::{
    ClaimedPush, HandoverFailure, HandoverOutcome, HandoverSkipReason, OutboxError,
    PushHandoverStore, WakePayload,
};
use sqlx::PgPool;
use time::OffsetDateTime;

pub struct PgPushHandoverStore {
    pool: PgPool,
}

impl PgPushHandoverStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    async fn is_published(&self, id: i64) -> Result<bool, OutboxError> {
        let published = sqlx::query_scalar!(
            r#"SELECT published_at IS NOT NULL AS "published!" FROM outbox_events WHERE id = $1"#,
            id
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(storage_error("push_handover_recheck"))?;
        Ok(published.unwrap_or(false))
    }
}

/// Settles the claimed job inside its transaction and names the result to report after the commit.
async fn settle(tx: &mut PgTx, id: i64, payload: &str) -> Result<HandoverOutcome, OutboxError> {
    let _: WakePayload = serde_json::from_str(payload).map_err(|_| OutboxError::InvalidRow)?;
    let enabled = sqlx::query_scalar!("SELECT enabled FROM push_delivery_control")
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("push_handover_switch"))?;
    if enabled {
        // Settling here would lose the alert: attempts do not exist yet, so the job has to wait.
        return Err(OutboxError::AttemptsUnavailable);
    }
    sqlx::query!(
        "UPDATE outbox_events SET published_at = now() WHERE id = $1",
        id
    )
    .execute(&mut **tx)
    .await
    .map_err(storage_error("push_handover_settle"))?;
    Ok(HandoverOutcome::WithoutAttempt(
        HandoverSkipReason::NotConfigured,
    ))
}

impl PushHandoverStore for PgPushHandoverStore {
    async fn handover_one(&mut self) -> Result<HandoverOutcome, HandoverFailure> {
        let unclaimed = |error: OutboxError| HandoverFailure {
            error,
            claimed: None,
        };
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|err| unclaimed(storage_error("push_handover_begin")(err).into()))?;
        let row = sqlx::query!(
            r#"SELECT id, payload::text AS "payload!", attempts
FROM outbox_events
WHERE topic = 'push' AND published_at IS NULL AND NOT dead AND next_attempt <= now()
ORDER BY id LIMIT 1 FOR UPDATE SKIP LOCKED"#
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(|err| unclaimed(storage_error("push_handover_claim")(err).into()))?;
        let Some(row) = row else {
            return Ok(HandoverOutcome::Empty);
        };
        let failure = |error| HandoverFailure {
            error,
            claimed: (error != OutboxError::AttemptsUnavailable).then_some(ClaimedPush {
                id: row.id,
                attempts: row.attempts,
            }),
        };
        let outcome = match settle(&mut tx, row.id, &row.payload).await {
            Ok(outcome) => outcome,
            Err(error) => {
                // Awaited, so that recording the failure does not wait for this row lock. If it
                // fails, the connection is gone and PostgreSQL rolls back by itself.
                let _ = tx
                    .rollback()
                    .await
                    .map_err(storage_error("push_handover_rollback"));
                return Err(failure(error));
            }
        };
        if let Err(err) = tx.commit().await {
            let error = storage_error("push_handover_commit")(err).into();
            // The answer can be lost after a successful commit. If this read fails too, the guard
            // of `record_failure` decides.
            return if self.is_published(row.id).await.unwrap_or(false) {
                Ok(HandoverOutcome::Uncertain)
            } else {
                Err(failure(error))
            };
        }
        Ok(outcome)
    }

    async fn record_failure(
        &mut self,
        job: ClaimedPush,
        next_attempt: OffsetDateTime,
        dead: bool,
    ) -> Result<bool, OutboxError> {
        let result = sqlx::query!(
            "UPDATE outbox_events SET attempts = attempts + 1, next_attempt = $3, dead = $4
WHERE id = $1 AND attempts = $2 AND published_at IS NULL AND NOT dead",
            job.id,
            job.attempts,
            next_attempt,
            dead
        )
        .execute(&self.pool)
        .await
        .map_err(storage_error("push_handover_record_failure"))?;
        Ok(result.rows_affected() == 1)
    }
}

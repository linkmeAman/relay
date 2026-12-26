//! PostgreSQL outbox: caller-owned inserts and worker-owned locked claim transactions.
use super::{PgTx, failure::storage_error};
use crate::infrastructure::outbox::{
    ClaimedRow, OutboxError, OutboxRow, OutboxStore, OutboxWriter, RemainingOutbox, RemovalOutbox,
    Topic,
};
use crate::modules::uow::StorageError;
use relay_domain::UserId;
use sqlx::PgPool;
use time::OffsetDateTime;

#[derive(Clone, Copy, Default)]
pub struct PgOutboxWriter;

impl OutboxWriter<PgTx> for PgOutboxWriter {
    async fn insert_rows(&self, tx: &mut PgTx, rows: &[OutboxRow]) -> Result<(), OutboxError> {
        for row in rows {
            let topic = match row.topic {
                Topic::Wake => "wake",
                Topic::Push => "push",
            };
            let event_head =
                i64::try_from(row.payload.event_head.0).map_err(|_| OutboxError::InvalidRow)?;
            sqlx::query!(
                "INSERT INTO outbox_events (topic, user_id, payload) VALUES ($1, $2, jsonb_build_object('event_head', $3::bigint))",
                topic, row.user_id.0, event_head
            )
            .execute(&mut **tx).await.map_err(storage_error("outbox_insert"))?;
        }
        Ok(())
    }
}

struct Claim {
    tx: PgTx,
    pending: Vec<i64>,
}

/// One instance per publisher worker; dropping it rolls back any unfinished batch.
pub struct PgOutboxStore {
    pool: PgPool,
    claim: Option<Claim>,
}

impl PgOutboxStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool, claim: None }
    }

    fn claim_tx(&mut self, ids: &[i64]) -> Result<&mut PgTx, OutboxError> {
        let claim = self.claim.as_mut().ok_or(OutboxError::InvalidClaim)?;
        if ids.iter().any(|id| !claim.pending.contains(id)) {
            return Err(OutboxError::InvalidClaim);
        }
        Ok(&mut claim.tx)
    }

    async fn settle(
        &mut self,
        operation: &'static str,
        ids: &[i64],
        result: Result<(), sqlx::Error>,
    ) -> Result<(), OutboxError> {
        if let Err(err) = result {
            self.claim = None;
            return Err(storage_error(operation)(err).into());
        }
        let claim = self.claim.as_mut().ok_or(OutboxError::InvalidClaim)?;
        claim.pending.retain(|id| !ids.contains(id));
        if claim.pending.is_empty() {
            // Release locks only after every outcome is recorded (BE-017, BE-018).
            let claim = self.claim.take().ok_or(OutboxError::InvalidClaim)?;
            claim
                .tx
                .commit()
                .await
                .map_err(storage_error("outbox_claim_commit"))?;
        }
        Ok(())
    }
}

impl OutboxStore for PgOutboxStore {
    async fn lag(&mut self) -> Result<std::time::Duration, OutboxError> {
        let row = sqlx::query!(
            r#"SELECT GREATEST(0, COALESCE(EXTRACT(EPOCH FROM (now() - MIN(next_attempt))) * 1000, 0))::bigint AS "lag_ms!" FROM outbox_events WHERE published_at IS NULL AND NOT dead"#
        )
        .fetch_one(&self.pool)
        .await
        .map_err(storage_error("outbox_lag"))?;
        Ok(std::time::Duration::from_millis(
            u64::try_from(row.lag_ms).unwrap_or_default(),
        ))
    }

    async fn claim_batch(&mut self, limit: u32) -> Result<Vec<ClaimedRow>, OutboxError> {
        if self.claim.is_some() {
            return Err(OutboxError::InvalidClaim);
        }
        let limit = i64::from(limit.min(100));
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(storage_error("outbox_claim_begin"))?;
        let rows = sqlx::query!(
            r#"SELECT id, topic, user_id, payload::text AS "payload!", attempts
FROM outbox_events
WHERE published_at IS NULL AND NOT dead AND next_attempt <= now()
ORDER BY id LIMIT $1 FOR UPDATE SKIP LOCKED"#,
            limit
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(storage_error("outbox_claim"))?;
        let mut claimed = Vec::with_capacity(rows.len());
        for row in rows {
            claimed.push(ClaimedRow {
                id: row.id,
                topic: match row.topic.as_str() {
                    "wake" => Topic::Wake,
                    "push" => Topic::Push,
                    _ => return Err(OutboxError::InvalidRow),
                },
                user_id: UserId(row.user_id),
                payload: serde_json::from_str(&row.payload).map_err(|_| OutboxError::InvalidRow)?,
                attempts: u32::try_from(row.attempts).map_err(|_| OutboxError::InvalidRow)?,
            });
        }
        if claimed.is_empty() {
            tx.commit()
                .await
                .map_err(storage_error("outbox_claim_commit"))?;
        } else {
            self.claim = Some(Claim {
                tx,
                pending: claimed.iter().map(|row| row.id).collect(),
            });
        }
        Ok(claimed)
    }

    async fn mark_published(&mut self, ids: &[i64]) -> Result<(), OutboxError> {
        if ids.is_empty() {
            return Ok(());
        }
        let tx = self.claim_tx(ids)?;
        let result = sqlx::query!(
            "UPDATE outbox_events SET published_at = now() WHERE id = ANY($1)",
            ids
        )
        .execute(&mut **tx)
        .await
        .map(|_| ());
        self.settle("outbox_mark_published", ids, result).await
    }

    async fn mark_failed(
        &mut self,
        id: i64,
        next_attempt: OffsetDateTime,
    ) -> Result<(), OutboxError> {
        let tx = self.claim_tx(&[id])?;
        let result = sqlx::query!(
            "UPDATE outbox_events SET attempts = attempts + 1, next_attempt = $2 WHERE id = $1",
            id,
            next_attempt
        )
        .execute(&mut **tx)
        .await
        .map(|_| ());
        self.settle("outbox_mark_failed", &[id], result).await
    }

    async fn mark_dead(&mut self, id: i64) -> Result<(), OutboxError> {
        let tx = self.claim_tx(&[id])?;
        let result = sqlx::query!(
            "UPDATE outbox_events SET dead = true, attempts = attempts + 1 WHERE id = $1",
            id
        )
        .execute(&mut **tx)
        .await
        .map(|_| ());
        self.settle("outbox_mark_dead", &[id], result).await
    }

    async fn dead_letter_count(&mut self) -> Result<u64, OutboxError> {
        let count = sqlx::query_scalar!(
            r#"SELECT count(*)::bigint AS "count!" FROM outbox_events WHERE dead"#
        )
        .fetch_one(&self.pool)
        .await
        .map_err(storage_error("outbox_dead_letter_count"))?;
        Ok(u64::try_from(count).unwrap_or_default())
    }

    async fn delete_published_batch(
        &mut self,
        cutoff: OffsetDateTime,
        limit: u32,
    ) -> Result<u64, OutboxError> {
        let result = sqlx::query!("DELETE FROM outbox_events WHERE id IN (SELECT id FROM outbox_events WHERE published_at < $1 AND NOT dead ORDER BY published_at LIMIT $2)", cutoff, i64::from(limit))
            .execute(&self.pool)
            .await
            .map_err(storage_error("outbox_purge"))?;
        Ok(result.rows_affected())
    }
}

impl RemovalOutbox<super::PgTx> for PgOutboxWriter {
    async fn remove_batch(
        &self,
        tx: &mut super::PgTx,
        user: relay_domain::UserId,
        limit: i64,
    ) -> Result<bool, StorageError> {
        sqlx::query!("DELETE FROM outbox_events WHERE id IN (SELECT id FROM outbox_events WHERE user_id = $1 ORDER BY id LIMIT $2 FOR UPDATE SKIP LOCKED)", user.0, limit)
            .execute(&mut **tx).await.map_err(super::failure::storage_error("outbox.removal"))?;
        let row = sqlx::query!(
            r#"SELECT EXISTS (SELECT 1 FROM outbox_events WHERE user_id = $1) AS "exists!""#,
            user.0
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(super::failure::storage_error("outbox.removal_remaining"))?;
        Ok(row.exists)
    }
}

impl RemainingOutbox<PgTx> for PgOutboxWriter {
    async fn remaining(&self, tx: &mut PgTx, user: UserId) -> Result<bool, StorageError> {
        let row = sqlx::query!(
            r#"SELECT EXISTS (SELECT 1 FROM outbox_events WHERE user_id = $1) AS "present!""#,
            user.0
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("removal.remaining"))?;
        Ok(row.present)
    }
}

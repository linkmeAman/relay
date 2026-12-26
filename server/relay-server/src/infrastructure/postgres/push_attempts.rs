//! PostgreSQL owner of push-attempt removal until a push module exists.
use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error},
    modules::{
        deletion::{RemainingPushAttempts, RemovalPushAttempts},
        uow::StorageError,
    },
};
use relay_domain::UserId;
use time::OffsetDateTime;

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

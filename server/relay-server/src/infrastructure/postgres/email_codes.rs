//! PostgreSQL implementation of `EmailCodeRepository` (ADR-031 "Atomicity").
//!
//! Mutations and locked reads serialize on the user row; snapshots do not lock.

use crate::modules::{
    auth::ports::{DeletionCodeRepository, RemainingCredentials},
    uow::StorageError,
};

use std::future::Future;

use relay_domain::UserId;
use sqlx::{PgPool, types::Uuid};
use time::{Duration, OffsetDateTime};

use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error},
    modules::auth::{
        AuthError,
        ports::{
            EmailCodePurpose, EmailCodeRepository, EmailCodeRetention, EmailCodeRow, NewEmailCode,
            ResendWindow,
        },
    },
};

/// PostgreSQL implementation of `EmailCodeRepository` and `EmailCodeRetention`.
#[derive(Clone)]
pub struct PgEmailCodeRepository {
    pool: PgPool,
}

impl PgEmailCodeRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Deletes at most `batch` `email_codes` rows created before `older_than` (ADR-034, BE-048).
    pub async fn prune_email_codes(
        &self,
        older_than: OffsetDateTime,
        batch: i64,
    ) -> Result<u64, AuthError> {
        if batch <= 0 {
            return Ok(0);
        }
        let result = sqlx::query!(
            "DELETE FROM email_codes
             WHERE id IN (SELECT id FROM email_codes WHERE created_at < $1 LIMIT $2)",
            older_than,
            batch,
        )
        .execute(&self.pool)
        .await
        .map_err(storage_error("email_codes.prune"))?;
        Ok(result.rows_affected())
    }
}

impl EmailCodeRetention for PgEmailCodeRepository {
    fn prune_email_codes(
        &self,
        older_than: OffsetDateTime,
        batch: i64,
    ) -> impl Future<Output = Result<u64, AuthError>> + Send {
        self.prune_email_codes(older_than, batch)
    }
}

impl EmailCodeRepository<PgTx> for PgEmailCodeRepository {
    async fn issue(&self, tx: &mut PgTx, code: NewEmailCode) -> Result<(), AuthError> {
        // Burn every older unused code, then insert the new one: only the newest is valid.
        sqlx::query!(
            "UPDATE email_codes
             SET used_at = $3
             WHERE user_id = $1
               AND purpose = $2
               AND used_at IS NULL",
            code.user_id.0,
            code.purpose.as_str(),
            code.created_at,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("email_codes.issue_burn"))?;

        sqlx::query!(
            "INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at, created_at)
             VALUES ($1, $2, $3, $4, $5, $6)",
            code.id,
            code.user_id.0,
            code.purpose.as_str(),
            code.code_hash,
            code.expires_at,
            code.created_at,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("email_codes.issue_insert"))?;
        Ok(())
    }

    async fn resend_window(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
        purpose: EmailCodePurpose,
        now: OffsetDateTime,
    ) -> Result<ResendWindow, AuthError> {
        let row = sqlx::query!(
            r#"SELECT
                 (SELECT max(created_at) FROM email_codes
                  WHERE user_id = $1 AND purpose = $2) AS "newest?",
                 (SELECT count(*) FROM email_codes
                  WHERE user_id = $1 AND purpose = $2 AND created_at > $3) AS "recent!""#,
            user_id.0,
            purpose.as_str(),
            now - Duration::hours(1),
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("email_codes.resend_window"))?;

        Ok(ResendWindow {
            since_last: row.newest.map(|at| (now - at).max(Duration::ZERO)),
            last_hour: u32::try_from(row.recent).unwrap_or(u32::MAX),
        })
    }

    async fn snapshot_newest(
        &self,
        email: &str,
        purpose: EmailCodePurpose,
        now: OffsetDateTime,
    ) -> Result<Option<(UserId, EmailCodeRow)>, AuthError> {
        let row = sqlx::query!(
            "SELECT c.user_id, c.id, c.code_hash, c.attempts, c.expires_at
             FROM users u JOIN email_codes c ON c.user_id = u.id
             WHERE lower(u.email) = lower($1)
               AND u.deleted_at IS NULL
               AND ($2 <> 'verify_email' OR u.email_verified_at IS NULL)
               AND c.purpose = $2
               AND c.used_at IS NULL
               AND c.expires_at > $3
             ORDER BY c.created_at DESC
             LIMIT 1",
            email,
            purpose.as_str(),
            now,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(storage_error("email_codes.snapshot_newest"))?;

        Ok(row.map(|row| {
            (
                UserId(row.user_id),
                EmailCodeRow {
                    id: row.id,
                    code_hash: row.code_hash,
                    attempts: row.attempts,
                    expires_at: row.expires_at,
                },
            )
        }))
    }

    async fn lock_newest(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
        purpose: EmailCodePurpose,
        now: OffsetDateTime,
    ) -> Result<Option<EmailCodeRow>, AuthError> {
        let row = sqlx::query!(
            "SELECT id, code_hash, attempts, expires_at
             FROM email_codes
             WHERE user_id = $1
               AND purpose = $2
               AND used_at IS NULL
               AND expires_at > $3
             ORDER BY created_at DESC
             LIMIT 1
             FOR UPDATE",
            user_id.0,
            purpose.as_str(),
            now,
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("email_codes.lock_newest"))?;

        Ok(row.map(|row| EmailCodeRow {
            id: row.id,
            code_hash: row.code_hash,
            attempts: row.attempts,
            expires_at: row.expires_at,
        }))
    }

    async fn record_failure(
        &self,
        tx: &mut PgTx,
        id: Uuid,
        now: OffsetDateTime,
    ) -> Result<(), AuthError> {
        // Five wrong guesses burn the code; the count itself is never sent to a client.
        sqlx::query!(
            "UPDATE email_codes
             SET attempts = attempts + 1,
                 used_at = CASE WHEN attempts + 1 >= 5 THEN $2 ELSE used_at END
             WHERE id = $1",
            id,
            now,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("email_codes.record_failure"))?;
        Ok(())
    }

    async fn consume(&self, tx: &mut PgTx, id: Uuid, now: OffsetDateTime) -> Result<(), AuthError> {
        sqlx::query!(
            "UPDATE email_codes
             SET used_at = $2
             WHERE id = $1 AND used_at IS NULL",
            id,
            now,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("email_codes.consume"))?;
        Ok(())
    }

    async fn invalidate_all_unused_for_user(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
        now: OffsetDateTime,
    ) -> Result<(), AuthError> {
        sqlx::query!(
            "UPDATE email_codes
             SET used_at = $2
             WHERE user_id = $1 AND used_at IS NULL",
            user_id.0,
            now,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("email_codes.invalidate_all_unused"))?;
        Ok(())
    }
}

impl DeletionCodeRepository<PgTx> for PgEmailCodeRepository {
    async fn delete_for_user(&self, tx: &mut PgTx, user: UserId) -> Result<(), AuthError> {
        sqlx::query!("DELETE FROM email_codes WHERE user_id = $1", user.0)
            .execute(&mut **tx)
            .await
            .map_err(storage_error("email_codes.delete_user"))?;
        sqlx::query!("DELETE FROM email_tokens WHERE user_id = $1", user.0)
            .execute(&mut **tx)
            .await
            .map_err(storage_error("email_tokens.delete_user"))?;
        Ok(())
    }
}

impl RemainingCredentials<PgTx> for PgEmailCodeRepository {
    async fn remaining(&self, tx: &mut PgTx, user: UserId) -> Result<(bool, bool), StorageError> {
        let row = sqlx::query!(r#"SELECT EXISTS (SELECT 1 FROM sessions s JOIN devices d ON d.id = s.device_id WHERE d.user_id = $1) AS "sessions!", (EXISTS (SELECT 1 FROM email_codes WHERE user_id = $1) OR EXISTS (SELECT 1 FROM email_tokens WHERE user_id = $1)) AS "codes!""#, user.0).fetch_one(&mut **tx).await.map_err(storage_error("removal.remaining"))?;
        Ok((row.sessions, row.codes))
    }
}

//! PostgreSQL repositories for auth sessions (ARC-021, ARC-022, BE-035, BE-036).

use crate::modules::{
    auth::ports::{DeletionSessionRepository, RemovalSessions},
    uow::StorageError,
};

use relay_domain::{DeviceId, SessionId, UserId};
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::{
    infrastructure::postgres::{PgTx, failure},
    modules::{
        auth::{
            AuthError, SessionFamily,
            ports::{NewSession, RotateOutcome, RotatedSession, SessionRepository},
        },
        devices::{DeviceSessionRevoker, DevicesError},
    },
};

/// Logs the sanitized cause of a failed session `operation`, then erases it (SEC-001).
fn storage_err(operation: &'static str) -> impl FnOnce(sqlx::Error) -> AuthError {
    let erase = failure::storage_error(operation);
    move |err| erase(err).into()
}

/// PostgreSQL implementation of `SessionRepository`.
#[derive(Clone)]
pub struct PgSessionRepository {
    pool: PgPool,
}

impl PgSessionRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl SessionRepository<PgTx> for PgSessionRepository {
    async fn insert(&self, tx: &mut PgTx, session: NewSession) -> Result<(), AuthError> {
        sqlx::query!(
            "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at, created_at)
             VALUES ($1, $2, $3, $4, $5, $6)",
            session.id.0,
            session.device_id.0,
            session.family_id,
            &session.refresh_token_hash[..],
            session.expires_at,
            session.created_at,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_err("session_insert"))?;
        Ok(())
    }

    async fn rotate(
        &self,
        tx: &mut PgTx,
        old_hash: &[u8; 32],
        next: RotatedSession,
        now: OffsetDateTime,
    ) -> Result<RotateOutcome, AuthError> {
        // Global lock order: device -> session (matches revoke_device and revoke_all_devices).
        // Locking the owning device FOR UPDATE before touching sessions avoids deadlocks
        // with concurrent device revocation or password reset and covers touch_last_seen.
        let device_id = sqlx::query_scalar!(
            r#"SELECT d.id
               FROM sessions s
               JOIN devices d ON d.id = s.device_id
               WHERE s.refresh_token_hash = $1
               FOR UPDATE OF d"#,
            &old_hash[..],
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_err("session_rotate_lock_device"))?;
        if device_id.is_none() {
            return Ok(RotateOutcome::Invalid);
        }

        let rotated = sqlx::query!(
            r#"UPDATE sessions s
               SET rotated_at = $2
               FROM devices d
               JOIN users u ON u.id = d.user_id
               WHERE s.device_id = d.id
                 AND s.refresh_token_hash = $1
                 AND s.rotated_at IS NULL
                 AND s.revoked_at IS NULL
                 AND s.expires_at > $2
                 AND d.revoked_at IS NULL
                 AND u.deleted_at IS NULL
               RETURNING u.id AS user_id, d.id AS device_id, s.family_id"#,
            &old_hash[..],
            now,
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_err("session_rotate"))?;

        if let Some(row) = rotated {
            sqlx::query!(
                "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at, created_at)
                 VALUES ($1, $2, $3, $4, $5, $6)",
                next.id.0,
                row.device_id,
                row.family_id,
                &next.refresh_token_hash[..],
                next.expires_at,
                next.created_at,
            )
            .execute(&mut **tx)
            .await
            .map_err(storage_err("session_rotate_insert"))?;

            return Ok(RotateOutcome::Rotated {
                user_id: UserId(row.user_id),
                device_id: DeviceId(row.device_id),
                session_id: next.id,
            });
        }

        let existing = sqlx::query!(
            "SELECT family_id, rotated_at
             FROM sessions
             WHERE refresh_token_hash = $1",
            &old_hash[..],
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_err("session_rotate_lookup"))?;

        if let Some(row) = existing
            && row.rotated_at.is_some()
        {
            sqlx::query!(
                "UPDATE sessions
                 SET revoked_at = $2
                 WHERE family_id = $1 AND revoked_at IS NULL",
                row.family_id,
                now,
            )
            .execute(&mut **tx)
            .await
            .map_err(storage_err("session_family_revoke"))?;
            return Ok(RotateOutcome::TokenReused {
                family: SessionFamily(row.family_id),
            });
        }

        Ok(RotateOutcome::Invalid)
    }

    async fn revoke_session(
        &self,
        session_id: SessionId,
        at: OffsetDateTime,
    ) -> Result<(), AuthError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(storage_err("session_revoke_begin"))?;
        let device = sqlx::query_scalar!(
            "SELECT d.id FROM sessions s JOIN devices d ON d.id = s.device_id WHERE s.id = $1 FOR UPDATE OF d",
            session_id.0,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(storage_err("session_revoke_lock_device"))?;
        if let Some(device) = device {
            sqlx::query!(
                r#"UPDATE devices d SET
                    push_generation = push_generation + CASE WHEN push_token IS NOT NULL THEN 1 ELSE 0 END,
                    push_token = NULL, push_provider = NULL, push_address_type = NULL,
                    push_registered_at = NULL, push_address_digest = NULL
                   WHERE d.id = $1 AND EXISTS (
                       SELECT 1 FROM sessions s WHERE s.id = $2 AND s.device_id = d.id
                         AND s.revoked_at IS NULL AND s.expires_at > $3
                         AND NOT EXISTS (SELECT 1 FROM sessions f WHERE f.family_id = s.family_id AND f.revoked_at IS NOT NULL)
                   )"#,
                device, session_id.0, at,
            )
            .execute(&mut *tx)
            .await
            .map_err(storage_err("session_revoke_clear_push"))?;
        }
        sqlx::query!(
            "UPDATE sessions
             SET revoked_at = $2
             WHERE id = $1 AND revoked_at IS NULL",
            session_id.0,
            at,
        )
        .execute(&mut *tx)
        .await
        .map_err(storage_err("session_revoke"))?;
        tx.commit()
            .await
            .map_err(storage_err("session_revoke_commit"))?;
        Ok(())
    }

    async fn revoke_all_for_user(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
        at: OffsetDateTime,
    ) -> Result<(), AuthError> {
        sqlx::query!(
            "UPDATE sessions s
             SET revoked_at = $2
             FROM devices d
             WHERE s.device_id = d.id
               AND d.user_id = $1
               AND s.revoked_at IS NULL",
            user_id.0,
            at,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_err("session_revoke_all_for_user"))?;
        Ok(())
    }

    async fn is_active(
        &self,
        session_id: SessionId,
        now: OffsetDateTime,
    ) -> Result<bool, AuthError> {
        let active = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                 SELECT 1
                 FROM sessions s
                 JOIN devices d ON d.id = s.device_id
                 JOIN users u ON u.id = d.user_id
                 WHERE s.id = $1
                   AND s.revoked_at IS NULL
                   AND s.expires_at > $2
                   AND d.revoked_at IS NULL
                   AND u.deleted_at IS NULL
                   AND NOT EXISTS (
                       SELECT 1
                       FROM sessions f
                       WHERE f.family_id = s.family_id
                         AND f.revoked_at IS NOT NULL
                   )
               ) AS "active!""#,
            session_id.0,
            now,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(storage_err("session_is_active"))?;
        Ok(active)
    }

    async fn family_of(&self, session_id: SessionId) -> Result<Option<SessionFamily>, AuthError> {
        let family =
            sqlx::query_scalar!("SELECT family_id FROM sessions WHERE id = $1", session_id.0,)
                .fetch_optional(&self.pool)
                .await
                .map_err(storage_err("session_family_of"))?;
        Ok(family.map(SessionFamily))
    }
}

/// PostgreSQL implementation of the devices-owned session revocation port (ARC-022, BE-039).
#[derive(Debug, Clone, Copy, Default)]
pub struct PgDeviceSessionRevoker;

impl DeviceSessionRevoker<PgTx> for PgDeviceSessionRevoker {
    async fn revoke_by_device(
        &self,
        tx: &mut PgTx,
        device_id: DeviceId,
        at: OffsetDateTime,
    ) -> Result<(), DevicesError> {
        sqlx::query!(
            "UPDATE sessions
             SET revoked_at = $2
             WHERE device_id = $1 AND revoked_at IS NULL",
            device_id.0,
            at,
        )
        .execute(&mut **tx)
        .await
        .map_err(|err| {
            DevicesError::Storage(failure::storage_error("device_sessions_revoke")(err))
        })?;
        Ok(())
    }
}

impl DeletionSessionRepository<PgTx> for PgSessionRepository {
    async fn lock_active_for_deletion(
        &self,
        tx: &mut PgTx,
        user: UserId,
        session: SessionId,
        now: OffsetDateTime,
    ) -> Result<bool, AuthError> {
        let row = sqlx::query!(
            "SELECT s.id FROM sessions s JOIN devices d ON d.id = s.device_id WHERE s.id = $1 AND d.user_id = $2 AND d.revoked_at IS NULL AND s.revoked_at IS NULL AND s.expires_at > $3 AND NOT EXISTS (SELECT 1 FROM sessions f WHERE f.family_id = s.family_id AND f.revoked_at IS NOT NULL) FOR UPDATE OF s",
            session.0, user.0, now
        ).fetch_optional(&mut **tx).await.map_err(storage_err("session.lock_deletion"))?;
        Ok(row.is_some())
    }
}

impl RemovalSessions<PgTx> for PgSessionRepository {
    async fn lock_batch(&self, tx: &mut PgTx, user: UserId) -> Result<(), StorageError> {
        sqlx::query!("SELECT s.id FROM sessions s JOIN devices d ON d.id = s.device_id WHERE d.user_id = $1 ORDER BY s.id LIMIT 256 FOR UPDATE OF s", user.0)
            .fetch_all(&mut **tx).await.map_err(failure::storage_error("session.removal_lock"))?;
        Ok(())
    }
    async fn remove_batch(&self, tx: &mut PgTx, user: UserId) -> Result<bool, StorageError> {
        sqlx::query!("DELETE FROM sessions WHERE id IN (SELECT s.id FROM sessions s JOIN devices d ON d.id = s.device_id WHERE d.user_id = $1 ORDER BY s.id LIMIT 256)", user.0)
            .execute(&mut **tx).await.map_err(failure::storage_error("session.remove"))?;
        let row = sqlx::query!(r#"SELECT EXISTS (SELECT 1 FROM sessions s JOIN devices d ON d.id = s.device_id WHERE d.user_id = $1) AS "exists!""#, user.0)
            .fetch_one(&mut **tx).await.map_err(failure::storage_error("session.remaining"))?;
        Ok(row.exists)
    }
}

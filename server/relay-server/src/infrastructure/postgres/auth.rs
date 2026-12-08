//! PostgreSQL repositories for auth sessions and email tokens (ARC-021, ARC-022, BE-035, BE-036).

use relay_domain::{DeviceId, SessionId, UserId};
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::{
    infrastructure::postgres::PgTx,
    modules::{
        auth::{
            AuthError,
            ports::{
                EmailTokenPurpose, EmailTokenRepository, NewEmailToken, NewSession, RotateOutcome,
                RotatedSession, SessionRepository,
            },
        },
        devices::{DeviceSessionRevoker, DevicesError},
        uow::StorageError,
    },
};

fn storage_err(_: sqlx::Error) -> AuthError {
    StorageError.into()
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
        .map_err(storage_err)?;
        Ok(())
    }

    async fn rotate(
        &self,
        tx: &mut PgTx,
        old_hash: &[u8; 32],
        next: RotatedSession,
        now: OffsetDateTime,
    ) -> Result<RotateOutcome, AuthError> {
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
        .map_err(storage_err)?;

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
            .map_err(storage_err)?;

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
        .map_err(storage_err)?;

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
            .map_err(storage_err)?;
            return Ok(RotateOutcome::TokenReused);
        }

        Ok(RotateOutcome::Invalid)
    }

    async fn revoke_session(
        &self,
        session_id: SessionId,
        at: OffsetDateTime,
    ) -> Result<(), AuthError> {
        sqlx::query!(
            "UPDATE sessions
             SET revoked_at = $2
             WHERE id = $1 AND revoked_at IS NULL",
            session_id.0,
            at,
        )
        .execute(&self.pool)
        .await
        .map_err(storage_err)?;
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
        .map_err(storage_err)?;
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
        .map_err(storage_err)?;
        Ok(active)
    }
}

/// PostgreSQL implementation of `EmailTokenRepository`.
#[derive(Clone, Copy, Default)]
pub struct PgEmailTokenRepository;

impl PgEmailTokenRepository {
    pub fn new() -> Self {
        Self
    }
}

impl EmailTokenRepository<PgTx> for PgEmailTokenRepository {
    async fn issue(&self, tx: &mut PgTx, token: NewEmailToken) -> Result<(), AuthError> {
        sqlx::query!(
            "UPDATE email_tokens
             SET used_at = $3
             WHERE user_id = $1
               AND purpose = $2
               AND used_at IS NULL",
            token.user_id.0,
            token.purpose.as_str(),
            token.created_at,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_err)?;

        sqlx::query!(
            "INSERT INTO email_tokens (id, user_id, purpose, token_hash, expires_at, created_at)
             VALUES ($1, $2, $3, $4, $5, $6)",
            token.id,
            token.user_id.0,
            token.purpose.as_str(),
            &token.token_hash[..],
            token.expires_at,
            token.created_at,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_err)?;
        Ok(())
    }

    async fn consume(
        &self,
        tx: &mut PgTx,
        token_hash: &[u8; 32],
        purpose: EmailTokenPurpose,
        now: OffsetDateTime,
    ) -> Result<Option<UserId>, AuthError> {
        let user_id = sqlx::query_scalar!(
            "UPDATE email_tokens
             SET used_at = $3
             WHERE token_hash = $1
               AND purpose = $2
               AND used_at IS NULL
               AND expires_at > $3
             RETURNING user_id",
            &token_hash[..],
            purpose.as_str(),
            now,
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_err)?;

        Ok(user_id.map(UserId))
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
        .map_err(|_| DevicesError::Storage(StorageError))?;
        Ok(())
    }
}

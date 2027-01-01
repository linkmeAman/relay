//! PostgreSQL repositories for auth sessions (ARC-021, ARC-022, BE-035, BE-036).

use crate::modules::{
    auth::ports::{DeletionSessionRepository, RemovalSessions},
    uow::StorageError,
};

use relay_domain::{DeviceId, SessionId, UserId};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};

const REFRESH_RETRY_WINDOW: Duration = Duration::minutes(5);

fn within_retry_window(rotated_at: OffsetDateTime, now: OffsetDateTime) -> bool {
    now < rotated_at + REFRESH_RETRY_WINDOW
}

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

    async fn check_active(
        &self,
        session_id: SessionId,
        now: OffsetDateTime,
        access_expires_at: Option<OffsetDateTime>,
    ) -> Result<bool, AuthError> {
        let started = tokio::time::Instant::now();
        macro_rules! active_query {
            ($at:expr) => {
                sqlx::query!(
                    r#"SELECT s.device_id, s.used_at
                       FROM sessions s
                       JOIN devices d ON d.id = s.device_id
                       JOIN users u ON u.id = d.user_id
                       WHERE s.id = $1
                         AND s.revoked_at IS NULL
                         AND s.replaced_at IS NULL
                         AND s.expires_at > $2
                         AND d.revoked_at IS NULL
                         AND u.deleted_at IS NULL
                         AND NOT EXISTS (
                             SELECT 1 FROM sessions f
                             WHERE f.family_id = s.family_id AND f.revoked_at IS NOT NULL
                         )"#,
                    session_id.0,
                    $at,
                )
            };
        }
        let initial = active_query!(now)
            .fetch_optional(&self.pool)
            .await
            .map_err(storage_err("session_is_active"))?;
        let Some(row) = initial else { return Ok(false) };
        if row.used_at.is_some() {
            return Ok(true);
        }
        // Explicit for the reason given in `PgUnitOfWork::begin`: the recheck must see the newest commits.
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await
            .map_err(storage_err("session_use_begin"))?;
        sqlx::query!(
            "SELECT id FROM devices WHERE id = $1 FOR UPDATE",
            row.device_id
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(storage_err("session_use_device"))?;
        sqlx::query!(
            "SELECT id FROM sessions WHERE id = $1 FOR UPDATE",
            session_id.0
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(storage_err("session_use_lock"))?;
        // Preserve the caller's clock while accounting for time spent waiting for locks.
        let now = now + Duration::try_from(started.elapsed()).unwrap_or(Duration::MAX);
        if access_expires_at
            .is_some_and(|expiry| now - expiry > crate::modules::auth::ACCESS_TOKEN_LEEWAY)
        {
            return Ok(false);
        }
        let current = active_query!(now)
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage_err("session_use_recheck"))?;
        let Some(row) = current else { return Ok(false) };
        if row.used_at.is_none() {
            sqlx::query!(
                "UPDATE sessions SET used_at = $2 WHERE id = $1",
                session_id.0,
                now
            )
            .execute(&mut *tx)
            .await
            .map_err(storage_err("session_use"))?;
        }
        tx.commit()
            .await
            .map_err(storage_err("session_use_commit"))?;
        Ok(true)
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
        let started = tokio::time::Instant::now();
        // All auth mutations lock the device before its sessions.
        let device_id = sqlx::query_scalar!(
            "SELECT d.id
             FROM sessions s
             JOIN devices d ON d.id = s.device_id
             WHERE s.refresh_token_hash = $1
             FOR UPDATE OF d",
            &old_hash[..],
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_err("session_rotate_lock_device"))?;
        let Some(device_id) = device_id else {
            return Ok(RotateOutcome::Invalid);
        };
        let row = sqlx::query!(
            r#"SELECT s.id, s.family_id, s.rotated_at, s.replaced_at, s.successor_id,
                      s.expires_at, s.revoked_at, d.user_id, d.revoked_at AS device_revoked,
                      u.deleted_at, EXISTS (
                          SELECT 1 FROM sessions f
                          WHERE f.family_id = s.family_id AND f.revoked_at IS NOT NULL
                      ) AS "family_revoked!"
               FROM sessions s
               JOIN devices d ON d.id = s.device_id
               JOIN users u ON u.id = d.user_id
               WHERE s.refresh_token_hash = $1
               FOR UPDATE OF s"#,
            &old_hash[..],
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_err("session_rotate_lock"))?;
        // The session can be deleted while this refresh waits for the device lock.
        let Some(row) = row else {
            return Ok(RotateOutcome::Invalid);
        };
        let id = row.id;
        let family = row.family_id;
        let user = row.user_id;
        let rotated = row.rotated_at;
        let replaced = row.replaced_at;
        let successor = row.successor_id;
        let next_row = if rotated.is_some()
            && replaced.is_none()
            && let Some(successor) = successor
        {
            sqlx::query!(
                "SELECT used_at, rotated_at, revoked_at, replaced_at, expires_at
                 FROM sessions
                 WHERE id = $1
                 FOR UPDATE",
                successor,
            )
            .fetch_optional(&mut **tx)
            .await
            .map_err(storage_err("session_rotate_successor"))?
        } else {
            None
        };
        let now = now + Duration::try_from(started.elapsed()).unwrap_or(Duration::MAX);
        let eligible_successor = next_row.is_some_and(|next_row| {
            next_row.used_at.is_none()
                && next_row.rotated_at.is_none()
                && next_row.revoked_at.is_none()
                && next_row.replaced_at.is_none()
                && next_row.expires_at > now
        });
        let live = row.revoked_at.is_none()
            && row.device_revoked.is_none()
            && row.deleted_at.is_none()
            && !row.family_revoked
            && row.expires_at > now;
        let retry = rotated.is_some_and(|at| within_retry_window(at, now))
            && replaced.is_none()
            && eligible_successor
            && live;
        if replaced.is_some() || (rotated.is_some() && !retry) {
            sqlx::query!(
                "UPDATE sessions
                 SET revoked_at = $2
                 WHERE family_id = $1 AND revoked_at IS NULL",
                family,
                now,
            )
            .execute(&mut **tx)
            .await
            .map_err(storage_err("session_family_revoke"))?;
            return Ok(RotateOutcome::TokenReused {
                family: SessionFamily(family),
            });
        }
        if !live {
            return Ok(RotateOutcome::Invalid);
        }
        if retry {
            sqlx::query!(
                "UPDATE sessions SET replaced_at = $2 WHERE id = $1",
                successor,
                now,
            )
            .execute(&mut **tx)
            .await
            .map_err(storage_err("session_replace"))?;
        } else {
            sqlx::query!(
                "UPDATE sessions
                 SET rotated_at = $2, used_at = COALESCE(used_at, $2)
                 WHERE id = $1",
                id,
                now,
            )
            .execute(&mut **tx)
            .await
            .map_err(storage_err("session_rotate"))?;
        }
        self.insert(
            tx,
            NewSession {
                id: next.id,
                device_id: DeviceId(device_id),
                family_id: family,
                refresh_token_hash: next.refresh_token_hash,
                expires_at: now + (next.expires_at - next.created_at),
                created_at: now,
            },
        )
        .await?;
        sqlx::query!(
            "UPDATE sessions SET successor_id = $2 WHERE id = $1",
            id,
            next.id.0,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_err("session_rotate_link"))?;
        Ok(RotateOutcome::Rotated {
            user_id: UserId(user),
            device_id: DeviceId(device_id),
            session_id: next.id,
        })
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
        self.check_active(session_id, now, None).await
    }

    async fn is_active_until(
        &self,
        session_id: SessionId,
        now: OffsetDateTime,
        access_expires_at: OffsetDateTime,
    ) -> Result<bool, AuthError> {
        self.check_active(session_id, now, Some(access_expires_at))
            .await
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

#[cfg(test)]
mod retry_window_tests {
    use super::*;

    #[test]
    fn exact_retry_boundary() {
        let start = OffsetDateTime::UNIX_EPOCH;
        assert!(within_retry_window(
            start,
            start + Duration::minutes(5) - Duration::milliseconds(1)
        ));
        assert!(!within_retry_window(start, start + Duration::minutes(5)));
    }
}

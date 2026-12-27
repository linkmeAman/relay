//! PostgreSQL implementation of `DeviceRepository` (ARC-021, ARC-022, BE-035, BE-036, SEC-001).

use crate::modules::devices::{DeviceDeletionRepository, RemainingDevices, RemovalDevices};

use relay_domain::{DeviceId, EventSeq, UserId};
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::modules::auth::{AuthenticatedCaller, hash_token};

/// Result of changing a current device's push address.
#[derive(Debug)]
pub enum PushRegistrationError {
    Inactive,
    Collision,
    Storage,
}

enum RegistrationAttemptError {
    Retry,
    Inactive,
    Collision,
    Database(sqlx::Error),
}

impl From<sqlx::Error> for RegistrationAttemptError {
    fn from(error: sqlx::Error) -> Self {
        match crate::infrastructure::postgres::failure::sqlstate(&error).as_deref() {
            Some("23505" | "40P01" | "40001") => Self::Retry,
            _ => Self::Database(error),
        }
    }
}

use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error},
    modules::{
        devices::{
            DeviceAckRepository, DeviceAckState, DeviceAuthorizationReader, DeviceName,
            DeviceRepository, DeviceRow, DevicesError, InactiveCause, NewDevice, Platform,
        },
        uow::StorageError,
    },
};

/// Digest-derived advisory key tagged in the high 16 bits with a Relay namespace (`ADR-041`).
/// The key must remain identical across all server versions running together.
fn push_digest_lock_key(digest: &[u8; 32]) -> i64 {
    let bits = digest[..8]
        .iter()
        .fold(0u64, |bits, byte| (bits << 8) | u64::from(*byte));
    (0x5250_0000_0000_0000 | (bits & 0x0000_FFFF_FFFF_FFFF)) as i64
}

/// PostgreSQL-backed device repository using compile-time checked SQLx queries.
#[derive(Clone)]
pub struct PgDeviceRepository {
    pool: PgPool,
}

impl PgDeviceRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Clears one bounded batch, provided the observed registration is still current.
    pub async fn prune_push_addresses(&self, cutoff: OffsetDateTime) -> Result<u64, StorageError> {
        let result = sqlx::query!(
            r#"WITH expired AS (
                 SELECT id, push_generation, push_registered_at FROM devices
                 WHERE push_token IS NOT NULL AND push_registered_at < $1
                 ORDER BY push_registered_at, id LIMIT 1000
               ),
               locked AS MATERIALIZED (
                 SELECT id FROM devices
                 WHERE id IN (SELECT id FROM expired)
                 ORDER BY id
                 FOR NO KEY UPDATE
               )
               UPDATE devices d SET push_generation = d.push_generation + 1,
                   push_token = NULL, push_provider = NULL, push_address_type = NULL,
                   push_registered_at = NULL, push_address_digest = NULL
               FROM expired e, locked l
               WHERE d.id = l.id AND d.id = e.id AND d.push_generation = e.push_generation
                 AND d.push_registered_at = e.push_registered_at AND d.push_registered_at < $1"#,
            cutoff
        )
        .execute(&self.pool)
        .await
        .map_err(storage_error("devices.prune_push"))?;
        Ok(result.rows_affected())
    }

    pub async fn run_push_retention<C: relay_domain::Clock + Send + Sync>(
        self,
        clock: C,
        metrics: std::sync::Arc<crate::observability::ServerMetrics>,
        cancel: tokio_util::sync::CancellationToken,
    ) {
        loop {
            let cutoff = OffsetDateTime::from(clock.now().0) - time::Duration::days(270);
            let ok = loop {
                let result = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return,
                    result = self.prune_push_addresses(cutoff) => result,
                };
                match result {
                    Ok(1000) => continue,
                    Ok(_) => break true,
                    Err(_) => {
                        tracing::warn!(
                            target: "relay::devices",
                            "push address retention failed"
                        );
                        break false;
                    }
                }
            };
            metrics.push_address_cleanup(ok);
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(std::time::Duration::from_secs(3600)) => {}
            }
        }
    }

    /// Atomically transfers or clears a registration for the authenticated session.
    pub async fn register_push_address(
        &self,
        caller: AuthenticatedCaller,
        address: Option<(&str, &str, &str)>,
        now: OffsetDateTime,
    ) -> Result<(), PushRegistrationError> {
        // Bounded at 8 attempts so racing ownership changes settle without spinning.
        self.register_push_address_with_attempts(caller, address, now, 8)
            .await
    }

    /// Runs a single registration attempt without retrying on transient lock or unique conflicts.
    #[doc(hidden)]
    pub async fn register_push_address_without_retry(
        &self,
        caller: AuthenticatedCaller,
        address: Option<(&str, &str, &str)>,
        now: OffsetDateTime,
    ) -> Result<(), PushRegistrationError> {
        self.register_push_address_with_attempts(caller, address, now, 1)
            .await
    }

    async fn register_push_address_with_attempts(
        &self,
        caller: AuthenticatedCaller,
        address: Option<(&str, &str, &str)>,
        now: OffsetDateTime,
        max_attempts: usize,
    ) -> Result<(), PushRegistrationError> {
        for _ in 0..max_attempts {
            match self.register_push_address_once(caller, address, now).await {
                Ok(()) => return Ok(()),
                Err(RegistrationAttemptError::Retry) => continue,
                Err(RegistrationAttemptError::Inactive) => {
                    return Err(PushRegistrationError::Inactive);
                }
                Err(RegistrationAttemptError::Collision) => {
                    return Err(PushRegistrationError::Collision);
                }
                Err(RegistrationAttemptError::Database(error)) => {
                    crate::infrastructure::postgres::failure::log_storage_failure(
                        "devices.register_push",
                        &error,
                    );
                    return Err(PushRegistrationError::Storage);
                }
            }
        }
        tracing::warn!(
            target: "relay::devices",
            "push address registration exhausted retries"
        );
        Err(PushRegistrationError::Storage)
    }

    async fn register_push_address_once(
        &self,
        caller: AuthenticatedCaller,
        address: Option<(&str, &str, &str)>,
        now: OffsetDateTime,
    ) -> Result<(), RegistrationAttemptError> {
        let mut tx = self.pool.begin().await?;
        let digest = address.map(|(_, _, token)| hash_token(token));
        if let Some(digest) = digest.as_ref() {
            crate::infrastructure::postgres::advisory_xact_lock(
                &mut tx,
                push_digest_lock_key(digest),
            )
            .await?;
        }
        let owner = if let (Some((provider, _, _)), Some(digest)) = (address, digest.as_ref()) {
            sqlx::query_scalar!(
                "SELECT id FROM devices WHERE push_provider = $1 AND push_address_digest = $2 AND push_token IS NOT NULL",
                provider, &digest[..]
            ).fetch_optional(&mut *tx).await?
        } else {
            None
        };
        let ids = [Some(caller.device_id.0), owner]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        sqlx::query!(
            "SELECT id FROM devices WHERE id = ANY($1) ORDER BY id FOR UPDATE",
            &ids
        )
        .fetch_all(&mut *tx)
        .await?;

        let collision = if let (Some((provider, _, token)), Some(digest)) =
            (address, digest.as_ref())
        {
            let current = sqlx::query!(
                "SELECT id, push_token FROM devices WHERE push_provider = $1 AND push_address_digest = $2 AND push_token IS NOT NULL",
                provider, &digest[..]
            ).fetch_optional(&mut *tx).await?;
            if current.as_ref().map(|row| row.id) != owner {
                return Err(RegistrationAttemptError::Retry);
            }
            current
                .as_ref()
                .is_some_and(|row| row.push_token.as_deref() != Some(token))
        } else {
            false
        };

        let session = sqlx::query!(
            r#"SELECT s.id FROM sessions s JOIN devices d ON d.id = s.device_id
               JOIN users u ON u.id = d.user_id
               WHERE s.id = $1 AND d.id = $2 AND u.id = $3
                 AND u.deleted_at IS NULL AND d.revoked_at IS NULL
                 AND s.revoked_at IS NULL AND s.expires_at > $4
                 AND NOT EXISTS (SELECT 1 FROM sessions f WHERE f.family_id = s.family_id AND f.revoked_at IS NOT NULL)
               FOR UPDATE OF s"#,
            caller.session_id.0, caller.device_id.0, caller.user_id.0, now
        ).fetch_optional(&mut *tx).await?;
        if session.is_none() {
            return Err(RegistrationAttemptError::Inactive);
        }
        if collision {
            return Err(RegistrationAttemptError::Collision);
        }

        if let Some(owner) = owner.filter(|id| *id != caller.device_id.0) {
            sqlx::query!(
                "UPDATE devices SET push_generation = push_generation + 1, push_token = NULL, push_provider = NULL, push_address_type = NULL, push_registered_at = NULL, push_address_digest = NULL WHERE id = $1",
                owner
            ).execute(&mut *tx).await?;
        }
        let (provider, kind, token) = match address {
            Some((provider, kind, token)) => (Some(provider), Some(kind), Some(token)),
            None => (None, None, None),
        };
        sqlx::query!(
            r#"UPDATE devices SET
                push_generation = push_generation + CASE WHEN
                    (push_provider, push_address_type, push_token) IS DISTINCT FROM ($2, $3, $4)
                    AND (push_token IS NOT NULL OR $4::text IS NOT NULL) THEN 1 ELSE 0 END,
                push_provider = $2, push_address_type = $3, push_token = $4,
                push_address_digest = $5, push_registered_at = CASE WHEN $4::text IS NULL THEN NULL ELSE $6::timestamptz END
               WHERE id = $1"#,
            caller.device_id.0, provider, kind, token, digest.as_ref().map(|d| &d[..]), now
        ).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
}

impl DeviceRepository<PgTx> for PgDeviceRepository {
    async fn register_push_address(
        &self,
        caller: AuthenticatedCaller,
        address: Option<(&str, &str, &str)>,
        at: OffsetDateTime,
    ) -> Result<(), DevicesError> {
        PgDeviceRepository::register_push_address(self, caller, address, at)
            .await
            .map_err(|error| match error {
                PushRegistrationError::Inactive => DevicesError::Inactive,
                PushRegistrationError::Collision => DevicesError::PushCollision,
                PushRegistrationError::Storage => DevicesError::Storage(StorageError),
            })
    }

    async fn count_active(&self, tx: &mut PgTx, user_id: UserId) -> Result<usize, DevicesError> {
        let count = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*) AS "count!"
            FROM devices
            WHERE user_id = $1 AND revoked_at IS NULL
            "#,
            user_id.0,
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("devices.count_active"))?;

        usize::try_from(count).map_err(|_| DevicesError::Storage(StorageError))
    }

    async fn insert(&self, tx: &mut PgTx, device: NewDevice) -> Result<(), DevicesError> {
        let name = device.name.as_ref().map(DeviceName::as_str);
        sqlx::query!(
            r#"
            INSERT INTO devices (id, user_id, platform, name, created_at)
            VALUES ($1, $2, $3, $4, $5)
            "#,
            device.id.0,
            device.user_id.0,
            device.platform.as_str(),
            name,
            device.created_at,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("devices.insert"))?;

        Ok(())
    }

    async fn list_active(&self, user_id: UserId) -> Result<Vec<DeviceRow>, DevicesError> {
        let rows = sqlx::query!(
            r#"
            SELECT id, platform, name, created_at, last_seen_at
            FROM devices
            WHERE user_id = $1 AND revoked_at IS NULL
            ORDER BY created_at ASC, id ASC
            "#,
            user_id.0,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(storage_error("devices.list_active"))?;

        rows.into_iter()
            .map(|row| {
                let platform = row
                    .platform
                    .parse::<Platform>()
                    .map_err(|_| DevicesError::Storage(StorageError))?;
                Ok(DeviceRow {
                    id: DeviceId(row.id),
                    platform,
                    name: row.name,
                    created_at: row.created_at,
                    last_seen_at: row.last_seen_at,
                })
            })
            .collect()
    }

    async fn lock_active_ids(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
    ) -> Result<Vec<DeviceId>, DevicesError> {
        let ids = sqlx::query_scalar!(
            r#"
            SELECT id FROM devices
            WHERE user_id = $1 AND revoked_at IS NULL
            ORDER BY id ASC
            FOR UPDATE
            "#,
            user_id.0,
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("devices.lock_active_ids"))?;
        Ok(ids.into_iter().map(DeviceId).collect())
    }

    async fn revoke_owned(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
        device_id: DeviceId,
        at: OffsetDateTime,
    ) -> Result<bool, DevicesError> {
        let result = sqlx::query!(
            r#"
            UPDATE devices
            SET revoked_at = $3,
                push_generation = push_generation + CASE WHEN push_token IS NOT NULL THEN 1 ELSE 0 END,
                push_token = NULL, push_provider = NULL, push_address_type = NULL,
                push_registered_at = NULL, push_address_digest = NULL
            WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL
            "#,
            device_id.0,
            user_id.0,
            at,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("devices.revoke_owned"))?;

        Ok(result.rows_affected() > 0)
    }

    async fn touch_last_seen(
        &self,
        tx: &mut PgTx,
        device_id: DeviceId,
        at: OffsetDateTime,
    ) -> Result<(), DevicesError> {
        sqlx::query!(
            r#"
            UPDATE devices
            SET last_seen_at = $2
            WHERE id = $1 AND revoked_at IS NULL
            "#,
            device_id.0,
            at,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("devices.touch_last_seen"))?;

        Ok(())
    }
}

impl DeviceAckRepository<PgTx> for PgDeviceRepository {
    async fn lock_for_ack(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
    ) -> Result<Vec<DeviceAckState>, DevicesError> {
        let rows = sqlx::query!(
            r#"
            SELECT id, acked_event_seq, revoked_at
            FROM devices
            WHERE user_id = $1
            ORDER BY id ASC
            FOR NO KEY UPDATE
            "#,
            user_id.0,
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("devices.lock_for_ack"))?;

        rows.into_iter()
            .map(|row| {
                let acked_event_seq = u64::try_from(row.acked_event_seq)
                    .map(EventSeq)
                    .map_err(|_| DevicesError::Storage(StorageError))?;
                Ok(DeviceAckState {
                    id: DeviceId(row.id),
                    acked_event_seq,
                    revoked_at: row.revoked_at,
                })
            })
            .collect()
    }

    async fn advance_acked_cursor(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
        device_id: DeviceId,
        cursor: EventSeq,
    ) -> Result<(), DevicesError> {
        let seq = i64::try_from(cursor.0).map_err(|_| DevicesError::Storage(StorageError))?;
        let res = sqlx::query!(
            r#"
            UPDATE devices
            SET acked_event_seq = GREATEST(acked_event_seq, $3)
            WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL
            "#,
            device_id.0,
            user_id.0,
            seq,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("devices.advance_acked_cursor"))?;
        if res.rows_affected() != 1 {
            return Err(DevicesError::Storage(StorageError));
        }
        Ok(())
    }
}

impl DeviceAuthorizationReader<PgTx> for PgDeviceRepository {
    async fn inactive_cause(
        &self,
        tx: &mut PgTx,
        user_id: UserId,
        device_id: DeviceId,
    ) -> Result<Option<InactiveCause>, DevicesError> {
        // Starts at the user, so a deleted user is recognised even without a device row.
        let caller = sqlx::query!(
            r#"
            SELECT u.deleted_at IS NOT NULL AS "user_deleted!",
                   d.id IS NOT NULL AS "device_owned!",
                   d.revoked_at IS NOT NULL AS "device_revoked!"
            FROM users u
            LEFT JOIN devices d ON d.id = $1 AND d.user_id = u.id
            WHERE u.id = $2
            "#,
            device_id.0,
            user_id.0,
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("devices.inactive_cause"))?;

        Ok(match caller {
            None => Some(InactiveCause::UnknownDevice),
            Some(c) if c.user_deleted => Some(InactiveCause::UserDeleted),
            Some(c) if !c.device_owned => Some(InactiveCause::UnknownDevice),
            Some(c) if c.device_revoked => Some(InactiveCause::DeviceRevoked),
            Some(_) => None,
        })
    }
}

impl DeviceDeletionRepository<PgTx> for PgDeviceRepository {
    async fn lock_all(&self, tx: &mut PgTx, user: UserId) -> Result<(), DevicesError> {
        sqlx::query!(
            "SELECT id FROM devices WHERE user_id = $1 ORDER BY id FOR NO KEY UPDATE",
            user.0
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("devices.lock_deletion"))?;
        Ok(())
    }
    async fn revoke_for_deletion(
        &self,
        tx: &mut PgTx,
        user: UserId,
        at: OffsetDateTime,
    ) -> Result<(), DevicesError> {
        sqlx::query!("UPDATE devices SET revoked_at = COALESCE(revoked_at, $2), push_generation = push_generation + CASE WHEN push_token IS NOT NULL THEN 1 ELSE 0 END, push_token = NULL, push_provider = NULL, push_address_type = NULL, push_registered_at = NULL, push_address_digest = NULL WHERE user_id = $1", user.0, at)
            .execute(&mut **tx).await.map_err(storage_error("devices.revoke_deletion"))?;
        Ok(())
    }
}

impl RemovalDevices<PgTx> for PgDeviceRepository {
    async fn lock_all(&self, tx: &mut PgTx, user: UserId) -> Result<(), StorageError> {
        DeviceDeletionRepository::lock_all(self, tx, user)
            .await
            .map_err(|_| StorageError)
    }
    async fn remove_all(&self, tx: &mut PgTx, user: UserId) -> Result<(), StorageError> {
        // taste_answer_revisions follows its device through ON DELETE CASCADE.
        sqlx::query!("DELETE FROM devices WHERE user_id = $1", user.0)
            .execute(&mut **tx)
            .await
            .map_err(storage_error("devices.remove"))?;
        Ok(())
    }
}

impl RemainingDevices<PgTx> for PgDeviceRepository {
    async fn remaining(&self, tx: &mut PgTx, user: UserId) -> Result<bool, StorageError> {
        let row = sqlx::query!(
            r#"SELECT EXISTS (SELECT 1 FROM devices WHERE user_id = $1) AS "present!""#,
            user.0
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("removal.remaining"))?;
        Ok(row.present)
    }
}

#[cfg(test)]
mod push_lock_tests {
    use super::*;

    #[test]
    fn key_is_stable_and_namespaced() {
        let digest = hash_token("example-token");
        let key = push_digest_lock_key(&digest);
        assert_eq!((key as u64) >> 48, 0x5250);
        assert_eq!(key, push_digest_lock_key(&digest));
    }
}

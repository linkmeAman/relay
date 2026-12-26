//! PostgreSQL implementation of `DeviceRepository` (ARC-021, ARC-022, BE-035, BE-036, SEC-001).

use crate::modules::devices::{DeviceDeletionRepository, RemainingDevices, RemovalDevices};

use relay_domain::{DeviceId, EventSeq, UserId};
use sqlx::PgPool;
use time::OffsetDateTime;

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

/// PostgreSQL-backed device repository using compile-time checked SQLx queries.
#[derive(Clone)]
pub struct PgDeviceRepository {
    pool: PgPool,
}

impl PgDeviceRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl DeviceRepository<PgTx> for PgDeviceRepository {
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
            SET revoked_at = $3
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
        sqlx::query!("UPDATE devices SET revoked_at = COALESCE(revoked_at, $2), push_token = NULL, push_provider = NULL WHERE user_id = $1", user.0, at)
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

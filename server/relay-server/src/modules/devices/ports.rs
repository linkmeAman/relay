//! Devices module repository and cross-module revocation ports (ARC-019, SOL-019..020, SOL-031).

use std::future::Future;

use relay_domain::{DeviceId, EventSeq, UserId};
use time::OffsetDateTime;

use super::{
    error::DevicesError,
    model::{DeviceName, InactiveCause, Platform},
};

/// Input for inserting a newly registered device row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDevice {
    pub id: DeviceId,
    pub user_id: UserId,
    pub platform: Platform,
    pub name: Option<DeviceName>,
    pub created_at: OffsetDateTime,
}

/// Persistence projection of an active device row owned by the devices module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRow {
    pub id: DeviceId,
    pub platform: Platform,
    pub name: Option<String>,
    pub created_at: OffsetDateTime,
    pub last_seen_at: Option<OffsetDateTime>,
}

/// Persistence port for the `devices` table (ARC-022, SOL-020).
pub trait DeviceRepository<Tx: Send>: Send + Sync {
    /// Changes the authenticated device's registration in its own transaction.
    fn register_push_address(
        &self,
        caller: crate::modules::auth::AuthenticatedCaller,
        address: Option<(&str, &str, &str)>,
        at: OffsetDateTime,
    ) -> impl Future<Output = Result<(), DevicesError>> + Send;

    /// Counts active (non-revoked) devices belonging to `user_id` inside `tx`.
    fn count_active(
        &self,
        tx: &mut Tx,
        user_id: UserId,
    ) -> impl Future<Output = Result<usize, DevicesError>> + Send;

    /// Inserts a new device row inside `tx`.
    fn insert(
        &self,
        tx: &mut Tx,
        device: NewDevice,
    ) -> impl Future<Output = Result<(), DevicesError>> + Send;

    /// Lists active (non-revoked) devices belonging to `user_id`.
    fn list_active(
        &self,
        user_id: UserId,
    ) -> impl Future<Output = Result<Vec<DeviceRow>, DevicesError>> + Send;

    /// Locks active device rows in stable order inside the caller's transaction.
    fn lock_active_ids(
        &self,
        tx: &mut Tx,
        user_id: UserId,
    ) -> impl Future<Output = Result<Vec<DeviceId>, DevicesError>> + Send;

    /// Revokes an active device owned by `user_id`; returns `false` if not found, foreign, or already revoked.
    fn revoke_owned(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        device_id: DeviceId,
        at: OffsetDateTime,
    ) -> impl Future<Output = Result<bool, DevicesError>> + Send;

    /// Updates `last_seen_at` for an active device inside `tx` (CONTEXT §11g).
    fn touch_last_seen(
        &self,
        tx: &mut Tx,
        device_id: DeviceId,
        at: OffsetDateTime,
    ) -> impl Future<Output = Result<(), DevicesError>> + Send;
}

/// Cross-module port invoked by `DeviceService::revoke_device` to revoke a device's sessions in the same transaction (ARC-024, BE-039).
pub trait DeviceSessionRevoker<Tx: Send>: Send + Sync {
    /// Marks all active sessions for `device_id` revoked at `at` inside `tx`.
    fn revoke_by_device(
        &self,
        tx: &mut Tx,
        device_id: DeviceId,
        at: OffsetDateTime,
    ) -> impl Future<Output = Result<(), DevicesError>> + Send;
}

/// Device cursor and revocation state locked during `sync.ack` (`BE-023`, `ADR-053`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceAckState {
    pub id: DeviceId,
    pub acked_event_seq: EventSeq,
    pub revoked_at: Option<OffsetDateTime>,
}

/// Persistence port for `devices.acked_event_seq` updates inside `sync.ack` (`ARC-022`, `ARC-024`).
pub trait DeviceAckRepository<Tx: Send>: Send + Sync {
    /// Locks all devices (active and revoked) of `user_id` ordered by `id ASC FOR NO KEY UPDATE`.
    fn lock_for_ack(
        &self,
        tx: &mut Tx,
        user_id: UserId,
    ) -> impl Future<Output = Result<Vec<DeviceAckState>, DevicesError>> + Send;

    /// Monotonically advances `acked_event_seq` for an active owned device inside `tx`.
    fn advance_acked_cursor(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        device_id: DeviceId,
        cursor: EventSeq,
    ) -> impl Future<Output = Result<(), DevicesError>> + Send;
}

/// Read-only authorization check of the calling device inside a use-case transaction (`BE-016`, `SEC-014`).
pub trait DeviceAuthorizationReader<Tx: Send>: Send + Sync {
    /// Returns why `user_id` may not act from `device_id`, or `None` when both are active.
    /// Takes no row locks: this statement's snapshot is the authorization boundary.
    fn inactive_cause(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        device_id: DeviceId,
    ) -> impl Future<Output = Result<Option<InactiveCause>, DevicesError>> + Send;
}

/// Device-table operations for account deletion.
pub trait DeviceDeletionRepository<Tx: Send>: Send + Sync {
    fn lock_all(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(), DevicesError>> + Send;
    fn revoke_for_deletion(
        &self,
        tx: &mut Tx,
        user: UserId,
        at: OffsetDateTime,
    ) -> impl Future<Output = Result<(), DevicesError>> + Send;
}

/// Device operations for account removal; the caller holds the user lock.
pub trait RemovalDevices<Tx: Send>: Send + Sync {
    fn lock_all(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(), crate::modules::uow::StorageError>> + Send;
    fn remove_all(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(), crate::modules::uow::StorageError>> + Send;
}

/// Account-removal verification for this owner's data.
pub trait RemainingDevices<Tx: Send>: Send + Sync {
    fn remaining(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<bool, crate::modules::uow::StorageError>> + Send;
}

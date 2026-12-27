//! Devices module application service (ARC-019, SOL-023, SOL-027, TST-003).

use relay_domain::{Clock, DeviceId, IdGenerator, UserId};
use serde::Serialize;
use time::OffsetDateTime;

use crate::modules::uow::UnitOfWork;

use super::{
    error::DevicesError,
    model::{DeviceName, Platform, ensure_below_device_limit},
    ports::{DeviceDeletionRepository, DeviceRepository, DeviceSessionRevoker, NewDevice},
};

/// Public view of an active device returned by `DeviceService::list_devices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceView {
    pub id: DeviceId,
    pub platform: Platform,
    pub name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_seen_at: Option<OffsetDateTime>,
    pub current: bool,
}

/// Application service orchestrating device registration, listing, activity tracking, and revocation.
pub struct DeviceService<U, DR, SR, C, I> {
    uow: U,
    devices: DR,
    session_revoker: SR,
    clock: C,
    ids: I,
}

impl<U, DR, SR, C, I> DeviceService<U, DR, SR, C, I>
where
    U: UnitOfWork,
    DR: DeviceRepository<U::Tx>,
    SR: DeviceSessionRevoker<U::Tx>,
    C: Clock + Send + Sync,
    I: IdGenerator + Send + Sync,
{
    pub fn new(uow: U, devices: DR, session_revoker: SR, clock: C, ids: I) -> Self {
        Self {
            uow,
            devices,
            session_revoker,
            clock,
            ids,
        }
    }

    /// Registers a new device inside the caller's transaction (caller holds user row lock).
    pub async fn register_device(
        &self,
        tx: &mut U::Tx,
        user_id: UserId,
        platform: Platform,
        name: Option<DeviceName>,
        at: OffsetDateTime,
    ) -> Result<DeviceId, DevicesError> {
        let active = self.devices.count_active(tx, user_id).await?;
        ensure_below_device_limit(active)?;
        let id = DeviceId(self.ids.new_id());
        self.devices
            .insert(
                tx,
                NewDevice {
                    id,
                    user_id,
                    platform,
                    name,
                    created_at: at,
                },
            )
            .await?;
        Ok(id)
    }

    /// Lists active devices for `user_id`, marking `current_device_id` as `current = true`.
    pub async fn list_devices(
        &self,
        user_id: UserId,
        current_device_id: DeviceId,
    ) -> Result<Vec<DeviceView>, DevicesError> {
        let rows = self.devices.list_active(user_id).await?;
        Ok(rows
            .into_iter()
            .map(|row| DeviceView {
                current: row.id == current_device_id,
                id: row.id,
                platform: row.platform,
                name: row.name,
                created_at: row.created_at,
                last_seen_at: row.last_seen_at,
            })
            .collect())
    }

    /// Registers or clears the authenticated device's push address in its own transaction.
    pub async fn register_push_address(
        &self,
        caller: crate::modules::auth::AuthenticatedCaller,
        address: Option<(&str, &str, &str)>,
        at: OffsetDateTime,
    ) -> Result<(), DevicesError> {
        self.devices
            .register_push_address(caller, address, at)
            .await
    }

    /// Revokes `device_id` owned by `user_id` and its sessions atomically in one transaction.
    /// Returns `DevicesError::NotFound` for unknown, foreign, or already-revoked devices.
    /// Live WebSocket kick is the caller's responsibility after this returns `Ok(())`.
    pub async fn revoke_device(
        &self,
        user_id: UserId,
        device_id: DeviceId,
    ) -> Result<(), DevicesError> {
        let now = OffsetDateTime::from(self.clock.now().0);
        let mut tx = self.uow.begin().await?;
        let revoked = self
            .devices
            .revoke_owned(&mut tx, user_id, device_id, now)
            .await?;
        if !revoked {
            return Err(DevicesError::NotFound);
        }
        self.session_revoker
            .revoke_by_device(&mut tx, device_id, now)
            .await?;
        self.uow.commit(tx).await?;
        Ok(())
    }

    /// Updates `last_seen_at` for an active device inside the caller's transaction (CONTEXT §11g).
    pub async fn touch_last_seen(
        &self,
        tx: &mut U::Tx,
        device_id: DeviceId,
        at: OffsetDateTime,
    ) -> Result<(), DevicesError> {
        self.devices.touch_last_seen(tx, device_id, at).await
    }

    /// Revokes every active device of `user_id` and its sessions inside the caller's
    /// transaction (ADR-031 "Device-slot recovery"). The caller holds the user row lock,
    /// so a concurrent login cannot register another device in between.
    pub async fn revoke_all_devices(
        &self,
        tx: &mut U::Tx,
        user_id: UserId,
        at: OffsetDateTime,
    ) -> Result<(), DevicesError> {
        for device_id in self.devices.lock_active_ids(tx, user_id).await? {
            if self
                .devices
                .revoke_owned(tx, user_id, device_id, at)
                .await?
            {
                self.session_revoker
                    .revoke_by_device(tx, device_id, at)
                    .await?;
            }
        }
        Ok(())
    }
}

impl<U: UnitOfWork, R: DeviceDeletionRepository<U::Tx>, V, C, I> DeviceService<U, R, V, C, I> {
    /// Locks all device rows in ID order for deletion.
    pub async fn lock_for_deletion(
        &self,
        tx: &mut U::Tx,
        user: UserId,
    ) -> Result<(), DevicesError> {
        self.devices.lock_all(tx, user).await
    }
    /// Revokes devices and clears push credentials inside the transaction.
    pub async fn revoke_for_deletion(
        &self,
        tx: &mut U::Tx,
        user: UserId,
        at: OffsetDateTime,
    ) -> Result<(), DevicesError> {
        self.devices.revoke_for_deletion(tx, user, at).await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::modules::{
        devices::ports::DeviceRow,
        uow::{StorageError, UnitOfWork},
    };
    use relay_domain::{Clock, IdGenerator, Timestamp};
    use std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicU64, AtomicUsize, Ordering},
        },
        time::{Duration, UNIX_EPOCH},
    };
    use uuid::Uuid;

    struct FixedClock(Timestamp);
    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            self.0
        }
    }

    struct SequentialIdGenerator(AtomicU64);
    impl IdGenerator for SequentialIdGenerator {
        fn new_id(&self) -> Uuid {
            Uuid::from_u128(u128::from(self.0.fetch_add(1, Ordering::Relaxed)))
        }
    }

    #[derive(Default)]
    struct FakeState {
        rows: Vec<(UserId, DeviceRow, bool)>,
        revoked_sessions: Vec<(DeviceId, OffsetDateTime)>,
        committed_count: usize,
        rolled_back_count: usize,
        fail_session_revoker: bool,
    }

    struct FakeTx {
        state: Arc<Mutex<FakeState>>,
        committed: bool,
    }
    impl Drop for FakeTx {
        fn drop(&mut self) {
            if !self.committed {
                self.state.lock().unwrap().rolled_back_count += 1;
            }
        }
    }

    #[derive(Clone)]
    struct FakeUow {
        state: Arc<Mutex<FakeState>>,
    }
    impl UnitOfWork for FakeUow {
        type Tx = FakeTx;

        async fn begin(&self) -> Result<Self::Tx, StorageError> {
            Ok(FakeTx {
                state: Arc::clone(&self.state),
                committed: false,
            })
        }

        async fn commit(&self, mut tx: Self::Tx) -> Result<(), StorageError> {
            tx.committed = true;
            self.state.lock().unwrap().committed_count += 1;
            Ok(())
        }
    }

    #[derive(Clone)]
    struct FakeDeviceRepo {
        state: Arc<Mutex<FakeState>>,
        insert_calls: Arc<AtomicUsize>,
    }
    impl DeviceRepository<FakeTx> for FakeDeviceRepo {
        async fn register_push_address(
            &self,
            _: crate::modules::auth::AuthenticatedCaller,
            _: Option<(&str, &str, &str)>,
            _: time::OffsetDateTime,
        ) -> Result<(), DevicesError> {
            Err(DevicesError::Storage(crate::modules::uow::StorageError))
        }

        async fn count_active(
            &self,
            _tx: &mut FakeTx,
            user_id: UserId,
        ) -> Result<usize, DevicesError> {
            let state = self.state.lock().unwrap();
            Ok(state
                .rows
                .iter()
                .filter(|(uid, _, revoked)| *uid == user_id && !*revoked)
                .count())
        }

        async fn insert(&self, _tx: &mut FakeTx, device: NewDevice) -> Result<(), DevicesError> {
            self.insert_calls.fetch_add(1, Ordering::Relaxed);
            let mut state = self.state.lock().unwrap();
            if state.rows.iter().any(|(_, row, _)| row.id == device.id) {
                return Err(DevicesError::Storage(StorageError));
            }
            state.rows.push((
                device.user_id,
                DeviceRow {
                    id: device.id,
                    platform: device.platform,
                    name: device.name.map(|n| n.as_str().to_owned()),
                    created_at: device.created_at,
                    last_seen_at: None,
                },
                false,
            ));
            Ok(())
        }

        async fn list_active(&self, user_id: UserId) -> Result<Vec<DeviceRow>, DevicesError> {
            let state = self.state.lock().unwrap();
            let mut rows: Vec<DeviceRow> = state
                .rows
                .iter()
                .filter(|(uid, _, revoked)| *uid == user_id && !*revoked)
                .map(|(_, row, _)| row.clone())
                .collect();
            rows.sort_by_key(|row| (row.created_at, row.id.0));
            Ok(rows)
        }

        async fn lock_active_ids(
            &self,
            _tx: &mut FakeTx,
            user_id: UserId,
        ) -> Result<Vec<DeviceId>, DevicesError> {
            Ok(self
                .list_active(user_id)
                .await?
                .into_iter()
                .map(|d| d.id)
                .collect())
        }

        async fn revoke_owned(
            &self,
            _tx: &mut FakeTx,
            user_id: UserId,
            device_id: DeviceId,
            _at: OffsetDateTime,
        ) -> Result<bool, DevicesError> {
            let mut state = self.state.lock().unwrap();
            if let Some((_, _, revoked)) = state
                .rows
                .iter_mut()
                .find(|(uid, row, revoked)| *uid == user_id && row.id == device_id && !*revoked)
            {
                *revoked = true;
                return Ok(true);
            }
            Ok(false)
        }

        async fn touch_last_seen(
            &self,
            _tx: &mut FakeTx,
            device_id: DeviceId,
            at: OffsetDateTime,
        ) -> Result<(), DevicesError> {
            let mut state = self.state.lock().unwrap();
            if let Some((_, row, _)) = state
                .rows
                .iter_mut()
                .find(|(_, row, revoked)| row.id == device_id && !*revoked)
            {
                row.last_seen_at = Some(at);
            }
            Ok(())
        }
    }

    #[derive(Clone)]
    struct FakeSessionRevoker {
        state: Arc<Mutex<FakeState>>,
    }
    impl DeviceSessionRevoker<FakeTx> for FakeSessionRevoker {
        async fn revoke_by_device(
            &self,
            _tx: &mut FakeTx,
            device_id: DeviceId,
            at: OffsetDateTime,
        ) -> Result<(), DevicesError> {
            let mut state = self.state.lock().unwrap();
            if state.fail_session_revoker {
                return Err(DevicesError::Storage(StorageError));
            }
            state.revoked_sessions.push((device_id, at));
            Ok(())
        }
    }

    struct Harness {
        service: DeviceService<
            FakeUow,
            FakeDeviceRepo,
            FakeSessionRevoker,
            FixedClock,
            SequentialIdGenerator,
        >,
        uow: FakeUow,
        state: Arc<Mutex<FakeState>>,
        insert_calls: Arc<AtomicUsize>,
        now: OffsetDateTime,
    }

    impl Harness {
        fn new(now_secs: u64) -> Self {
            let state = Arc::new(Mutex::new(FakeState::default()));
            let insert_calls = Arc::new(AtomicUsize::new(0));
            let uow = FakeUow {
                state: Arc::clone(&state),
            };
            let repo = FakeDeviceRepo {
                state: Arc::clone(&state),
                insert_calls: Arc::clone(&insert_calls),
            };
            let revoker = FakeSessionRevoker {
                state: Arc::clone(&state),
            };
            let sys = UNIX_EPOCH + Duration::from_secs(now_secs);
            let service = DeviceService::new(
                uow.clone(),
                repo,
                revoker,
                FixedClock(Timestamp(sys)),
                SequentialIdGenerator(AtomicU64::new(100)),
            );
            Self {
                service,
                uow,
                state,
                insert_calls,
                now: OffsetDateTime::from(sys),
            }
        }

        async fn register_committed(
            &self,
            user_id: UserId,
            platform: Platform,
            name: Option<DeviceName>,
        ) -> DeviceId {
            let mut tx = self.uow.begin().await.unwrap();
            let id = self
                .service
                .register_device(&mut tx, user_id, platform, name, self.now)
                .await
                .unwrap();
            self.uow.commit(tx).await.unwrap();
            id
        }
    }

    fn uid(n: u64) -> UserId {
        UserId(Uuid::from_u128(u128::from(n)))
    }

    #[tokio::test]
    async fn register_device_allows_five_and_rejects_sixth_with_limit_reached() {
        let h = Harness::new(1_700_000_000);
        let user_id = uid(1);
        let mut tx = h.uow.begin().await.unwrap();

        let mut registered = Vec::new();
        for idx in 0..5 {
            let name = DeviceName::parse(Some(&format!("Device {idx}"))).unwrap();
            let id = h
                .service
                .register_device(&mut tx, user_id, Platform::Android, name, h.now)
                .await
                .unwrap();
            registered.push(id);
        }
        assert_eq!(registered.len(), 5);
        assert_eq!(h.insert_calls.load(Ordering::Relaxed), 5);

        let err = h
            .service
            .register_device(&mut tx, user_id, Platform::Ios, None, h.now)
            .await
            .unwrap_err();
        assert_eq!(err, DevicesError::LimitReached);
        assert_eq!(h.insert_calls.load(Ordering::Relaxed), 5);
        h.uow.commit(tx).await.unwrap();
    }

    #[tokio::test]
    async fn list_devices_marks_only_caller_current_device() {
        let h = Harness::new(1_700_000_100);
        let (user_a, user_b) = (uid(1), uid(2));
        let d1 = h.register_committed(user_a, Platform::Android, None).await;
        let d2 = h
            .register_committed(
                user_a,
                Platform::Ios,
                DeviceName::parse(Some("iPhone")).unwrap(),
            )
            .await;
        let _other = h.register_committed(user_b, Platform::Ios, None).await;

        let views = h.service.list_devices(user_a, d2).await.unwrap();
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].id, d1);
        assert!(!views[0].current);
        assert_eq!(views[1].id, d2);
        assert!(views[1].current);
        assert_eq!(views[1].name.as_deref(), Some("iPhone"));
    }

    #[tokio::test]
    async fn revoke_device_revokes_owned_device_and_sessions_in_one_tx() {
        let h = Harness::new(1_700_000_200);
        let user_id = uid(1);
        let device_id = h.register_committed(user_id, Platform::Android, None).await;

        h.service.revoke_device(user_id, device_id).await.unwrap();
        {
            let guard = h.state.lock().unwrap();
            assert_eq!(guard.committed_count, 2);
            assert_eq!(guard.revoked_sessions, vec![(device_id, h.now)]);
        }

        assert!(
            h.service
                .list_devices(user_id, device_id)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            h.service.revoke_device(user_id, device_id).await,
            Err(DevicesError::NotFound)
        );
    }

    #[tokio::test]
    async fn revoke_device_returns_not_found_for_foreign_or_unknown_device() {
        let h = Harness::new(1_700_000_300);
        let (owner, other) = (uid(1), uid(2));
        let owner_device = h.register_committed(owner, Platform::Ios, None).await;

        assert_eq!(
            h.service.revoke_device(other, owner_device).await,
            Err(DevicesError::NotFound)
        );
        assert_eq!(
            h.service
                .revoke_device(owner, DeviceId(Uuid::from_u128(999)))
                .await,
            Err(DevicesError::NotFound)
        );

        let guard = h.state.lock().unwrap();
        assert!(guard.revoked_sessions.is_empty());
        assert_eq!(guard.committed_count, 1);
        assert_eq!(guard.rolled_back_count, 2);
    }

    #[tokio::test]
    async fn revoke_device_rolls_back_when_session_revoker_fails() {
        let h = Harness::new(1_700_000_400);
        let user_id = uid(1);
        let device_id = h.register_committed(user_id, Platform::Android, None).await;

        h.state.lock().unwrap().fail_session_revoker = true;
        let err = h
            .service
            .revoke_device(user_id, device_id)
            .await
            .unwrap_err();
        assert_eq!(err, DevicesError::Storage(StorageError));

        let guard = h.state.lock().unwrap();
        assert_eq!(guard.committed_count, 1);
        assert_eq!(guard.rolled_back_count, 1);
    }

    #[tokio::test]
    async fn touch_last_seen_updates_device_timestamp() {
        let h = Harness::new(1_700_000_500);
        let user_id = uid(1);
        let seen = h.now + time::Duration::seconds(100);
        let mut tx = h.uow.begin().await.unwrap();
        let device_id = h
            .service
            .register_device(&mut tx, user_id, Platform::Android, None, h.now)
            .await
            .unwrap();
        h.service
            .touch_last_seen(&mut tx, device_id, seen)
            .await
            .unwrap();
        h.uow.commit(tx).await.unwrap();

        let views = h.service.list_devices(user_id, device_id).await.unwrap();
        assert_eq!(views[0].last_seen_at, Some(seen));
    }
}

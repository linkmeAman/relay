#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::ports::{
    EmailCodePurpose, EmailCodeRepository, EmailCodeRow, NewEmailCode, NewSession, ResendWindow,
    RotateOutcome, RotatedSession, SessionRepository,
};
use super::{
    AuthError, AuthPorts, AuthService, PasswordHasherPool, SessionFamily, SessionKicker,
    TokenKeyring,
};
use crate::modules::devices::{
    DeviceRepository, DeviceService, DeviceSessionRevoker, DevicesError,
};
use crate::modules::uow::UnitOfWork;
use crate::modules::users::{
    ClaimHandleOutcome, CreateUserOutcome, Handle, NewUser, UserLookup, UserRepository, UserService,
};
use relay_domain::{Clock, DeviceId, IdGenerator, SessionId, UserId};
use time::OffsetDateTime;
type Devices<P> = DeviceService<
    <P as AuthPorts>::Uow,
    <P as AuthPorts>::Devices,
    <P as AuthPorts>::Revoker,
    <P as AuthPorts>::Clock,
    <P as AuthPorts>::Ids,
>;
use crate::modules::{
    auth::email::RecordingEmailSender,
    devices::{DeviceRow, NewDevice},
    uow::StorageError,
    users::{LockedUser, UserRecord, UsersError},
};
use relay_domain::Timestamp;
use sqlx::types::Uuid;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone)]
struct User {
    handle: Handle,
    record: UserRecord,
}
#[derive(Clone)]
struct Code {
    code: NewEmailCode,
    attempts: i32,
    used: bool,
}
#[derive(Clone)]
struct Session {
    session: NewSession,
    user: UserId,
    rotated: bool,
    revoked: bool,
}
#[derive(Clone, Default)]
struct State {
    users: Vec<User>,
    devices: Vec<(UserId, DeviceRow)>,
    codes: Vec<Code>,
    sessions: Vec<Session>,
    kicked_sessions: Vec<SessionId>,
    kicked_families: Vec<SessionFamily>,
    kicked_users: Vec<UserId>,
    kicked_devices: Vec<DeviceId>,
    fail_reads: bool,
    pause_begin: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
    pause_find: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
    /// Port calls in order; shared by every clone of the state, so calls made
    /// inside a transaction that is later dropped are still recorded.
    trace: Arc<Mutex<Vec<&'static str>>>,
}
#[derive(Clone, Default)]
pub struct Fake(Arc<Mutex<State>>);
pub struct TxFake(State);
impl UnitOfWork for Fake {
    type Tx = TxFake;
    async fn begin(&self) -> Result<TxFake, StorageError> {
        self.note("begin");
        let pause = self.0.lock().unwrap().pause_begin.take();
        if let Some((reached, resume)) = pause {
            reached.notify_one();
            resume.notified().await;
        }
        Ok(TxFake(self.0.lock().unwrap().clone()))
    }
    async fn commit(&self, tx: TxFake) -> Result<(), StorageError> {
        self.note("commit");
        *self.0.lock().unwrap() = tx.0;
        Ok(())
    }
}
impl UserRepository<TxFake> for Fake {
    async fn create(
        &self,
        tx: &mut TxFake,
        user: NewUser,
    ) -> Result<CreateUserOutcome, UsersError> {
        if tx
            .0
            .users
            .iter()
            .any(|u| u.record.email.normalized() == user.email.normalized())
        {
            return Ok(CreateUserOutcome::EmailTaken);
        }
        tx.0.users.push(User {
            handle: user.handle,
            record: UserRecord {
                id: user.id,
                email: user.email,
                password_hash: user.password_hash,
                email_verified_at: None,
                deleted_at: None,
            },
        });
        Ok(CreateUserOutcome::Created)
    }
    async fn find(&self, lookup: UserLookup<'_>) -> Result<Option<UserRecord>, UsersError> {
        self.note("find");
        let pause = self.0.lock().unwrap().pause_find.take();
        if let Some((reached, resume)) = pause {
            reached.notify_one();
            resume.notified().await;
        }
        Ok(self
            .0
            .lock()
            .unwrap()
            .users
            .iter()
            .find(|u| match lookup {
                UserLookup::VerifiedHandle(h) => {
                    &u.handle == h
                        && u.record.email_verified_at.is_some()
                        && u.record.deleted_at.is_none()
                }
                UserLookup::NormalizedEmail(e) => {
                    u.record.email.normalized() == e && u.record.deleted_at.is_none()
                }
            })
            .map(|u| u.record.clone()))
    }
    async fn find_public_by_handle(
        &self,
        handle: &Handle,
    ) -> Result<Option<(UserId, Handle)>, UsersError> {
        self.note("occupancy");
        Ok(self
            .0
            .lock()
            .unwrap()
            .users
            .iter()
            .find(|u| {
                &u.handle == handle
                    && u.record.deleted_at.is_none()
                    && u.record.email_verified_at.is_some()
            })
            .map(|u| (u.record.id, u.handle.clone())))
    }
    async fn lock_active(
        &self,
        tx: &mut TxFake,
        id: UserId,
    ) -> Result<Option<LockedUser>, UsersError> {
        self.note("lock_user");
        Ok(tx
            .0
            .users
            .iter()
            .find(|u| u.record.id == id && u.record.deleted_at.is_none())
            .map(|u| LockedUser {
                handle: u.handle.clone(),
                password_hash: u.record.password_hash.clone(),
                email_verified: u.record.email_verified_at.is_some(),
            }))
    }
    async fn lock_active_share(&self, tx: &mut TxFake, id: UserId) -> Result<bool, UsersError> {
        Ok(tx
            .0
            .users
            .iter()
            .any(|u| u.record.id == id && u.record.deleted_at.is_none()))
    }
    async fn claim_and_verify(
        &self,
        tx: &mut TxFake,
        id: UserId,
        handle: &Handle,
        password_hash: String,
        at: OffsetDateTime,
    ) -> Result<ClaimHandleOutcome, UsersError> {
        self.note("claim");
        let taken = tx.0.users.iter().any(|u| {
            u.record.id != id
                && &u.handle == handle
                && u.record.email_verified_at.is_some()
                && u.record.deleted_at.is_none()
        });
        if taken {
            return Ok(ClaimHandleOutcome::HandleTaken);
        }
        let Some(u) = tx.0.users.iter_mut().find(|u| {
            u.record.id == id
                && u.record.deleted_at.is_none()
                && u.record.email_verified_at.is_none()
        }) else {
            return Err(UsersError::Storage(StorageError));
        };
        u.handle = handle.clone();
        u.record.password_hash = password_hash;
        u.record.email_verified_at = Some(at);
        Ok(ClaimHandleOutcome::Claimed)
    }
    async fn update_password_hash(
        &self,
        tx: &mut TxFake,
        id: UserId,
        hash: String,
    ) -> Result<bool, UsersError> {
        self.note("update_password");
        if let Some(u) =
            tx.0.users
                .iter_mut()
                .find(|u| u.record.id == id && u.record.deleted_at.is_none())
        {
            u.record.password_hash = hash;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}
impl DeviceRepository<TxFake> for Fake {
    async fn register_push_address(
        &self,
        _: crate::modules::auth::AuthenticatedCaller,
        _: Option<(&str, &str, &str)>,
        _: time::OffsetDateTime,
    ) -> Result<(), DevicesError> {
        Err(DevicesError::Storage(crate::modules::uow::StorageError))
    }

    async fn count_active(&self, tx: &mut TxFake, user: UserId) -> Result<usize, DevicesError> {
        Ok(tx.0.devices.iter().filter(|(u, _)| *u == user).count())
    }
    async fn insert(&self, tx: &mut TxFake, d: NewDevice) -> Result<(), DevicesError> {
        tx.0.devices.push((
            d.user_id,
            DeviceRow {
                id: d.id,
                platform: d.platform,
                name: d.name.map(|n| n.as_str().to_owned()),
                created_at: d.created_at,
                last_seen_at: None,
            },
        ));
        Ok(())
    }
    async fn list_active(&self, user: UserId) -> Result<Vec<DeviceRow>, DevicesError> {
        if self.0.lock().unwrap().fail_reads {
            return Err(DevicesError::Storage(StorageError));
        }
        Ok(self
            .0
            .lock()
            .unwrap()
            .devices
            .iter()
            .filter(|(u, _)| *u == user)
            .map(|(_, d)| d.clone())
            .collect())
    }
    async fn lock_active_ids(
        &self,
        tx: &mut TxFake,
        user: UserId,
    ) -> Result<Vec<DeviceId>, DevicesError> {
        self.note("revoke_devices");
        Ok(tx
            .0
            .devices
            .iter()
            .filter(|(u, _)| *u == user)
            .map(|(_, d)| d.id)
            .collect())
    }

    async fn revoke_owned(
        &self,
        tx: &mut TxFake,
        user: UserId,
        id: DeviceId,
        _: OffsetDateTime,
    ) -> Result<bool, DevicesError> {
        let before = tx.0.devices.len();
        tx.0.devices
            .retain(|(owner, device)| *owner != user || device.id != id);
        Ok(tx.0.devices.len() != before)
    }
    async fn touch_last_seen(
        &self,
        tx: &mut TxFake,
        id: DeviceId,
        at: OffsetDateTime,
    ) -> Result<(), DevicesError> {
        if let Some((_, d)) = tx.0.devices.iter_mut().find(|(_, d)| d.id == id) {
            d.last_seen_at = Some(at);
        }
        Ok(())
    }
}
impl DeviceSessionRevoker<TxFake> for Fake {
    async fn revoke_by_device(
        &self,
        tx: &mut TxFake,
        id: DeviceId,
        _: OffsetDateTime,
    ) -> Result<(), DevicesError> {
        for session in &mut tx.0.sessions {
            if session.session.device_id == id {
                session.revoked = true;
            }
        }
        Ok(())
    }
}
impl EmailCodeRepository<TxFake> for Fake {
    async fn issue(&self, tx: &mut TxFake, code: NewEmailCode) -> Result<(), AuthError> {
        for row in &mut tx.0.codes {
            if row.code.user_id == code.user_id && row.code.purpose == code.purpose {
                row.used = true;
            }
        }
        tx.0.codes.push(Code {
            code,
            attempts: 0,
            used: false,
        });
        Ok(())
    }
    async fn resend_window(
        &self,
        tx: &mut TxFake,
        user: UserId,
        purpose: EmailCodePurpose,
        now: OffsetDateTime,
    ) -> Result<ResendWindow, AuthError> {
        let mut newest = None;
        let mut recent = 0;
        for row in &tx.0.codes {
            if row.code.user_id != user || row.code.purpose != purpose {
                continue;
            }
            newest = Some(newest.map_or(row.code.created_at, |at: OffsetDateTime| {
                at.max(row.code.created_at)
            }));
            if row.code.created_at > now - time::Duration::hours(1) {
                recent += 1;
            }
        }
        Ok(ResendWindow {
            since_last: newest.map(|at| (now - at).max(time::Duration::ZERO)),
            last_hour: recent,
        })
    }
    async fn snapshot_newest(
        &self,
        email: &str,
        purpose: EmailCodePurpose,
        now: OffsetDateTime,
    ) -> Result<Option<(UserId, EmailCodeRow)>, AuthError> {
        self.note("snapshot_code");
        let state = self.0.lock().unwrap();
        let Some(user) = state.users.iter().find(|user| {
            user.record.email.normalized() == email
                && user.record.deleted_at.is_none()
                && (purpose != EmailCodePurpose::VerifyEmail
                    || user.record.email_verified_at.is_none())
        }) else {
            return Ok(None);
        };
        let newest = state
            .codes
            .iter()
            .filter(|row| {
                row.code.user_id == user.record.id
                    && row.code.purpose == purpose
                    && !row.used
                    && row.code.expires_at > now
            })
            .max_by_key(|row| row.code.created_at);
        Ok(newest.map(|row| {
            (
                user.record.id,
                EmailCodeRow {
                    id: row.code.id,
                    code_hash: row.code.code_hash.clone(),
                    attempts: row.attempts,
                    expires_at: row.code.expires_at,
                },
            )
        }))
    }
    async fn lock_newest(
        &self,
        tx: &mut TxFake,
        user: UserId,
        purpose: EmailCodePurpose,
        now: OffsetDateTime,
    ) -> Result<Option<EmailCodeRow>, AuthError> {
        self.note("lock_code");
        let newest =
            tx.0.codes
                .iter()
                .filter(|row| {
                    row.code.user_id == user
                        && row.code.purpose == purpose
                        && !row.used
                        && row.code.expires_at > now
                })
                .max_by_key(|row| row.code.created_at);
        Ok(newest.map(|row| EmailCodeRow {
            id: row.code.id,
            code_hash: row.code.code_hash.clone(),
            attempts: row.attempts,
            expires_at: row.code.expires_at,
        }))
    }
    async fn record_failure(
        &self,
        tx: &mut TxFake,
        id: Uuid,
        _: OffsetDateTime,
    ) -> Result<(), AuthError> {
        self.note("record_failure");
        if let Some(row) = tx.0.codes.iter_mut().find(|row| row.code.id == id) {
            row.attempts += 1;
            if row.attempts >= 5 {
                row.used = true;
            }
        }
        Ok(())
    }
    async fn consume(&self, tx: &mut TxFake, id: Uuid, _: OffsetDateTime) -> Result<(), AuthError> {
        self.note("consume");
        if let Some(row) = tx.0.codes.iter_mut().find(|row| row.code.id == id) {
            row.used = true;
        }
        Ok(())
    }
    async fn invalidate_all_unused_for_user(
        &self,
        tx: &mut TxFake,
        user_id: UserId,
        _: OffsetDateTime,
    ) -> Result<(), AuthError> {
        self.note("invalidate");
        for row in &mut tx.0.codes {
            if row.code.user_id == user_id && !row.used {
                row.used = true;
            }
        }
        Ok(())
    }
}
impl SessionRepository<TxFake> for Fake {
    async fn insert(&self, tx: &mut TxFake, session: NewSession) -> Result<(), AuthError> {
        let user =
            tx.0.devices
                .iter()
                .find(|(_, d)| d.id == session.device_id)
                .unwrap()
                .0;
        tx.0.sessions.push(Session {
            session,
            user,
            rotated: false,
            revoked: false,
        });
        Ok(())
    }
    async fn rotate(
        &self,
        tx: &mut TxFake,
        hash: &[u8; 32],
        next: RotatedSession,
        now: OffsetDateTime,
    ) -> Result<RotateOutcome, AuthError> {
        let Some(old) =
            tx.0.sessions
                .iter()
                .find(|s| &s.session.refresh_token_hash == hash)
                .cloned()
        else {
            return Ok(RotateOutcome::Invalid);
        };
        if old.rotated {
            for s in &mut tx.0.sessions {
                if s.session.family_id == old.session.family_id {
                    s.revoked = true;
                }
            }
            return Ok(RotateOutcome::TokenReused {
                family: SessionFamily(old.session.family_id),
            });
        }
        if old.revoked || old.session.expires_at <= now {
            return Ok(RotateOutcome::Invalid);
        }
        tx.0.sessions
            .iter_mut()
            .find(|s| s.session.id == old.session.id)
            .unwrap()
            .rotated = true;
        let device_id = old.session.device_id;
        tx.0.sessions.push(Session {
            user: old.user,
            rotated: false,
            revoked: false,
            session: NewSession {
                id: next.id,
                device_id,
                family_id: old.session.family_id,
                refresh_token_hash: next.refresh_token_hash,
                expires_at: next.expires_at,
                created_at: next.created_at,
            },
        });
        Ok(RotateOutcome::Rotated {
            user_id: old.user,
            device_id,
            session_id: next.id,
        })
    }
    async fn revoke_session(&self, id: SessionId, _: OffsetDateTime) -> Result<(), AuthError> {
        if self.0.lock().unwrap().fail_reads {
            return Err(AuthError::Storage(StorageError));
        }
        if let Some(s) = self
            .0
            .lock()
            .unwrap()
            .sessions
            .iter_mut()
            .find(|s| s.session.id == id)
        {
            s.revoked = true;
        }
        Ok(())
    }
    async fn revoke_all_for_user(
        &self,
        tx: &mut TxFake,
        id: UserId,
        _: OffsetDateTime,
    ) -> Result<(), AuthError> {
        self.note("revoke_sessions");
        for s in &mut tx.0.sessions {
            if s.user == id {
                s.revoked = true;
            }
        }
        Ok(())
    }
    async fn is_active(&self, id: SessionId, now: OffsetDateTime) -> Result<bool, AuthError> {
        let state = self.0.lock().unwrap();
        Ok(state.sessions.iter().any(|s| {
            s.session.id == id
                && !s.revoked
                && s.session.expires_at > now
                && !state
                    .sessions
                    .iter()
                    .any(|other| other.session.family_id == s.session.family_id && other.revoked)
        }))
    }

    async fn is_active_until(
        &self,
        id: SessionId,
        now: OffsetDateTime,
        access_expires_at: OffsetDateTime,
    ) -> Result<bool, AuthError> {
        let started = std::time::Instant::now();
        let active = <Self as SessionRepository<TxFake>>::is_active(self, id, now).await?;
        let now = now + time::Duration::try_from(started.elapsed()).unwrap_or(time::Duration::MAX);
        Ok(active && now - access_expires_at <= crate::modules::auth::ACCESS_TOKEN_LEEWAY)
    }
    async fn family_of(&self, id: SessionId) -> Result<Option<SessionFamily>, AuthError> {
        let state = self.0.lock().unwrap();
        Ok(state
            .sessions
            .iter()
            .find(|s| s.session.id == id)
            .map(|s| SessionFamily(s.session.family_id)))
    }
}
impl SessionKicker for Fake {
    fn kick_session(&self, id: SessionId) {
        self.0.lock().unwrap().kicked_sessions.push(id);
    }
    fn kick_family(&self, family: SessionFamily) {
        self.0.lock().unwrap().kicked_families.push(family);
    }
    fn kick_device(&self, id: DeviceId) {
        self.0.lock().unwrap().kicked_devices.push(id);
    }
    fn kick_user(&self, id: UserId) {
        self.note("kick_user");
        self.0.lock().unwrap().kicked_users.push(id);
    }
}
#[derive(Clone)]
pub struct FakeClock(Arc<AtomicU64>);
impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        Timestamp(
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(self.0.load(Ordering::SeqCst)),
        )
    }
}
#[derive(Clone)]
pub struct FakeIds(Arc<AtomicU64>);
impl IdGenerator for FakeIds {
    fn new_id(&self) -> Uuid {
        Uuid::from_u128(u128::from(self.0.fetch_add(1, Ordering::SeqCst)))
    }
}
pub struct Ports {
    fake: Fake,
    users: UserService<Fake, TxFake>,
    devices: DeviceService<Fake, Fake, Fake, FakeClock, FakeIds>,
    email: TestEmail,
    clock: FakeClock,
    ids: FakeIds,
}
impl AuthPorts for Ports {
    type Uow = Fake;
    type Users = Fake;
    type Devices = Fake;
    type Revoker = Fake;
    type Sessions = Fake;
    type EmailCodes = Fake;
    type Email = TestEmail;
    type Clock = FakeClock;
    type Ids = FakeIds;
    type Kicker = Fake;
    fn uow(&self) -> &Fake {
        &self.fake
    }
    fn users(&self) -> &UserService<Fake, TxFake> {
        &self.users
    }
    fn devices(&self) -> &Devices<Self> {
        &self.devices
    }
    fn sessions(&self) -> &Fake {
        &self.fake
    }
    fn email_codes(&self) -> &Fake {
        &self.fake
    }
    fn email(&self) -> &TestEmail {
        &self.email
    }
    fn clock(&self) -> &FakeClock {
        &self.clock
    }
    fn ids(&self) -> &FakeIds {
        &self.ids
    }
    fn kicker(&self) -> &Fake {
        &self.fake
    }
}
pub fn harness() -> (AuthService<Ports>, TestEmail, Fake) {
    use pasetors::{
        keys::{AsymmetricKeyPair, Generate},
        version4::V4,
    };
    let fake = Fake::default();
    let clock = FakeClock(Arc::new(AtomicU64::new(1_800_000_000)));
    let ids = FakeIds(Arc::new(AtomicU64::new(1)));
    let ports = Ports {
        users: UserService::new(fake.clone()),
        devices: DeviceService::new(
            fake.clone(),
            fake.clone(),
            fake.clone(),
            clock.clone(),
            ids.clone(),
        ),
        fake: fake.clone(),
        email: TestEmail::default(),
        clock,
        ids,
    };
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let email = ports.email.clone();
    #[cfg_attr(not(test), allow(unused_mut))]
    let mut hasher = PasswordHasherPool::new(2);
    #[cfg(test)]
    {
        hasher.trace = Some(fake.0.lock().unwrap().trace.clone());
    }
    let service = AuthService::new(
        ports,
        hasher,
        TokenKeyring::new("key".into(), vec![("key".into(), pair.secret)]).unwrap(),
        "https://relay.example".into(),
    );
    (service, email, fake)
}

impl Fake {
    fn note(&self, call: &'static str) {
        let trace = self.0.lock().unwrap().trace.clone();
        trace.lock().unwrap().push(call);
    }
    /// Takes every port call and Argon2 job recorded since the last take.
    pub fn take_trace(&self) -> Vec<&'static str> {
        let trace = self.0.lock().unwrap().trace.clone();
        std::mem::take(&mut *trace.lock().unwrap())
    }
    pub fn delete_user(&self, email: &str) {
        for user in &mut self.0.lock().unwrap().users {
            if user.record.email.normalized() == email {
                user.record.deleted_at = Some(OffsetDateTime::UNIX_EPOCH);
            }
        }
    }
    /// Expires, or marks used, every code of the user with this email.
    pub fn retire_codes(&self, email: &str, expire: bool) {
        let mut state = self.0.lock().unwrap();
        let ids: Vec<UserId> = state
            .users
            .iter()
            .filter(|u| u.record.email.normalized() == email)
            .map(|u| u.record.id)
            .collect();
        for row in &mut state.codes {
            if ids.contains(&row.code.user_id) {
                if expire {
                    row.code.expires_at = OffsetDateTime::UNIX_EPOCH;
                } else {
                    row.used = true;
                }
            }
        }
    }
    /// Wrong attempts counted across every code.
    pub fn attempts(&self) -> i32 {
        self.0
            .lock()
            .unwrap()
            .codes
            .iter()
            .map(|c| c.attempts)
            .sum()
    }
    /// Holds the next user lookup (login's first step) until `resume` is notified;
    /// `reached` is notified when it starts waiting.
    pub fn pause_next_find(&self) -> (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>) {
        let reached = Arc::new(tokio::sync::Notify::new());
        let resume = Arc::new(tokio::sync::Notify::new());
        self.0.lock().unwrap().pause_find = Some((reached.clone(), resume.clone()));
        (reached, resume)
    }
    pub fn fail_reads(&self, value: bool) {
        self.0.lock().unwrap().fail_reads = value;
    }
    pub fn kicked_devices(&self) -> Vec<DeviceId> {
        self.0.lock().unwrap().kicked_devices.clone()
    }
    pub fn kicked_families(&self) -> Vec<SessionFamily> {
        self.0.lock().unwrap().kicked_families.clone()
    }
    pub fn kicked_users(&self) -> Vec<UserId> {
        self.0.lock().unwrap().kicked_users.clone()
    }
}

#[derive(Clone, Default)]
pub struct TestEmail(Arc<RecordingEmailSender>);
impl TestEmail {
    pub async fn messages(&self) -> Vec<super::email::OutgoingEmail> {
        self.0.messages().await
    }
}
impl super::email::EmailSender for TestEmail {
    async fn send(&self, msg: super::email::OutgoingEmail) -> Result<(), super::email::EmailError> {
        super::email::EmailSender::send(&*self.0, msg).await
    }
}

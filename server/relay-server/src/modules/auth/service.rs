use relay_domain::{Clock, DeviceId, IdGenerator, SessionId, UserId};
use time::{Duration, OffsetDateTime};

use super::{
    ACCESS_TOKEN_LIFETIME, AccessClaims, AuthServiceError as Error, AuthenticatedCaller,
    LoginResult, OpaqueToken, PasswordHasherPool, RefreshResult, SessionKicker, TokenKeyring,
    email::{EmailSender, password_reset_email, verification_email},
    hash_token,
    ports::{
        EmailTokenPurpose, EmailTokenRepository, NewEmailToken, NewSession, RotateOutcome,
        RotatedSession, SessionRepository,
    },
};
use crate::modules::{
    devices::{
        DeviceName, DeviceRepository, DeviceService, DeviceSessionRevoker, DevicesError, Platform,
    },
    uow::UnitOfWork,
    users::{
        CreateUserOutcome, Email, Handle, NewUser, Password, UserLookup, UserRepository,
        UserService,
    },
};

type Tx<P> = <<P as AuthPorts>::Uow as UnitOfWork>::Tx;
type Devices<P> = DeviceService<
    <P as AuthPorts>::Uow,
    <P as AuthPorts>::Devices,
    <P as AuthPorts>::Revoker,
    <P as AuthPorts>::Clock,
    <P as AuthPorts>::Ids,
>;

pub trait AuthPorts: Send + Sync + 'static {
    type Uow: UnitOfWork;
    type Users: UserRepository<Tx<Self>>;
    type Devices: DeviceRepository<Tx<Self>>;
    type Revoker: DeviceSessionRevoker<Tx<Self>>;
    type Sessions: SessionRepository<Tx<Self>>;
    type EmailTokens: EmailTokenRepository<Tx<Self>>;
    type Email: EmailSender;
    type Clock: Clock + Send + Sync;
    type Ids: IdGenerator + Send + Sync;
    type Kicker: SessionKicker;
    fn uow(&self) -> &Self::Uow;
    fn users(&self) -> &UserService<Self::Users, Tx<Self>>;
    fn devices(&self) -> &Devices<Self>;
    fn sessions(&self) -> &Self::Sessions;
    fn email_tokens(&self) -> &Self::EmailTokens;
    fn email(&self) -> &Self::Email;
    fn clock(&self) -> &Self::Clock;
    fn ids(&self) -> &Self::Ids;
    fn kicker(&self) -> &Self::Kicker;
}

pub struct AuthService<P: AuthPorts> {
    ports: P,
    hasher: PasswordHasherPool,
    keys: TokenKeyring,
    public_base_url: String,
}

impl<P: AuthPorts> AuthService<P> {
    pub async fn list_devices(
        &self,
        caller: AuthenticatedCaller,
    ) -> Result<Vec<crate::modules::devices::DeviceView>, DevicesError> {
        self.ports
            .devices()
            .list_devices(caller.user_id, caller.device_id)
            .await
    }

    pub async fn revoke_device(
        &self,
        caller: AuthenticatedCaller,
        device_id: DeviceId,
    ) -> Result<(), DevicesError> {
        self.ports
            .devices()
            .revoke_device(caller.user_id, device_id)
            .await?;
        self.ports.kicker().kick_device(device_id);
        Ok(())
    }

    pub async fn lookup_user(&self, handle: &Handle) -> Result<Option<(UserId, Handle)>, Error> {
        self.ports
            .users()
            .find_public_by_handle(handle)
            .await
            .map_err(|_| Error::Internal)
    }

    pub fn new(
        ports: P,
        hasher: PasswordHasherPool,
        keys: TokenKeyring,
        public_base_url: String,
    ) -> Self {
        Self {
            ports,
            hasher,
            keys,
            public_base_url,
        }
    }

    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::from(self.ports.clock().now().0)
    }

    fn access(
        &self,
        user_id: UserId,
        device_id: DeviceId,
        session_id: SessionId,
        now: OffsetDateTime,
    ) -> Result<(String, OffsetDateTime), Error> {
        let expires_at = now + ACCESS_TOKEN_LIFETIME;
        let claims = AccessClaims {
            user_id,
            device_id,
            session_id,
            issued_at: now,
            expires_at,
        };
        Ok((
            self.keys.issue(&claims).map_err(|_| Error::Internal)?,
            expires_at,
        ))
    }

    pub async fn register(
        &self,
        handle: Handle,
        email: Email,
        password: Password,
    ) -> Result<(), Error> {
        let hash = self
            .hasher
            .hash(password)
            .await
            .map_err(|_| Error::Internal)?;
        let now = self.now();
        let id = UserId(self.ports.ids().new_id());
        let mut tx = self
            .ports
            .uow()
            .begin()
            .await
            .map_err(|_| Error::Internal)?;
        match self
            .ports
            .users()
            .create_user(
                &mut tx,
                NewUser {
                    id,
                    handle,
                    email: email.clone(),
                    password_hash: hash,
                },
            )
            .await
            .map_err(|_| Error::Internal)?
        {
            CreateUserOutcome::HandleTaken => return Err(Error::HandleTaken),
            CreateUserOutcome::EmailTaken => return Ok(()),
            CreateUserOutcome::Created => {}
        }
        let (token, token_hash) = OpaqueToken::generate().map_err(|_| Error::Internal)?;
        self.ports
            .email_tokens()
            .issue(
                &mut tx,
                NewEmailToken {
                    id: self.ports.ids().new_id(),
                    user_id: id,
                    purpose: EmailTokenPurpose::VerifyEmail,
                    token_hash,
                    expires_at: now + Duration::hours(24),
                    created_at: now,
                },
            )
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .uow()
            .commit(tx)
            .await
            .map_err(|_| Error::Internal)?;
        if self
            .ports
            .email()
            .send(verification_email(
                email.as_str(),
                &self.public_base_url,
                &token,
            ))
            .await
            .is_err()
        {
            tracing::warn!(user_id = %id, "email delivery failed");
        }
        Ok(())
    }

    pub async fn verify_email(&self, raw_token: &str) -> Result<(), Error> {
        let now = self.now();
        let mut tx = self
            .ports
            .uow()
            .begin()
            .await
            .map_err(|_| Error::Internal)?;
        let user_id = self
            .ports
            .email_tokens()
            .consume(
                &mut tx,
                &hash_token(raw_token),
                EmailTokenPurpose::VerifyEmail,
                now,
            )
            .await
            .map_err(|_| Error::Internal)?
            .ok_or(Error::InvalidEmailToken)?;
        if !self
            .ports
            .users()
            .mark_email_verified(&mut tx, user_id, now)
            .await
            .map_err(|_| Error::Internal)?
        {
            return Err(Error::InvalidEmailToken);
        }
        self.ports
            .uow()
            .commit(tx)
            .await
            .map_err(|_| Error::Internal)
    }

    pub async fn login(
        &self,
        handle: Handle,
        password: Password,
        platform: Platform,
        name: Option<DeviceName>,
    ) -> Result<LoginResult, Error> {
        let user = self
            .ports
            .users()
            .find(UserLookup::Handle(&handle))
            .await
            .map_err(|_| Error::Internal)?
            .filter(|u| u.deleted_at.is_none());
        let valid = self
            .hasher
            .verify(&password, user.as_ref().map(|u| u.password_hash.as_str()))
            .await
            .map_err(|_| Error::Internal)?;
        let user = user.filter(|_| valid).ok_or(Error::InvalidCredentials)?;
        let now = self.now();
        let mut tx = self
            .ports
            .uow()
            .begin()
            .await
            .map_err(|_| Error::Internal)?;
        let locked = self
            .ports
            .users()
            .lock_active(&mut tx, user.id)
            .await
            .map_err(|_| Error::Internal)?
            .filter(|locked| locked.password_hash == user.password_hash)
            .ok_or(Error::InvalidCredentials)?;
        if !locked.email_verified {
            return Err(Error::EmailNotVerified);
        }
        let device_id = self
            .ports
            .devices()
            .register_device(&mut tx, user.id, platform, name, now)
            .await
            .map_err(|e| {
                if matches!(e, DevicesError::LimitReached) {
                    Error::DeviceLimit
                } else {
                    Error::Internal
                }
            })?;
        self.ports
            .devices()
            .touch_last_seen(&mut tx, device_id, now)
            .await
            .map_err(|_| Error::Internal)?;
        let session_id = SessionId(self.ports.ids().new_id());
        let (refresh_token, refresh_token_hash) =
            OpaqueToken::generate().map_err(|_| Error::Internal)?;
        self.ports
            .sessions()
            .insert(
                &mut tx,
                NewSession {
                    id: session_id,
                    device_id,
                    family_id: self.ports.ids().new_id(),
                    refresh_token_hash,
                    expires_at: now + Duration::days(30),
                    created_at: now,
                },
            )
            .await
            .map_err(|_| Error::Internal)?;
        let (access_token, access_expires_at) = self.access(user.id, device_id, session_id, now)?;
        self.ports
            .uow()
            .commit(tx)
            .await
            .map_err(|_| Error::Internal)?;
        Ok(LoginResult {
            access_token,
            refresh_token,
            user_id: user.id,
            device_id,
            session_id,
            access_expires_at,
        })
    }

    pub async fn refresh(&self, raw_refresh_token: &str) -> Result<RefreshResult, Error> {
        let now = self.now();
        let session_id = SessionId(self.ports.ids().new_id());
        let (refresh_token, refresh_token_hash) =
            OpaqueToken::generate().map_err(|_| Error::Internal)?;
        let mut tx = self
            .ports
            .uow()
            .begin()
            .await
            .map_err(|_| Error::Internal)?;
        let outcome = self
            .ports
            .sessions()
            .rotate(
                &mut tx,
                &hash_token(raw_refresh_token),
                RotatedSession {
                    id: session_id,
                    refresh_token_hash,
                    expires_at: now + Duration::days(30),
                    created_at: now,
                },
                now,
            )
            .await
            .map_err(|_| Error::Internal)?;
        match outcome {
            RotateOutcome::Invalid => Err(Error::Unauthorized),
            RotateOutcome::TokenReused => {
                self.ports
                    .uow()
                    .commit(tx)
                    .await
                    .map_err(|_| Error::Internal)?;
                Err(Error::TokenReused)
            }
            RotateOutcome::Rotated {
                user_id,
                device_id,
                session_id,
            } => {
                self.ports
                    .devices()
                    .touch_last_seen(&mut tx, device_id, now)
                    .await
                    .map_err(|_| Error::Internal)?;
                let (access_token, access_expires_at) =
                    self.access(user_id, device_id, session_id, now)?;
                self.ports
                    .uow()
                    .commit(tx)
                    .await
                    .map_err(|_| Error::Internal)?;
                Ok(RefreshResult {
                    access_token,
                    refresh_token,
                    access_expires_at,
                })
            }
        }
    }

    pub async fn logout(&self, caller: AuthenticatedCaller) -> Result<(), Error> {
        self.ports
            .sessions()
            .revoke_session(caller.session_id, self.now())
            .await
            .map_err(|_| Error::Internal)?;
        self.ports.kicker().kick_session(caller.session_id);
        Ok(())
    }

    pub async fn request_password_reset(&self, raw_email: &str) -> Result<(), Error> {
        let Ok(email) = Email::parse(raw_email) else {
            return Ok(());
        };
        let Some(user) = self
            .ports
            .users()
            .find(UserLookup::NormalizedEmail(&email.normalized()))
            .await
            .map_err(|_| Error::Internal)?
            .filter(|u| u.deleted_at.is_none())
        else {
            return Ok(());
        };
        let now = self.now();
        let (token, token_hash) = OpaqueToken::generate().map_err(|_| Error::Internal)?;
        let mut tx = self
            .ports
            .uow()
            .begin()
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .email_tokens()
            .issue(
                &mut tx,
                NewEmailToken {
                    id: self.ports.ids().new_id(),
                    user_id: user.id,
                    purpose: EmailTokenPurpose::ResetPassword,
                    token_hash,
                    expires_at: now + Duration::hours(1),
                    created_at: now,
                },
            )
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .uow()
            .commit(tx)
            .await
            .map_err(|_| Error::Internal)?;
        if self
            .ports
            .email()
            .send(password_reset_email(
                user.email.as_str(),
                &self.public_base_url,
                &token,
            ))
            .await
            .is_err()
        {
            tracing::warn!(user_id = %user.id, "email delivery failed");
        }
        Ok(())
    }

    pub async fn confirm_password_reset(
        &self,
        raw_token: &str,
        password: Password,
    ) -> Result<(), Error> {
        let hash = self
            .hasher
            .hash(password)
            .await
            .map_err(|_| Error::Internal)?;
        let now = self.now();
        let mut tx = self
            .ports
            .uow()
            .begin()
            .await
            .map_err(|_| Error::Internal)?;
        let user_id = self
            .ports
            .email_tokens()
            .consume(
                &mut tx,
                &hash_token(raw_token),
                EmailTokenPurpose::ResetPassword,
                now,
            )
            .await
            .map_err(|_| Error::Internal)?
            .ok_or(Error::InvalidEmailToken)?;
        self.ports
            .users()
            .lock_active(&mut tx, user_id)
            .await
            .map_err(|_| Error::Internal)?
            .ok_or(Error::InvalidEmailToken)?;
        if !self
            .ports
            .users()
            .update_password_hash(&mut tx, user_id, hash)
            .await
            .map_err(|_| Error::Internal)?
        {
            return Err(Error::InvalidEmailToken);
        }
        self.ports
            .sessions()
            .revoke_all_for_user(&mut tx, user_id, now)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .uow()
            .commit(tx)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports.kicker().kick_user(user_id);
        Ok(())
    }

    pub async fn authenticate_bearer(&self, token: &str) -> Result<AuthenticatedCaller, Error> {
        let claims = self.authenticate_access(token).await?;
        Ok(AuthenticatedCaller {
            user_id: claims.user_id,
            device_id: claims.device_id,
            session_id: claims.session_id,
        })
    }

    /// Verifies access credentials and the live session, retaining the token expiry for WebSockets.
    pub async fn authenticate_access(&self, token: &str) -> Result<AccessClaims, Error> {
        let now = self.now();
        let claims = self
            .keys
            .verify(token, now)
            .map_err(|_| Error::Unauthorized)?;
        if !self
            .ports
            .sessions()
            .is_active(claims.session_id, now)
            .await
            .map_err(|_| Error::Internal)?
        {
            return Err(Error::Unauthorized);
        }
        Ok(claims)
    }
}

#[cfg(test)]
mod tests {
    use super::Error;
    #[test]
    fn auth_errors_do_not_expose_secrets() {
        assert_eq!(Error::InvalidCredentials.to_string(), "invalid credentials");
        assert_eq!(Error::TokenReused.to_string(), "token reused");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod service_tests {
    use super::*;
    use crate::modules::{
        auth::{AuthError, email::RecordingEmailSender},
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
    struct Token {
        token: NewEmailToken,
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
        tokens: Vec<Token>,
        sessions: Vec<Session>,
        kicked_sessions: Vec<SessionId>,
        kicked_users: Vec<UserId>,
        pause_begin: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
    }
    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<State>>);
    struct TxFake(State);
    impl UnitOfWork for Fake {
        type Tx = TxFake;
        async fn begin(&self) -> Result<TxFake, StorageError> {
            let pause = self.0.lock().unwrap().pause_begin.take();
            if let Some((reached, resume)) = pause {
                reached.notify_one();
                resume.notified().await;
            }
            Ok(TxFake(self.0.lock().unwrap().clone()))
        }
        async fn commit(&self, tx: TxFake) -> Result<(), StorageError> {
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
            if tx.0.users.iter().any(|u| u.handle == user.handle) {
                return Ok(CreateUserOutcome::HandleTaken);
            }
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
            Ok(self
                .0
                .lock()
                .unwrap()
                .users
                .iter()
                .find(|u| match lookup {
                    UserLookup::Handle(h) => &u.handle == h,
                    UserLookup::NormalizedEmail(e) => u.record.email.normalized() == e,
                })
                .map(|u| u.record.clone()))
        }
        async fn find_public_by_handle(
            &self,
            _: &Handle,
        ) -> Result<Option<(UserId, Handle)>, UsersError> {
            Ok(None)
        }
        async fn lock_active(
            &self,
            tx: &mut TxFake,
            id: UserId,
        ) -> Result<Option<LockedUser>, UsersError> {
            Ok(tx
                .0
                .users
                .iter()
                .find(|u| u.record.id == id && u.record.deleted_at.is_none())
                .map(|u| LockedUser {
                    password_hash: u.record.password_hash.clone(),
                    email_verified: u.record.email_verified_at.is_some(),
                }))
        }
        async fn mark_email_verified(
            &self,
            tx: &mut TxFake,
            id: UserId,
            at: OffsetDateTime,
        ) -> Result<bool, UsersError> {
            if let Some(u) =
                tx.0.users
                    .iter_mut()
                    .find(|u| u.record.id == id && u.record.deleted_at.is_none())
            {
                u.record.email_verified_at = Some(at);
                Ok(true)
            } else {
                Ok(false)
            }
        }
        async fn update_password_hash(
            &self,
            tx: &mut TxFake,
            id: UserId,
            hash: String,
        ) -> Result<bool, UsersError> {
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
        async fn revoke_owned(
            &self,
            _: &mut TxFake,
            _: UserId,
            _: DeviceId,
            _: OffsetDateTime,
        ) -> Result<bool, DevicesError> {
            Ok(false)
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
            _: &mut TxFake,
            _: DeviceId,
            _: OffsetDateTime,
        ) -> Result<(), DevicesError> {
            Ok(())
        }
    }
    impl EmailTokenRepository<TxFake> for Fake {
        async fn issue(&self, tx: &mut TxFake, token: NewEmailToken) -> Result<(), AuthError> {
            for t in &mut tx.0.tokens {
                if t.token.user_id == token.user_id && t.token.purpose == token.purpose {
                    t.used = true;
                }
            }
            tx.0.tokens.push(Token { token, used: false });
            Ok(())
        }
        async fn consume(
            &self,
            tx: &mut TxFake,
            hash: &[u8; 32],
            purpose: EmailTokenPurpose,
            now: OffsetDateTime,
        ) -> Result<Option<UserId>, AuthError> {
            Ok(tx
                .0
                .tokens
                .iter_mut()
                .find(|t| {
                    &t.token.token_hash == hash
                        && t.token.purpose == purpose
                        && !t.used
                        && t.token.expires_at > now
                })
                .map(|t| {
                    t.used = true;
                    t.token.user_id
                }))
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
                return Ok(RotateOutcome::TokenReused);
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
                    && !state.sessions.iter().any(|other| {
                        other.session.family_id == s.session.family_id && other.revoked
                    })
            }))
        }
    }
    impl SessionKicker for Fake {
        fn kick_session(&self, id: SessionId) {
            self.0.lock().unwrap().kicked_sessions.push(id);
        }
        fn kick_device(&self, _: DeviceId) {}
        fn kick_user(&self, id: UserId) {
            self.0.lock().unwrap().kicked_users.push(id);
        }
    }
    #[derive(Clone)]
    struct FakeClock(Arc<AtomicU64>);
    impl Clock for FakeClock {
        fn now(&self) -> Timestamp {
            Timestamp(
                std::time::UNIX_EPOCH
                    + std::time::Duration::from_secs(self.0.load(Ordering::SeqCst)),
            )
        }
    }
    #[derive(Clone)]
    struct FakeIds(Arc<AtomicU64>);
    impl IdGenerator for FakeIds {
        fn new_id(&self) -> Uuid {
            Uuid::from_u128(u128::from(self.0.fetch_add(1, Ordering::SeqCst)))
        }
    }
    struct Ports {
        fake: Fake,
        users: UserService<Fake, TxFake>,
        devices: DeviceService<Fake, Fake, Fake, FakeClock, FakeIds>,
        email: RecordingEmailSender,
        clock: FakeClock,
        ids: FakeIds,
    }
    impl AuthPorts for Ports {
        type Uow = Fake;
        type Users = Fake;
        type Devices = Fake;
        type Revoker = Fake;
        type Sessions = Fake;
        type EmailTokens = Fake;
        type Email = RecordingEmailSender;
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
        fn email_tokens(&self) -> &Fake {
            &self.fake
        }
        fn email(&self) -> &RecordingEmailSender {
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
    fn harness() -> AuthService<Ports> {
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
            fake,
            email: RecordingEmailSender::default(),
            clock,
            ids,
        };
        let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
        AuthService::new(
            ports,
            PasswordHasherPool::new(2),
            TokenKeyring::new("key".into(), vec![("key".into(), pair.secret)]).unwrap(),
            "https://relay.example".into(),
        )
    }
    fn password(value: &str) -> Password {
        Password::parse(value).unwrap()
    }

    #[test]
    fn access_token_claims_and_expiry() {
        let s = harness();
        let now = s.now();
        let user = UserId(Uuid::from_u128(1));
        let device = DeviceId(Uuid::from_u128(2));
        let session = SessionId(Uuid::from_u128(3));
        let (token, expiry) = s.access(user, device, session, now).unwrap();
        assert_eq!(expiry - now, Duration::minutes(15));
        let claims = s.keys.verify(&token, now).unwrap();
        assert_eq!(
            (claims.user_id, claims.device_id, claims.session_id),
            (user, device, session)
        );
        assert_eq!((claims.issued_at, claims.expires_at), (now, expiry));
        assert!(harness().keys.verify(&token, now).is_err());
        assert!(
            s.keys
                .verify(&token, expiry + Duration::seconds(31))
                .is_err()
        );
        let mut tampered = token.into_bytes();
        tampered[12] = if tampered[12] == b'A' { b'B' } else { b'A' };
        assert!(
            s.keys
                .verify(&String::from_utf8(tampered).unwrap(), now)
                .is_err()
        );
    }
    fn handle(value: &str) -> Handle {
        Handle::parse(value).unwrap()
    }
    async fn last_token(service: &AuthService<Ports>) -> String {
        service
            .ports
            .email
            .messages()
            .await
            .last()
            .unwrap()
            .text_body
            .split("token=")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn registration_verification_login_refresh_logout_and_reset() {
        let s = harness();
        let pass = password("valid password");
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
        let verify = last_token(&s).await;
        assert_eq!(
            s.register(
                handle("alice"),
                Email::parse("b@example.com").unwrap(),
                pass.clone()
            )
            .await,
            Err(Error::HandleTaken)
        );
        s.register(
            handle("bob"),
            Email::parse("A@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
        assert_eq!(s.ports.email.messages().await.len(), 1);
        assert!(matches!(
            s.login(handle("missing"), pass.clone(), Platform::Ios, None)
                .await,
            Err(Error::InvalidCredentials)
        ));
        assert!(matches!(
            s.login(
                handle("alice"),
                password("wrong password"),
                Platform::Ios,
                None
            )
            .await,
            Err(Error::InvalidCredentials)
        ));
        assert!(matches!(
            s.login(handle("alice"), pass.clone(), Platform::Ios, None)
                .await,
            Err(Error::EmailNotVerified)
        ));
        s.verify_email(&verify).await.unwrap();
        assert_eq!(s.verify_email(&verify).await, Err(Error::InvalidEmailToken));
        let login = s
            .login(handle("alice"), pass.clone(), Platform::Ios, None)
            .await
            .unwrap();
        let caller = s.authenticate_bearer(&login.access_token).await.unwrap();
        assert_eq!(caller.user_id, login.user_id);
        let refresh = s.refresh(&login.refresh_token).await.unwrap();
        assert!(matches!(
            s.refresh(&login.refresh_token).await,
            Err(Error::TokenReused)
        ));
        assert!(matches!(
            s.refresh(&refresh.refresh_token).await,
            Err(Error::Unauthorized)
        ));
        let login = s
            .login(handle("alice"), pass.clone(), Platform::Ios, None)
            .await
            .unwrap();
        s.logout(s.authenticate_bearer(&login.access_token).await.unwrap())
            .await
            .unwrap();
        assert_eq!(
            s.authenticate_bearer(&login.access_token).await,
            Err(Error::Unauthorized)
        );
        assert!(
            s.ports
                .fake
                .0
                .lock()
                .unwrap()
                .kicked_sessions
                .contains(&login.session_id)
        );
        s.request_password_reset("bad").await.unwrap();
        s.request_password_reset("unknown@example.com")
            .await
            .unwrap();
        s.request_password_reset("a@example.com").await.unwrap();
        let reset = last_token(&s).await;
        assert_eq!(
            s.confirm_password_reset(&verify, pass.clone()).await,
            Err(Error::InvalidEmailToken)
        );
        s.confirm_password_reset(&reset, password("new valid password"))
            .await
            .unwrap();
        assert_eq!(
            s.confirm_password_reset(&reset, pass.clone()).await,
            Err(Error::InvalidEmailToken)
        );
        assert!(
            s.ports
                .fake
                .0
                .lock()
                .unwrap()
                .kicked_users
                .contains(&login.user_id)
        );
        assert!(matches!(
            s.login(handle("alice"), pass, Platform::Ios, None).await,
            Err(Error::InvalidCredentials)
        ));
        assert!(
            s.login(
                handle("alice"),
                password("new valid password"),
                Platform::Ios,
                None
            )
            .await
            .is_ok()
        );
    }
    #[tokio::test]
    async fn reset_between_password_verification_and_lock_rejects_login() {
        let s = Arc::new(harness());
        let pass = password("valid password");
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
        s.verify_email(&last_token(&s).await).await.unwrap();
        s.request_password_reset("a@example.com").await.unwrap();
        let reset = last_token(&s).await;
        let reached = Arc::new(tokio::sync::Notify::new());
        let resume = Arc::new(tokio::sync::Notify::new());
        s.ports.fake.0.lock().unwrap().pause_begin = Some((reached.clone(), resume.clone()));
        let login_service = s.clone();
        let login = tokio::spawn(async move {
            login_service
                .login(handle("alice"), pass, Platform::Ios, None)
                .await
        });
        reached.notified().await;
        s.confirm_password_reset(&reset, password("new valid password"))
            .await
            .unwrap();
        resume.notify_one();
        assert!(matches!(
            login.await.unwrap(),
            Err(Error::InvalidCredentials)
        ));
        assert!(s.ports.fake.0.lock().unwrap().sessions.is_empty());
    }
    #[tokio::test]
    async fn expiry_boundaries_and_device_limit() {
        let s = harness();
        let pass = password("valid password");
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
        let expired_verify = last_token(&s).await;
        s.ports.clock.0.fetch_add(24 * 60 * 60, Ordering::SeqCst);
        assert_eq!(
            s.verify_email(&expired_verify).await,
            Err(Error::InvalidEmailToken)
        );
        s.request_password_reset("a@example.com").await.unwrap();
        let expired_reset = last_token(&s).await;
        s.ports.clock.0.fetch_add(60 * 60, Ordering::SeqCst);
        assert_eq!(
            s.confirm_password_reset(&expired_reset, pass.clone()).await,
            Err(Error::InvalidEmailToken)
        );
        assert_eq!(
            s.verify_email("unknown").await,
            Err(Error::InvalidEmailToken)
        );
        assert_eq!(
            s.verify_email(&expired_reset).await,
            Err(Error::InvalidEmailToken)
        );
        s.ports.fake.0.lock().unwrap().users[0]
            .record
            .email_verified_at = Some(s.now());
        let mut first = None;
        for _ in 0..5 {
            let login = s
                .login(handle("alice"), pass.clone(), Platform::Ios, None)
                .await
                .unwrap();
            if first.is_none() {
                first = Some(login.refresh_token);
            }
        }
        assert!(matches!(
            s.login(handle("alice"), pass.clone(), Platform::Ios, None)
                .await,
            Err(Error::DeviceLimit)
        ));
        s.ports
            .clock
            .0
            .fetch_add(30 * 24 * 60 * 60, Ordering::SeqCst);
        assert!(matches!(
            s.refresh(first.as_ref().unwrap()).await,
            Err(Error::Unauthorized)
        ));
        assert!(matches!(
            s.refresh("unknown").await,
            Err(Error::Unauthorized)
        ));
    }
}

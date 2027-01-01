use std::sync::Arc;

use relay_domain::{Clock, DeviceId, IdGenerator, SessionId, UserId};
use time::{Duration, OffsetDateTime};

use super::{
    ACCESS_TOKEN_LIFETIME, AccessClaims, AuthServiceError as Error, AuthenticatedCaller, EmailCode,
    LoginResult, OpaqueToken, PasswordHasherPool, RefreshResult, SessionFamily, SessionKicker,
    TokenKeyring,
    email::{EmailSender, OutgoingEmail, password_reset_email, verification_email},
    hash_token,
    ports::{
        DeletionCodeRepository, DeletionSessionRepository, EmailCodePurpose, EmailCodeRepository,
        NewEmailCode, NewSession, RotateOutcome, RotatedSession, SessionRepository,
    },
};
use crate::modules::{
    devices::{
        DeviceDeletionRepository, DeviceName, DeviceRepository, DeviceService,
        DeviceSessionRevoker, DevicesError, Platform,
    },
    sync::DeletionCounterRepository,
    uow::{EligibilityBarrier, UnitOfWork},
    users::{
        ClaimHandleOutcome, CreateUserOutcome, Email, Handle, NewUser, Password,
        UserDeletionRepository, UserLookup, UserProfile, UserRepository, UserService,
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

/// At least 60 s between two codes for the same user and purpose (ADR-031).
const RESEND_INTERVAL: Duration = Duration::seconds(60);

/// At most five codes per rolling hour for the same user and purpose (ADR-031).
const RESEND_HOURLY_LIMIT: u32 = 5;

/// Bound deferred deliveries without queueing requests behind SMTP (BE-031, SEC-001).
const EMAIL_DELIVERY_LIMIT: usize = 32;
const EMAIL_SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

pub trait AuthPorts: Send + Sync + 'static {
    type Uow: UnitOfWork;
    type Users: UserRepository<Tx<Self>>;
    type Devices: DeviceRepository<Tx<Self>>;
    type Revoker: DeviceSessionRevoker<Tx<Self>>;
    type Sessions: SessionRepository<Tx<Self>>;
    type EmailCodes: EmailCodeRepository<Tx<Self>>;
    type Email: EmailSender;
    type Clock: Clock + Send + Sync;
    type Ids: IdGenerator + Send + Sync;
    type Kicker: SessionKicker;
    fn uow(&self) -> &Self::Uow;
    fn users(&self) -> &UserService<Self::Users, Tx<Self>>;
    fn devices(&self) -> &Devices<Self>;
    fn sessions(&self) -> &Self::Sessions;
    fn email_codes(&self) -> &Self::EmailCodes;
    fn email(&self) -> &Self::Email;
    fn clock(&self) -> &Self::Clock;
    fn ids(&self) -> &Self::Ids;
    fn kicker(&self) -> &Self::Kicker;
}

pub struct AuthService<P: AuthPorts> {
    ports: Arc<P>,
    email_tasks: tokio::sync::Mutex<tokio::task::JoinSet<()>>,
    email_slots: Arc<tokio::sync::Semaphore>,
    email_stop: tokio_util::sync::CancellationToken,
    hasher: PasswordHasherPool,
    keys: TokenKeyring,
    public_base_url: String,
}

/// Password proof to be rechecked under the user lock before deletion.
pub struct ConfirmedDeletion {
    user_id: UserId,
    session_id: SessionId,
    verified_hash: String,
}

impl<P: AuthPorts> AuthService<P> {
    /// Verifies the caller’s password before a deletion transaction is opened.
    pub async fn confirm_deletion(
        &self,
        caller: AuthenticatedCaller,
        password: Password,
    ) -> Result<ConfirmedDeletion, Error> {
        let profile = self
            .ports
            .users()
            .profile(caller.user_id)
            .await
            .map_err(|_| Error::Internal)?
            .ok_or(Error::Unauthorized)?;
        let user = self
            .ports
            .users()
            .find(UserLookup::NormalizedEmail(&profile.email.normalized()))
            .await
            .map_err(|_| Error::Internal)?
            .filter(|user| user.id == caller.user_id && user.deleted_at.is_none())
            .ok_or(Error::Unauthorized)?;
        if !self
            .hasher
            .verify(&password, Some(&user.password_hash))
            .await
            .map_err(|_| Error::Internal)?
        {
            return Err(Error::InvalidCredentials);
        }
        Ok(ConfirmedDeletion {
            user_id: caller.user_id,
            session_id: caller.session_id,
            verified_hash: user.password_hash,
        })
    }

    pub async fn list_devices(
        &self,
        caller: AuthenticatedCaller,
    ) -> Result<Vec<crate::modules::devices::DeviceView>, DevicesError> {
        self.ports
            .devices()
            .list_devices(caller.user_id, caller.device_id)
            .await
    }

    pub async fn register_push_address(
        &self,
        caller: AuthenticatedCaller,
        address: Option<(&str, &str, &str)>,
    ) -> Result<(), DevicesError> {
        self.ports
            .devices()
            .register_push_address(caller, address, self.now())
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
            ports: Arc::new(ports),
            email_tasks: tokio::sync::Mutex::new(tokio::task::JoinSet::new()),
            email_slots: Arc::new(tokio::sync::Semaphore::new(EMAIL_DELIVERY_LIMIT)),
            email_stop: tokio_util::sync::CancellationToken::new(),
            hasher,
            keys,
            public_base_url,
        }
    }

    /// The configured public base URL, kept for later deep links (ADR-031:
    /// code emails carry no links, so nothing here reads it yet).
    pub fn public_base_url(&self) -> &str {
        &self.public_base_url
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
        // ADR-050: check verified/nondeleted handle occupancy before any email-existence branch.
        if self
            .ports
            .users()
            .find_public_by_handle(&handle)
            .await
            .map_err(|_| Error::Internal)?
            .is_some()
        {
            return Err(Error::HandleTaken);
        }
        let hash = self
            .hasher
            .hash(password)
            .await
            .map_err(|_| Error::Internal)?;
        // Hash the verification code before the transaction opens, on every path:
        // a taken email then costs the same Argon2 work as a new account and
        // neither path holds a pooled connection while hashing (SEC-002, BE-030).
        let (code, code_hash) = self.hashed_code().await?;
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
            // The same 202 as a new account; the unused code is dropped, nothing is
            // written and no email is sent (ADR-031, ADR-050). Commit the outer
            // transaction after the savepoint rolled back and pass commit errors on.
            CreateUserOutcome::EmailTaken => {
                self.ports
                    .uow()
                    .commit(tx)
                    .await
                    .map_err(|_| Error::Internal)?;
                return Ok(());
            }
            CreateUserOutcome::Created => {}
        }
        let code = self
            .issue_hashed_code(
                &mut tx,
                id,
                EmailCodePurpose::VerifyEmail,
                now,
                code,
                code_hash,
            )
            .await?;
        self.ports
            .uow()
            .commit(tx)
            .await
            .map_err(|_| Error::Internal)?;
        // Hand delivery to the tracked sender, as resend and reset do, so a
        // dropped request future cannot lose the committed code's email (BE-031).
        if let Some(code) = code {
            self.send_background(verification_email(email.as_str(), code.as_str()), id)
                .await;
        }
        Ok(())
    }

    /// A fresh code and its Argon2id hash (ADR-031).
    async fn hashed_code(&self) -> Result<(EmailCode, String), Error> {
        let code = EmailCode::generate().map_err(|_| Error::Internal)?;
        let code_hash = self
            .hasher
            .hash_code(&code)
            .await
            .map_err(|_| Error::Internal)?;
        Ok((code, code_hash))
    }

    /// Issues a pre-hashed code under the user lock, honoring the resend limits.
    async fn issue_hashed_code(
        &self,
        tx: &mut Tx<P>,
        user_id: UserId,
        purpose: EmailCodePurpose,
        now: OffsetDateTime,
        code: EmailCode,
        code_hash: String,
    ) -> Result<Option<EmailCode>, Error> {
        if !self.code_window_allows(tx, user_id, purpose, now).await? {
            return Ok(None);
        }
        let Some(locked) = self
            .ports
            .users()
            .lock_active(tx, user_id)
            .await
            .map_err(|_| Error::Internal)?
        else {
            return Ok(None);
        };
        if purpose == EmailCodePurpose::VerifyEmail && locked.email_verified {
            return Ok(None);
        }
        if !self.code_window_allows(tx, user_id, purpose, now).await? {
            return Ok(None);
        }
        self.ports
            .email_codes()
            .issue(
                tx,
                NewEmailCode {
                    id: self.ports.ids().new_id(),
                    user_id,
                    purpose,
                    code_hash,
                    expires_at: now + purpose.lifetime(),
                    created_at: now,
                },
            )
            .await
            .map_err(|_| Error::Internal)?;
        Ok(Some(code))
    }

    async fn code_window_allows(
        &self,
        tx: &mut Tx<P>,
        user_id: UserId,
        purpose: EmailCodePurpose,
        now: OffsetDateTime,
    ) -> Result<bool, Error> {
        let window = self
            .ports
            .email_codes()
            .resend_window(tx, user_id, purpose, now)
            .await
            .map_err(|_| Error::Internal)?;
        let too_soon = window
            .since_last
            .is_some_and(|elapsed| elapsed < RESEND_INTERVAL);
        Ok(!too_soon && window.last_hour < RESEND_HOURLY_LIMIT)
    }

    /// Delivery runs after commit and outside the request; never log provider diagnostics.
    async fn send_background(&self, message: OutgoingEmail, user_id: UserId) {
        let Ok(permit) = self.email_slots.clone().try_acquire_owned() else {
            tracing::warn!(user_id = %user_id, "email delivery dropped");
            return;
        };
        let ports = self.ports.clone();
        let stop = self.email_stop.clone();
        let mut tasks = self.email_tasks.lock().await;
        if self.email_slots.is_closed() {
            return;
        }
        while let Some(result) = tasks.try_join_next() {
            if result.is_err() {
                tracing::warn!("email task failed");
            }
        }
        tasks.spawn(async move {
            let _permit = permit;
            tokio::select! {
                _ = stop.cancelled() => {},
                result = ports.email().send(message) => {
                    if result.is_err() {
                        tracing::warn!(user_id = %user_id, "email delivery failed");
                    }
                }
            }
        });
    }

    /// Observe outstanding email deliveries; also provides deterministic test synchronization.
    pub async fn flush_email(&self) {
        let mut tasks = self.email_tasks.lock().await;
        while let Some(result) = tasks.join_next().await {
            if result.is_err() {
                tracing::warn!("email task failed");
            }
        }
    }

    /// Stop admission, drain for five seconds, then cancel and await deliveries (BE-031).
    pub async fn shutdown_email(&self) {
        self.email_slots.close();
        if tokio::time::timeout(EMAIL_SHUTDOWN_GRACE, self.flush_email())
            .await
            .is_err()
        {
            self.email_stop.cancel();
            self.flush_email().await;
        }
    }

    pub async fn verify_email(
        &self,
        raw_email: &str,
        raw_code: &str,
        raw_new_password: &str,
        raw_handle: Option<&str>,
    ) -> Result<(), Error> {
        // 1. Validate request and password before account access; normalize email.
        let (email, code) = parse_code(raw_email, raw_code)?;
        let new_password = Password::parse(raw_new_password).map_err(|_| Error::InvalidRequest)?;
        let handle = raw_handle
            .map(Handle::parse)
            .transpose()
            .map_err(|_| Error::InvalidRequest)?;
        let snapshot = self
            .ports
            .email_codes()
            .snapshot_newest(
                &email.normalized(),
                EmailCodePurpose::VerifyEmail,
                self.now(),
            )
            .await
            .map_err(|_| Error::Internal)?;
        let Some((user_id, snapshot)) = snapshot else {
            return self.invalid_code(&code).await;
        };
        let valid = self
            .hasher
            .verify_code(&code, Some(&snapshot.code_hash))
            .await
            .map_err(|_| Error::Internal)?;
        let new_hash = if valid && snapshot.expires_at > self.now() {
            Some(
                self.hasher
                    .hash(new_password)
                    .await
                    .map_err(|_| Error::Internal)?,
            )
        } else {
            None
        };

        let mut tx = self
            .ports
            .uow()
            .begin()
            .await
            .map_err(|_| Error::Internal)?;
        let Some(locked) = self
            .ports
            .users()
            .lock_active(&mut tx, user_id)
            .await
            .map_err(|_| Error::Internal)?
        else {
            return Err(Error::InvalidCode);
        };
        if locked.email_verified {
            return Err(Error::InvalidCode);
        }
        let selected_handle = handle.unwrap_or(locked.handle);
        let Some(row) = self
            .ports
            .email_codes()
            .lock_newest(&mut tx, user_id, EmailCodePurpose::VerifyEmail, self.now())
            .await
            .map_err(|_| Error::Internal)?
        else {
            return Err(Error::InvalidCode);
        };
        let now = self.now();
        if row.id != snapshot.id
            || row.code_hash != snapshot.code_hash
            || row.attempts >= 5
            || row.expires_at <= now
        {
            return Err(Error::InvalidCode);
        }
        if !valid {
            self.ports
                .email_codes()
                .record_failure(&mut tx, row.id, now)
                .await
                .map_err(|_| Error::Internal)?;
            self.ports
                .uow()
                .commit(tx)
                .await
                .map_err(|_| Error::Internal)?;
            return Err(Error::InvalidCode);
        }
        let Some(new_hash) = new_hash else {
            return Err(Error::InvalidCode);
        };
        let after_hash_now = self.now();
        if row.expires_at <= after_hash_now {
            return Err(Error::InvalidCode);
        }

        // 5. Claim handle + set password hash + verify inside a savepoint under the partial index.
        match self
            .ports
            .users()
            .claim_and_verify(&mut tx, user_id, &selected_handle, new_hash, after_hash_now)
            .await
            .map_err(|_| Error::Internal)?
        {
            ClaimHandleOutcome::HandleTaken => {
                self.ports
                    .uow()
                    .commit(tx)
                    .await
                    .map_err(|_| Error::Internal)?;
                if row.expires_at <= self.now() {
                    return Err(Error::InvalidCode);
                }
                return Err(Error::HandleTaken);
            }
            ClaimHandleOutcome::Claimed => {}
        }

        // 6. Consume proof, invalidate all other unused codes, revoke devices then sessions, recheck expiry, commit, kick.
        let promote_now = self.now();
        self.ports
            .email_codes()
            .consume(&mut tx, row.id, promote_now)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .email_codes()
            .invalidate_all_unused_for_user(&mut tx, user_id, promote_now)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .devices()
            .revoke_all_devices(&mut tx, user_id, promote_now)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .sessions()
            .revoke_all_for_user(&mut tx, user_id, promote_now)
            .await
            .map_err(|_| Error::Internal)?;
        if row.expires_at <= self.now() {
            return Err(Error::InvalidCode);
        }
        self.ports
            .uow()
            .commit(tx)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports.kicker().kick_user(user_id);
        Ok(())
    }

    pub async fn resend_verification(&self, raw_email: &str) -> Result<(), Error> {
        let (code, code_hash) = self.hashed_code().await?;
        let Ok(email) = Email::parse(raw_email) else {
            return Ok(());
        };
        let Some(user) = self
            .ports
            .users()
            .find(UserLookup::NormalizedEmail(&email.normalized()))
            .await
            .map_err(|_| Error::Internal)?
            .filter(|u| u.deleted_at.is_none() && u.email_verified_at.is_none())
        else {
            return Ok(());
        };
        let now = self.now();
        let mut tx = self
            .ports
            .uow()
            .begin()
            .await
            .map_err(|_| Error::Internal)?;
        let Some(code) = self
            .issue_hashed_code(
                &mut tx,
                user.id,
                EmailCodePurpose::VerifyEmail,
                now,
                code,
                code_hash,
            )
            .await?
        else {
            return Ok(());
        };
        self.ports
            .uow()
            .commit(tx)
            .await
            .map_err(|_| Error::Internal)?;
        self.send_background(
            verification_email(user.email.as_str(), code.as_str()),
            user.id,
        )
        .await;
        Ok(())
    }

    /// A wrong, expired, burned, used or unknown code, a verified account and
    /// an unknown email all fail with the one `invalid_code` error (ADR-031).
    async fn invalid_code(&self, code: &EmailCode) -> Result<(), Error> {
        self.hasher
            .verify_code(code, None)
            .await
            .map_err(|_| Error::Internal)?;
        Err(Error::InvalidCode)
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
            .find(UserLookup::VerifiedHandle(&handle))
            .await
            .map_err(|_| Error::Internal)?
            .filter(|u| u.deleted_at.is_none() && u.email_verified_at.is_some());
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
            .filter(|locked| locked.email_verified && locked.password_hash == user.password_hash)
            .ok_or(Error::InvalidCredentials)?;
        let _ = locked;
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
        let session_id = SessionId(self.ports.ids().new_id());
        let (refresh_token, refresh_token_hash) =
            OpaqueToken::generate().map_err(|_| Error::Internal)?;
        let mut tx = self
            .ports
            .uow()
            .begin()
            .await
            .map_err(|_| Error::Internal)?;
        let now = self.now();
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
            RotateOutcome::TokenReused { family } => {
                self.ports
                    .uow()
                    .commit(tx)
                    .await
                    .map_err(|_| Error::Internal)?;
                // The family is revoked, so its live sockets close now (SEC-011, PRO-033).
                self.ports.kicker().kick_family(family);
                Err(Error::TokenReused)
            }
            RotateOutcome::Rotated {
                user_id,
                device_id,
                session_id,
            } => {
                let now = self.now();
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
        // One revoked session makes the whole family inactive, so a socket that
        // moved to a newer session of it by in-band refresh closes too (PRO-033).
        match self.ports.sessions().family_of(caller.session_id).await {
            Ok(Some(family)) => {
                self.ports.kicker().kick_family(family);
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(_) => {
                // Track the unclosed rotated-family gap explicitly and report an
                // error instead of returning 204 when successor closure is unverified.
                tracing::warn!(
                    target: "relay::auth",
                    session_id = %caller.session_id,
                    "logout revoked session and kicked current socket, but family lookup failed"
                );
                Err(Error::Internal)
            }
        }
    }

    pub async fn request_password_reset(&self, raw_email: &str) -> Result<(), Error> {
        let (code, code_hash) = self.hashed_code().await?;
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
        let mut tx = self
            .ports
            .uow()
            .begin()
            .await
            .map_err(|_| Error::Internal)?;
        let Some(code) = self
            .issue_hashed_code(
                &mut tx,
                user.id,
                EmailCodePurpose::ResetPassword,
                now,
                code,
                code_hash,
            )
            .await?
        else {
            return Ok(());
        };
        self.ports
            .uow()
            .commit(tx)
            .await
            .map_err(|_| Error::Internal)?;
        self.send_background(
            password_reset_email(user.email.as_str(), code.as_str()),
            user.id,
        )
        .await;
        Ok(())
    }

    pub async fn confirm_password_reset(
        &self,
        raw_email: &str,
        raw_code: &str,
        password: Password,
    ) -> Result<(), Error> {
        // 1. Validate email and code before account lookup; normalize email.
        let (email, code) = parse_code(raw_email, raw_code)?;
        let snapshot = self
            .ports
            .email_codes()
            .snapshot_newest(
                &email.normalized(),
                EmailCodePurpose::ResetPassword,
                self.now(),
            )
            .await
            .map_err(|_| Error::Internal)?;
        let Some((user_id, snapshot)) = snapshot else {
            return self.invalid_code(&code).await;
        };
        let valid = self
            .hasher
            .verify_code(&code, Some(&snapshot.code_hash))
            .await
            .map_err(|_| Error::Internal)?;
        let new_hash = if valid && snapshot.expires_at > self.now() {
            Some(
                self.hasher
                    .hash(password)
                    .await
                    .map_err(|_| Error::Internal)?,
            )
        } else {
            None
        };

        let mut tx = self
            .ports
            .uow()
            .begin()
            .await
            .map_err(|_| Error::Internal)?;
        let Some(locked) = self
            .ports
            .users()
            .lock_active(&mut tx, user_id)
            .await
            .map_err(|_| Error::Internal)?
        else {
            return Err(Error::InvalidCode);
        };
        let _ = locked;
        let Some(row) = self
            .ports
            .email_codes()
            .lock_newest(
                &mut tx,
                user_id,
                EmailCodePurpose::ResetPassword,
                self.now(),
            )
            .await
            .map_err(|_| Error::Internal)?
        else {
            return Err(Error::InvalidCode);
        };
        let now = self.now();
        if row.id != snapshot.id
            || row.code_hash != snapshot.code_hash
            || row.attempts >= 5
            || row.expires_at <= now
        {
            return Err(Error::InvalidCode);
        }
        if !valid {
            self.ports
                .email_codes()
                .record_failure(&mut tx, row.id, now)
                .await
                .map_err(|_| Error::Internal)?;
            self.ports
                .uow()
                .commit(tx)
                .await
                .map_err(|_| Error::Internal)?;
            return Err(Error::InvalidCode);
        }
        let Some(new_hash) = new_hash else {
            return Err(Error::InvalidCode);
        };
        let after_hash_now = self.now();
        if row.expires_at <= after_hash_now {
            return Err(Error::InvalidCode);
        }

        let hash = new_hash;
        self.ports
            .email_codes()
            .consume(&mut tx, row.id, after_hash_now)
            .await
            .map_err(|_| Error::Internal)?;
        if !self
            .ports
            .users()
            .update_password_hash(&mut tx, user_id, hash)
            .await
            .map_err(|_| Error::Internal)?
        {
            return Err(Error::Internal);
        }
        // Lock devices before sessions, matching revoke_device to avoid deadlocks.
        // Revocation also frees every device slot (ADR-031).
        self.ports
            .devices()
            .revoke_all_devices(&mut tx, user_id, after_hash_now)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .sessions()
            .revoke_all_for_user(&mut tx, user_id, after_hash_now)
            .await
            .map_err(|_| Error::Internal)?;

        // 4. Recheck expiry immediately before commit; commit, then kick user.
        if row.expires_at <= self.now() {
            return Err(Error::InvalidCode);
        }
        self.ports
            .uow()
            .commit(tx)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports.kicker().kick_user(user_id);
        Ok(())
    }

    /// The signed-in user's own profile, from `GET /v1/me` (ADR-031).
    pub async fn me(&self, caller: AuthenticatedCaller) -> Result<UserProfile, Error> {
        self.ports
            .users()
            .profile(caller.user_id)
            .await
            .map_err(|_| Error::Internal)?
            .ok_or(Error::Unauthorized)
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
            .is_active_until(claims.session_id, now, claims.expires_at)
            .await
            .map_err(|_| Error::Internal)?
        {
            return Err(Error::Unauthorized);
        }
        self.keys
            .verify(token, self.now())
            .map_err(|_| Error::Unauthorized)?;
        Ok(claims)
    }

    /// Re-reads that a session, its device, user and refresh-token family are still
    /// unrevoked; `Unauthorized` when not (SEC-011).
    pub async fn session_active(&self, session_id: SessionId) -> Result<(), Error> {
        self.ensure_session_active(session_id, self.now()).await
    }

    async fn ensure_session_active(
        &self,
        session_id: SessionId,
        now: OffsetDateTime,
    ) -> Result<(), Error> {
        if self
            .ports
            .sessions()
            .is_active(session_id, now)
            .await
            .map_err(|_| Error::Internal)?
        {
            Ok(())
        } else {
            Err(Error::Unauthorized)
        }
    }

    /// The refresh-token family of a live session, which a WebSocket is bound to (ADR-017).
    pub async fn session_family(&self, session_id: SessionId) -> Result<SessionFamily, Error> {
        self.ports
            .sessions()
            .family_of(session_id)
            .await
            .map_err(|_| Error::Internal)?
            .ok_or(Error::Unauthorized)
    }

    /// Verifies an in-band `auth.refresh` token for a socket bound to `family` (PRO-032, SEC-010).
    ///
    /// `POST /v1/auth/refresh` rotates into a new session of the same family, so the
    /// token may name a different session; it must still be active and belong to the
    /// socket's user, device and family. Only the signed token is trusted.
    pub async fn authenticate_in_band(
        &self,
        token: &str,
        current: &AccessClaims,
        family: SessionFamily,
    ) -> Result<AccessClaims, Error> {
        let claims = self
            .keys
            .verify(token, self.now())
            .map_err(|_| Error::Unauthorized)?;
        if claims.user_id != current.user_id || claims.device_id != current.device_id {
            return Err(Error::Unauthorized);
        }
        if claims.session_id != current.session_id
            && self.session_family(claims.session_id).await? != family
        {
            return Err(Error::Unauthorized);
        }
        self.authenticate_access(token).await
    }
}

fn parse_code(raw_email: &str, raw_code: &str) -> Result<(Email, EmailCode), Error> {
    let email = Email::parse(raw_email).map_err(|_| Error::InvalidRequest)?;
    let code = EmailCode::parse(raw_code).ok_or(Error::InvalidRequest)?;
    Ok((email, code))
}

/// Extra repositories used only by the caller-owned deletion transaction.
pub trait DeletionPorts: AuthPorts {
    type Barrier: EligibilityBarrier<Tx<Self>>;
    type Counter: DeletionCounterRepository<Tx<Self>>;
    fn deletion_barrier(&self) -> &Self::Barrier;
    fn deletion_counter(&self) -> &Self::Counter;
}

impl<P> AuthService<P>
where
    P: DeletionPorts,
    P::Users: UserDeletionRepository<Tx<P>>,
    P::Devices: DeviceDeletionRepository<Tx<P>>,
    P::Sessions: DeletionSessionRepository<Tx<P>>,
    P::EmailCodes: DeletionCodeRepository<Tx<P>>,
{
    /// The caller must make the ADR-062 recovery intent durable before committing, then close
    /// the user's sockets after commit. Without a kick, token expiry closes a socket within 15 minutes 30 seconds.
    /// On any error the caller must roll back the transaction.
    pub async fn delete_account_in(
        &self,
        tx: &mut Tx<P>,
        confirmed: ConfirmedDeletion,
    ) -> Result<(), Error> {
        let user = confirmed.user_id;
        self.ports
            .deletion_barrier()
            .lock_shared(tx)
            .await
            .map_err(|_| Error::Internal)?;
        let locked = self
            .ports
            .users()
            .lock_active(tx, user)
            .await
            .map_err(|_| Error::Internal)?
            .ok_or(Error::Unauthorized)?;
        if locked.password_hash != confirmed.verified_hash {
            return Err(Error::Unauthorized);
        }
        self.ports
            .devices()
            .lock_for_deletion(tx, user)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .deletion_counter()
            .lock_deletion_counter(tx, user)
            .await
            .map_err(|_| Error::Internal)?;
        let now = self.now();
        if !self
            .ports
            .sessions()
            .lock_active_for_deletion(tx, user, confirmed.session_id, now)
            .await
            .map_err(|_| Error::Internal)?
        {
            return Err(Error::Unauthorized);
        }
        self.ports
            .users()
            .tombstone(tx, user, now)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .devices()
            .revoke_for_deletion(tx, user, now)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .sessions()
            .revoke_all_for_user(tx, user, now)
            .await
            .map_err(|_| Error::Internal)?;
        self.ports
            .email_codes()
            .delete_for_user(tx, user)
            .await
            .map_err(|_| Error::Internal)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Error;
    #[test]
    fn auth_errors_do_not_expose_secrets() {
        assert_eq!(Error::InvalidCredentials.to_string(), "invalid credentials");
        assert_eq!(Error::TokenReused.to_string(), "token reused");
        assert_eq!(Error::InvalidCode.to_string(), "invalid code");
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
        fail_family_of: bool,
        fail_step: Option<&'static str>,
        pause_begin: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
        pause_lock_active: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
        pause_lock_newest: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
        pause_claim: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
        pause_commit: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
        /// Holds the last write of a promotion, before its final expiry check.
        pause_revoke_sessions: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
        committed: Option<Arc<tokio::sync::Notify>>,
        /// Transactions begun so far; shared by every clone of the state.
        begins: Arc<AtomicU64>,
        code_steps: Arc<Mutex<Vec<&'static str>>>,
    }
    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<State>>);
    struct TxFake(State);
    impl UnitOfWork for Fake {
        type Tx = TxFake;
        async fn begin(&self) -> Result<TxFake, StorageError> {
            self.0.lock().unwrap().begins.fetch_add(1, Ordering::SeqCst);
            let pause = self.0.lock().unwrap().pause_begin.take();
            if let Some((reached, resume)) = pause {
                reached.notify_one();
                resume.notified().await;
            }
            if self.0.lock().unwrap().fail_step == Some("begin") {
                self.0.lock().unwrap().fail_step = None;
                return Err(StorageError);
            }
            Ok(TxFake(self.0.lock().unwrap().clone()))
        }
        async fn commit(&self, tx: TxFake) -> Result<(), StorageError> {
            let pause = self.0.lock().unwrap().pause_commit.take();
            if let Some((reached, resume)) = pause {
                reached.notify_one();
                resume.notified().await;
            }
            if self.0.lock().unwrap().fail_step == Some("commit") {
                self.0.lock().unwrap().fail_step = None;
                return Err(StorageError);
            }
            let committed = {
                let mut state = self.0.lock().unwrap();
                *state = tx.0;
                state.committed.take()
            };
            if let Some(committed) = committed {
                committed.notify_one();
            }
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
            Ok(self
                .0
                .lock()
                .unwrap()
                .users
                .iter()
                .find(|u| {
                    &u.handle == handle
                        && u.record.email_verified_at.is_some()
                        && u.record.deleted_at.is_none()
                })
                .map(|u| (u.record.id, u.handle.clone())))
        }
        async fn profile(&self, id: UserId) -> Result<Option<UserProfile>, UsersError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .users
                .iter()
                .find(|u| u.record.id == id && u.record.deleted_at.is_none())
                .map(|u| UserProfile {
                    id: u.record.id,
                    handle: u.handle.clone(),
                    email: u.record.email.clone(),
                    email_verified_at: u.record.email_verified_at,
                    created_at: OffsetDateTime::UNIX_EPOCH,
                }))
        }
        async fn lock_active(
            &self,
            tx: &mut TxFake,
            id: UserId,
        ) -> Result<Option<LockedUser>, UsersError> {
            self.0
                .lock()
                .unwrap()
                .code_steps
                .lock()
                .unwrap()
                .push("lock");
            let pause = self.0.lock().unwrap().pause_lock_active.take();
            if let Some((reached, resume)) = pause {
                reached.notify_one();
                resume.notified().await;
            }
            if self.0.lock().unwrap().fail_step == Some("lock_active") {
                self.0.lock().unwrap().fail_step = None;
                return Err(UsersError::Storage(StorageError));
            }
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
            let pause = self.0.lock().unwrap().pause_claim.take();
            if let Some((reached, resume)) = pause {
                reached.notify_one();
                resume.notified().await;
            }
            if self.0.lock().unwrap().fail_step == Some("claim") {
                self.0.lock().unwrap().fail_step = None;
                return Err(UsersError::Storage(StorageError));
            }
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
            if self.0.lock().unwrap().fail_step == Some("revoke_devices") {
                self.0.lock().unwrap().fail_step = None;
                return Err(DevicesError::Storage(StorageError));
            }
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
            _: &mut TxFake,
            _: DeviceId,
            _: OffsetDateTime,
        ) -> Result<(), DevicesError> {
            Ok(())
        }
    }
    impl EmailCodeRepository<TxFake> for Fake {
        async fn issue(&self, tx: &mut TxFake, code: NewEmailCode) -> Result<(), AuthError> {
            self.0
                .lock()
                .unwrap()
                .code_steps
                .lock()
                .unwrap()
                .push("issue");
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
        ) -> Result<super::super::ports::ResendWindow, AuthError> {
            self.0
                .lock()
                .unwrap()
                .code_steps
                .lock()
                .unwrap()
                .push("window");
            let mut newest = None;
            let mut recent = 0;
            for row in &tx.0.codes {
                if row.code.user_id != user || row.code.purpose != purpose {
                    continue;
                }
                newest = Some(newest.map_or(row.code.created_at, |at: OffsetDateTime| {
                    at.max(row.code.created_at)
                }));
                if row.code.created_at > now - Duration::hours(1) {
                    recent += 1;
                }
            }
            Ok(super::super::ports::ResendWindow {
                since_last: newest.map(|at| (now - at).max(Duration::ZERO)),
                last_hour: recent,
            })
        }
        async fn snapshot_newest(
            &self,
            email: &str,
            purpose: EmailCodePurpose,
            now: OffsetDateTime,
        ) -> Result<Option<(UserId, super::super::ports::EmailCodeRow)>, AuthError> {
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
                    super::super::ports::EmailCodeRow {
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
        ) -> Result<Option<super::super::ports::EmailCodeRow>, AuthError> {
            let pause = self.0.lock().unwrap().pause_lock_newest.take();
            if let Some((reached, resume)) = pause {
                reached.notify_one();
                resume.notified().await;
            }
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
            Ok(newest.map(|row| super::super::ports::EmailCodeRow {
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
            if let Some(row) = tx.0.codes.iter_mut().find(|row| row.code.id == id) {
                row.attempts += 1;
                if row.attempts >= 5 {
                    row.used = true;
                }
            }
            Ok(())
        }
        async fn consume(
            &self,
            tx: &mut TxFake,
            id: Uuid,
            _: OffsetDateTime,
        ) -> Result<(), AuthError> {
            if self.0.lock().unwrap().fail_step == Some("consume") {
                self.0.lock().unwrap().fail_step = None;
                return Err(AuthError::Storage(StorageError));
            }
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
            if self.0.lock().unwrap().fail_step == Some("invalidate") {
                self.0.lock().unwrap().fail_step = None;
                return Err(AuthError::Storage(StorageError));
            }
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
            let pause = self.0.lock().unwrap().pause_revoke_sessions.take();
            if let Some((reached, resume)) = pause {
                reached.notify_one();
                resume.notified().await;
            }
            if self.0.lock().unwrap().fail_step == Some("revoke_sessions") {
                self.0.lock().unwrap().fail_step = None;
                return Err(AuthError::Storage(StorageError));
            }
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

        async fn is_active_until(
            &self,
            id: SessionId,
            now: OffsetDateTime,
            access_expires_at: OffsetDateTime,
        ) -> Result<bool, AuthError> {
            let started = std::time::Instant::now();
            let active = <Self as SessionRepository<TxFake>>::is_active(self, id, now).await?;
            let now =
                now + time::Duration::try_from(started.elapsed()).unwrap_or(time::Duration::MAX);
            Ok(active && now - access_expires_at <= crate::modules::auth::ACCESS_TOKEN_LEEWAY)
        }
        async fn family_of(&self, id: SessionId) -> Result<Option<SessionFamily>, AuthError> {
            let state = self.0.lock().unwrap();
            if state.fail_family_of {
                return Err(AuthError::Storage(StorageError));
            }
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
        type EmailCodes = Fake;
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
        fn email_codes(&self) -> &Fake {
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
    fn handle(value: &str) -> Handle {
        Handle::parse(value).unwrap()
    }
    async fn last_verify_code(service: &AuthService<Ports>) -> String {
        service.flush_email().await;
        service
            .ports
            .email
            .messages()
            .await
            .iter()
            .rev()
            .find(|m| m.subject.ends_with("is your Relay code"))
            .unwrap()
            .subject
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    }
    async fn last_reset_code(service: &AuthService<Ports>) -> String {
        service.flush_email().await;
        service
            .ports
            .email
            .messages()
            .await
            .iter()
            .rev()
            .find(|m| m.subject == "Reset your Relay password")
            .unwrap()
            .text_body
            .lines()
            .next()
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn proof_hashes_finish_before_transaction_and_stale_codes_are_not_charged() {
        use std::sync::atomic::AtomicUsize;
        for reset in [false, true] {
            for correct in [false, true] {
                let (mut s, verify_code) = pending_with_session("a@example.com", "alice").await;
                let code = if reset {
                    s.request_password_reset("a@example.com").await.unwrap();
                    last_reset_code(&s).await
                } else {
                    verify_code
                };
                let begins = s.ports.fake.0.lock().unwrap().begins.clone();
                let before = begins.load(Ordering::SeqCst);
                let hash_begins = Arc::new(Mutex::new(Vec::new()));
                let calls = Arc::new(AtomicUsize::new(0));
                s.hasher.on_start = Some(Arc::new({
                    let hash_begins = hash_begins.clone();
                    let calls = calls.clone();
                    move || {
                        calls.fetch_add(1, Ordering::SeqCst);
                        hash_begins
                            .lock()
                            .unwrap()
                            .push(begins.load(Ordering::SeqCst));
                    }
                }));
                let reached = Arc::new(tokio::sync::Notify::new());
                let resume = Arc::new(tokio::sync::Notify::new());
                s.ports.fake.0.lock().unwrap().pause_begin =
                    Some((reached.clone(), resume.clone()));
                let submitted = if correct {
                    code.clone()
                } else if code == "000000" {
                    "000001".into()
                } else {
                    "000000".into()
                };
                let s = Arc::new(s);
                let task = tokio::spawn({
                    let s = s.clone();
                    async move {
                        if reset {
                            s.confirm_password_reset(
                                "a@example.com",
                                &submitted,
                                password("new password"),
                            )
                            .await
                        } else {
                            s.verify_email("a@example.com", &submitted, "new password", None)
                                .await
                        }
                    }
                });
                tokio::time::timeout(std::time::Duration::from_secs(10), reached.notified())
                    .await
                    .expect("transaction must begin");
                {
                    let mut state = s.ports.fake.0.lock().unwrap();
                    let purpose = if reset {
                        EmailCodePurpose::ResetPassword
                    } else {
                        EmailCodePurpose::VerifyEmail
                    };
                    let row = state
                        .codes
                        .iter_mut()
                        .find(|row| row.code.purpose == purpose)
                        .unwrap();
                    row.code.id = Uuid::from_u128(999);
                    row.attempts = 0;
                }
                resume.notify_one();
                assert_eq!(
                    tokio::time::timeout(std::time::Duration::from_secs(10), task)
                        .await
                        .unwrap()
                        .unwrap(),
                    Err(Error::InvalidCode)
                );
                let state = s.ports.fake.0.lock().unwrap();
                assert_eq!(
                    state
                        .codes
                        .iter()
                        .find(|row| row.code.id == Uuid::from_u128(999))
                        .unwrap()
                        .attempts,
                    0
                );
                let hashes = hash_begins.lock().unwrap();
                assert_eq!(calls.load(Ordering::SeqCst), if correct { 2 } else { 1 });
                assert!(hashes.iter().all(|&n| n == before));
            }
        }
    }

    #[tokio::test]
    async fn proof_workers_and_permit_waits_precede_transactions() {
        use std::sync::atomic::AtomicUsize;
        for job in 0..3 {
            let (mut s, code) = pending_with_session("a@example.com", "alice").await;
            let begins = s.ports.fake.0.lock().unwrap().begins.clone();
            let before = begins.load(Ordering::SeqCst);
            let reached = Arc::new(tokio::sync::Notify::new());
            let (release, held) = std::sync::mpsc::channel::<()>();
            let held = Mutex::new(held);
            let calls = AtomicUsize::new(0);
            s.hasher = PasswordHasherPool::new(1);
            s.hasher.on_start = Some(Arc::new({
                let reached = reached.clone();
                move || {
                    if calls.fetch_add(1, Ordering::SeqCst) == usize::from(job == 2) {
                        reached.notify_one();
                        held.lock()
                            .unwrap()
                            .recv_timeout(std::time::Duration::from_secs(10))
                            .expect("release hash worker");
                    }
                }
            }));
            let s = Arc::new(s);
            let first = tokio::spawn({
                let s = s.clone();
                async move {
                    let address = if job == 0 {
                        "absent@example.com"
                    } else {
                        "a@example.com"
                    };
                    s.verify_email(address, &code, "new password", None).await
                }
            });
            tokio::time::timeout(std::time::Duration::from_secs(10), reached.notified())
                .await
                .expect("hash worker must start");
            let second = tokio::spawn({
                let s = s.clone();
                async move {
                    s.verify_email("absent@example.com", "123456", "new password", None)
                        .await
                }
            });
            tokio::task::yield_now().await;
            assert_eq!(begins.load(Ordering::SeqCst), before);
            release.send(()).unwrap();
            let first_result = tokio::time::timeout(std::time::Duration::from_secs(10), first)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                first_result,
                if job == 0 {
                    Err(Error::InvalidCode)
                } else {
                    Ok(())
                }
            );
            assert_eq!(
                tokio::time::timeout(std::time::Duration::from_secs(10), second)
                    .await
                    .unwrap()
                    .unwrap(),
                Err(Error::InvalidCode)
            );
        }
    }

    #[tokio::test]
    #[allow(clippy::panic)]
    async fn reset_failures_roll_back_and_do_not_kick() {
        use std::sync::atomic::AtomicUsize;
        for step in [
            "proof",
            "password",
            "consume",
            "revoke_devices",
            "revoke_sessions",
            "commit",
        ] {
            let (mut s, _) = pending_with_session("a@example.com", "alice").await;
            s.request_password_reset("a@example.com").await.unwrap();
            let code = last_reset_code(&s).await;
            if step == "proof" || step == "password" {
                let calls = AtomicUsize::new(0);
                let target = usize::from(step == "password");
                s.hasher.on_start = Some(Arc::new(move || {
                    if calls.fetch_add(1, Ordering::SeqCst) == target {
                        panic!("injected hash failure");
                    }
                }));
            } else {
                s.ports.fake.0.lock().unwrap().fail_step = Some(step);
            }
            let before = promotion_state(&s);
            assert_eq!(
                s.confirm_password_reset("a@example.com", &code, password("new password"))
                    .await,
                Err(Error::Internal),
                "{step}"
            );
            assert_eq!(promotion_state(&s), before, "{step}");
            s.confirm_password_reset("a@example.com", &code, password("new password"))
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn failure_timing_samples_cover_real_and_dummy_proofs() {
        let (s, code) = pending_with_session("a@example.com", "alice").await;
        let wrong = if code == "000000" { "000001" } else { "000000" };
        let mut samples = [Vec::new(), Vec::new()];
        for _ in 0..4 {
            for (index, address) in ["a@example.com", "absent@example.com"]
                .into_iter()
                .enumerate()
            {
                let start = std::time::Instant::now();
                assert_eq!(
                    s.verify_email(address, wrong, "new password", None).await,
                    Err(Error::InvalidCode)
                );
                samples[index].push(start.elapsed().as_micros());
            }
        }
        for sample in &mut samples {
            sample.sort_unstable();
        }
        assert!(
            samples
                .iter()
                .all(|sample| sample.len() == 4 && sample[0] > 0)
        );
        eprintln!(
            "proof failure timing samples (microseconds): real={:?}, dummy={:?}",
            samples[0], samples[1]
        );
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

    #[tokio::test]
    async fn deletion_confirmation_checks_the_callers_password() {
        let (s, _) = pending_with_session("a@example.com", "alice").await;
        let user_id = s.ports.fake.0.lock().unwrap().users[0].record.id;
        let caller = AuthenticatedCaller {
            user_id,
            device_id: DeviceId(Uuid::from_u128(500)),
            session_id: SessionId(Uuid::from_u128(501)),
        };
        assert!(matches!(
            s.confirm_deletion(caller, password("wrong password")).await,
            Err(Error::InvalidCredentials)
        ));
        let confirmed = s
            .confirm_deletion(caller, password("provisional-pw"))
            .await
            .unwrap();
        assert_eq!(confirmed.user_id, user_id);
        assert_eq!(confirmed.session_id, caller.session_id);
        assert_eq!(
            confirmed.verified_hash,
            s.ports.fake.0.lock().unwrap().users[0].record.password_hash
        );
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
        let verify = last_verify_code(&s).await;
        // ADR-050: pending handle does not reserve H; a second pending registration gets 202.
        s.register(
            handle("alice"),
            Email::parse("b@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
        s.register(
            handle("bob"),
            Email::parse("A@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
        s.flush_email().await;
        assert_eq!(s.ports.email.messages().await.len(), 2);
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
        // ADR-050: pending login fails uniformly with absent handles (no 403 email_not_verified).
        assert!(matches!(
            s.login(handle("alice"), pass.clone(), Platform::Ios, None)
                .await,
            Err(Error::InvalidCredentials)
        ));
        // ADR-051: verification chooses the sign-in password.
        let chosen = password("chosen verify password");
        s.verify_email("a@example.com", &verify, chosen.expose(), None)
            .await
            .unwrap();
        assert_eq!(
            s.verify_email("a@example.com", &verify, chosen.expose(), None)
                .await,
            Err(Error::InvalidCode)
        );
        // Once verified, registering the claimed handle returns HandleTaken.
        assert_eq!(
            s.register(
                handle("alice"),
                Email::parse("c@example.com").unwrap(),
                pass.clone()
            )
            .await,
            Err(Error::HandleTaken)
        );
        let user_id = s.ports.fake.0.lock().unwrap().users[0].record.id;
        let me = s
            .me(AuthenticatedCaller {
                user_id,
                device_id: DeviceId(Uuid::from_u128(999)),
                session_id: SessionId(Uuid::from_u128(999)),
            })
            .await
            .unwrap();
        assert_eq!(me.handle, handle("alice"));
        assert_eq!(me.email, Email::parse("a@example.com").unwrap());
        // Old provisional password cannot log in; chosen password succeeds.
        assert!(matches!(
            s.login(handle("alice"), pass.clone(), Platform::Ios, None)
                .await,
            Err(Error::InvalidCredentials)
        ));
        let login = s
            .login(handle("alice"), chosen.clone(), Platform::Ios, None)
            .await
            .unwrap();
        let caller = s.authenticate_bearer(&login.access_token).await.unwrap();
        assert_eq!(caller.user_id, login.user_id);
        let family = s.session_family(login.session_id).await.unwrap();
        let refresh = s.refresh(&login.refresh_token).await.unwrap();
        assert!(s.ports.fake.0.lock().unwrap().kicked_families.is_empty());
        assert!(matches!(
            s.refresh(&login.refresh_token).await,
            Err(Error::TokenReused)
        ));
        // Reuse revokes the family, so its live sockets are kicked (SEC-011).
        assert_eq!(s.ports.fake.0.lock().unwrap().kicked_families, vec![family]);
        assert!(matches!(
            s.refresh(&refresh.refresh_token).await,
            Err(Error::Unauthorized)
        ));
        let login = s
            .login(handle("alice"), chosen.clone(), Platform::Ios, None)
            .await
            .unwrap();
        let family = s.session_family(login.session_id).await.unwrap();
        s.logout(s.authenticate_bearer(&login.access_token).await.unwrap())
            .await
            .unwrap();
        assert!(
            s.ports
                .fake
                .0
                .lock()
                .unwrap()
                .kicked_families
                .contains(&family)
        );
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
        let reset = last_reset_code(&s).await;
        assert_eq!(
            s.confirm_password_reset("a@example.com", &verify, pass.clone())
                .await,
            Err(Error::InvalidCode)
        );
        s.confirm_password_reset("a@example.com", &reset, password("new valid password"))
            .await
            .unwrap();
        assert_eq!(
            s.confirm_password_reset("a@example.com", &reset, pass.clone())
                .await,
            Err(Error::InvalidCode)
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
        // A reset frees every device slot, so the next login is not limited.
        assert!(s.ports.fake.0.lock().unwrap().devices.is_empty());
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
    async fn registration_sends_exactly_one_email_without_waiting_for_delivery() {
        let s = harness();
        // Hold the recording mailbox so delivery cannot finish until the response returns.
        let mailbox = s.ports.email.messages.lock().await;
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            s.register(
                handle("alice"),
                Email::parse("a@example.com").unwrap(),
                password("valid password"),
            ),
        )
        .await
        .expect("SMTP must not block the registration response")
        .unwrap();
        assert!(mailbox.is_empty());
        assert_eq!(s.email_tasks.lock().await.len(), 1);
        drop(mailbox);
        s.flush_email().await;
        let messages = s.ports.email.messages().await;
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].to, "a@example.com");
        assert!(messages[0].subject.ends_with("is your Relay code"));
        // A taken email still answers `Ok` and sends nothing (ADR-031).
        s.register(
            handle("bob"),
            Email::parse("A@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        s.flush_email().await;
        assert_eq!(s.ports.email.messages().await.len(), 1);
        s.shutdown_email().await;
        assert!(s.email_tasks.lock().await.is_empty());
    }

    #[tokio::test]
    async fn registration_email_survives_request_dropped_after_commit() {
        let s = Arc::new(harness());
        let committed = Arc::new(tokio::sync::Notify::new());
        s.ports.fake.0.lock().unwrap().committed = Some(committed.clone());
        // Block the provider so delivery is still pending when the request goes away.
        let mailbox = s.ports.email.messages.lock().await;
        let request = tokio::spawn({
            let s = s.clone();
            async move {
                s.register(
                    handle("alice"),
                    Email::parse("a@example.com").unwrap(),
                    password("valid password"),
                )
                .await
            }
        });
        committed.notified().await;
        // The client gives up once the code is committed: drop the request future.
        request.abort();
        if let Ok(result) = request.await {
            assert_eq!(result, Ok(()));
        }
        assert_eq!(s.ports.fake.0.lock().unwrap().codes.len(), 1);
        assert!(mailbox.is_empty());
        drop(mailbox);
        let code = last_verify_code(&s).await;
        assert_eq!(s.ports.email.messages().await.len(), 1);
        s.verify_email("a@example.com", &code, "valid password", None)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn wrong_codes_burn_after_five_attempts() {
        let s = harness();
        let pass = password("valid password");
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
        s.verify_email(
            "a@example.com",
            &last_verify_code(&s).await,
            pass.expose(),
            None,
        )
        .await
        .unwrap();
        s.request_password_reset("a@example.com").await.unwrap();
        let code = last_reset_code(&s).await;
        for _ in 0..5 {
            assert_eq!(
                s.confirm_password_reset("a@example.com", "000000", pass.clone())
                    .await,
                Err(Error::InvalidCode)
            );
        }
        assert_eq!(
            s.confirm_password_reset("a@example.com", &code, pass.clone())
                .await,
            Err(Error::InvalidCode)
        );
        let code = s.ports.fake.0.lock().unwrap().codes.clone();
        let reset = code
            .iter()
            .find(|row| row.code.purpose == EmailCodePurpose::ResetPassword)
            .unwrap();
        assert!(reset.used);
        assert!(reset.attempts >= 5);
    }

    #[tokio::test]
    async fn resend_rechecks_verified_state_under_user_lock() {
        let s = Arc::new(harness());
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        s.ports.clock.0.fetch_add(61, Ordering::SeqCst);
        let reached = Arc::new(tokio::sync::Notify::new());
        let resume = Arc::new(tokio::sync::Notify::new());
        s.ports.fake.0.lock().unwrap().pause_begin = Some((reached.clone(), resume.clone()));
        let task = tokio::spawn({
            let s = s.clone();
            async move { s.resend_verification("a@example.com").await }
        });
        reached.notified().await;
        s.ports.fake.0.lock().unwrap().users[0]
            .record
            .email_verified_at = Some(s.now());
        resume.notify_one();
        assert_eq!(task.await.unwrap(), Ok(()));
        s.flush_email().await;
        assert_eq!(s.ports.fake.0.lock().unwrap().codes.len(), 1);
        assert_eq!(s.ports.email.messages().await.len(), 1);
    }

    #[tokio::test]
    async fn register_with_taken_email_hashes_like_a_new_account_without_side_effects() {
        use std::sync::atomic::AtomicUsize;
        let mut s = harness();
        let calls = Arc::new(AtomicUsize::new(0));
        // Transactions already begun when each Argon2 job starts.
        let begun_at_hash = Arc::new(Mutex::new(Vec::new()));
        let begins = s.ports.fake.0.lock().unwrap().begins.clone();
        s.hasher.on_start = Some(Arc::new({
            let calls = calls.clone();
            let begun_at_hash = begun_at_hash.clone();
            let begins = begins.clone();
            move || {
                calls.fetch_add(1, Ordering::SeqCst);
                begun_at_hash
                    .lock()
                    .unwrap()
                    .push(begins.load(Ordering::SeqCst));
            }
        }));
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        s.flush_email().await;
        // A new account runs two Argon2 jobs: the password and the verification code.
        let new_account = calls.load(Ordering::SeqCst);
        assert_eq!(new_account, 2);
        let (users, codes) = {
            let state = s.ports.fake.0.lock().unwrap();
            (state.users.len(), state.codes.len())
        };
        s.ports.clock.0.fetch_add(61, Ordering::SeqCst);
        // The same 202 for a taken email (case-folded) must cost the same Argon2 work,
        // so its response time does not reveal that the account exists.
        s.register(
            handle("mallory"),
            Email::parse("A@Example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        s.flush_email().await;
        assert_eq!(calls.load(Ordering::SeqCst) - new_account, new_account);
        // Both registrations hash before their one transaction begins, so neither
        // holds a pooled connection while Argon2 runs.
        assert_eq!(*begun_at_hash.lock().unwrap(), vec![0, 0, 1, 1]);
        assert_eq!(begins.load(Ordering::SeqCst), 2);
        let state = s.ports.fake.0.lock().unwrap().clone();
        assert_eq!(state.users.len(), users);
        assert_eq!(state.codes.len(), codes);
        assert_eq!(s.ports.email.messages().await.len(), 1);
    }

    #[tokio::test]
    async fn resend_and_reset_requests_hash_once_for_every_eligibility_path() {
        use std::sync::atomic::AtomicUsize;
        let mut s = harness();
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        s.hasher.on_start = Some(Arc::new({
            let calls = calls.clone();
            move || {
                calls.fetch_add(1, Ordering::SeqCst);
            }
        }));
        for reset in [false, true] {
            for address in [
                "unknown@example.com",
                "a@example.com",
                "a@example.com",
                "bad",
            ] {
                s.ports.clock.0.fetch_add(61, Ordering::SeqCst);
                let before = calls.load(Ordering::SeqCst);
                if reset {
                    s.request_password_reset(address).await.unwrap();
                } else {
                    s.resend_verification(address).await.unwrap();
                }
                assert_eq!(calls.load(Ordering::SeqCst) - before, 1);
            }
        }
        s.ports.fake.0.lock().unwrap().users[0]
            .record
            .email_verified_at = Some(s.now());
        let before = calls.load(Ordering::SeqCst);
        s.resend_verification("a@example.com").await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst) - before, 1);
        // A resend suppressed by the cooldown must also hash once.
        let before = calls.load(Ordering::SeqCst);
        s.request_password_reset("a@example.com").await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst) - before, 1);
        s.ports.fake.0.lock().unwrap().users[0].record.deleted_at = Some(s.now());
        for reset in [false, true] {
            let before = calls.load(Ordering::SeqCst);
            if reset {
                s.request_password_reset("a@example.com").await.unwrap();
            } else {
                s.resend_verification("a@example.com").await.unwrap();
            }
            assert_eq!(calls.load(Ordering::SeqCst) - before, 1);
        }
        s.flush_email().await;
    }

    #[tokio::test]
    async fn resend_and_reset_wait_for_hash_without_starting_transactions() {
        use std::{
            future::{Future, poll_fn},
            sync::{Barrier, atomic::AtomicBool},
            task::Poll,
        };

        let mut s = harness();
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        s.ports.clock.0.fetch_add(61, Ordering::SeqCst);
        let begins = s.ports.fake.0.lock().unwrap().begins.clone();
        let baseline = begins.load(Ordering::SeqCst);
        let release = Arc::new(Barrier::new(2));
        let first = Arc::new(AtomicBool::new(true));
        let (started, mut starts) = tokio::sync::mpsc::channel(1);
        s.hasher = PasswordHasherPool::new(1);
        s.hasher.on_start = Some(Arc::new({
            let release = release.clone();
            move || {
                if first.swap(false, Ordering::SeqCst) {
                    started.blocking_send(()).unwrap();
                    release.wait();
                }
            }
        }));
        let s = Arc::new(s);
        let resend = tokio::spawn({
            let s = s.clone();
            async move { s.resend_verification("a@example.com").await }
        });
        starts.recv().await.unwrap();
        let mut reset = Box::pin(s.request_password_reset("a@example.com"));
        poll_fn(|cx| {
            assert!(reset.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        assert_eq!(begins.load(Ordering::SeqCst), baseline);
        s.ports.clock.0.fetch_add(61, Ordering::SeqCst);
        let expected_time = s.now();
        release.wait();
        assert_eq!(resend.await.unwrap(), Ok(()));
        assert_eq!(reset.await, Ok(()));
        let state = s.ports.fake.0.lock().unwrap();
        assert!(state.codes.iter().any(|row| {
            row.code.purpose == EmailCodePurpose::ResetPassword
                && row.code.created_at == expected_time
        }));
    }

    #[tokio::test]
    async fn reset_request_after_promotion_issues_a_new_usable_code() {
        let s = Arc::new(harness());
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        let verification = last_verify_code(&s).await;
        let reached = Arc::new(tokio::sync::Notify::new());
        let resume = Arc::new(tokio::sync::Notify::new());
        s.ports.fake.0.lock().unwrap().pause_begin = Some((reached.clone(), resume.clone()));
        let reset = tokio::spawn({
            let s = s.clone();
            async move { s.request_password_reset("a@example.com").await }
        });
        reached.notified().await;
        s.verify_email("a@example.com", &verification, "valid password", None)
            .await
            .unwrap();
        resume.notify_one();
        assert_eq!(reset.await.unwrap(), Ok(()));
        let code = last_reset_code(&s).await;
        assert_eq!(
            s.confirm_password_reset("a@example.com", &code, password("new valid password"))
                .await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn resend_and_reset_responses_do_not_wait_for_delivery() {
        let s = harness();
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        s.flush_email().await;
        s.ports.clock.0.fetch_add(61, Ordering::SeqCst);
        // Hold the recording mailbox so delivery cannot finish until responses return.
        let mailbox = s.ports.email.messages.lock().await;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            s.resend_verification("a@example.com").await.unwrap();
            s.request_password_reset("a@example.com").await.unwrap();
        })
        .await
        .expect("SMTP must not block either response");
        assert_eq!(mailbox.len(), 1);
        drop(mailbox);
        s.flush_email().await;
        assert_eq!(s.ports.email.messages().await.len(), 3);
        s.shutdown_email().await;
        assert!(s.email_tasks.lock().await.is_empty());
    }

    #[tokio::test]
    async fn over_cap_email_is_dropped_without_blocking_or_invalidating_code() {
        let s = harness();
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        s.flush_email().await;
        let user_id = s.ports.fake.0.lock().unwrap().users[0].record.id;
        let mailbox = s.ports.email.messages.lock().await;
        for _ in 0..32 {
            s.send_background(password_reset_email("a@example.com", "123456"), user_id)
                .await;
        }
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            s.request_password_reset("a@example.com"),
        )
        .await
        .expect("a saturated sender must not block the response")
        .unwrap();
        assert_eq!(s.email_tasks.lock().await.len(), 32);
        {
            let state = s.ports.fake.0.lock().unwrap();
            let reset = state.codes.last().unwrap();
            assert_eq!(reset.code.purpose, EmailCodePurpose::ResetPassword);
            assert!(!reset.used);
            assert!(reset.code.expires_at > s.now());
        }
        drop(mailbox);
        s.flush_email().await;
        assert_eq!(s.ports.email.messages().await.len(), 33);
        s.ports.clock.0.fetch_add(61, Ordering::SeqCst);
        s.request_password_reset("a@example.com").await.unwrap();
        s.flush_email().await;
        assert_eq!(s.ports.email.messages().await.len(), 34);
    }

    #[tokio::test]
    async fn pending_email_completes_during_shutdown_grace() {
        use std::{
            future::{Future, poll_fn},
            task::Poll,
        };
        let s = harness();
        let mailbox = s.ports.email.messages.lock().await;
        s.send_background(
            password_reset_email("a@example.com", "123456"),
            UserId(Uuid::from_u128(1)),
        )
        .await;
        let mut shutdown = Box::pin(s.shutdown_email());
        poll_fn(|cx| {
            assert!(shutdown.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        // The provider becomes available after shutdown begins, within its grace period.
        drop(mailbox);
        shutdown.await;
        assert_eq!(s.ports.email.messages().await.len(), 1);
        assert!(s.email_tasks.lock().await.is_empty());
    }

    #[tokio::test]
    async fn shutdown_cancels_email_after_bounded_grace() {
        let s = harness();
        let mailbox = s.ports.email.messages.lock().await;
        let user_id = UserId(Uuid::from_u128(1));
        s.send_background(password_reset_email("a@example.com", "123456"), user_id)
            .await;
        tokio::time::pause();
        let started = tokio::time::Instant::now();
        s.shutdown_email().await;
        // Tokio rounds deadlines to its millisecond timer ticks.
        assert_eq!(started.elapsed().as_secs(), EMAIL_SHUTDOWN_GRACE.as_secs());
        assert!(s.email_tasks.lock().await.is_empty());
        drop(mailbox);
        s.send_background(password_reset_email("a@example.com", "123456"), user_id)
            .await;
        s.flush_email().await;
        assert!(s.ports.email.messages().await.is_empty());
    }

    #[tokio::test]
    async fn code_requests_check_window_before_and_after_lock() {
        let s = harness();
        s.register(
            handle("window"),
            Email::parse("window@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        let steps = s.ports.fake.0.lock().unwrap().code_steps.clone();
        for reset in [false, true] {
            if reset {
                s.request_password_reset("window@example.com")
                    .await
                    .unwrap();
            }
            steps.lock().unwrap().clear();
            if reset {
                s.request_password_reset("window@example.com")
                    .await
                    .unwrap();
            } else {
                s.resend_verification("window@example.com").await.unwrap();
            }
            assert_eq!(
                *steps.lock().unwrap(),
                vec!["window"],
                "cooldown must avoid lock"
            );
            s.ports.clock.0.fetch_add(61, Ordering::SeqCst);
            steps.lock().unwrap().clear();
            if reset {
                s.request_password_reset("window@example.com")
                    .await
                    .unwrap();
            } else {
                s.resend_verification("window@example.com").await.unwrap();
            }
            assert_eq!(
                *steps.lock().unwrap(),
                vec!["window", "lock", "window", "issue"],
                "eligible issuance must recheck under lock"
            );
        }
    }

    #[tokio::test]
    async fn resend_cooldown_and_hourly_cap_suppress_mail() {
        let s = harness();
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        s.verify_email(
            "a@example.com",
            &last_verify_code(&s).await,
            "valid password",
            None,
        )
        .await
        .unwrap();
        async fn reset_emails(s: &AuthService<Ports>) -> usize {
            s.flush_email().await;
            s.ports
                .email
                .messages()
                .await
                .iter()
                .filter(|m| m.subject == "Reset your Relay password")
                .count()
        }
        s.request_password_reset("a@example.com").await.unwrap();
        assert_eq!(reset_emails(&s).await, 1);
        // Inside the 60 s cooldown: still 202, no new email.
        s.request_password_reset("a@example.com").await.unwrap();
        assert_eq!(reset_emails(&s).await, 1);
        for _ in 0..10 {
            s.ports.clock.0.fetch_add(61, Ordering::SeqCst);
            s.request_password_reset("a@example.com").await.unwrap();
        }
        // Five per rolling hour, counted from created_at.
        assert_eq!(reset_emails(&s).await, 5);
        let steps = s.ports.fake.0.lock().unwrap().code_steps.clone();
        steps.lock().unwrap().clear();
        s.ports.clock.0.fetch_add(61, Ordering::SeqCst);
        s.request_password_reset("a@example.com").await.unwrap();
        assert_eq!(
            *steps.lock().unwrap(),
            vec!["window"],
            "hourly cap must avoid lock"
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
        s.verify_email(
            "a@example.com",
            &last_verify_code(&s).await,
            pass.expose(),
            None,
        )
        .await
        .unwrap();
        s.request_password_reset("a@example.com").await.unwrap();
        let reset = last_reset_code(&s).await;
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
        s.confirm_password_reset("a@example.com", &reset, password("new valid password"))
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
        let expired_verify = last_verify_code(&s).await;
        s.ports.clock.0.fetch_add(30 * 60, Ordering::SeqCst);
        assert_eq!(
            s.verify_email("a@example.com", &expired_verify, pass.expose(), None)
                .await,
            Err(Error::InvalidCode)
        );
        s.request_password_reset("a@example.com").await.unwrap();
        let expired_reset = last_reset_code(&s).await;
        s.ports.clock.0.fetch_add(15 * 60, Ordering::SeqCst);
        assert_eq!(
            s.confirm_password_reset("a@example.com", &expired_reset, pass.clone())
                .await,
            Err(Error::InvalidCode)
        );
        assert_eq!(
            s.verify_email("unknown@example.com", "123456", pass.expose(), None)
                .await,
            Err(Error::InvalidCode)
        );
        assert_eq!(
            s.verify_email("a@example.com", "12345", pass.expose(), None)
                .await,
            Err(Error::InvalidRequest)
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

    #[tokio::test]
    async fn logout_revokes_and_kicks_current_session_even_when_family_lookup_fails() {
        let s = harness();
        let pass = password("valid password");
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
        s.verify_email(
            "a@example.com",
            &last_verify_code(&s).await,
            pass.expose(),
            None,
        )
        .await
        .unwrap();
        let login = s
            .login(handle("alice"), pass, Platform::Ios, None)
            .await
            .unwrap();
        let caller = s.authenticate_bearer(&login.access_token).await.unwrap();

        s.ports.fake.0.lock().unwrap().fail_family_of = true;
        let err = s.logout(caller).await.unwrap_err();
        assert_eq!(err, Error::Internal);

        // Revocation in storage and closing the current session's socket must still happen.
        let revoked = s
            .ports
            .fake
            .0
            .lock()
            .unwrap()
            .sessions
            .iter()
            .find(|row| row.session.id == login.session_id)
            .unwrap()
            .revoked;
        assert!(revoked, "session must be revoked even when family_of fails");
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
                .contains(&login.session_id),
            "current local session socket must be kicked even when family_of fails"
        );
    }

    #[tokio::test]
    async fn logout_with_rotated_family_kicks_family_for_successor() {
        let s = harness();
        let pass = password("valid password");
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
        s.verify_email(
            "a@example.com",
            &last_verify_code(&s).await,
            pass.expose(),
            None,
        )
        .await
        .unwrap();
        let login = s
            .login(handle("alice"), pass, Platform::Ios, None)
            .await
            .unwrap();
        let family = s.session_family(login.session_id).await.unwrap();
        let caller = s.authenticate_bearer(&login.access_token).await.unwrap();
        let rotated = s.refresh(&login.refresh_token).await.unwrap();

        s.logout(caller).await.unwrap();

        assert!(
            s.ports
                .fake
                .0
                .lock()
                .unwrap()
                .kicked_sessions
                .contains(&login.session_id)
        );
        assert!(
            s.ports
                .fake
                .0
                .lock()
                .unwrap()
                .kicked_families
                .contains(&family),
            "normal logout after rotation must still kick the family so successor sockets close"
        );
        assert_eq!(
            s.authenticate_bearer(&rotated.access_token).await,
            Err(Error::Unauthorized)
        );
    }

    #[tokio::test]
    async fn reset_policy_order() {
        use std::sync::atomic::AtomicUsize;
        let mut s = harness();
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
        s.request_password_reset("a@example.com").await.unwrap();
        let reset_code = last_reset_code(&s).await;

        let calls = Arc::new(AtomicUsize::new(0));
        s.hasher.on_start = Some(Arc::new({
            let calls = calls.clone();
            move || {
                calls.fetch_add(1, Ordering::SeqCst);
            }
        }));

        // Policy/syntax failure: 0 Argon2 calls, 0 attempts.
        assert_eq!(
            s.confirm_password_reset("a@example.com", "12345", password("valid password"))
                .await,
            Err(Error::InvalidRequest)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        // Policy-valid failed proofs (unknown user, wrong code): exactly 1 code verify, 0 password hashes.
        let before = calls.load(Ordering::SeqCst);
        assert_eq!(
            s.confirm_password_reset(
                "nobody@example.com",
                "123456",
                password("new valid password")
            )
            .await,
            Err(Error::InvalidCode)
        );
        assert_eq!(
            calls.load(Ordering::SeqCst) - before,
            1,
            "absent-user reset must run only 1 dummy code verify and 0 password hashes"
        );

        let wrong = if reset_code == "000000" {
            "000001"
        } else {
            "000000"
        };
        let before = calls.load(Ordering::SeqCst);
        assert_eq!(
            s.confirm_password_reset("a@example.com", wrong, password("new valid password"))
                .await,
            Err(Error::InvalidCode)
        );
        assert_eq!(
            calls.load(Ordering::SeqCst) - before,
            1,
            "wrong-code reset must run only 1 code verify and 0 password hashes"
        );

        // Correct live proof: 1 code verify + 1 password hash = 2 Argon2 calls.
        let before = calls.load(Ordering::SeqCst);
        s.confirm_password_reset("a@example.com", &reset_code, password("new valid password"))
            .await
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst) - before, 2);
    }

    #[tokio::test]
    async fn limits_delivery_and_redaction() {
        use std::sync::atomic::AtomicUsize;
        use tracing_subscriber::fmt::MakeWriter;

        #[derive(Clone, Default)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        impl<'a> MakeWriter<'a> for Buf {
            type Writer = BufWriter;
            fn make_writer(&'a self) -> Self::Writer {
                BufWriter(self.0.clone())
            }
        }
        struct BufWriter(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for BufWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let buf = Buf::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(crate::telemetry::RedactingMakeWriter::new(buf.clone()))
            .finish();
        let _guard = tracing::dispatcher::set_default(&tracing::Dispatch::new(subscriber));

        let mut s = harness();
        let calls = Arc::new(AtomicUsize::new(0));
        s.hasher.on_start = Some(Arc::new({
            let calls = calls.clone();
            move || {
                calls.fetch_add(1, Ordering::SeqCst);
            }
        }));

        s.register(
            handle("alice"),
            Email::parse("alice.secret@example.com").unwrap(),
            password("provisional-secret-pw"),
        )
        .await
        .unwrap();
        s.flush_email().await;
        let mails = s.ports.email.messages().await;
        assert_eq!(mails.len(), 1);
        assert!(
            mails[0]
                .text_body
                .contains("Finish by choosing your password in Relay.")
                && mails[0].text_body.contains(
                    "If you didn't start this signup, ignore this email. Never share this code."
                ),
            "verification email must include ADR-051 copy"
        );
        assert!(
            mails[0]
                .text_body
                .contains("relay verify --email <your email> ")
                && mails[0].text_body.contains("[--handle <replacement>]"),
            "verification email must include ADR-051 CLI hint"
        );

        let verify_code = last_verify_code(&s).await;
        let chosen_pw = "chosen-secret-verify-pw";

        // Policy failure: 0 Argon2 calls; wrong proof: 1 Argon2 code check (no password hash).
        let before = calls.load(Ordering::SeqCst);
        assert_eq!(
            s.verify_email("alice.secret@example.com", &verify_code, "short", None)
                .await,
            Err(Error::InvalidRequest)
        );
        assert_eq!(calls.load(Ordering::SeqCst) - before, 0);

        let wrong = if verify_code == "000000" {
            "000001"
        } else {
            "000000"
        };
        let before = calls.load(Ordering::SeqCst);
        assert_eq!(
            s.verify_email("alice.secret@example.com", wrong, chosen_pw, None)
                .await,
            Err(Error::InvalidCode)
        );
        assert_eq!(calls.load(Ordering::SeqCst) - before, 1);

        // Valid proof: 1 code check + 1 password hash = 2 Argon2 calls.
        let before = calls.load(Ordering::SeqCst);
        s.verify_email("alice.secret@example.com", &verify_code, chosen_pw, None)
            .await
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst) - before, 2);

        // Verify diagnostic logs never contain email, code, or passwords (SEC-001).
        let logs = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert!(!logs.contains("alice.secret@example.com"));
        assert!(!logs.contains(&verify_code));
        assert!(!logs.contains("provisional-secret-pw"));
        assert!(!logs.contains(chosen_pw));
    }

    /// A pending registration with a device and session that promotion would
    /// revoke, so a partial rollback is visible.
    async fn pending_with_session(address: &str, wanted: &str) -> (AuthService<Ports>, String) {
        let s = harness();
        s.register(
            handle(wanted),
            Email::parse(address).unwrap(),
            password("provisional-pw"),
        )
        .await
        .unwrap();
        let code = last_verify_code(&s).await;
        seed_session(&s, 0);
        (s, code)
    }

    fn seed_session(s: &AuthService<Ports>, user: usize) {
        let now = s.now();
        let mut state = s.ports.fake.0.lock().unwrap();
        let user = state.users[user].record.id;
        let device_id = DeviceId(Uuid::from_u128(500));
        state.devices.push((
            user,
            DeviceRow {
                id: device_id,
                platform: Platform::Ios,
                name: None,
                created_at: now,
                last_seen_at: None,
            },
        ));
        state.sessions.push(Session {
            session: NewSession {
                id: SessionId(Uuid::from_u128(501)),
                device_id,
                family_id: Uuid::from_u128(502),
                refresh_token_hash: [5; 32],
                expires_at: now + Duration::days(30),
                created_at: now,
            },
            user,
            rotated: false,
            revoked: false,
        });
    }

    /// Everything promotion writes: handle, hash, verification, code state,
    /// devices and sessions.
    fn promotion_state(s: &AuthService<Ports>) -> String {
        let state = s.ports.fake.0.lock().unwrap();
        let users: Vec<_> = state
            .users
            .iter()
            .map(|u| {
                (
                    u.handle.as_str(),
                    &u.record.password_hash,
                    u.record.email_verified_at,
                )
            })
            .collect();
        let codes: Vec<_> = state.codes.iter().map(|c| (c.attempts, c.used)).collect();
        let sessions: Vec<_> = state.sessions.iter().map(|row| row.revoked).collect();
        format!(
            "{users:?} {codes:?} {sessions:?} devices={} kicks={}",
            state.devices.len(),
            state.kicked_users.len()
        )
    }

    #[tokio::test]
    #[allow(clippy::panic)]
    async fn atomic_promotion_faults_and_expiry_unit() {
        use std::sync::atomic::AtomicUsize;
        // 1. A failure at each write, at hashing and at commit changes nothing,
        // and the same code then succeeds.
        for step in [
            "hash",
            "claim",
            "consume",
            "invalidate",
            "revoke_devices",
            "revoke_sessions",
            "commit",
        ] {
            let (mut s, code) = pending_with_session("a@example.com", "alice").await;
            if step == "hash" {
                // Job 1 checks the code; job 2 hashes the chosen password. A
                // panic in the blocking job is the hasher's failure path.
                let jobs = AtomicUsize::new(0);
                s.hasher.on_start = Some(Arc::new(move || {
                    if jobs.fetch_add(1, Ordering::SeqCst) == 1 {
                        panic!("injected hashing failure");
                    }
                }));
            } else {
                s.ports.fake.0.lock().unwrap().fail_step = Some(step);
            }
            let before = promotion_state(&s);
            assert_eq!(
                s.verify_email(
                    "a@example.com",
                    &code,
                    "chosen-pw-after-fault",
                    Some("replacement")
                )
                .await,
                Err(Error::Internal),
                "step={step}"
            );
            assert_eq!(promotion_state(&s), before, "step={step}");
            s.verify_email(
                "a@example.com",
                &code,
                "chosen-pw-after-fault",
                Some("replacement"),
            )
            .await
            .unwrap();
            assert!(
                s.login(
                    handle("replacement"),
                    password("chosen-pw-after-fault"),
                    Platform::Ios,
                    None
                )
                .await
                .is_ok(),
                "step={step}"
            );
        }

        // 2. The code expires while waiting for the transaction, the user lock,
        // the code lock, the unique index or the last write.
        for wait_point in ["begin", "user", "code", "index", "last_write"] {
            let (s, code) = pending_with_session("a@example.com", "alice").await;
            let s = Arc::new(s);
            let reached = Arc::new(tokio::sync::Notify::new());
            let resume = Arc::new(tokio::sync::Notify::new());
            let pause = Some((reached.clone(), resume.clone()));
            {
                let mut state = s.ports.fake.0.lock().unwrap();
                match wait_point {
                    "begin" => state.pause_begin = pause,
                    "user" => state.pause_lock_active = pause,
                    "code" => state.pause_lock_newest = pause,
                    "index" => state.pause_claim = pause,
                    _ => state.pause_revoke_sessions = pause,
                }
            }
            let before = promotion_state(&s);
            let task = tokio::spawn({
                let s = s.clone();
                async move {
                    s.verify_email("a@example.com", &code, "chosen-pw-expired", None)
                        .await
                }
            });
            reached.notified().await;
            s.ports.clock.0.fetch_add(30 * 60, Ordering::SeqCst);
            resume.notify_one();
            assert_eq!(
                task.await.unwrap(),
                Err(Error::InvalidCode),
                "wait_point={wait_point}"
            );
            assert_eq!(promotion_state(&s), before, "wait_point={wait_point}");
        }

        // 3. The code expires while the chosen password is being hashed.
        let (mut s, code) = pending_with_session("a@example.com", "alice").await;
        let jobs = AtomicUsize::new(0);
        let clock = s.ports.clock.clone();
        s.hasher.on_start = Some(Arc::new(move || {
            if jobs.fetch_add(1, Ordering::SeqCst) == 1 {
                clock.0.fetch_add(30 * 60, Ordering::SeqCst);
            }
        }));
        let before = promotion_state(&s);
        assert_eq!(
            s.verify_email("a@example.com", &code, "chosen-pw-expired", None)
                .await,
            Err(Error::InvalidCode)
        );
        assert_eq!(promotion_state(&s), before);

        // 4. A claim that loses to another account: 409 while the code is live,
        // but expiry during the index wait wins over handle_taken. Either way
        // the loser is unchanged.
        for expire in [false, true] {
            let s = Arc::new(harness());
            s.register(
                handle("shared_h"),
                Email::parse("winner@example.com").unwrap(),
                password("provisional-1"),
            )
            .await
            .unwrap();
            let win_code = last_verify_code(&s).await;
            s.register(
                handle("shared_h"),
                Email::parse("loser@example.com").unwrap(),
                password("provisional-2"),
            )
            .await
            .unwrap();
            let lose_code = last_verify_code(&s).await;
            s.verify_email("winner@example.com", &win_code, "winner-pw-123", None)
                .await
                .unwrap();
            seed_session(&s, 1);
            let reached = Arc::new(tokio::sync::Notify::new());
            let resume = Arc::new(tokio::sync::Notify::new());
            s.ports.fake.0.lock().unwrap().pause_claim = Some((reached.clone(), resume.clone()));
            let before = promotion_state(&s);
            let task = tokio::spawn({
                let s = s.clone();
                async move {
                    s.verify_email("loser@example.com", &lose_code, "loser-pw-123", None)
                        .await
                }
            });
            reached.notified().await;
            if expire {
                s.ports.clock.0.fetch_add(30 * 60, Ordering::SeqCst);
            }
            resume.notify_one();
            let expected = if expire {
                Error::InvalidCode
            } else {
                Error::HandleTaken
            };
            assert_eq!(task.await.unwrap(), Err(expected));
            assert_eq!(promotion_state(&s), before);
        }
    }

    /// A reset code that expires while confirmation waits for the user lock,
    /// the code lock, the password hash or the last write before commit answers
    /// `invalid_code` and changes nothing (ADR-051).
    #[tokio::test]
    async fn reset_confirm_expiry_at_every_wait_unit() {
        use std::sync::atomic::AtomicUsize;
        for wait_point in ["user", "code", "hash", "last_write"] {
            let (mut s, _) = pending_with_session("a@example.com", "alice").await;
            s.request_password_reset("a@example.com").await.unwrap();
            let code = last_reset_code(&s).await;
            let jobs = Arc::new(Mutex::new(Vec::new()));
            s.hasher.trace = Some(jobs.clone());
            let reached = Arc::new(tokio::sync::Notify::new());
            let resume = Arc::new(tokio::sync::Notify::new());
            let pause = Some((reached.clone(), resume.clone()));
            if wait_point == "hash" {
                // Job 1 checks the code; job 2 hashes the new password.
                let started = AtomicUsize::new(0);
                let clock = s.ports.clock.clone();
                s.hasher.on_start = Some(Arc::new(move || {
                    if started.fetch_add(1, Ordering::SeqCst) == 1 {
                        clock.0.fetch_add(30 * 60, Ordering::SeqCst);
                    }
                }));
                // Tripwire: the first write would answer `Internal`, so the
                // expiry must be caught before anything is written.
                s.ports.fake.0.lock().unwrap().fail_step = Some("consume");
            } else {
                let mut state = s.ports.fake.0.lock().unwrap();
                match wait_point {
                    "user" => state.pause_lock_active = pause,
                    "code" => state.pause_lock_newest = pause,
                    _ => state.pause_revoke_sessions = pause,
                }
            }
            let s = Arc::new(s);
            let before = promotion_state(&s);
            let task = tokio::spawn({
                let s = s.clone();
                async move {
                    s.confirm_password_reset("a@example.com", &code, password("reset-pw-expired"))
                        .await
                }
            });
            if wait_point != "hash" {
                reached.notified().await;
                s.ports.clock.0.fetch_add(30 * 60, Ordering::SeqCst);
                resume.notify_one();
            }
            assert_eq!(
                task.await.unwrap(),
                Err(Error::InvalidCode),
                "wait_point={wait_point}"
            );
            assert_eq!(promotion_state(&s), before, "wait_point={wait_point}");
            // Proof and password hashing finish before any lock wait.
            let expected: &[&str] = &["verify_code", "hash_password"];
            assert_eq!(*jobs.lock().unwrap(), expected, "wait_point={wait_point}");
        }
    }

    /// A login with the registration password is held in its password check
    /// while verification replaces that password. A pending account is never a
    /// login candidate, so this login cannot reach the user lock; the reset
    /// case that does is `reset_between_password_verification_and_lock_rejects_login`.
    #[tokio::test]
    async fn login_overlapping_verification_rejects_the_registration_password() {
        use std::sync::atomic::AtomicUsize;
        let mut s = harness();
        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("provisional-pw"),
        )
        .await
        .unwrap();
        let code = last_verify_code(&s).await;
        let reached = Arc::new(tokio::sync::Notify::new());
        let (resume, held) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new(held);
        let jobs = AtomicUsize::new(0);
        s.hasher.on_start = Some(Arc::new({
            let reached = reached.clone();
            move || {
                if jobs.fetch_add(1, Ordering::SeqCst) == 0 {
                    reached.notify_one();
                    held.lock().unwrap().recv().unwrap();
                }
            }
        }));
        let s = Arc::new(s);
        let login = tokio::spawn({
            let s = s.clone();
            async move {
                s.login(
                    handle("alice"),
                    password("provisional-pw"),
                    Platform::Ios,
                    None,
                )
                .await
            }
        });
        reached.notified().await;
        s.verify_email("a@example.com", &code, "chosen-verify-pw", None)
            .await
            .unwrap();
        resume.send(()).unwrap();
        assert!(matches!(
            login.await.unwrap(),
            Err(Error::InvalidCredentials)
        ));
        assert!(s.ports.fake.0.lock().unwrap().sessions.is_empty());
    }

    #[tokio::test]
    async fn register_taken_email_commits_and_reports_commit_failure() {
        use std::sync::atomic::AtomicUsize;

        let mut s = harness();
        let calls = Arc::new(AtomicUsize::new(0));
        s.hasher.on_start = Some(Arc::new({
            let calls = calls.clone();
            move || {
                calls.fetch_add(1, Ordering::SeqCst);
            }
        }));

        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("provisional-pw"),
        )
        .await
        .unwrap();
        s.flush_email().await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let state_before = promotion_state(&s);
        let mail_before = s.ports.email.messages().await.len();

        // When committing the outer transaction fails after savepoint rollback,
        // register must report the error rather than returning Ok(()).
        s.ports.fake.0.lock().unwrap().fail_step = Some("commit");
        let before = calls.load(Ordering::SeqCst);
        let err = s
            .register(
                handle("mallory"),
                Email::parse("A@example.com").unwrap(),
                password("another-pw"),
            )
            .await
            .unwrap_err();
        assert_eq!(err, Error::Internal);
        assert_eq!(calls.load(Ordering::SeqCst) - before, 2);
        assert!(
            s.ports.fake.0.lock().unwrap().fail_step.is_none(),
            "commit must have been invoked on EmailTaken"
        );
        assert_eq!(promotion_state(&s), state_before);
        s.flush_email().await;
        assert_eq!(s.ports.email.messages().await.len(), mail_before);

        // When commit succeeds, EmailTaken returns Ok(()) without new rows or mail.
        let before = calls.load(Ordering::SeqCst);
        s.register(
            handle("mallory"),
            Email::parse("A@example.com").unwrap(),
            password("another-pw"),
        )
        .await
        .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst) - before, 2);
        assert_eq!(promotion_state(&s), state_before);
        s.flush_email().await;
        assert_eq!(s.ports.email.messages().await.len(), mail_before);
    }

    #[tokio::test]
    async fn verify_email_verified_prefilter_skips_locks_and_locked_recheck_guards_races() {
        use std::sync::atomic::AtomicUsize;

        let mut s = harness();
        let calls = Arc::new(AtomicUsize::new(0));
        s.hasher.on_start = Some(Arc::new({
            let calls = calls.clone();
            move || {
                calls.fetch_add(1, Ordering::SeqCst);
            }
        }));

        s.register(
            handle("alice"),
            Email::parse("a@example.com").unwrap(),
            password("provisional-pw"),
        )
        .await
        .unwrap();
        let code = last_verify_code(&s).await;
        s.verify_email("a@example.com", &code, "chosen-verify-pw", None)
            .await
            .unwrap();

        // Already-verified account: prefiltered before opening a transaction/lock,
        // still executes 1 dummy Argon2 check and returns InvalidCode.
        let begins_before = s.ports.fake.0.lock().unwrap().begins.load(Ordering::SeqCst);
        let calls_before = calls.load(Ordering::SeqCst);
        assert_eq!(
            s.verify_email("a@example.com", &code, "chosen-verify-pw-2", None)
                .await,
            Err(Error::InvalidCode)
        );
        assert_eq!(
            s.ports.fake.0.lock().unwrap().begins.load(Ordering::SeqCst),
            begins_before,
            "verified accounts must be filtered before opening a transaction/lock"
        );
        assert_eq!(calls.load(Ordering::SeqCst) - calls_before, 1);

        // Deleted account: also prefiltered before transaction/lock with 1 dummy check.
        s.register(
            handle("bob"),
            Email::parse("b@example.com").unwrap(),
            password("provisional-pw"),
        )
        .await
        .unwrap();
        let bob_code = last_verify_code(&s).await;
        s.ports.fake.0.lock().unwrap().users[1].record.deleted_at = Some(s.now());
        let begins_before = s.ports.fake.0.lock().unwrap().begins.load(Ordering::SeqCst);
        let calls_before = calls.load(Ordering::SeqCst);
        assert_eq!(
            s.verify_email("b@example.com", &bob_code, "chosen-verify-pw-2", None)
                .await,
            Err(Error::InvalidCode)
        );
        assert_eq!(
            s.ports.fake.0.lock().unwrap().begins.load(Ordering::SeqCst),
            begins_before
        );
        assert_eq!(calls.load(Ordering::SeqCst) - calls_before, 1);

        // Lookup-pending -> concurrent promotion -> lock acquisition: locked recheck
        // catches the concurrent verification and returns InvalidCode with 1 dummy hash.
        for concurrent in ["verify", "delete"] {
            let s = Arc::new(harness());
            s.register(
                handle("race_u"),
                Email::parse("race@example.com").unwrap(),
                password("provisional-pw"),
            )
            .await
            .unwrap();
            let race_code = last_verify_code(&s).await;
            let reached = Arc::new(tokio::sync::Notify::new());
            let resume = Arc::new(tokio::sync::Notify::new());
            s.ports.fake.0.lock().unwrap().pause_begin = Some((reached.clone(), resume.clone()));
            let task = tokio::spawn({
                let s = s.clone();
                let race_code = race_code.clone();
                async move {
                    s.verify_email("race@example.com", &race_code, "loser-pw-123", None)
                        .await
                }
            });
            reached.notified().await;
            if concurrent == "verify" {
                s.verify_email("race@example.com", &race_code, "winner-pw-123", None)
                    .await
                    .unwrap();
            } else {
                s.ports.fake.0.lock().unwrap().users[0].record.deleted_at = Some(s.now());
            }
            let before_resume = promotion_state(&s);
            resume.notify_one();
            assert_eq!(
                task.await.unwrap(),
                Err(Error::InvalidCode),
                "concurrent={concurrent}"
            );
            assert_eq!(
                promotion_state(&s),
                before_resume,
                "concurrent={concurrent}"
            );
        }
    }
}

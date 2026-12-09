//! Account orchestration. Session operations share one mutex across HTTP awaits:
//! a single-use refresh token cannot be replayed by concurrent commands.

/// Production relay-network adapter, wired only by EngineRuntime.
pub mod network;
/// Account transport contract; the application service depends only on this port.
pub mod ports;
/// Secure-storage DTOs and credential-free identity/event contracts.
pub mod session;

use crate::CoreError;
use ports::AccountApi;
use relay_domain::DeviceId;
use relay_protocol::http::*;
use session::{Session, SessionEvent, SessionIdentity, StoredSession};
use std::{fmt, future::Future};
use tokio::sync::{Mutex, watch};

/// Account use cases. Access credentials never leave this service's memory.
pub struct AccountService<A: AccountApi> {
    api: A,
    session: Mutex<Option<Session>>,
    events: watch::Sender<SessionEvent>,
}

impl<A: AccountApi> fmt::Debug for AccountService<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccountService { credentials: [REDACTED] }")
    }
}

impl<A: AccountApi> AccountService<A> {
    /// Inject an adapter (or fake). No runtime or network tasks are created here.
    pub fn new(api: A) -> Self {
        let (events, _) = watch::channel(SessionEvent::SignedOut);
        Self {
            api,
            session: Mutex::new(None),
            events,
        }
    }

    /// Subscribe to the latest session, including the current value on reattach.
    pub fn session_stream(&self) -> watch::Receiver<SessionEvent> {
        self.events.subscribe()
    }

    /// Request registration and verification email; server owns field policy.
    pub async fn register(
        &self,
        handle: String,
        email: String,
        password: String,
    ) -> Result<(), CoreError> {
        self.api
            .register(RegisterRequest {
                handle,
                email,
                password,
            })
            .await
    }
    /// Verify an email with a six-digit code; failures collapse to `invalid_code`.
    pub async fn verify_email(&self, email: String, code: String) -> Result<(), CoreError> {
        self.api
            .verify_email(VerifyEmailRequest { email, code })
            .await
    }
    /// Ask for a new verification code; the server never reveals whether the account exists.
    pub async fn resend_verification(&self, email: String) -> Result<(), CoreError> {
        self.api
            .resend_verification(VerifyEmailResendRequest { email })
            .await
    }
    /// Read the signed-in user's own handle and email through `GET /v1/me`.
    pub async fn me(&self) -> Result<MeResponse, CoreError> {
        let mut session = self.session.lock().await;
        self.authenticated(&mut session, |access| self.api.me(access))
            .await
    }
    /// Log in and return the refresh credential exclusively for secure storage.
    pub async fn login(
        &self,
        handle: String,
        password: String,
        platform: String,
        device_name: Option<String>,
    ) -> Result<StoredSession, CoreError> {
        if !matches!(platform.as_str(), "android" | "ios") {
            return Err(CoreError::InvalidInput);
        }
        let mut session = self.session.lock().await;
        let next: Session = self
            .api
            .login(LoginRequest {
                handle,
                password,
                device: DeviceInfo {
                    platform,
                    name: device_name,
                },
            })
            .await?
            .into();
        let stored = next.stored.clone();
        *session = Some(next);
        self.events
            .send_replace(SessionEvent::Rotated(stored.clone()));
        Ok(stored)
    }
    /// Restore by rotating a secure-storage credential, never by trusting its IDs.
    /// Server validates the refresh token and ownership of device-revoke targets.
    /// Transient failures retain the credential for a later authenticated retry.
    pub async fn restore(&self, stored: StoredSession) -> Result<StoredSession, CoreError> {
        if stored.refresh_token.is_empty() {
            return Err(CoreError::InvalidInput);
        }
        let mut session = self.session.lock().await;
        *session = Some(Session {
            access_token: String::new(),
            stored,
        });
        self.refresh(&mut session).await?;
        Ok(session.as_ref().ok_or(CoreError::Internal)?.stored.clone())
    }
    /// Read the signed-in identity without exporting tokens or making a request.
    pub async fn whoami(&self) -> Result<SessionIdentity, CoreError> {
        Ok(self
            .session
            .lock()
            .await
            .as_ref()
            .ok_or(CoreError::NotSignedIn)?
            .stored
            .identity())
    }
    /// List active devices, refreshing and retrying authorization once.
    pub async fn list_devices(&self) -> Result<DeviceListResponse, CoreError> {
        let mut session = self.session.lock().await;
        self.authenticated(&mut session, |access| self.api.list_devices(access))
            .await
    }
    /// Revoke an owned device; revoking this device also clears local credentials.
    pub async fn revoke_device(&self, id: DeviceId) -> Result<(), CoreError> {
        let mut session = self.session.lock().await;
        self.authenticated(&mut session, |access| self.api.revoke_device(access, id))
            .await?;
        if session.as_ref().is_some_and(|s| s.stored.device_id == id) {
            self.sign_out(&mut session);
        }
        Ok(())
    }
    /// Resolve a verified handle through the authenticated API.
    pub async fn lookup(&self, handle: String) -> Result<UserLookupResponse, CoreError> {
        let mut session = self.session.lock().await;
        self.authenticated(&mut session, |access| {
            self.api.lookup(access, handle.clone())
        })
        .await
    }
    /// Revoke the current device; already revoked or absent still signs out locally.
    pub async fn logout(&self) -> Result<(), CoreError> {
        let mut session = self.session.lock().await;
        let Some(current) = session.as_ref() else {
            self.sign_out(&mut session);
            return Ok(());
        };
        let id = current.stored.device_id;
        let result = self
            .authenticated(&mut session, |access| self.api.revoke_device(access, id))
            .await;
        match result {
            Ok(())
            | Err(CoreError::Api(
                HttpErrorCode::Unauthorized | HttpErrorCode::NotFound | HttpErrorCode::TokenReused,
            )) => {
                self.sign_out(&mut session);
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
    /// Request a reset email with the server's non-enumerating response.
    pub async fn forgot_password(&self, email: String) -> Result<(), CoreError> {
        self.api
            .forgot_password(PasswordResetRequest { email })
            .await
    }
    /// Consume a reset code and replace the server credential.
    pub async fn reset_password(
        &self,
        email: String,
        code: String,
        new_password: String,
    ) -> Result<(), CoreError> {
        self.api
            .reset_password(PasswordResetConfirm {
                email,
                code,
                new_password,
            })
            .await
    }

    pub(crate) async fn access_token(
        &self,
        identity: SessionIdentity,
    ) -> Result<String, CoreError> {
        let session = self.session.lock().await;
        let current = session
            .as_ref()
            .filter(|s| s.stored.identity() == identity)
            .ok_or(CoreError::NotSignedIn)?;
        Ok(current.access_token.clone())
    }

    pub(crate) async fn force_refresh(&self, identity: SessionIdentity) -> Result<(), CoreError> {
        let mut session = self.session.lock().await;
        if !session
            .as_ref()
            .is_some_and(|s| s.stored.identity() == identity)
        {
            return Err(CoreError::NotSignedIn);
        }
        self.refresh(&mut session).await
    }

    pub(crate) async fn clear_if(&self, identity: SessionIdentity) {
        let mut session = self.session.lock().await;
        if session
            .as_ref()
            .is_some_and(|s| s.stored.identity() == identity)
        {
            self.sign_out(&mut session);
        }
    }

    pub(crate) async fn with_session_access<T, F: Future<Output = Result<T, CoreError>>>(
        &self,
        identity: SessionIdentity,
        operation: impl Fn(String) -> F,
    ) -> Result<T, CoreError> {
        let mut session = self.session.lock().await;
        if !session
            .as_ref()
            .is_some_and(|s| s.stored.identity() == identity)
        {
            return Err(CoreError::NotSignedIn);
        }
        self.authenticated(&mut session, operation).await
    }

    pub(crate) async fn with_access<T, F: Future<Output = Result<T, CoreError>>>(
        &self,
        operation: impl Fn(String) -> F,
    ) -> Result<T, CoreError> {
        self.authenticated(&mut *self.session.lock().await, operation)
            .await
    }

    async fn authenticated<T, F: Future<Output = Result<T, CoreError>>>(
        &self,
        session: &mut Option<Session>,
        operation: impl Fn(String) -> F,
    ) -> Result<T, CoreError> {
        let access = session
            .as_ref()
            .ok_or(CoreError::NotSignedIn)?
            .access_token
            .clone();
        let mut result = operation(access).await;
        if result.as_ref().err() == Some(&CoreError::Api(HttpErrorCode::Unauthorized)) {
            self.refresh(session).await?;
            result = operation(
                session
                    .as_ref()
                    .ok_or(CoreError::NotSignedIn)?
                    .access_token
                    .clone(),
            )
            .await;
        }
        if matches!(
            result,
            Err(CoreError::Api(
                HttpErrorCode::Unauthorized | HttpErrorCode::TokenReused
            ))
        ) {
            self.sign_out(session);
        }
        result
    }

    async fn refresh(&self, session: &mut Option<Session>) -> Result<(), CoreError> {
        let current = session.as_ref().ok_or(CoreError::NotSignedIn)?;
        let result = self
            .api
            .refresh(RefreshRequest {
                refresh_token: current.stored.refresh_token.clone(),
            })
            .await;
        match result {
            Ok(next) => {
                let current = session.as_mut().ok_or(CoreError::Internal)?;
                current.access_token = next.access_token;
                current.stored.refresh_token = next.refresh_token;
                self.events
                    .send_replace(SessionEvent::Rotated(current.stored.clone()));
                Ok(())
            }
            Err(error) => {
                if matches!(
                    error,
                    CoreError::Api(
                        HttpErrorCode::Unauthorized
                            | HttpErrorCode::TokenReused
                            | HttpErrorCode::InvalidToken
                    )
                ) {
                    self.sign_out(session);
                }
                Err(error)
            }
        }
    }

    pub(crate) async fn clear(&self) {
        self.sign_out(&mut *self.session.lock().await);
    }

    fn sign_out(&self, session: &mut Option<Session>) {
        *session = None;
        self.events.send_replace(SessionEvent::SignedOut);
    }
}

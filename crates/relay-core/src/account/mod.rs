//! Account orchestration. Session operations share one mutex across HTTP awaits:
//! a single-use refresh token cannot be replayed by concurrent commands.

/// Production relay-network adapter, wired only by EngineRuntime.
pub mod network;
/// Account transport contract; the application service depends only on this port.
pub mod ports;
/// Secure-storage DTOs and credential-free identity/event contracts.
pub mod session;

use crate::{CoreError, chat::local_drafts::LocalDrafts};
use ports::AccountApi;
use relay_domain::{Clock, DeviceId, SessionId, SystemClock, UserId};
use relay_protocol::http::*;
use session::{
    Session, SessionEvent, SessionGeneration, SessionIdentity, SessionSnapshot, SessionStamp,
    SpentTokens, StoredSession,
};
use std::{collections::HashMap, fmt, future::Future};
use tokio::sync::{Mutex, MutexGuard, watch};
use tokio_util::sync::CancellationToken;

/// Whether the server confirmed account deletion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletionOutcome {
    /// Deletion was confirmed and the local session ended.
    Deleted,
    /// The server could not confirm the outcome.
    Unknown,
}

/// Runs a future unless `cancel` fires first, returning `None` on cancellation.
pub(crate) async fn run_cancellable<T, F: Future<Output = T>>(
    cancel: Option<&CancellationToken>,
    future: F,
) -> Option<T> {
    match cancel {
        Some(token) => tokio::select! {
            biased;
            _ = token.cancelled() => None,
            value = future => Some(value),
        },
        None => Some(future.await),
    }
}

/// Account use cases. Access credentials never leave this service's memory.
pub struct AccountService<A: AccountApi> {
    api: A,
    session: Mutex<Option<Session>>,
    events: watch::Sender<SessionEvent>,
    identities: watch::Sender<SessionSnapshot>,
    restoring: std::sync::Mutex<bool>,
    /// Signed-out accounts whose cached `/me` is not yet deleted. While this process lives, a wake
    /// or an open retries, and `ChatRuntime::get` deletes it before returning that account's service.
    /// Limit (ADR-031): memory-only, as on `main`. If the process exits first, the value stays in
    /// that account's encrypted database, readable only with an active session of that account.
    pending_me_clear: std::sync::Mutex<HashMap<UserId, SessionGeneration>>,
    /// End of each user's current limit on sends. It outlives a sync driver, and the user
    /// finds it again after another one was signed in. Memory only (PRO-018).
    pub(crate) send_pause:
        std::sync::Arc<std::sync::Mutex<HashMap<UserId, crate::chat::sync_driver::PauseUntil>>>,
    /// End of the current limit on new connections. The server counts those per address, so
    /// it holds for every user of this engine. Memory only (PRO-018).
    pub(crate) connect_pause:
        std::sync::Arc<std::sync::Mutex<Option<crate::chat::sync_driver::PauseUntil>>>,
    /// Where a sign-out finds the drafts it removes first (ADR-061).
    drafts: LocalDrafts,
    /// The session whose sign-out has begun, noted before its local part is written.
    ending: std::sync::Mutex<Option<SessionGeneration>>,
    clock: Box<dyn Clock + Send + Sync>,
}

struct RestoreGuard<'a>(&'a std::sync::Mutex<bool>);

impl Drop for RestoreGuard<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = false;
    }
}

/// A sign-out that waits for its local part. If it is dropped meanwhile, the session ends
/// anyway, because its mark may be written already.
struct SigningOut<'a, A: AccountApi> {
    account: &'a AccountService<A>,
    session: Option<&'a mut Option<Session>>,
}

impl<A: AccountApi> SigningOut<'_, A> {
    fn finish(mut self) -> Option<Session> {
        self.session
            .take()
            .and_then(|session| self.account.end_session(session))
    }
}

impl<A: AccountApi> Drop for SigningOut<'_, A> {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            self.account.end_session(session);
        }
    }
}

impl<A: AccountApi> fmt::Debug for AccountService<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccountService { credentials: [REDACTED] }")
    }
}

impl<A: AccountApi> AccountService<A> {
    /// Inject an adapter (or fake). No runtime or network tasks are created here.
    pub fn new(api: A) -> Self {
        Self::with_clock(api, SystemClock)
    }

    /// Inject the wall clock used to translate server expiry into a monotonic deadline.
    pub fn with_clock(api: A, clock: impl Clock + Send + Sync + 'static) -> Self {
        let (events, _) = watch::channel(SessionEvent::SignedOut);
        let (identities, _) = watch::channel(SessionSnapshot::SignedOut {
            generation: SessionGeneration::next(),
        });
        Self {
            api,
            session: Mutex::new(None),
            events,
            identities,
            restoring: std::sync::Mutex::new(false),
            pending_me_clear: std::sync::Mutex::new(HashMap::new()),
            send_pause: Default::default(),
            connect_pause: Default::default(),
            drafts: LocalDrafts::default(),
            ending: std::sync::Mutex::new(None),
            clock: Box::new(clock),
        }
    }

    /// Without this, a sign-out has no drafts to remove.
    pub(crate) fn with_local_drafts(mut self, drafts: LocalDrafts) -> Self {
        self.drafts = drafts;
        self
    }

    /// Whether `stamp` is signed in and no sign-out of it has begun. Only then may the mark
    /// of an earlier, interrupted sign-out be removed (ADR-061).
    pub(crate) fn may_begin(&self, stamp: SessionStamp) -> bool {
        let ending = *self.ending.lock().unwrap_or_else(|e| e.into_inner());
        ending != Some(stamp.generation) && self.session_snapshot().active() == Some(stamp)
    }

    /// Subscribe to the latest session, including the current value on reattach.
    pub fn session_stream(&self) -> watch::Receiver<SessionEvent> {
        self.events.subscribe()
    }

    /// Internal identity stream updated on every session change (login, restore,
    /// replacement, or sign-out), carrying the session generation while ignoring
    /// token rotations.
    pub(crate) fn identity_stream(&self) -> watch::Receiver<SessionSnapshot> {
        self.identities.subscribe()
    }

    /// Current internal session snapshot without advancing any subscriber cursor.
    pub(crate) fn session_snapshot(&self) -> SessionSnapshot {
        *self.identities.borrow()
    }

    /// Signed-in identity and generation under the session lock.
    pub(crate) async fn session_stamp(&self) -> Result<SessionStamp, CoreError> {
        self.session
            .lock()
            .await
            .as_ref()
            .map(Session::stamp)
            .ok_or(CoreError::NotSignedIn)
    }

    /// Credential-free session stamp, waiting for an in-progress restore to finish.
    pub async fn active_stamp(&self) -> Result<SessionStamp, CoreError> {
        let snapshot = {
            let restoring = self.restoring.lock().unwrap_or_else(|e| e.into_inner());
            if *restoring {
                None
            } else {
                Some(self.session_snapshot())
            }
        };
        match snapshot {
            Some(snapshot) => snapshot.active().ok_or(CoreError::NotSignedIn),
            None => self.session_stamp().await,
        }
    }

    pub(crate) fn pending_me_clears(&self) -> Vec<(UserId, SessionGeneration)> {
        self.pending_me_clear
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(&user_id, &generation)| (user_id, generation))
            .collect()
    }

    pub(crate) fn pending_me_clear_for(&self, user_id: UserId) -> Option<SessionGeneration> {
        self.pending_me_clear
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&user_id)
            .copied()
    }

    pub(crate) fn complete_me_clear(&self, user_id: UserId, generation: SessionGeneration) {
        let mut pending = self
            .pending_me_clear
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if pending.get(&user_id) == Some(&generation) {
            pending.remove(&user_id);
        }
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
    /// Verify an email and choose a password and optional replacement handle.
    pub async fn verify_email(
        &self,
        email: String,
        code: String,
        new_password: String,
        handle: Option<String>,
    ) -> Result<(), CoreError> {
        self.api
            .verify_email(VerifyEmailRequest {
                email,
                code,
                new_password,
                handle,
            })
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
    /// Read `/v1/me` only if `expected` is still the active session.
    pub(crate) async fn me_for(&self, expected: SessionStamp) -> Result<MeResponse, CoreError> {
        self.with_session_access(expected, |access| self.api.me(access))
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
        let response = self
            .api
            .login(LoginRequest {
                handle,
                password,
                device: DeviceInfo {
                    platform,
                    name: device_name,
                },
            })
            .await?;
        let next = Session::new(response, self.clock.now().0);
        let stamp = next.stamp();
        let stored = next.stored.clone();
        {
            let _guard = self.restoring.lock().unwrap_or_else(|e| e.into_inner());
            *session = Some(next);
            self.identities.send_replace(SessionSnapshot::Active(stamp));
        }
        self.events
            .send_replace(SessionEvent::Rotated(stored.clone()));
        Ok(stored)
    }
    /// Restore by rotating a secure-storage credential, never by trusting its IDs.
    /// Server validates the refresh token and ownership of device-revoke targets.
    /// Transient failures retain a provisional session and return `Ok(stored)` with
    /// no `SessionEvent`, leaving rotation to the sync driver or next call.
    ///
    /// A caller can have read its credential before this engine rotated it, and
    /// presenting a used token revokes the family (ADR-017). So when the held session
    /// has the same identity and remembers spending the supplied token, the held token
    /// is presented instead. Any other token is presented as supplied, including a used
    /// one that is no longer remembered; the server decides.
    ///
    /// The credential must belong to the configured server: it names no issuer, so the
    /// caller checks that (ADR-033).
    pub async fn restore(&self, stored: StoredSession) -> Result<StoredSession, CoreError> {
        if stored.refresh_token.is_empty() {
            return Err(CoreError::InvalidInput);
        }
        let mut session = self.session.lock().await;
        {
            let mut restoring = self.restoring.lock().unwrap_or_else(|e| e.into_inner());
            // No await until the session is set again: cancellation must not lose it.
            let (stored, spent) = match session.take() {
                Some(held) if held.stored.identity() == stored.identity() => {
                    let known = held.spent.contains(&stored.refresh_token);
                    (if known { held.stored } else { stored }, held.spent)
                }
                _ => (stored, SpentTokens::default()),
            };
            let next = Session {
                generation: SessionGeneration::next(),
                access_token: String::new(),
                access_expires_at: String::new(),
                refresh_at: None,
                stored,
                spent,
            };
            let stamp = next.stamp();
            *session = Some(next);
            *restoring = true;
            self.identities.send_replace(SessionSnapshot::Active(stamp));
        }
        let _restore = RestoreGuard(&self.restoring);
        match self.refresh(&mut session).await {
            Ok(()) => {}
            Err(error) if error.is_transient() => {}
            Err(error) => return Err(error),
        }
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
    /// Delete the signed-in account, ending the local session only on confirmation.
    pub async fn delete_account(&self, password: String) -> Result<DeletionOutcome, CoreError> {
        let mut session = self.session.lock().await;
        let status = self
            .authenticated(&mut session, |access| {
                self.api.delete_account(
                    access,
                    AccountDeletionRequest {
                        password: password.clone(),
                    },
                )
            })
            .await?;
        match status {
            AccountDeletionStatus::Deleted => {
                self.sign_out(&mut session).await;
                Ok(DeletionOutcome::Deleted)
            }
            AccountDeletionStatus::InProgress => Ok(DeletionOutcome::Unknown),
        }
    }
    /// Revoke an owned device; revoking this device also clears local credentials.
    pub async fn revoke_device(&self, id: DeviceId) -> Result<(), CoreError> {
        let mut session = self.session.lock().await;
        self.authenticated(&mut session, |access| self.api.revoke_device(access, id))
            .await?;
        if session.as_ref().is_some_and(|s| s.stored.device_id == id) {
            self.sign_out(&mut session).await;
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
    /// Sign out locally before attempting remote revocation, even if it fails.
    pub async fn logout(&self) -> Result<(), CoreError> {
        self.end_and_revoke(self.session.lock().await).await
    }
    /// [`Self::logout`] for the session the caller means. A late call for one that has ended
    /// must not reach the next: with another session signed in, it is `NotSignedIn` and
    /// nothing is done. With none, there is nothing left to do.
    pub async fn logout_session(&self, session_id: SessionId) -> Result<(), CoreError> {
        let session = self.session.lock().await;
        if session
            .as_ref()
            .is_some_and(|s| s.stored.session_id != session_id)
        {
            return Err(CoreError::NotSignedIn);
        }
        self.end_and_revoke(session).await
    }
    async fn end_and_revoke(
        &self,
        mut session: MutexGuard<'_, Option<Session>>,
    ) -> Result<(), CoreError> {
        let current = self.sign_out(&mut session).await;
        drop(session);
        let Some(current) = current else {
            return Ok(());
        };
        let device = current.stored.device_id;
        let mut result = self.api.revoke_device(current.access_token, device).await;
        if result == Err(CoreError::Api(HttpErrorCode::Unauthorized)) {
            // Expired access: rotate once privately. The new credentials are never
            // published, so the platform cannot persist a signed-out session. The session
            // is already gone, so the token used here is not remembered as spent.
            result = match self
                .api
                .refresh(RefreshRequest {
                    refresh_token: current.stored.refresh_token,
                })
                .await
            {
                Ok(next) => self.api.revoke_device(next.access_token, device).await,
                Err(error) => Err(error),
            };
        }
        match result {
            Ok(())
            | Err(CoreError::Api(
                HttpErrorCode::Unauthorized
                | HttpErrorCode::NotFound
                | HttpErrorCode::TokenReused
                | HttpErrorCode::InvalidToken,
            )) => Ok(()),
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

    /// Serializes a local taste operation with sign-out and session replacement.
    pub(crate) async fn taste_store<T: Send + 'static>(
        &self,
        expected: SessionStamp,
        store: &crate::StoreHandle,
        operation: impl FnOnce(&mut relay_storage::Store) -> Result<T, relay_storage::StorageError>
        + Send
        + 'static,
    ) -> Result<T, CoreError> {
        let session = self.session.lock().await;
        if !session.as_ref().is_some_and(|s| s.stamp() == expected) || !self.may_begin(expected) {
            return Err(CoreError::NotSignedIn);
        }
        let result = store.run(operation).await;
        drop(session);
        result
    }

    pub(crate) async fn access_token(&self, expected: SessionStamp) -> Result<String, CoreError> {
        let session = self.session.lock().await;
        let current = session
            .as_ref()
            .filter(|s| s.stamp() == expected)
            .ok_or(CoreError::NotSignedIn)?;
        Ok(current.access_token.clone())
    }

    pub(crate) async fn refresh_at(
        &self,
        expected: SessionStamp,
    ) -> Result<Option<tokio::time::Instant>, CoreError> {
        let session = self.session.lock().await;
        Ok(session
            .as_ref()
            .filter(|s| s.stamp() == expected)
            .ok_or(CoreError::NotSignedIn)?
            .refresh_at)
    }

    pub(crate) async fn force_refresh(&self, expected: SessionStamp) -> Result<(), CoreError> {
        let mut session = self.session.lock().await;
        if !session.as_ref().is_some_and(|s| s.stamp() == expected) {
            return Err(CoreError::NotSignedIn);
        }
        self.refresh(&mut session).await
    }

    /// Refreshes `expected` atomically under the session lock only if the current access token
    /// still matches `used_access` (or `used_access` is `None`). If another task rotated the
    /// session since `used_access` was read, returns that newer access token without spending
    /// another refresh. Once the HTTPS refresh starts, it finishes and publishes before
    /// cancellation exits (`CE-042`).
    pub(crate) async fn refresh_if_access_unchanged(
        &self,
        expected: SessionStamp,
        used_access: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Option<String>, CoreError> {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        let Some(mut session) = run_cancellable(Some(cancel), self.session.lock()).await else {
            return Ok(None);
        };
        let current = session
            .as_ref()
            .filter(|s| s.stamp() == expected)
            .ok_or(CoreError::NotSignedIn)?;
        if !current.access_token.is_empty()
            && used_access.is_some_and(|used| used != current.access_token)
        {
            return Ok(Some(current.access_token.clone()));
        }
        if cancel.is_cancelled() {
            return Ok(None);
        }
        self.refresh(&mut session).await?;
        Ok(Some(
            session
                .as_ref()
                .filter(|s| s.stamp() == expected)
                .ok_or(CoreError::NotSignedIn)?
                .access_token
                .clone(),
        ))
    }

    pub(crate) async fn clear_if(&self, expected: SessionStamp) {
        let mut session = self.session.lock().await;
        if session.as_ref().is_some_and(|s| s.stamp() == expected) {
            self.sign_out(&mut session).await;
        }
    }

    pub(crate) async fn with_session_access<T, F: Future<Output = Result<T, CoreError>>>(
        &self,
        expected: SessionStamp,
        operation: impl Fn(String) -> F,
    ) -> Result<T, CoreError> {
        self.with_session_access_cancellable(expected, None, operation)
            .await?
            .ok_or(CoreError::Internal)
    }

    pub(crate) async fn with_session_access_cancellable<
        T,
        F: Future<Output = Result<T, CoreError>>,
    >(
        &self,
        expected: SessionStamp,
        cancel: Option<&CancellationToken>,
        operation: impl Fn(String) -> F,
    ) -> Result<Option<T>, CoreError> {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            return Ok(None);
        }
        let Some(mut session) = run_cancellable(cancel, self.session.lock()).await else {
            return Ok(None);
        };
        if !session.as_ref().is_some_and(|s| s.stamp() == expected) {
            return Err(CoreError::NotSignedIn);
        }
        self.authenticated_inner(&mut session, cancel, operation)
            .await
    }

    /// An authorized request for `user` only: with any other session nothing is sent.
    pub(crate) async fn with_user_access<T, F: Future<Output = Result<T, CoreError>>>(
        &self,
        user: UserId,
        operation: impl Fn(String) -> F,
    ) -> Result<T, CoreError> {
        let mut session = self.session.lock().await;
        if session.as_ref().is_none_or(|s| s.stored.user_id != user) {
            return Err(CoreError::NotSignedIn);
        }
        self.authenticated(&mut session, operation).await
    }

    async fn authenticated<T, F: Future<Output = Result<T, CoreError>>>(
        &self,
        session: &mut Option<Session>,
        operation: impl Fn(String) -> F,
    ) -> Result<T, CoreError> {
        self.authenticated_inner(session, None, operation)
            .await?
            .ok_or(CoreError::Internal)
    }

    async fn authenticated_inner<T, F: Future<Output = Result<T, CoreError>>>(
        &self,
        session: &mut Option<Session>,
        cancel: Option<&CancellationToken>,
        operation: impl Fn(String) -> F,
    ) -> Result<Option<T>, CoreError> {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            return Ok(None);
        }
        let access = session
            .as_ref()
            .ok_or(CoreError::NotSignedIn)?
            .access_token
            .clone();
        let Some(mut result) = run_cancellable(cancel, operation(access)).await else {
            return Ok(None);
        };
        if result.as_ref().err() == Some(&CoreError::Api(HttpErrorCode::Unauthorized)) {
            if cancel.is_some_and(CancellationToken::is_cancelled) {
                return Ok(None);
            }
            // Complete an already-started single-use refresh so replacement credentials
            // commit and publish before cancellation stops further requests.
            self.refresh(session).await?;
            if cancel.is_some_and(CancellationToken::is_cancelled) {
                return Ok(None);
            }
            let access = session
                .as_ref()
                .ok_or(CoreError::NotSignedIn)?
                .access_token
                .clone();
            let Some(retried) = run_cancellable(cancel, operation(access)).await else {
                return Ok(None);
            };
            result = retried;
        }
        if matches!(
            result,
            Err(CoreError::Api(
                HttpErrorCode::Unauthorized | HttpErrorCode::TokenReused
            ))
        ) {
            self.sign_out(session).await;
        }
        result.map(Some)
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
                // Every rotation of a live session passes here; only `logout` refreshes
                // apart from it, after the session has ended.
                let used = std::mem::replace(&mut current.stored.refresh_token, next.refresh_token);
                current.spent.remember(used);
                current.access_expires_at = next.access_expires_at;
                current.refresh_at =
                    session::refresh_deadline(&current.access_expires_at, self.clock.now().0);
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
                    self.sign_out(session).await;
                }
                Err(error)
            }
        }
    }

    /// Forgets the session because the engine stops. That is no sign-out: the drafts stay.
    pub(crate) async fn clear(&self) {
        self.end_session(&mut *self.session.lock().await);
    }

    #[cfg(test)]
    pub(crate) fn lock_session_blocking(&self) -> impl Drop + '_ {
        self.session.blocking_lock()
    }

    /// Every real sign-out. The drafts go first, before anyone can see that the session
    /// ended: whoever stops the app after that and restores the same session finds none
    /// (ADR-061).
    async fn sign_out(&self, session: &mut Option<Session>) -> Option<Session> {
        let stamp = session.as_ref().map(Session::stamp);
        let signing_out = SigningOut {
            account: self,
            session: Some(session),
        };
        if let Some(stamp) = stamp {
            *self.ending.lock().unwrap_or_else(|e| e.into_inner()) = Some(stamp.generation);
            self.drafts.end_session(stamp.identity).await;
        }
        signing_out.finish()
    }

    /// Ends the session in memory and reports it.
    fn end_session(&self, session: &mut Option<Session>) -> Option<Session> {
        if let Some(prev) = session.as_ref() {
            self.pending_me_clear
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(prev.stored.user_id, prev.generation);
        }
        let prev = {
            let _guard = self.restoring.lock().unwrap_or_else(|e| e.into_inner());
            let prev = session.take();
            self.identities.send_replace(SessionSnapshot::SignedOut {
                generation: SessionGeneration::next(),
            });
            prev
        };
        self.events.send_replace(SessionEvent::SignedOut);
        prev
    }
}

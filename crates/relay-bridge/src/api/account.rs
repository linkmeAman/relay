//! Credential DTOs are consumed only by the secure-storage service; identity,
//! devices, and lookup DTOs are safe to map into feature UI state.
#![forbid(unsafe_code)]
use super::{BridgeError, guard_async};
use crate::frb_generated::StreamSink;
use flutter_rust_bridge::frb;
use relay_core::{AccountService, CoreError, EngineRuntime, NetworkAccountApi};
use std::{fmt, sync::Arc};

/// Persistent credential DTO. Never include it in UI providers or diagnostics.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredSession {
    /// Owning user, as a UUID string.
    pub user_id: String,
    /// Device this session belongs to.
    pub device_id: String,
    /// Session the refresh token was issued for.
    pub session_id: String,
    /// Opaque refresh token; store only in platform secure storage (SEC-001).
    pub refresh_token: String,
}

impl fmt::Debug for StoredSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StoredSession { refresh_token: [REDACTED] }")
    }
}
impl From<relay_core::StoredSession> for StoredSession {
    fn from(s: relay_core::StoredSession) -> Self {
        Self {
            user_id: s.user_id.to_string(),
            device_id: s.device_id.to_string(),
            session_id: s.session_id.to_string(),
            refresh_token: s.refresh_token,
        }
    }
}
impl TryFrom<StoredSession> for relay_core::StoredSession {
    type Error = CoreError;
    fn try_from(s: StoredSession) -> Result<Self, Self::Error> {
        Ok(Self {
            user_id: s.user_id.parse().map_err(|_| CoreError::InvalidInput)?,
            device_id: s.device_id.parse().map_err(|_| CoreError::InvalidInput)?,
            session_id: s.session_id.parse().map_err(|_| CoreError::InvalidInput)?,
            refresh_token: s.refresh_token,
        })
    }
}

/// Credential-free identity returned by whoami.
#[derive(Debug, Clone)]
pub struct Identity {
    /// Owning user, as a UUID string.
    pub user_id: String,
    /// Device the caller authenticated as.
    pub device_id: String,
    /// Session the caller authenticated as.
    pub session_id: String,
}

/// Active-device information returned by the server.
#[derive(Debug, Clone)]
pub struct Device {
    /// Device UUID issued for this login; a fresh login registers a new device.
    pub id: String,
    /// `android` or `ios`.
    pub platform: String,
    /// Operator-visible label, when the client supplied one.
    pub name: Option<String>,
    /// Server timestamp of device registration.
    pub created_at: String,
    /// Server timestamp of the latest successful login or refresh for the device.
    pub last_seen_at: Option<String>,
    /// Whether this device is the caller.
    pub current: bool,
}

/// The signed-in user's own identity from `GET /v1/me` (ADR-031).
#[derive(Clone)]
pub struct Me {
    /// User UUID.
    pub user_id: String,
    /// Verified, lowercased handle without the leading `@`.
    pub handle: String,
    /// Verified email address; excluded from `Debug` output (SEC-001).
    pub email: String,
}

impl fmt::Debug for Me {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Me { email: [REDACTED] }")
    }
}

/// Verified handle lookup; email is deliberately absent.
#[derive(Debug, Clone)]
pub struct User {
    /// User UUID of the matched account.
    pub user_id: String,
    /// Verified handle the lookup matched.
    pub handle: String,
}

/// Latest secure-storage state; the stream coalesces to one pending value.
#[derive(Debug, Clone)]
pub struct SessionEvent {
    /// Which transition produced this event.
    pub kind: SessionEventKind,
    /// Current credentials; absent after sign-out.
    pub session: Option<StoredSession>,
}

/// Discriminant for the flat DTO; avoids an additional Dart codegen dependency.
#[derive(Debug, Clone, Copy)]
pub enum SessionEventKind {
    /// The refresh token family rotated; replace stored credentials.
    Rotated,
    /// The session ended; clear stored credentials.
    SignedOut,
}

/// Whether deletion was confirmed by the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountDeletionResult {
    /// The account was deleted.
    Deleted,
    /// The outcome could not be confirmed.
    Unknown,
}

impl From<relay_core::DeletionOutcome> for AccountDeletionResult {
    fn from(value: relay_core::DeletionOutcome) -> Self {
        match value {
            relay_core::DeletionOutcome::Deleted => Self::Deleted,
            relay_core::DeletionOutcome::Unknown => Self::Unknown,
        }
    }
}

/// Confirm account deletion with the current password.
pub async fn account_delete(password: String) -> Result<AccountDeletionResult, BridgeError> {
    guard_async(async {
        let _switch = super::ACCOUNT_SWITCH.write().await;
        Ok(service()?.delete_account(password).await?.into())
    })
    .await
}

#[frb(ignore)]
fn service() -> Result<Arc<AccountService<NetworkAccountApi>>, BridgeError> {
    Ok(EngineRuntime::global()?.account()?)
}

/// Register and request the verification email.
pub async fn account_register(
    handle: String,
    email: String,
    password: String,
) -> Result<(), BridgeError> {
    guard_async(async { Ok(service()?.register(handle, email, password).await?) }).await
}
/// Verify the email with the six-digit code from the email (ADR-031).
pub async fn account_verify_email(
    email: String,
    code: String,
    new_password: String,
    handle: Option<String>,
) -> Result<(), BridgeError> {
    guard_async(async {
        Ok(service()?
            .verify_email(email, code, new_password, handle)
            .await?)
    })
    .await
}
/// Ask for a new verification code; the server never says whether the account exists.
pub async fn account_resend_verification(email: String) -> Result<(), BridgeError> {
    guard_async(async { Ok(service()?.resend_verification(email).await?) }).await
}
impl From<relay_core::Me> for Me {
    fn from(me: relay_core::Me) -> Self {
        Self {
            user_id: me.user_id.to_string(),
            handle: me.handle,
            email: me.email,
        }
    }
}

/// Read the signed-in user's own handle and email and refresh the local cache;
/// a changed value emits a `me` chat change (ADR-031).
pub async fn account_me() -> Result<Me, BridgeError> {
    guard_async(async {
        let _session = super::ACCOUNT_SWITCH.read().await;
        Ok(EngineRuntime::global()?.account_me().await?.into())
    })
    .await
}
/// The cached `/me` value from the encrypted store, with no network call (ADR-031).
pub async fn account_me_cached() -> Result<Option<Me>, BridgeError> {
    guard_async(async {
        let _session = super::ACCOUNT_SWITCH.read().await;
        let engine = EngineRuntime::global()?;
        let account = engine.account()?;
        let stamp = match account.active_stamp().await {
            Ok(stamp) => stamp,
            Err(CoreError::NotSignedIn) => {
                engine.require_chat_configured().await?;
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };
        let result = engine.account_me_cached().await;
        if account.active_stamp().await.ok() != Some(stamp) {
            return Err(CoreError::NotSignedIn.into());
        }
        Ok(result?.map(Into::into))
    })
    .await
}
/// Authenticate using platform/device configuration supplied at engine start.
pub async fn account_login(handle: String, password: String) -> Result<StoredSession, BridgeError> {
    guard_async(async {
        let _switch = super::ACCOUNT_SWITCH.write().await;
        let (platform, name) = EngineRuntime::global()?.device_info()?;
        Ok(service()?
            .login(handle, password, platform, name)
            .await?
            .into())
    })
    .await
}
/// Rotate a credential loaded from platform secure storage.
pub async fn account_restore(stored: StoredSession) -> Result<StoredSession, BridgeError> {
    guard_async(async {
        let _switch = super::ACCOUNT_SWITCH.write().await;
        Ok(service()?.restore(stored.try_into()?).await?.into())
    })
    .await
}
/// Read memory-only identity; no token crosses this boundary.
pub async fn account_whoami() -> Result<Identity, BridgeError> {
    guard_async(async {
        let s = service()?.whoami().await?;
        Ok(Identity {
            user_id: s.user_id.to_string(),
            device_id: s.device_id.to_string(),
            session_id: s.session_id.to_string(),
        })
    })
    .await
}
/// List the user's active devices.
pub async fn account_list_devices() -> Result<Vec<Device>, BridgeError> {
    guard_async(async {
        Ok(service()?
            .list_devices()
            .await?
            .devices
            .into_iter()
            .map(|d| Device {
                id: d.id.to_string(),
                platform: d.platform,
                name: d.name,
                created_at: d.created_at,
                last_seen_at: d.last_seen_at,
                current: d.current,
            })
            .collect())
    })
    .await
}
/// Revoke an owned device, clearing local state when it is the current device.
pub async fn account_revoke_device(id: String) -> Result<(), BridgeError> {
    guard_async(async {
        let _switch = super::ACCOUNT_SWITCH.write().await;
        Ok(service()?
            .revoke_device(id.parse().map_err(|_| CoreError::InvalidInput)?)
            .await?)
    })
    .await
}
/// Resolve a verified handle.
pub async fn account_lookup(handle: String) -> Result<User, BridgeError> {
    guard_async(async {
        let user = service()?.lookup(handle).await?;
        Ok(User {
            user_id: user.user_id.to_string(),
            handle: user.handle,
        })
    })
    .await
}
/// Revoke this device and sign out of the session named, including already-revoked sessions.
/// With another session signed in, it is refused with `not_signed_in` and nothing is done: a
/// late call must not end the next session.
pub async fn account_logout(session_id: String) -> Result<(), BridgeError> {
    guard_async(async {
        let session_id = session_id.parse().map_err(|_| CoreError::InvalidInput)?;
        let _switch = super::ACCOUNT_SWITCH.write().await;
        Ok(service()?.logout_session(session_id).await?)
    })
    .await
}
/// Request a password-reset email without revealing account existence.
pub async fn account_forgot_password(email: String) -> Result<(), BridgeError> {
    guard_async(async { Ok(service()?.forgot_password(email).await?) }).await
}
/// Confirm a password reset with the six-digit code from the email.
pub async fn account_reset_password(
    email: String,
    code: String,
    new_password: String,
) -> Result<(), BridgeError> {
    guard_async(async { Ok(service()?.reset_password(email, code, new_password).await?) }).await
}

/// The secure-storage service listens once; hot restart replaces the old listener.
/// It must persist every observed rotation before initiating further app actions.
pub async fn session_stream(sink: StreamSink<SessionEvent>) -> Result<(), BridgeError> {
    guard_async(async {
        let engine = EngineRuntime::global()?;
        let token = engine.replace_session_listener()?;
        let mut events = service()?.session_stream();
        loop {
            if token.is_cancelled() {
                return Ok(());
            }
            let event = match events.borrow_and_update().clone() {
                relay_core::SessionEvent::Rotated(s) => SessionEvent {
                    kind: SessionEventKind::Rotated,
                    session: Some(s.into()),
                },
                _ => SessionEvent {
                    kind: SessionEventKind::SignedOut,
                    session: None,
                },
            };
            if sink.add(event).is_err() {
                return Ok(());
            }
            tokio::select! {
                biased;
                _ = token.cancelled() => return Ok(()),
                changed = events.changed() => if changed.is_err() { return Ok(()); },
            }
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deletion_result_mapping() {
        assert_eq!(
            AccountDeletionResult::from(relay_core::DeletionOutcome::Deleted),
            AccountDeletionResult::Deleted
        );
        assert_eq!(
            AccountDeletionResult::from(relay_core::DeletionOutcome::Unknown),
            AccountDeletionResult::Unknown
        );
    }
    #[test]
    fn me_debug_redacts_email() {
        let me = Me {
            user_id: "00000000-0000-0000-0000-000000000001".into(),
            handle: "alice".into(),
            email: "alice-secret@example.test".into(),
        };
        let debug = format!("{me:?}");
        assert!(!debug.contains("alice-secret@example.test"));
        assert_eq!(debug, "Me { email: [REDACTED] }");
    }

    #[test]
    fn stored_session_debug_redacts_refresh_and_invalid_ids_are_typed() {
        let stored = StoredSession {
            user_id: "invalid".into(),
            device_id: "invalid".into(),
            session_id: "invalid".into(),
            refresh_token: "refresh-secret".into(),
        };
        assert!(!format!("{stored:?}").contains("refresh-secret"));
        assert_eq!(
            relay_core::StoredSession::try_from(stored),
            Err(CoreError::InvalidInput)
        );
    }
}

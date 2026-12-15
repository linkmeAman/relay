use relay_domain::{DeviceId, SessionId, UserId};
use relay_protocol::http::LoginResponse;
use std::fmt;

/// The only credential DTO handed to the platform secure-storage service.
/// Never place this value in UI state or logs; access tokens are deliberately absent.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredSession {
    /// Account the credentials belong to.
    pub user_id: UserId,
    /// Device this session was issued for.
    pub device_id: DeviceId,
    /// Session the refresh token is bound to.
    pub session_id: SessionId,
    /// Opaque rotating token; only the secure-storage service may persist it.
    pub refresh_token: String,
}

impl fmt::Debug for StoredSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredSession")
            .field("identity", &self.identity())
            .field("refresh_token", &"[REDACTED]")
            .finish()
    }
}

impl StoredSession {
    /// The credential-free identity derived from these credentials.
    pub(crate) fn identity(&self) -> SessionIdentity {
        SessionIdentity {
            user_id: self.user_id,
            device_id: self.device_id,
            session_id: self.session_id,
        }
    }
}

/// Safe account identity for UI use; carries no credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionIdentity {
    /// Account signed in on this device.
    pub user_id: UserId,
    /// Device the session belongs to.
    pub device_id: DeviceId,
    /// Session being shown to the UI.
    pub session_id: SessionId,
}

/// Latest credential state, coalesced in a capacity-one watch channel (CE-016).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionEvent {
    /// The refresh family rotated; replace the stored credentials.
    Rotated(StoredSession),
    /// The session ended; clear stored credentials.
    SignedOut,
}

/// In-memory credentials of the active session; never persisted as a whole.
pub(super) struct Session {
    /// Short-lived bearer token for HTTP and WebSocket calls.
    pub access_token: String,
    /// Durable half of the same credentials.
    pub stored: StoredSession,
}

impl From<LoginResponse> for Session {
    fn from(value: LoginResponse) -> Self {
        Self {
            access_token: value.access_token,
            stored: StoredSession {
                user_id: value.user_id,
                device_id: value.device_id,
                session_id: value.session_id,
                refresh_token: value.refresh_token,
            },
        }
    }
}

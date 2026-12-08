use relay_domain::{DeviceId, SessionId, UserId};
use relay_protocol::http::LoginResponse;
use std::fmt;

/// The only credential DTO handed to the platform secure-storage service.
/// Never place this value in UI state or logs; access tokens are deliberately absent.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredSession {
    pub user_id: UserId,
    pub device_id: DeviceId,
    pub session_id: SessionId,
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
    pub user_id: UserId,
    pub device_id: DeviceId,
    pub session_id: SessionId,
}

/// Latest credential state, coalesced in a capacity-one watch channel (CE-016).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionEvent {
    Rotated(StoredSession),
    SignedOut,
}

pub(super) struct Session {
    pub access_token: String,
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

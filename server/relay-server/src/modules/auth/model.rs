use relay_domain::{DeviceId, SessionId, UserId};
// `sqlx::types::Uuid` re-exports `uuid::Uuid`; it is not a DB type (SOL-031).
use sqlx::types::Uuid;
use time::OffsetDateTime;

/// The refresh-token family a login starts; every rotated session keeps it (ADR-017).
///
/// A live WebSocket is bound to its family, not to one session row, because each
/// `POST /v1/auth/refresh` creates a new session in the same family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionFamily(pub Uuid);

pub trait SessionKicker: Send + Sync {
    fn kick_session(&self, session_id: SessionId);
    /// Closes every live connection whose session belongs to `family` (SEC-011, PRO-033).
    fn kick_family(&self, family: SessionFamily);
    fn kick_device(&self, device_id: DeviceId);
    fn kick_user(&self, user_id: UserId);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthenticatedCaller {
    pub user_id: UserId,
    pub device_id: DeviceId,
    pub session_id: SessionId,
}

pub struct LoginResult {
    pub access_token: String,
    pub refresh_token: String,
    pub user_id: UserId,
    pub device_id: DeviceId,
    pub session_id: SessionId,
    pub access_expires_at: OffsetDateTime,
}

pub struct RefreshResult {
    pub access_token: String,
    pub refresh_token: String,
    pub access_expires_at: OffsetDateTime,
}

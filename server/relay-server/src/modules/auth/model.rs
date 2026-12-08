use relay_domain::{DeviceId, SessionId, UserId};
use time::OffsetDateTime;

pub trait SessionKicker: Send + Sync {
    fn kick_session(&self, session_id: SessionId);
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

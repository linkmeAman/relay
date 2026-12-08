//! Auth module repository ports and persistence DTOs (ARC-019, ARC-022, ARC-024, SOL-020).

use std::{fmt, future::Future};

use relay_domain::{DeviceId, SessionId, UserId};
// `uuid` is only in `[dev-dependencies]` of relay-server; `sqlx::types::Uuid` is a direct re-export of `uuid::Uuid` (not a DB type, SOL-031).
use sqlx::types::Uuid;
use time::OffsetDateTime;

use super::AuthError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailTokenPurpose {
    VerifyEmail,
    ResetPassword,
}

impl EmailTokenPurpose {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VerifyEmail => "verify_email",
            Self::ResetPassword => "reset_password",
        }
    }
}

#[derive(Clone)]
pub struct NewEmailToken {
    pub id: Uuid,
    pub user_id: UserId,
    pub purpose: EmailTokenPurpose,
    pub token_hash: [u8; 32],
    pub expires_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

impl fmt::Debug for NewEmailToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewEmailToken")
            .field("id", &self.id)
            .field("user_id", &self.user_id)
            .field("purpose", &self.purpose)
            .field("token_hash", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .field("created_at", &self.created_at)
            .finish()
    }
}

#[derive(Clone)]
pub struct NewSession {
    pub id: SessionId,
    pub device_id: DeviceId,
    pub family_id: Uuid,
    pub refresh_token_hash: [u8; 32],
    pub expires_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

impl fmt::Debug for NewSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewSession")
            .field("id", &self.id)
            .field("device_id", &self.device_id)
            .field("family_id", &self.family_id)
            .field("refresh_token_hash", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .field("created_at", &self.created_at)
            .finish()
    }
}

#[derive(Clone)]
pub struct RotatedSession {
    pub id: SessionId,
    pub refresh_token_hash: [u8; 32],
    pub expires_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

impl fmt::Debug for RotatedSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RotatedSession")
            .field("id", &self.id)
            .field("refresh_token_hash", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .field("created_at", &self.created_at)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotateOutcome {
    Rotated {
        user_id: UserId,
        device_id: DeviceId,
        session_id: SessionId,
    },
    TokenReused,
    Invalid,
}

pub trait SessionRepository<Tx: Send>: Send + Sync {
    fn insert(
        &self,
        tx: &mut Tx,
        session: NewSession,
    ) -> impl Future<Output = Result<(), AuthError>> + Send;

    fn rotate(
        &self,
        tx: &mut Tx,
        old_hash: &[u8; 32],
        next: RotatedSession,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<RotateOutcome, AuthError>> + Send;

    fn revoke_session(
        &self,
        session_id: SessionId,
        at: OffsetDateTime,
    ) -> impl Future<Output = Result<(), AuthError>> + Send;

    fn revoke_all_for_user(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        at: OffsetDateTime,
    ) -> impl Future<Output = Result<(), AuthError>> + Send;

    fn is_active(
        &self,
        session_id: SessionId,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<bool, AuthError>> + Send;
}

pub trait EmailTokenRepository<Tx: Send>: Send + Sync {
    fn issue(
        &self,
        tx: &mut Tx,
        token: NewEmailToken,
    ) -> impl Future<Output = Result<(), AuthError>> + Send;

    fn consume(
        &self,
        tx: &mut Tx,
        token_hash: &[u8; 32],
        purpose: EmailTokenPurpose,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<Option<UserId>, AuthError>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_session_debug_redacts_hash() {
        let session = RotatedSession {
            id: SessionId(Uuid::nil()),
            refresh_token_hash: [42; 32],
            expires_at: OffsetDateTime::UNIX_EPOCH,
            created_at: OffsetDateTime::UNIX_EPOCH,
        };
        let debug = format!("{session:?}");
        assert!(debug.contains("[REDACTED]"));
        assert!(!debug.contains("42"));
    }
}

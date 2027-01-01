//! Auth module repository ports and persistence DTOs (ARC-019, ARC-022, ARC-024, SOL-020).

use std::{fmt, future::Future};

use relay_domain::{DeviceId, SessionId, UserId};
// `uuid` is only in `[dev-dependencies]` of relay-server; `sqlx::types::Uuid` is a direct re-export of `uuid::Uuid` (not a DB type, SOL-031).
use sqlx::types::Uuid;
use time::{Duration, OffsetDateTime};

use super::{AuthError, SessionFamily};

/// The two purposes a six-digit code is issued for (ADR-031).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailCodePurpose {
    VerifyEmail,
    ResetPassword,
}

impl EmailCodePurpose {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VerifyEmail => "verify_email",
            Self::ResetPassword => "reset_password",
        }
    }

    /// How long a code stays valid (ADR-031 "Lifetimes").
    pub const fn lifetime(self) -> Duration {
        match self {
            Self::VerifyEmail => Duration::minutes(30),
            Self::ResetPassword => Duration::minutes(15),
        }
    }
}

/// A code about to be stored. `code_hash` is an Argon2id PHC string.
#[derive(Clone)]
pub struct NewEmailCode {
    pub id: Uuid,
    pub user_id: UserId,
    pub purpose: EmailCodePurpose,
    pub code_hash: String,
    pub expires_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

impl fmt::Debug for NewEmailCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewEmailCode")
            .field("id", &self.id)
            .field("user_id", &self.user_id)
            .field("purpose", &self.purpose)
            .field("code_hash", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .field("created_at", &self.created_at)
            .finish()
    }
}

/// The newest active code row, read as a snapshot or under row locks.
#[derive(Clone)]
pub struct EmailCodeRow {
    pub id: Uuid,
    pub code_hash: String,
    pub attempts: i32,
    pub expires_at: OffsetDateTime,
}

impl fmt::Debug for EmailCodeRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmailCodeRow")
            .field("id", &self.id)
            .field("code_hash", &"[REDACTED]")
            .field("attempts", &self.attempts)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Resend limits measured from `email_codes.created_at` (ADR-031 "Resend limits").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResendWindow {
    /// Time since the newest code, or `None` when no code was ever issued.
    pub since_last: Option<Duration>,
    /// Codes created for this (user, purpose) within the rolling hour.
    pub last_hour: u32,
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
    /// A rotated token was presented again; the whole `family` is now revoked.
    TokenReused {
        family: SessionFamily,
    },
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

    fn is_active_until(
        &self,
        session_id: SessionId,
        now: OffsetDateTime,
        access_expires_at: OffsetDateTime,
    ) -> impl Future<Output = Result<bool, AuthError>> + Send;

    /// The refresh-token family of `session_id`, or `None` for an unknown session.
    fn family_of(
        &self,
        session_id: SessionId,
    ) -> impl Future<Output = Result<Option<SessionFamily>, AuthError>> + Send;
}

/// Persistence port for the `email_codes` table (ADR-031 "Atomicity").
///
/// Mutations and locked reads hold the user row's `FOR UPDATE` lock, so
/// issuance and failure accounting are serialized per user.
pub trait EmailCodeRepository<Tx: Send>: Send + Sync {
    /// Burns every older unused code for `(user, purpose)` and inserts `code`.
    fn issue(
        &self,
        tx: &mut Tx,
        code: NewEmailCode,
    ) -> impl Future<Output = Result<(), AuthError>> + Send;

    /// Reads the resend window; issuance must recheck it under the user row lock.
    fn resend_window(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        purpose: EmailCodePurpose,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<ResendWindow, AuthError>> + Send;

    /// Reads the newest unused, unexpired code without locking it.
    fn snapshot_newest(
        &self,
        email: &str,
        purpose: EmailCodePurpose,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<Option<(UserId, EmailCodeRow)>, AuthError>> + Send;

    /// Locks (`FOR UPDATE`) the newest unused, unexpired code row, if any.
    fn lock_newest(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        purpose: EmailCodePurpose,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<Option<EmailCodeRow>, AuthError>> + Send;

    /// Counts one wrong attempt and burns the code when it reaches five.
    fn record_failure(
        &self,
        tx: &mut Tx,
        id: Uuid,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<(), AuthError>> + Send;

    /// Marks the code used, so it can never succeed twice.
    fn consume(
        &self,
        tx: &mut Tx,
        id: Uuid,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<(), AuthError>> + Send;

    /// Marks every remaining unused verification and reset code for `user_id` as used.
    fn invalidate_all_unused_for_user(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<(), AuthError>> + Send;
}

/// Retention port for pruning expired `email_codes` rows (ADR-034, SOL-020).
pub trait EmailCodeRetention: Send + Sync {
    /// Deletes at most `batch` rows with `created_at < older_than` and returns the deleted count.
    fn prune_email_codes(
        &self,
        older_than: OffsetDateTime,
        batch: i64,
    ) -> impl Future<Output = Result<u64, AuthError>> + Send;
}

/// Transactional session and code operations used during deletion.
pub trait DeletionSessionRepository<Tx: Send>: Send + Sync {
    fn lock_active_for_deletion(
        &self,
        tx: &mut Tx,
        user: UserId,
        session: SessionId,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<bool, AuthError>> + Send;
}
pub trait DeletionCodeRepository<Tx: Send>: Send + Sync {
    fn delete_for_user(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(), AuthError>> + Send;
}

/// Bounded session removal after locking the user's devices.
pub trait RemovalSessions<Tx: Send>: Send + Sync {
    fn lock_batch(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(), crate::modules::uow::StorageError>> + Send;
    fn remove_batch(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<bool, crate::modules::uow::StorageError>> + Send;
}

/// Account-removal verification for this owner's data.
pub trait RemainingCredentials<Tx: Send>: Send + Sync {
    fn remaining(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(bool, bool), crate::modules::uow::StorageError>> + Send;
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

    #[test]
    fn code_purposes_keep_the_adr_lifetimes() {
        assert_eq!(EmailCodePurpose::VerifyEmail.as_str(), "verify_email");
        assert_eq!(EmailCodePurpose::ResetPassword.as_str(), "reset_password");
        assert_eq!(
            EmailCodePurpose::VerifyEmail.lifetime(),
            Duration::minutes(30)
        );
        assert_eq!(
            EmailCodePurpose::ResetPassword.lifetime(),
            Duration::minutes(15)
        );

        let pending = NewEmailCode {
            id: Uuid::nil(),
            user_id: UserId(Uuid::nil()),
            purpose: EmailCodePurpose::VerifyEmail,
            code_hash: "$argon2id$secret".into(),
            expires_at: OffsetDateTime::UNIX_EPOCH,
            created_at: OffsetDateTime::UNIX_EPOCH,
        };
        assert!(format!("{pending:?}").contains("[REDACTED]"));
        assert!(!format!("{pending:?}").contains("argon2id"));
        let row = EmailCodeRow {
            id: Uuid::nil(),
            code_hash: "$argon2id$secret".into(),
            attempts: 0,
            expires_at: OffsetDateTime::UNIX_EPOCH,
        };
        assert!(!format!("{row:?}").contains("argon2id"));
    }
}

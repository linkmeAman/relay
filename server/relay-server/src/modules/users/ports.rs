//! Repository ports and persistence DTOs for the users module (ARC-019, ARC-022, ARC-024).

use std::{fmt, future::Future};

use relay_domain::UserId;
use time::OffsetDateTime;

use super::{
    error::UsersError,
    model::{Email, Handle},
};

/// Lookup key for querying a user record by handle or ASCII-normalized email.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserLookup<'a> {
    Handle(&'a Handle),
    NormalizedEmail(&'a str),
}

/// Parameters required to persist a newly registered user row.
#[derive(Clone, PartialEq, Eq)]
pub struct NewUser {
    pub id: UserId,
    pub handle: Handle,
    pub email: Email,
    pub password_hash: String,
}

impl fmt::Debug for NewUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewUser")
            .field("id", &self.id)
            .field("handle", &self.handle)
            .field("email", &self.email)
            .field("password_hash", &"<redacted>")
            .finish()
    }
}

/// Stored user record returned to auth and identity workflows.
#[derive(Clone, PartialEq, Eq)]
pub struct UserRecord {
    pub id: UserId,
    pub email: Email,
    pub password_hash: String,
    pub email_verified_at: Option<OffsetDateTime>,
    pub deleted_at: Option<OffsetDateTime>,
}

impl fmt::Debug for UserRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UserRecord")
            .field("id", &self.id)
            .field("email", &self.email)
            .field("password_hash", &"<redacted>")
            .field("email_verified_at", &self.email_verified_at)
            .field("deleted_at", &self.deleted_at)
            .finish()
    }
}

/// Public profile of an active user, returned by `GET /v1/me` (ADR-031).
#[derive(Clone, PartialEq, Eq)]
pub struct UserProfile {
    pub id: UserId,
    pub handle: Handle,
    pub email: Email,
    pub email_verified_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

impl fmt::Debug for UserProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UserProfile")
            .field("id", &self.id)
            .field("handle", &self.handle)
            .field("email_verified_at", &self.email_verified_at)
            .field("created_at", &self.created_at)
            .finish_non_exhaustive()
    }
}

/// Active user data read while holding its row lock.
#[derive(Clone, PartialEq, Eq)]
pub struct LockedUser {
    pub password_hash: String,
    pub email_verified: bool,
}

impl fmt::Debug for LockedUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LockedUser")
            .field("password_hash", &"<redacted>")
            .field("email_verified", &self.email_verified)
            .finish()
    }
}

/// Outcome of inserting a new user row against unique handle/email constraints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateUserOutcome {
    Created,
    HandleTaken,
    EmailTaken,
}

/// Persistence port for the `users` table (ARC-022).
pub trait UserRepository<Tx: Send>: Send + Sync {
    /// Inserts a new user within `tx`, mapping unique constraint conflicts to outcomes.
    fn create(
        &self,
        tx: &mut Tx,
        user: NewUser,
    ) -> impl Future<Output = Result<CreateUserOutcome, UsersError>> + Send;

    /// Fetches a user by handle or normalized email (including deleted rows for uniform login checks).
    fn find(
        &self,
        lookup: UserLookup<'_>,
    ) -> impl Future<Output = Result<Option<UserRecord>, UsersError>> + Send;

    /// Fetches `(id, handle)` only for verified, non-deleted users (CONTEXT §11h).
    fn find_public_by_handle(
        &self,
        handle: &Handle,
    ) -> impl Future<Output = Result<Option<(UserId, Handle)>, UsersError>> + Send;

    /// Reads the public profile of an active user by id (ADR-031 `GET /v1/me`).
    ///
    /// The default answers "no profile" for storeless doubles; PostgreSQL
    /// overrides it with a read.
    fn profile(
        &self,
        user_id: UserId,
    ) -> impl Future<Output = Result<Option<UserProfile>, UsersError>> + Send {
        let _ = user_id;
        async { Ok(None) }
    }

    /// Acquires a `FOR UPDATE` row lock if the user exists and is not deleted.
    fn lock_active(
        &self,
        tx: &mut Tx,
        user_id: UserId,
    ) -> impl Future<Output = Result<Option<LockedUser>, UsersError>> + Send;

    /// Marks the user's email verified at `at` if active; returns whether a row matched.
    fn mark_email_verified(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        at: OffsetDateTime,
    ) -> impl Future<Output = Result<bool, UsersError>> + Send;

    /// Updates the user's password hash if active; returns whether a row matched.
    fn update_password_hash(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        hash: String,
    ) -> impl Future<Output = Result<bool, UsersError>> + Send;
}

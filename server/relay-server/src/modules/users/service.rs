//! Users module application facade over `UserRepository` (ARC-019, ARC-020, ARC-024).

use std::marker::PhantomData;

use relay_domain::UserId;
use time::OffsetDateTime;

use super::{
    error::UsersError,
    model::Handle,
    ports::{
        CreateUserOutcome, LockedUser, NewUser, UserLookup, UserProfile, UserRecord, UserRepository,
    },
};

/// Facade exposing users-table operations to other modules and transport (ARC-020).
pub struct UserService<R, Tx> {
    repo: R,
    _tx: PhantomData<fn() -> Tx>,
}

impl<R: Clone, Tx> Clone for UserService<R, Tx> {
    fn clone(&self) -> Self {
        Self {
            repo: self.repo.clone(),
            _tx: PhantomData,
        }
    }
}

impl<R, Tx> UserService<R, Tx> {
    /// Wraps a `UserRepository` implementation.
    pub fn new(repo: R) -> Self {
        Self {
            repo,
            _tx: PhantomData,
        }
    }
}

impl<Tx: Send, R: UserRepository<Tx>> UserService<R, Tx> {
    /// Creates a new user inside `tx`.
    pub async fn create_user(
        &self,
        tx: &mut Tx,
        user: NewUser,
    ) -> Result<CreateUserOutcome, UsersError> {
        self.repo.create(tx, user).await
    }

    /// Finds a user by handle or normalized email.
    pub async fn find(&self, lookup: UserLookup<'_>) -> Result<Option<UserRecord>, UsersError> {
        self.repo.find(lookup).await
    }

    /// Finds a verified, non-deleted user's public `(UserId, Handle)` by handle.
    pub async fn find_public_by_handle(
        &self,
        handle: &Handle,
    ) -> Result<Option<(UserId, Handle)>, UsersError> {
        self.repo.find_public_by_handle(handle).await
    }

    /// Reads the public profile of an active user by id (ADR-031 `GET /v1/me`).
    pub async fn profile(&self, user_id: UserId) -> Result<Option<UserProfile>, UsersError> {
        self.repo.profile(user_id).await
    }

    /// Acquires a `FOR UPDATE` lock on an active (non-deleted) user row.
    pub async fn lock_active(
        &self,
        tx: &mut Tx,
        user_id: UserId,
    ) -> Result<Option<LockedUser>, UsersError> {
        self.repo.lock_active(tx, user_id).await
    }

    /// Marks the user's email verified at `at` if not deleted.
    pub async fn mark_email_verified(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        at: OffsetDateTime,
    ) -> Result<bool, UsersError> {
        self.repo.mark_email_verified(tx, user_id, at).await
    }

    /// Updates the user's password hash if not deleted.
    pub async fn update_password_hash(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        hash: String,
    ) -> Result<bool, UsersError> {
        self.repo.update_password_hash(tx, user_id, hash).await
    }
}

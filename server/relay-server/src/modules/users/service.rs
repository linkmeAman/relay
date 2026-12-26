//! Users module application facade over `UserRepository` (ARC-019, ARC-020, ARC-024).

use std::marker::PhantomData;

use relay_domain::UserId;
use time::OffsetDateTime;

use super::{
    error::UsersError,
    model::Handle,
    ports::{
        ClaimHandleOutcome, CreateUserOutcome, LockedUser, NewUser, UserDeletionRepository,
        UserLookup, UserProfile, UserRecord, UserRepository,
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

    /// Acquires a `FOR NO KEY UPDATE` lock on an active (non-deleted) user row.
    pub async fn lock_active(
        &self,
        tx: &mut Tx,
        user_id: UserId,
    ) -> Result<Option<LockedUser>, UsersError> {
        self.repo.lock_active(tx, user_id).await
    }

    /// Acquires a `FOR SHARE` lock on an active (non-deleted) user row (`ADR-063`).
    pub async fn lock_active_share(
        &self,
        tx: &mut Tx,
        user_id: UserId,
    ) -> Result<bool, UsersError> {
        self.repo.lock_active_share(tx, user_id).await
    }

    /// Atomically claims `handle`, replaces `password_hash`, and marks email verified at `verified_at`.
    pub async fn claim_and_verify(
        &self,
        tx: &mut Tx,
        user_id: UserId,
        handle: &Handle,
        password_hash: String,
        verified_at: OffsetDateTime,
    ) -> Result<ClaimHandleOutcome, UsersError> {
        self.repo
            .claim_and_verify(tx, user_id, handle, password_hash, verified_at)
            .await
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

impl<Tx: Send, R: UserDeletionRepository<Tx>> UserService<R, Tx> {
    /// Replaces identifying account fields inside the caller's transaction.
    pub async fn tombstone(
        &self,
        tx: &mut Tx,
        user: UserId,
        at: OffsetDateTime,
    ) -> Result<(), UsersError> {
        self.repo.tombstone(tx, user, at).await
    }
}

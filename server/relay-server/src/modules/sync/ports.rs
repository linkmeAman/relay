//! Sync module repository port (ARC-019, ARC-022, BE-012, BE-014).

use std::future::Future;

use relay_domain::{EventSeq, UserId};

use super::{
    error::SyncError,
    model::{CursorBounds, NewUserEvent, UserEvent},
};

/// Sync-owned deduplication under the recipient's locked event counter.
pub trait CleanupEvents<Tx: Send>: Send + Sync {
    /// Lock or create the live recipient's counter without advancing it, then test for the notice.
    fn parked_exists(
        &self,
        tx: &mut Tx,
        recipient: UserId,
        chat: relay_domain::ConversationId,
        author: UserId,
    ) -> impl Future<Output = Result<bool, crate::modules::uow::StorageError>> + Send;
}

/// Persistence port for `user_event_counters` and `user_events` (ARC-022).
pub trait SyncRepository<Tx: Send>: Send + Sync {
    /// Atomically creates or increments the user's event counter row inside `tx` and returns the new sequence.
    fn next_event_seq(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<EventSeq, SyncError>> + Send;

    /// Inserts one event row at `seq` for `user` inside `tx`.
    fn insert_event(
        &self,
        tx: &mut Tx,
        user: UserId,
        seq: EventSeq,
        event: &NewUserEvent,
    ) -> impl Future<Output = Result<(), SyncError>> + Send;

    /// Reads up to `limit` events for `user` strictly after `after`, ordered by `event_seq ASC`.
    ///
    /// Fails with `SyncError::Unrepresentable` for the first row that has no wire form (`ADR-056`).
    /// `tx` stays usable then.
    fn page_events(
        &self,
        tx: &mut Tx,
        user: UserId,
        after: EventSeq,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<UserEvent>, SyncError>> + Send;

    /// Returns the user's current `last_event_seq`, or `EventSeq(0)` when no counter row exists yet.
    fn head(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<EventSeq, SyncError>> + Send;
}

/// Sync-owned counter and bounds port used by receipts (`ARC-022`, `ARC-024`, `ADR-053`).
pub trait SyncReceiptRepository<Tx: Send>: Send + Sync {
    /// Reads `(last_event_seq, pruned_before_seq)` without acquiring row locks.
    fn cursor_bounds(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<CursorBounds, SyncError>> + Send;

    /// Atomically locks `user_event_counters(user)` once and reserves `count` contiguous sequences,
    /// returning the new `last_event_seq` for a live user. A deleted user leaves no reservation.
    fn reserve_event_seqs(
        &self,
        tx: &mut Tx,
        user: UserId,
        count: u64,
    ) -> impl Future<Output = Result<Option<EventSeq>, SyncError>> + Send;
}

/// Locks the event counter against concurrent receipt production during deletion.
pub trait DeletionCounterRepository<Tx: Send>: Send + Sync {
    fn lock_deletion_counter(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(), SyncError>> + Send;
}

/// Event-log operations for a deleted account, under its user lock.
pub trait RemovalEvents<Tx: Send>: Send + Sync {
    fn lock_counter(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(), crate::modules::uow::StorageError>> + Send;
    fn remove_batch(
        &self,
        tx: &mut Tx,
        user: UserId,
        limit: i64,
    ) -> impl Future<Output = Result<bool, crate::modules::uow::StorageError>> + Send;
    fn remove_counter(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(), crate::modules::uow::StorageError>> + Send;
}

/// Account-removal verification for this owner's data.
pub trait RemainingEvents<Tx: Send>: Send + Sync {
    fn remaining(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(bool, bool), crate::modules::uow::StorageError>> + Send;
}

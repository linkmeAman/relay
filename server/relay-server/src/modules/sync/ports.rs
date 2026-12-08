//! Sync module repository port (ARC-019, ARC-022, BE-012, BE-014).

use std::future::Future;

use relay_domain::{EventSeq, UserId};

use super::{
    error::SyncError,
    model::{NewUserEvent, UserEvent},
};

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

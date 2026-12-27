use super::{ClaimedPush, ClaimedRow, HandoverFailure, HandoverOutcome, OutboxError, OutboxRow};
use relay_domain::{EventSeq, UserId};
use std::{future::Future, sync::Arc, time::Duration};
use time::OffsetDateTime;
use tokio::sync::watch;

pub trait OutboxWriter<Tx: Send>: Send + Sync {
    fn insert_rows(
        &self,
        tx: &mut Tx,
        rows: &[OutboxRow],
    ) -> impl Future<Output = Result<(), OutboxError>> + Send;
}

/// One store per worker. Claims hold locks until every row is settled; dropping rolls back.
pub trait OutboxStore: Send {
    /// Age of the oldest due row (approximation; exact creation time arrives with a later migration if needed).
    fn lag(&mut self) -> impl Future<Output = Result<Duration, OutboxError>> + Send;
    /// Claims due `wake` rows only; push jobs belong to [`PushHandoverStore`] (ADR-059).
    fn claim_batch(
        &mut self,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<ClaimedRow>, OutboxError>> + Send;
    fn mark_published(
        &mut self,
        ids: &[i64],
    ) -> impl Future<Output = Result<(), OutboxError>> + Send;
    fn mark_failed(
        &mut self,
        id: i64,
        next_attempt: OffsetDateTime,
    ) -> impl Future<Output = Result<(), OutboxError>> + Send;
    fn mark_dead(&mut self, id: i64) -> impl Future<Output = Result<(), OutboxError>> + Send;
    /// Counts currently dead-lettered rows for startup and hourly gauge reconciliation.
    fn dead_letter_count(&mut self) -> impl Future<Output = Result<u64, OutboxError>> + Send;
    fn delete_published_batch(
        &mut self,
        cutoff: OffsetDateTime,
        limit: u32,
    ) -> impl Future<Output = Result<u64, OutboxError>> + Send;
    fn delete_published_before(
        &mut self,
        cutoff: OffsetDateTime,
    ) -> impl Future<Output = Result<u64, OutboxError>> + Send {
        async move {
            let mut total = 0;
            loop {
                let count = self.delete_published_batch(cutoff, 1000).await?;
                total += count;
                if count < 1000 {
                    return Ok(total);
                }
            }
        }
    }
}

/// Push jobs, one per transaction and never together with wakes (ADR-059, BE-017).
pub trait PushHandoverStore: Send {
    /// Claims, settles and commits at most one due job. After an error nothing of it remains.
    fn handover_one(
        &mut self,
    ) -> impl Future<Output = Result<HandoverOutcome, HandoverFailure>> + Send;
    /// Records a failed handover in a transaction of its own. `false`: the job was settled or
    /// changed since `job` was claimed, and nothing was recorded.
    fn record_failure(
        &mut self,
        job: ClaimedPush,
        next_attempt: OffsetDateTime,
        dead: bool,
    ) -> impl Future<Output = Result<bool, OutboxError>> + Send;
}

pub trait WakeBus: Send + Sync {
    fn publish(
        &self,
        user_id: UserId,
        event_head: EventSeq,
    ) -> impl Future<Output = Result<(), OutboxError>> + Send;
    fn subscribe(
        &self,
        user_id: UserId,
    ) -> impl Future<Output = Result<watch::Receiver<Option<EventSeq>>, OutboxError>> + Send;
}

impl<T: WakeBus> WakeBus for Arc<T> {
    async fn publish(&self, user_id: UserId, event_head: EventSeq) -> Result<(), OutboxError> {
        (**self).publish(user_id, event_head).await
    }

    async fn subscribe(
        &self,
        user_id: UserId,
    ) -> Result<watch::Receiver<Option<EventSeq>>, OutboxError> {
        (**self).subscribe(user_id).await
    }
}

/// Bounded removal of work addressed to a deleted account.
pub trait RemovalOutbox<Tx: Send>: Send + Sync {
    fn remove_batch(
        &self,
        tx: &mut Tx,
        user: UserId,
        limit: i64,
    ) -> impl Future<Output = Result<bool, crate::modules::uow::StorageError>> + Send;
}

/// Account-removal verification for addressed outbox rows.
pub trait RemainingOutbox<Tx: Send>: Send + Sync {
    fn remaining(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<bool, crate::modules::uow::StorageError>> + Send;
}

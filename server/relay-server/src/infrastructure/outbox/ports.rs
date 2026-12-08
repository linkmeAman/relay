use super::{ClaimedRow, OutboxError, OutboxRow};
use relay_domain::{EventSeq, UserId};
use std::future::Future;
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

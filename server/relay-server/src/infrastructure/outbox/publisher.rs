//! Polls the transactional outbox and publishes content-free hints.
use super::{
    MAX_ATTEMPTS, OutboxError, OutboxStore, PUBLISHED_RETENTION, Topic, WakeBus, WakePayload,
    backoff,
};
use relay_domain::UserId;
use std::{
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use time::OffsetDateTime;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

const BATCH: u32 = 100;
const PURGE_BATCH: u64 = 1000;
const POLL: Duration = Duration::from_millis(250);
const PURGE_INTERVAL: Duration = Duration::from_secs(3600);

pub trait OutboxMetrics: Send + Sync {
    fn published(&self, n: u64);
    fn failed(&self, n: u64);
    fn dead_lettered(&self, n: u64);
    fn dead_letter_rows(&self, count: u64);
    fn lag(&self, duration: Duration);
    fn purged(&self, n: u64);
    fn purge_succeeded(&self);
    fn purge_failed(&self);
}

#[derive(Default)]
pub struct AtomicOutboxMetrics {
    published: AtomicU64,
    failed: AtomicU64,
    dead: AtomicU64,
    dead_rows: AtomicU64,
    lag_ms: AtomicU64,
    purged: AtomicU64,
    purge_ok: AtomicU64,
    purge_err: AtomicU64,
}
impl AtomicOutboxMetrics {
    pub fn snapshot(&self) -> (u64, u64, u64, u64, u64) {
        (
            self.published.load(Ordering::Relaxed),
            self.failed.load(Ordering::Relaxed),
            self.dead.load(Ordering::Relaxed),
            self.lag_ms.load(Ordering::Relaxed),
            self.purged.load(Ordering::Relaxed),
        )
    }

    pub fn dead_rows(&self) -> u64 {
        self.dead_rows.load(Ordering::Relaxed)
    }

    pub fn purge_counts(&self) -> (u64, u64) {
        (
            self.purge_ok.load(Ordering::Relaxed),
            self.purge_err.load(Ordering::Relaxed),
        )
    }
}
impl OutboxMetrics for AtomicOutboxMetrics {
    fn published(&self, n: u64) {
        self.published.fetch_add(n, Ordering::Relaxed);
    }
    fn failed(&self, n: u64) {
        self.failed.fetch_add(n, Ordering::Relaxed);
    }
    fn dead_lettered(&self, n: u64) {
        self.dead.fetch_add(n, Ordering::Relaxed);
        self.dead_rows.fetch_add(n, Ordering::Relaxed);
    }
    fn dead_letter_rows(&self, count: u64) {
        self.dead_rows.store(count, Ordering::Relaxed);
    }
    fn lag(&self, duration: Duration) {
        self.lag_ms.store(
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
    }
    fn purged(&self, n: u64) {
        self.purged.fetch_add(n, Ordering::Relaxed);
    }
    fn purge_succeeded(&self) {
        self.purge_ok.fetch_add(1, Ordering::Relaxed);
    }
    fn purge_failed(&self) {
        self.purge_err.fetch_add(1, Ordering::Relaxed);
    }
}

pub trait PushPublisher: Send + Sync {
    fn publish(
        &self,
        user_id: UserId,
        payload: WakePayload,
    ) -> impl Future<Output = Result<(), OutboxError>> + Send;
}
pub struct NoopPushPublisher;
impl PushPublisher for NoopPushPublisher {
    async fn publish(&self, _user_id: UserId, _payload: WakePayload) -> Result<(), OutboxError> {
        Ok(())
    }
}

pub struct OutboxPublisher<S, B, P, M> {
    store: S,
    bus: B,
    push: P,
    metrics: Arc<M>,
    pub nudge: Arc<Notify>,
}
impl<S: OutboxStore, B: WakeBus, P: PushPublisher, M: OutboxMetrics> OutboxPublisher<S, B, P, M> {
    pub fn new(store: S, bus: B, push: P, metrics: Arc<M>) -> Self {
        Self {
            store,
            bus,
            push,
            metrics,
            nudge: Arc::new(Notify::new()),
        }
    }
    /// Claims and publishes one batch of due outbox rows, recording each outcome as it settles.
    pub async fn publish_batch(&mut self) -> Result<usize, OutboxError> {
        self.metrics.lag(self.store.lag().await?);
        let rows = self.store.claim_batch(BATCH).await?;
        let len = rows.len();
        for row in rows {
            let result = match row.topic {
                Topic::Wake => self.bus.publish(row.user_id, row.payload.event_head).await,
                Topic::Push => self.push.publish(row.user_id, row.payload).await,
            };
            if result.is_ok() {
                self.store.mark_published(&[row.id]).await?;
                self.metrics.published(1);
            } else if row.attempts.saturating_add(1) >= MAX_ATTEMPTS {
                let attempts = row.attempts.saturating_add(1);
                self.store.mark_dead(row.id).await?;
                self.metrics.failed(1);
                self.metrics.dead_lettered(1);
                tracing::warn!(target: "relay::outbox", outbox_id = %row.id, topic = ?row.topic, attempts, "outbox row dead-lettered");
            } else {
                self.store
                    .mark_failed(row.id, OffsetDateTime::now_utc() + backoff(row.attempts))
                    .await?;
                self.metrics.failed(1);
            }
        }
        Ok(len)
    }

    /// Reconciles the dead-letter row gauge and purges expired published outbox rows.
    pub async fn purge(&mut self) -> Result<(), OutboxError> {
        match self.purge_inner().await {
            Ok(()) => {
                self.metrics.purge_succeeded();
                Ok(())
            }
            Err(err) => {
                self.metrics.purge_failed();
                Err(err)
            }
        }
    }

    async fn purge_inner(&mut self) -> Result<(), OutboxError> {
        let dead = self.store.dead_letter_count().await?;
        self.metrics.dead_letter_rows(dead);
        let cutoff = OffsetDateTime::now_utc() - PUBLISHED_RETENTION;
        loop {
            let n = self
                .store
                .delete_published_batch(cutoff, PURGE_BATCH as u32)
                .await?;
            self.metrics.purged(n);
            if n < PURGE_BATCH {
                return Ok(());
            }
        }
    }
    pub async fn run(mut self, cancel: CancellationToken) {
        let mut next_purge = tokio::time::Instant::now();
        loop {
            if tokio::time::Instant::now() >= next_purge {
                tokio::select! {
                    _ = cancel.cancelled() => return,
                    result = self.purge() => if let Err(err) = result {
                        // `OutboxError` displays fixed strings only; the storage cause is
                        // logged by the adapter under `relay::storage` (SEC-001).
                        tracing::warn!(target: "relay::outbox", error = %err, "outbox purge failed");
                    },
                }
                next_purge = tokio::time::Instant::now() + PURGE_INTERVAL;
            }
            let result = tokio::select! {
                _ = cancel.cancelled() => return,
                result = self.publish_batch() => result,
            };
            match result {
                Ok(n) if n > 0 => continue,
                Err(err) => {
                    tracing::warn!(target: "relay::outbox", error = %err, "outbox batch failed")
                }
                _ => {}
            }
            tokio::select! { _ = cancel.cancelled() => return, _ = tokio::time::sleep(POLL) => {}, _ = self.nudge.notified() => {} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metrics_record_outcomes() {
        let metrics = AtomicOutboxMetrics::default();
        metrics.published(2);
        metrics.failed(1);
        metrics.dead_lettered(1);
        metrics.lag(Duration::from_millis(42));
        metrics.purged(3);
        assert_eq!(metrics.snapshot(), (2, 1, 1, 42, 3));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod behavior_tests {
    use super::*;
    use crate::infrastructure::outbox::{ClaimedRow, InProcessWakeBus};
    use relay_domain::EventSeq;

    #[derive(Default)]
    struct Store {
        rows: Vec<ClaimedRow>,
        outcomes: Vec<(i64, &'static str)>,
        purge_counts: Vec<u64>,
        dead_count: u64,
        lag: Duration,
        fail_on_id: Option<i64>,
        fail_purge: bool,
    }
    impl OutboxStore for Store {
        async fn lag(&mut self) -> Result<Duration, OutboxError> {
            Ok(self.lag)
        }
        async fn claim_batch(&mut self, _: u32) -> Result<Vec<ClaimedRow>, OutboxError> {
            Ok(std::mem::take(&mut self.rows))
        }
        async fn mark_published(&mut self, ids: &[i64]) -> Result<(), OutboxError> {
            if self.fail_on_id == Some(ids[0]) {
                return Err(OutboxError::InvalidClaim);
            }
            self.outcomes.push((ids[0], "published"));
            Ok(())
        }
        async fn mark_failed(&mut self, id: i64, next: OffsetDateTime) -> Result<(), OutboxError> {
            assert!(next > OffsetDateTime::now_utc());
            if self.fail_on_id == Some(id) {
                return Err(OutboxError::InvalidClaim);
            }
            self.outcomes.push((id, "failed"));
            Ok(())
        }
        async fn mark_dead(&mut self, id: i64) -> Result<(), OutboxError> {
            if self.fail_on_id == Some(id) {
                return Err(OutboxError::InvalidClaim);
            }
            self.outcomes.push((id, "dead"));
            self.dead_count += 1;
            Ok(())
        }
        async fn dead_letter_count(&mut self) -> Result<u64, OutboxError> {
            Ok(self.dead_count)
        }
        async fn delete_published_batch(
            &mut self,
            _: OffsetDateTime,
            _: u32,
        ) -> Result<u64, OutboxError> {
            if self.fail_purge {
                return Err(OutboxError::InvalidClaim);
            }
            Ok(self.purge_counts.pop().unwrap_or(0))
        }
    }
    struct FailingPush;
    impl PushPublisher for FailingPush {
        async fn publish(&self, _: UserId, _: WakePayload) -> Result<(), OutboxError> {
            Err(OutboxError::InvalidRow)
        }
    }
    fn row(id: i64, topic: Topic, attempts: u32, user_id: UserId) -> ClaimedRow {
        ClaimedRow {
            id,
            topic,
            attempts,
            user_id,
            payload: WakePayload {
                event_head: EventSeq(42),
            },
        }
    }
    #[tokio::test]
    async fn publishes_wake_and_retries_or_dead_letters_failed_push() {
        let user = UserId(uuid::Uuid::now_v7());
        let bus = Arc::new(InProcessWakeBus::default());
        let rx = bus.subscribe(user).await.unwrap();
        let store = Store {
            rows: vec![
                row(1, Topic::Wake, 0, user),
                row(2, Topic::Push, 0, user),
                row(3, Topic::Push, MAX_ATTEMPTS - 1, user),
            ],
            outcomes: vec![],
            purge_counts: vec![],
            lag: Duration::ZERO,
            ..Store::default()
        };
        let metrics = Arc::new(AtomicOutboxMetrics::default());
        let mut publisher =
            OutboxPublisher::new(store, Arc::clone(&bus), FailingPush, metrics.clone());
        assert_eq!(publisher.publish_batch().await.unwrap(), 3);
        assert_eq!(*rx.borrow(), Some(EventSeq(42)));
        assert_eq!(
            publisher.store.outcomes,
            vec![(1, "published"), (2, "failed"), (3, "dead")]
        );
        assert_eq!(metrics.snapshot(), (1, 2, 1, 0, 0));
        let mut push = OutboxPublisher::new(
            Store {
                rows: vec![row(4, Topic::Push, 0, user)],
                ..Store::default()
            },
            InProcessWakeBus::default(),
            NoopPushPublisher,
            metrics,
        );
        push.publish_batch().await.unwrap();
        assert_eq!(push.store.outcomes, vec![(4, "published")]);
    }
    #[tokio::test]
    async fn records_store_lag() {
        let metrics = Arc::new(AtomicOutboxMetrics::default());
        let mut publisher = OutboxPublisher::new(
            Store {
                lag: Duration::from_secs(12),
                ..Store::default()
            },
            InProcessWakeBus::default(),
            NoopPushPublisher,
            Arc::clone(&metrics),
        );
        publisher.publish_batch().await.unwrap();
        assert_eq!(metrics.snapshot().3, 12000);
    }
    #[tokio::test]
    async fn cleanup_drains_all_batches() {
        let mut store = Store {
            purge_counts: vec![1, 1000, 1000],
            ..Store::default()
        };
        assert_eq!(
            store
                .delete_published_before(OffsetDateTime::now_utc())
                .await
                .unwrap(),
            2001
        );
        assert!(store.purge_counts.is_empty());
    }
    #[tokio::test(start_paused = true)]
    async fn cancellation_stops_idle_publisher() {
        let cancel = CancellationToken::new();
        let publisher = OutboxPublisher::new(
            Store::default(),
            InProcessWakeBus::default(),
            NoopPushPublisher,
            Arc::new(AtomicOutboxMetrics::default()),
        );
        let task = tokio::spawn(publisher.run(cancel.clone()));
        tokio::task::yield_now().await;
        cancel.cancel();
        tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn later_store_error_preserves_settled_dead_letter_metrics_and_log() {
        use std::sync::{Arc, Mutex};
        use tracing_subscriber::fmt::MakeWriter;

        #[derive(Clone, Default)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        struct BufWriter(Arc<Mutex<Vec<u8>>>);
        impl<'a> MakeWriter<'a> for Buf {
            type Writer = BufWriter;
            fn make_writer(&'a self) -> Self::Writer {
                BufWriter(self.0.clone())
            }
        }
        impl std::io::Write for BufWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let buf = Buf::default();
        let inner = buf.0.clone();
        let subscriber = tracing_subscriber::fmt().json().with_writer(buf).finish();
        let _guard = tracing::dispatcher::set_default(&tracing::Dispatch::new(subscriber));

        let user = UserId(uuid::Uuid::now_v7());
        let store = Store {
            rows: vec![
                row(1, Topic::Push, MAX_ATTEMPTS - 1, user),
                row(2, Topic::Wake, 0, user),
            ],
            fail_on_id: Some(2),
            ..Store::default()
        };
        let metrics = Arc::new(AtomicOutboxMetrics::default());
        let mut publisher = OutboxPublisher::new(
            store,
            InProcessWakeBus::default(),
            FailingPush,
            Arc::clone(&metrics),
        );

        let err = publisher.publish_batch().await.unwrap_err();
        assert_eq!(err, OutboxError::InvalidClaim);
        assert_eq!(publisher.store.outcomes, vec![(1, "dead")]);
        assert_eq!(metrics.snapshot(), (0, 1, 1, 0, 0));
        assert_eq!(metrics.dead_rows(), 1);

        let logs = String::from_utf8(inner.lock().unwrap().clone()).unwrap();
        assert!(
            logs.contains("outbox row dead-lettered"),
            "expected dead-letter warning log before later row failed: {logs}"
        );
    }

    #[tokio::test]
    async fn purge_counts_dead_rows_and_records_ok_or_error() {
        let metrics = Arc::new(AtomicOutboxMetrics::default());
        let mut publisher = OutboxPublisher::new(
            Store {
                dead_count: 3,
                purge_counts: vec![2],
                ..Store::default()
            },
            InProcessWakeBus::default(),
            NoopPushPublisher,
            Arc::clone(&metrics),
        );
        publisher.purge().await.unwrap();
        assert_eq!(metrics.dead_rows(), 3);
        assert_eq!(metrics.snapshot().4, 2);
        assert_eq!(metrics.purge_counts(), (1, 0));

        publisher.store.fail_purge = true;
        assert!(publisher.purge().await.is_err());
        assert_eq!(metrics.purge_counts(), (1, 1));
    }
}

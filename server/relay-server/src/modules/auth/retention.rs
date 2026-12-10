//! Hourly retention pruner for `email_codes` (ADR-034; BE-031, BE-048, SEC-001).

use relay_domain::Clock;
use time::{Duration, OffsetDateTime};
use tokio_util::sync::CancellationToken;

use super::{AuthError, ports::EmailCodeRetention};

/// Delete codes 24 hours after creation, covering code lifetimes and the 1 h resend window.
pub const EMAIL_CODE_RETENTION: Duration = Duration::hours(24);

/// Maximum rows deleted per SQL statement.
pub const EMAIL_CODE_PRUNE_BATCH: i64 = 1000;

/// Interval between scheduled prune passes.
pub const EMAIL_CODE_PRUNE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(3600);

/// Background pruner for expired `email_codes` rows.
///
/// Runs once immediately on startup and then hourly until `cancel` is triggered,
/// logging only aggregate deleted counts (SEC-001).
pub struct EmailCodePruner<R, C> {
    repo: R,
    clock: C,
    batch: i64,
}

impl<R: EmailCodeRetention, C: Clock + Send + Sync> EmailCodePruner<R, C> {
    pub const fn new(repo: R, clock: C) -> Self {
        Self {
            repo,
            clock,
            batch: EMAIL_CODE_PRUNE_BATCH,
        }
    }

    /// Deletes all rows older than [`EMAIL_CODE_RETENTION`] in bounded batches,
    /// stopping once a batch deletes fewer than `batch` rows.
    pub async fn prune_once(&self) -> Result<u64, AuthError> {
        let cutoff = OffsetDateTime::from(self.clock.now().0) - EMAIL_CODE_RETENTION;
        let batch_limit = u64::try_from(self.batch).unwrap_or(0);
        let mut total = 0_u64;
        loop {
            let deleted = self.repo.prune_email_codes(cutoff, self.batch).await?;
            total = total.saturating_add(deleted);
            if deleted < batch_limit || batch_limit == 0 {
                return Ok(total);
            }
        }
    }

    /// Runs one prune pass at startup, then repeats hourly until `cancel` is cancelled.
    pub async fn run(self, cancel: CancellationToken) {
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                result = self.prune_once() => match result {
                    Ok(deleted) => {
                        tracing::info!(target: "relay::auth", deleted, "pruned expired email codes");
                    }
                    Err(_) => {
                        tracing::warn!(target: "relay::auth", "email code prune failed");
                    }
                }
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(EMAIL_CODE_PRUNE_INTERVAL) => {}
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{
        collections::VecDeque,
        sync::{
            Arc, Mutex,
            atomic::{AtomicU64, Ordering},
        },
    };

    use relay_domain::Timestamp;

    use super::*;
    use crate::modules::uow::StorageError;

    #[derive(Clone)]
    struct FixedClock(Arc<AtomicU64>);

    impl FixedClock {
        fn new(epoch_secs: u64) -> Self {
            Self(Arc::new(AtomicU64::new(epoch_secs)))
        }
    }

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp(
                std::time::UNIX_EPOCH
                    + std::time::Duration::from_secs(self.0.load(Ordering::SeqCst)),
            )
        }
    }

    #[derive(Clone, Default)]
    struct FakeRetention {
        responses: Arc<Mutex<VecDeque<Result<u64, AuthError>>>>,
        calls: Arc<Mutex<Vec<(OffsetDateTime, i64)>>>,
    }

    impl FakeRetention {
        fn with_counts(counts: impl IntoIterator<Item = Result<u64, AuthError>>) -> Self {
            Self {
                responses: Arc::new(Mutex::new(counts.into_iter().collect())),
                calls: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn calls(&self) -> Vec<(OffsetDateTime, i64)> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl EmailCodeRetention for FakeRetention {
        async fn prune_email_codes(
            &self,
            older_than: OffsetDateTime,
            batch: i64,
        ) -> Result<u64, AuthError> {
            self.calls.lock().unwrap().push((older_than, batch));
            self.responses.lock().unwrap().pop_front().unwrap_or(Ok(0))
        }
    }

    #[tokio::test]
    async fn prune_once_loops_full_batches_and_stops_when_partial_or_empty() {
        let now_secs = 1_800_000_000_u64;
        let expected_cutoff = OffsetDateTime::from_unix_timestamp(i64::try_from(now_secs).unwrap())
            .unwrap()
            - Duration::hours(24);

        // Full batches (1000, 1000) continue; a partial batch (42) stops the loop.
        let repo = FakeRetention::with_counts([Ok(1000), Ok(1000), Ok(42), Ok(999)]);
        let pruner = EmailCodePruner::new(repo.clone(), FixedClock::new(now_secs));
        assert_eq!(pruner.prune_once().await.unwrap(), 2042);
        let calls = repo.calls();
        assert_eq!(calls.len(), 3, "must stop right after partial batch 42");
        assert!(calls.iter().all(|&(cutoff, batch)| {
            cutoff == expected_cutoff && batch == EMAIL_CODE_PRUNE_BATCH
        }));

        // An exact full batch followed by 0 stops on 0.
        let repo = FakeRetention::with_counts([Ok(1000), Ok(0), Ok(500)]);
        let pruner = EmailCodePruner::new(repo.clone(), FixedClock::new(now_secs));
        assert_eq!(pruner.prune_once().await.unwrap(), 1000);
        assert_eq!(repo.calls().len(), 2);

        // Immediate zero stops in one call.
        let repo = FakeRetention::with_counts([Ok(0)]);
        let pruner = EmailCodePruner::new(repo.clone(), FixedClock::new(now_secs));
        assert_eq!(pruner.prune_once().await.unwrap(), 0);
        assert_eq!(repo.calls().len(), 1);
    }

    #[tokio::test]
    async fn prune_once_propagates_storage_error_without_continuing() {
        let repo = FakeRetention::with_counts([Ok(1000), Err(StorageError.into()), Ok(10)]);
        let pruner = EmailCodePruner::new(repo.clone(), FixedClock::new(1_800_000_000));
        assert!(matches!(
            pruner.prune_once().await,
            Err(AuthError::Storage(_))
        ));
        assert_eq!(repo.calls().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn background_pruner_runs_at_startup_then_hourly_and_stops_on_cancel() {
        let repo = FakeRetention::with_counts([Ok(5), Ok(3), Ok(1)]);
        let pruner = EmailCodePruner::new(repo.clone(), FixedClock::new(1_800_000_000));
        let cancel = CancellationToken::new();
        let task = tokio::spawn(pruner.run(cancel.clone()));

        // Runs once immediately at startup.
        tokio::task::yield_now().await;
        assert_eq!(repo.calls().len(), 1);

        // Does not run again before an hour has elapsed.
        tokio::time::advance(std::time::Duration::from_secs(3599)).await;
        tokio::task::yield_now().await;
        assert_eq!(repo.calls().len(), 1);

        // Runs again at the hourly boundary.
        tokio::time::advance(std::time::Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(repo.calls().len(), 2);

        cancel.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
    }
}

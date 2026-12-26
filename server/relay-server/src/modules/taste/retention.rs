//! Hourly retention cleanup for left taste periods and expired introductions (`ADR-064`; `BE-031`, `BE-048`, `SEC-001`).

use std::future::Future;

use relay_domain::Clock;
use tokio_util::sync::CancellationToken;

use super::{CleanupResult, TasteError, TasteRemoval, TasteRemovalRepository};
use crate::modules::{
    uow::{EligibilityBarrier, UnitOfWork},
    users::CleanupUsers,
};

/// Maximum closed periods removed per `clean_up` call inside a pass.
pub const TASTE_CLEANUP_BATCH: usize = 100;

/// Interval between scheduled taste cleanup passes.
pub const TASTE_CLEANUP_INTERVAL: std::time::Duration = std::time::Duration::from_secs(3600);

/// Cleanup job contract consumed by [`TastePruner`].
pub trait TasteCleanup: Send + Sync {
    /// Cleans up at most `limit` closed periods and returns how many periods were removed.
    fn clean_up(
        &self,
        limit: usize,
    ) -> impl Future<Output = Result<CleanupResult, TasteError>> + Send;
}

impl<U, R, B, US, C> TasteCleanup for TasteRemoval<U, R, B, US, C>
where
    U: UnitOfWork,
    R: TasteRemovalRepository<U::Tx>,
    B: EligibilityBarrier<U::Tx>,
    US: CleanupUsers<U::Tx>,
    C: Clock + Send + Sync,
{
    fn clean_up(
        &self,
        limit: usize,
    ) -> impl Future<Output = Result<CleanupResult, TasteError>> + Send {
        TasteRemoval::clean_up(self, limit)
    }
}

/// Background retention worker for taste data (`ADR-064`, `BE-031`, `BE-048`, `SEC-001`).
///
/// Runs once immediately at startup and then hourly until `cancel` is cancelled, logging only
/// aggregate removed counts without identifiers or taste data (`SEC-001`).
pub struct TastePruner<J> {
    job: J,
    batch: usize,
}

impl<J: TasteCleanup> TastePruner<J> {
    pub const fn new(job: J) -> Self {
        Self {
            job,
            batch: TASTE_CLEANUP_BATCH,
        }
    }

    /// Attempts one bounded batch; later passes continue from its cursors.
    pub async fn clean_up_once(&self) -> Result<CleanupResult, TasteError> {
        self.job.clean_up(self.batch).await
    }

    /// Runs one cleanup pass at startup, then repeats hourly until `cancel` is cancelled.
    pub async fn run(self, cancel: CancellationToken) {
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                result = self.clean_up_once() => match result {
                    Ok(result) => {
                        tracing::info!(target: "relay::taste", removed = result.removed, failures = result.failures, "cleaned up left taste periods");
                    }
                    Err(_) => {
                        tracing::warn!(target: "relay::taste", "taste cleanup failed");
                    }
                }
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(TASTE_CLEANUP_INTERVAL) => {}
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };

    use super::*;

    #[derive(Clone, Default)]
    struct FakeCleanup {
        responses: Arc<Mutex<VecDeque<Result<u64, TasteError>>>>,
        calls: Arc<Mutex<Vec<usize>>>,
    }

    impl FakeCleanup {
        fn with_counts(counts: impl IntoIterator<Item = Result<u64, TasteError>>) -> Self {
            Self {
                responses: Arc::new(Mutex::new(counts.into_iter().collect())),
                calls: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn calls(&self) -> Vec<usize> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl TasteCleanup for FakeCleanup {
        async fn clean_up(&self, limit: usize) -> Result<CleanupResult, TasteError> {
            self.calls.lock().unwrap().push(limit);
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(0))
                .map(|removed| CleanupResult {
                    removed,
                    failures: 0,
                })
        }
    }

    #[tokio::test]
    async fn clean_up_once_runs_one_bounded_batch() {
        let job = FakeCleanup::with_counts([Ok(5), Ok(3)]);
        let pruner = TastePruner::new(job.clone());
        assert_eq!(pruner.clean_up_once().await.unwrap().removed, 5);
        assert_eq!(job.calls(), vec![TASTE_CLEANUP_BATCH]);
    }

    #[tokio::test(start_paused = true)]
    async fn background_pruner_runs_at_startup_then_hourly_and_stops_on_cancel() {
        let job = FakeCleanup::with_counts([Ok(5), Ok(3), Ok(1)]);
        let pruner = TastePruner::new(job.clone());
        let cancel = CancellationToken::new();
        let task = tokio::spawn(pruner.run(cancel.clone()));

        tokio::task::yield_now().await;
        assert_eq!(job.calls().len(), 1);

        tokio::time::advance(std::time::Duration::from_secs(3599)).await;
        tokio::task::yield_now().await;
        assert_eq!(job.calls().len(), 1);

        tokio::time::advance(std::time::Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(job.calls().len(), 2);

        cancel.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn background_pruner_logs_only_counts() {
        if crate::telemetry::passed_in_own_process(
            module_path!(),
            "background_pruner_logs_only_counts",
        ) {
            return;
        }
        let (logs, _guard) = crate::telemetry::capture_logs();
        let job = FakeCleanup::with_counts([Ok(5)]);
        let cancel = CancellationToken::new();
        let task = tokio::spawn(TastePruner::new(job.clone()).run(cancel.clone()));
        tokio::task::yield_now().await;
        cancel.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
        let logs = String::from_utf8(logs.lock().unwrap().clone()).unwrap();
        let line: serde_json::Value = serde_json::from_str(logs.lines().next().unwrap()).unwrap();
        assert_eq!(logs.lines().count(), 1);
        assert_eq!(
            line["fields"],
            serde_json::json!({"message": "cleaned up left taste periods", "removed": 5, "failures": 0})
        );
    }
}

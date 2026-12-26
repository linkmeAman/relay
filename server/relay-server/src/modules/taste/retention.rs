//! Hourly retention cleanup for left taste periods and expired introductions (`ADR-064`; `BE-031`, `BE-048`, `SEC-001`).

use std::future::Future;

use relay_domain::Clock;
use tokio_util::sync::CancellationToken;

use super::{
    CleanupResult, KEPT_DAYS, ReportAdmin, TasteError, TasteRemoval, TasteRemovalRepository,
    TasteReportsRepository,
};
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

/// Handled-report cleanup contract consumed by [`TastePruner`].
pub trait ReportCleanup: Send + Sync {
    fn prune_handled(&self) -> impl Future<Output = Result<u64, TasteError>> + Send;
}

impl<U, R> ReportCleanup for ReportAdmin<U, R>
where
    U: UnitOfWork,
    R: TasteReportsRepository<U::Tx>,
{
    async fn prune_handled(&self) -> Result<u64, TasteError> {
        ReportAdmin::prune_handled(self, KEPT_DAYS).await
    }
}

/// Background retention worker for taste data (`ADR-064`, `BE-031`, `BE-048`, `SEC-001`).
///
/// Runs once immediately at startup and then hourly until `cancel` is cancelled, logging only
/// aggregate removed counts without identifiers or taste data (`SEC-001`).
pub struct TastePruner<J, R> {
    job: J,
    reports: R,
    batch: usize,
}

impl<J: TasteCleanup, R: ReportCleanup> TastePruner<J, R> {
    pub const fn new(job: J, reports: R) -> Self {
        Self {
            job,
            reports,
            batch: TASTE_CLEANUP_BATCH,
        }
    }

    /// Attempts one bounded batch; later passes continue from its cursors.
    pub async fn clean_up_once(&self) -> Result<CleanupResult, TasteError> {
        self.job.clean_up(self.batch).await
    }

    /// Runs both cleanup jobs once, independently logging their outcomes.
    pub async fn run_once(&self) {
        match self.clean_up_once().await {
            Ok(result) => {
                tracing::info!(target: "relay::taste", removed = result.removed, failures = result.failures, "cleaned up left taste periods");
            }
            Err(_) => {
                tracing::warn!(target: "relay::taste", "taste cleanup failed");
            }
        }
        match self.reports.prune_handled().await {
            Ok(0) => {}
            Ok(deleted) => {
                tracing::info!(target: "relay::taste", deleted, "cleaned up handled reports");
            }
            Err(_) => tracing::warn!(target: "relay::taste", "report cleanup failed"),
        }
    }

    /// Runs one cleanup pass at startup, then repeats hourly until `cancel` is cancelled.
    pub async fn run(self, cancel: CancellationToken) {
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                () = self.run_once() => {}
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

    impl ReportCleanup for FakeCleanup {
        async fn prune_handled(&self) -> Result<u64, TasteError> {
            self.calls.lock().unwrap().push(0);
            self.responses.lock().unwrap().pop_front().unwrap_or(Ok(0))
        }
    }

    #[tokio::test]
    async fn clean_up_once_runs_one_bounded_batch() {
        let job = FakeCleanup::with_counts([Ok(5), Ok(3)]);
        let pruner = TastePruner::new(job.clone(), FakeCleanup::default());
        assert_eq!(pruner.clean_up_once().await.unwrap().removed, 5);
        assert_eq!(job.calls(), vec![TASTE_CLEANUP_BATCH]);
    }

    #[tokio::test(start_paused = true)]
    async fn background_pruner_runs_at_startup_then_hourly_and_stops_on_cancel() {
        let job = FakeCleanup::with_counts([Ok(5), Ok(3), Ok(1)]);
        let reports = FakeCleanup::with_counts([Ok(2), Ok(1)]);
        let pruner = TastePruner::new(job.clone(), reports.clone());
        let cancel = CancellationToken::new();
        let task = tokio::spawn(pruner.run(cancel.clone()));

        tokio::task::yield_now().await;
        assert_eq!(job.calls().len(), 1);
        assert_eq!(reports.calls().len(), 1);

        tokio::time::advance(std::time::Duration::from_secs(3599)).await;
        tokio::task::yield_now().await;
        assert_eq!(job.calls().len(), 1);
        assert_eq!(reports.calls().len(), 1);

        tokio::time::advance(std::time::Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(job.calls().len(), 2);
        assert_eq!(reports.calls().len(), 2);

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
        let task = tokio::spawn(
            TastePruner::new(job.clone(), FakeCleanup::with_counts([Ok(2)])).run(cancel.clone()),
        );
        tokio::task::yield_now().await;
        cancel.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
        TastePruner::new(FakeCleanup::default(), FakeCleanup::with_counts([Ok(0)]))
            .run_once()
            .await;
        TastePruner::new(
            FakeCleanup::default(),
            FakeCleanup::with_counts([Err(TasteError::InvalidInput)]),
        )
        .run_once()
        .await;
        let logs = String::from_utf8(logs.lock().unwrap().clone()).unwrap();
        let lines: Vec<serde_json::Value> = logs
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            lines.iter().map(|line| &line["fields"]).collect::<Vec<_>>(),
            vec![
                &serde_json::json!({"message": "cleaned up left taste periods", "removed": 5, "failures": 0}),
                &serde_json::json!({"message": "cleaned up handled reports", "deleted": 2}),
                &serde_json::json!({"message": "cleaned up left taste periods", "removed": 0, "failures": 0}),
                &serde_json::json!({"message": "cleaned up left taste periods", "removed": 0, "failures": 0}),
                &serde_json::json!({"message": "report cleanup failed"}),
            ]
        );
        assert_eq!(lines[4]["level"], "WARN");
    }

    #[tokio::test(start_paused = true)]
    async fn failures_do_not_stop_the_other_job_or_later_passes() {
        let periods = FakeCleanup::with_counts([Err(TasteError::InvalidInput), Ok(1), Ok(1)]);
        let reports = FakeCleanup::with_counts([Ok(1), Err(TasteError::InvalidInput), Ok(1)]);
        let pruner = TastePruner::new(periods.clone(), reports.clone());
        let cancel = CancellationToken::new();
        let task = tokio::spawn(pruner.run(cancel.clone()));

        tokio::task::yield_now().await;
        assert_eq!(periods.calls().len(), 1);
        assert_eq!(reports.calls().len(), 1);

        tokio::time::advance(TASTE_CLEANUP_INTERVAL).await;
        tokio::task::yield_now().await;
        assert_eq!(periods.calls().len(), 2);
        assert_eq!(reports.calls().len(), 2);

        tokio::time::advance(TASTE_CLEANUP_INTERVAL).await;
        tokio::task::yield_now().await;
        assert_eq!(periods.calls().len(), 3);
        assert_eq!(reports.calls().len(), 3);

        cancel.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
    }
}

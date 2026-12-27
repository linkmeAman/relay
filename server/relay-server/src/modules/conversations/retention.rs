//! Hourly cleanup of handled chat reports (ADR-072; SEC-001).

use std::future::Future;

use tokio_util::sync::CancellationToken;

use super::{ChatReportAdmin, ChatReportsRepository};
use crate::modules::{
    taste::{KEPT_DAYS, TASTE_CLEANUP_INTERVAL},
    uow::{StorageError, UnitOfWork},
};

pub trait ChatReportCleanup: Send + Sync {
    fn prune_handled(&self) -> impl Future<Output = Result<u64, StorageError>> + Send;
}

impl<U, R> ChatReportCleanup for ChatReportAdmin<U, R>
where
    U: UnitOfWork,
    R: ChatReportsRepository<U::Tx>,
{
    async fn prune_handled(&self) -> Result<u64, StorageError> {
        ChatReportAdmin::prune_handled(self, KEPT_DAYS).await
    }
}

/// Runs chat report cleanup at startup and hourly until cancelled.
pub struct ChatReportPruner<J> {
    job: J,
}

impl<J: ChatReportCleanup> ChatReportPruner<J> {
    pub const fn new(job: J) -> Self {
        Self { job }
    }

    async fn run_once(&self) {
        match self.job.prune_handled().await {
            Ok(0) => {}
            Ok(deleted) => {
                tracing::info!(target: "relay::conversations", deleted, "cleaned up handled chat reports");
            }
            Err(_) => tracing::warn!(target: "relay::conversations", "chat report cleanup failed"),
        }
    }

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
        responses: Arc<Mutex<VecDeque<Result<u64, StorageError>>>>,
        calls: Arc<Mutex<usize>>,
    }

    impl FakeCleanup {
        fn with_counts(counts: impl IntoIterator<Item = Result<u64, StorageError>>) -> Self {
            Self {
                responses: Arc::new(Mutex::new(counts.into_iter().collect())),
                calls: Arc::new(Mutex::new(0)),
            }
        }
    }

    impl ChatReportCleanup for FakeCleanup {
        async fn prune_handled(&self) -> Result<u64, StorageError> {
            *self.calls.lock().unwrap() += 1;
            self.responses.lock().unwrap().pop_front().unwrap_or(Ok(0))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn runs_at_start_and_hourly_after_errors_until_cancelled() {
        let job = FakeCleanup::with_counts([Err(StorageError), Ok(2), Ok(1)]);
        let cancel = CancellationToken::new();
        let task = tokio::spawn(ChatReportPruner::new(job.clone()).run(cancel.clone()));

        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 1);
        tokio::time::advance(TASTE_CLEANUP_INTERVAL - std::time::Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 1);
        tokio::time::advance(std::time::Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 2);

        cancel.cancel();
        task.await.unwrap();
        tokio::time::advance(TASTE_CLEANUP_INTERVAL).await;
        assert_eq!(*job.calls.lock().unwrap(), 2);
    }

    #[tokio::test]
    async fn logs_only_positive_counts_and_redacted_errors() {
        if crate::telemetry::passed_in_own_process(
            module_path!(),
            "logs_only_positive_counts_and_redacted_errors",
        ) {
            return;
        }
        let (logs, _guard) = crate::telemetry::capture_logs();
        let pruner =
            ChatReportPruner::new(FakeCleanup::with_counts([Ok(0), Ok(2), Err(StorageError)]));
        pruner.run_once().await;
        pruner.run_once().await;
        pruner.run_once().await;
        let logs = String::from_utf8(logs.lock().unwrap().clone()).unwrap();
        let lines: Vec<serde_json::Value> = logs
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines[0]["fields"],
            serde_json::json!({"message": "cleaned up handled chat reports", "deleted": 2})
        );
        assert_eq!(
            lines[1]["fields"],
            serde_json::json!({"message": "chat report cleanup failed"})
        );
        assert_eq!(lines[1]["level"], "WARN");
    }
}

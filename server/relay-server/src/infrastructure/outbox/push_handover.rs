//! Hands push jobs over one at a time, apart from the wake batches (ADR-059, BE-017, BE-018).
use super::{OutboxError, PushHandoverStore, publisher::OutboxMetrics};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub struct PushHandoverWorker<S, M> {
    _store: S,
    _metrics: Arc<M>,
}

impl<S: PushHandoverStore, M: OutboxMetrics> PushHandoverWorker<S, M> {
    pub fn new(store: S, metrics: Arc<M>) -> Self {
        Self {
            _store: store,
            _metrics: metrics,
        }
    }

    // Seam of the test commit: does nothing yet.
    pub async fn handover_next(&mut self) -> Result<bool, OutboxError> {
        Ok(false)
    }

    pub async fn run(self, cancel: CancellationToken) {
        cancel.cancelled().await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{
        infrastructure::outbox::{
            ClaimedPush, HandoverFailure, HandoverOutcome, HandoverSkipReason, MAX_ATTEMPTS,
            backoff,
        },
        observability::ServerMetrics,
    };
    use std::{collections::VecDeque, sync::Mutex, time::Duration};
    use time::OffsetDateTime;

    type Recorded = Arc<Mutex<Vec<(ClaimedPush, OffsetDateTime, bool)>>>;

    /// Plays back handover results, then stays empty. `record` answers every failure.
    struct Store {
        results: VecDeque<Result<HandoverOutcome, HandoverFailure>>,
        record: Result<bool, OutboxError>,
        recorded: Recorded,
    }
    impl PushHandoverStore for Store {
        async fn handover_one(&mut self) -> Result<HandoverOutcome, HandoverFailure> {
            self.results
                .pop_front()
                .unwrap_or(Ok(HandoverOutcome::Empty))
        }
        async fn record_failure(
            &mut self,
            job: ClaimedPush,
            next_attempt: OffsetDateTime,
            dead: bool,
        ) -> Result<bool, OutboxError> {
            self.recorded
                .lock()
                .unwrap()
                .push((job, next_attempt, dead));
            self.record
        }
    }

    const SETTLED: Result<HandoverOutcome, HandoverFailure> = Ok(HandoverOutcome::WithoutAttempt(
        HandoverSkipReason::NotConfigured,
    ));

    fn failed(attempts: u32) -> Result<HandoverOutcome, HandoverFailure> {
        Err(HandoverFailure {
            error: OutboxError::InvalidRow,
            claimed: Some(ClaimedPush {
                id: 7,
                attempts: i32::try_from(attempts).unwrap(),
            }),
        })
    }

    fn worker(
        results: impl Into<VecDeque<Result<HandoverOutcome, HandoverFailure>>>,
        record: Result<bool, OutboxError>,
        metrics: &ServerMetrics,
    ) -> (
        PushHandoverWorker<Store, crate::observability::PrometheusOutboxMetrics>,
        Recorded,
    ) {
        let recorded = Recorded::default();
        let store = Store {
            results: results.into(),
            record,
            recorded: Arc::clone(&recorded),
        };
        let worker = PushHandoverWorker::new(store, Arc::new(metrics.outbox()));
        (worker, recorded)
    }

    /// Published, failed, dead-lettered, batch errors and jobs settled as `not_configured`.
    fn counts(metrics: &ServerMetrics) -> [String; 5] {
        let text = metrics.encode_prometheus_text().unwrap();
        [
            "relay_outbox_attempts_total{outcome=\"published\"} ",
            "relay_outbox_attempts_total{outcome=\"failed\"} ",
            "relay_outbox_dead_letter_total ",
            "relay_outbox_batch_errors_total ",
            "relay_push_handovers_without_attempt_total{reason=\"not_configured\"} ",
        ]
        .map(|series| {
            let value = text.lines().find_map(|line| line.strip_prefix(series));
            value.unwrap_or("missing").to_owned()
        })
    }

    /// Catches: a failure without backoff, dead one attempt early or late, or counted twice.
    #[tokio::test]
    async fn failures_back_off_and_die_at_the_limit() {
        let metrics = ServerMetrics::new();
        let results = [
            failed(3),
            failed(MAX_ATTEMPTS - 2),
            failed(MAX_ATTEMPTS - 1),
            SETTLED,
        ];
        let (mut worker, recorded) = worker(results, Ok(true), &metrics);
        let before = OffsetDateTime::now_utc();
        for _ in 0..4 {
            assert!(worker.handover_next().await.unwrap());
        }
        assert!(!worker.handover_next().await.unwrap());
        let recorded = recorded.lock().unwrap();
        assert_eq!(
            recorded.iter().map(|r| r.2).collect::<Vec<_>>(),
            [false, false, true]
        );
        for (job, next_attempt, _) in recorded.iter() {
            let delay = *next_attempt - before - backoff(u32::try_from(job.attempts).unwrap());
            assert!(delay >= time::Duration::ZERO && delay < time::Duration::minutes(1));
        }
        assert_eq!(counts(&metrics), ["1", "3", "1", "0", "1"]);
    }

    /// Catches: failure or dead metrics for a job that another worker settled meanwhile (N1-28).
    #[tokio::test]
    async fn a_stale_failure_counts_nothing() {
        let metrics = ServerMetrics::new();
        let (mut worker, recorded) = worker([failed(MAX_ATTEMPTS - 1)], Ok(false), &metrics);
        assert!(worker.handover_next().await.unwrap());
        assert_eq!(recorded.lock().unwrap().len(), 1);
        assert_eq!(counts(&metrics), ["0", "0", "0", "0", "0"]);
    }

    /// Catches: blaming a job for an error that is not its own, and errors no alert can see.
    #[tokio::test]
    async fn errors_without_a_recorded_job_count_as_batch_errors() {
        let metrics = ServerMetrics::new();
        let error = OutboxError::AttemptsUnavailable;
        let nobody = Err(HandoverFailure {
            error,
            claimed: None,
        });
        let (mut worker, recorded) = worker(
            [nobody, failed(0)],
            Err(OutboxError::InvalidClaim),
            &metrics,
        );
        assert_eq!(worker.handover_next().await, Err(error));
        assert!(recorded.lock().unwrap().is_empty());
        assert_eq!(worker.handover_next().await, Err(OutboxError::InvalidClaim));
        assert_eq!(counts(&metrics), ["0", "0", "0", "2", "0"]);
    }

    /// Catches: waiting for a poll after a failed job, spinning after an error, a deaf shutdown.
    #[tokio::test(start_paused = true)]
    async fn run_passes_failed_jobs_waits_after_errors_and_stops() {
        let metrics = ServerMetrics::new();
        let error = OutboxError::AttemptsUnavailable;
        let nobody = Err(HandoverFailure {
            error,
            claimed: None,
        });
        let (worker, _) = worker([failed(0), SETTLED, nobody, SETTLED], Ok(true), &metrics);
        let cancel = CancellationToken::new();
        let task = tokio::spawn(worker.run(cancel.clone()));
        tokio::time::sleep(Duration::from_millis(249)).await;
        assert_eq!(counts(&metrics), ["1", "1", "0", "1", "1"]);
        tokio::time::sleep(Duration::from_millis(2)).await;
        assert_eq!(counts(&metrics), ["2", "1", "0", "1", "2"]);
        cancel.cancel();
        tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
    }
}

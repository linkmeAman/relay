//! Receipt writer port and metrics decorator for WebSocket dispatch (`ADR-016`, `ADR-028`, `PRO-040`).

use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex, PoisonError},
};

use relay_domain::{ConversationId, DeviceId, EventSeq, SequenceNumber, UserId};

use crate::modules::receipts::{
    AckOutcome, ReadOutcome, ReceiptsError, ReceiptsPorts, ReceiptsService,
};

/// Facade over `ReceiptsService` so WebSocket dispatch and tests stay decoupled from concrete ports.
pub trait ReceiptWriter: Send + Sync + 'static {
    fn ack_cursor(
        &self,
        caller: UserId,
        caller_device: DeviceId,
        cursor: EventSeq,
    ) -> impl Future<Output = Result<AckOutcome, ReceiptsError>> + Send;

    fn mark_read(
        &self,
        caller: UserId,
        caller_device: DeviceId,
        conversation_id: ConversationId,
        requested: SequenceNumber,
    ) -> impl Future<Output = Result<ReadOutcome, ReceiptsError>> + Send;
}

impl<P: ReceiptsPorts + 'static> ReceiptWriter for ReceiptsService<P> {
    fn ack_cursor(
        &self,
        caller: UserId,
        caller_device: DeviceId,
        cursor: EventSeq,
    ) -> impl Future<Output = Result<AckOutcome, ReceiptsError>> + Send {
        ReceiptsService::ack_cursor(self, caller, caller_device, cursor)
    }

    fn mark_read(
        &self,
        caller: UserId,
        caller_device: DeviceId,
        conversation_id: ConversationId,
        requested: SequenceNumber,
    ) -> impl Future<Output = Result<ReadOutcome, ReceiptsError>> + Send {
        ReceiptsService::mark_read(self, caller, caller_device, conversation_id, requested)
    }
}

/// Bounded receipt operation label (`ADR-028` §4, `SEC-001`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReceiptOperation {
    Ack,
    Read,
}

impl ReceiptOperation {
    /// Returns the static label/log representation (`"ack"` or `"read"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ack => "ack",
            Self::Read => "read",
        }
    }
}

/// Bounded outcome label for `relay_receipt_requests_total` (`ADR-028` §4, `SEC-001`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReceiptOutcome {
    Advanced,
    Unchanged,
    Rejected,
    ResetRequired,
    Inactive,
    Error,
}

/// Internal port recording aggregate receipt request counts without coupling
/// `transport::ws` to a concrete exporter (`ADR-028`, `SEC-001`).
pub trait ReceiptMetrics: Send + Sync {
    fn record(&self, operation: ReceiptOperation, outcome: ReceiptOutcome);
}

impl<T: ReceiptMetrics + ?Sized> ReceiptMetrics for Arc<T> {
    fn record(&self, operation: ReceiptOperation, outcome: ReceiptOutcome) {
        (**self).record(operation, outcome);
    }
}

/// In-memory [`ReceiptMetrics`] adapter for unit tests.
#[derive(Debug, Default)]
pub struct InMemoryReceiptMetrics {
    counts: Mutex<HashMap<(ReceiptOperation, ReceiptOutcome), u64>>,
}

impl InMemoryReceiptMetrics {
    /// Number of completed requests recorded for `(operation, outcome)`.
    pub fn count(&self, operation: ReceiptOperation, outcome: ReceiptOutcome) -> u64 {
        self.counts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(operation, outcome))
            .copied()
            .unwrap_or(0)
    }

    /// Total number of completed receipt requests recorded across all operations and outcomes.
    pub fn total(&self) -> u64 {
        self.counts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .sum()
    }
}

impl ReceiptMetrics for InMemoryReceiptMetrics {
    fn record(&self, operation: ReceiptOperation, outcome: ReceiptOutcome) {
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = counts.entry((operation, outcome)).or_insert(0);
        *entry = entry.saturating_add(1);
    }
}

/// Decorator over [`ReceiptWriter`] that counts completed receipt requests by operation and outcome.
/// Dropped in-flight futures do not reach `record` and are not counted.
pub struct MeteredReceipts<R> {
    inner: R,
    metrics: Arc<dyn ReceiptMetrics>,
}

impl<R> MeteredReceipts<R> {
    /// Wraps `inner` and emits metrics into `metrics`.
    pub fn new(inner: R, metrics: impl ReceiptMetrics + 'static) -> Self {
        Self {
            inner,
            metrics: Arc::new(metrics),
        }
    }
}

fn error_outcome(err: &ReceiptsError) -> ReceiptOutcome {
    match err {
        ReceiptsError::InvalidCursor
        | ReceiptsError::InvalidReadSequence
        | ReceiptsError::NotFound => ReceiptOutcome::Rejected,
        ReceiptsError::ResetRequired { .. } => ReceiptOutcome::ResetRequired,
        ReceiptsError::Inactive(_) => ReceiptOutcome::Inactive,
        ReceiptsError::Storage(_) => ReceiptOutcome::Error,
    }
}

impl<R: ReceiptWriter> ReceiptWriter for MeteredReceipts<R> {
    async fn ack_cursor(
        &self,
        caller: UserId,
        caller_device: DeviceId,
        cursor: EventSeq,
    ) -> Result<AckOutcome, ReceiptsError> {
        let result = self.inner.ack_cursor(caller, caller_device, cursor).await;
        let outcome = match &result {
            Ok(out) if out.cursor > out.prev_max => ReceiptOutcome::Advanced,
            Ok(_) => ReceiptOutcome::Unchanged,
            Err(err) => error_outcome(err),
        };
        self.metrics.record(ReceiptOperation::Ack, outcome);
        result
    }

    async fn mark_read(
        &self,
        caller: UserId,
        caller_device: DeviceId,
        conversation_id: ConversationId,
        requested: SequenceNumber,
    ) -> Result<ReadOutcome, ReceiptsError> {
        let result = self
            .inner
            .mark_read(caller, caller_device, conversation_id, requested)
            .await;
        let outcome = match &result {
            Ok(out) if out.advanced => ReceiptOutcome::Advanced,
            Ok(_) => ReceiptOutcome::Unchanged,
            Err(err) => error_outcome(err),
        };
        self.metrics.record(ReceiptOperation::Read, outcome);
        result
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::modules::{devices::InactiveCause, uow::StorageError};
    use std::collections::VecDeque;
    use tokio::sync::Notify;
    use uuid::Uuid;

    struct ScriptedWriter {
        ack_results: Mutex<VecDeque<Result<AckOutcome, ReceiptsError>>>,
        read_results: Mutex<VecDeque<Result<ReadOutcome, ReceiptsError>>>,
        block_ack: Option<Arc<Notify>>,
    }

    impl ScriptedWriter {
        fn new(
            ack_results: Vec<Result<AckOutcome, ReceiptsError>>,
            read_results: Vec<Result<ReadOutcome, ReceiptsError>>,
        ) -> Self {
            Self {
                ack_results: Mutex::new(ack_results.into()),
                read_results: Mutex::new(read_results.into()),
                block_ack: None,
            }
        }
    }

    impl ReceiptWriter for ScriptedWriter {
        async fn ack_cursor(
            &self,
            _: UserId,
            _: DeviceId,
            _: EventSeq,
        ) -> Result<AckOutcome, ReceiptsError> {
            if let Some(entered) = &self.block_ack {
                entered.notify_one();
                std::future::pending::<()>().await;
            }
            self.ack_results.lock().unwrap().pop_front().unwrap()
        }

        async fn mark_read(
            &self,
            _: UserId,
            _: DeviceId,
            _: ConversationId,
            _: SequenceNumber,
        ) -> Result<ReadOutcome, ReceiptsError> {
            self.read_results.lock().unwrap().pop_front().unwrap()
        }
    }

    fn uid() -> UserId {
        UserId(Uuid::from_u128(1))
    }
    fn did() -> DeviceId {
        DeviceId(Uuid::from_u128(2))
    }
    fn cid() -> ConversationId {
        ConversationId(Uuid::from_u128(3))
    }

    #[tokio::test]
    async fn metered_receipts_records_every_operation_and_outcome() {
        let metrics = Arc::new(InMemoryReceiptMetrics::default());
        let writer = MeteredReceipts::new(
            ScriptedWriter::new(
                vec![
                    Ok(AckOutcome {
                        cursor: EventSeq(5),
                        prev_max: EventSeq(2),
                        advanced_conversations: 1,
                        receipts_emitted: 1,
                    }),
                    Ok(AckOutcome {
                        cursor: EventSeq(5),
                        prev_max: EventSeq(5),
                        advanced_conversations: 0,
                        receipts_emitted: 0,
                    }),
                    Err(ReceiptsError::InvalidCursor),
                    Err(ReceiptsError::ResetRequired { head: EventSeq(9) }),
                    Err(ReceiptsError::Inactive(InactiveCause::DeviceRevoked)),
                    Err(ReceiptsError::Storage(StorageError)),
                ],
                vec![
                    Ok(ReadOutcome {
                        last_read_sequence: SequenceNumber(3),
                        advanced: true,
                    }),
                    Ok(ReadOutcome {
                        last_read_sequence: SequenceNumber(3),
                        advanced: false,
                    }),
                    Err(ReceiptsError::InvalidReadSequence),
                    Err(ReceiptsError::NotFound),
                    Err(ReceiptsError::Inactive(InactiveCause::UserDeleted)),
                    Err(ReceiptsError::Inactive(InactiveCause::UnknownDevice)),
                    Err(ReceiptsError::Storage(StorageError)),
                ],
            ),
            Arc::clone(&metrics),
        );

        for seq in 0..6 {
            let _ = writer.ack_cursor(uid(), did(), EventSeq(seq)).await;
        }
        for seq in 0..7 {
            let _ = writer
                .mark_read(uid(), did(), cid(), SequenceNumber(seq))
                .await;
        }

        assert_eq!(
            metrics.count(ReceiptOperation::Ack, ReceiptOutcome::Advanced),
            1
        );
        assert_eq!(
            metrics.count(ReceiptOperation::Ack, ReceiptOutcome::Unchanged),
            1
        );
        assert_eq!(
            metrics.count(ReceiptOperation::Ack, ReceiptOutcome::Rejected),
            1
        );
        assert_eq!(
            metrics.count(ReceiptOperation::Ack, ReceiptOutcome::ResetRequired),
            1
        );
        assert_eq!(
            metrics.count(ReceiptOperation::Ack, ReceiptOutcome::Inactive),
            1
        );
        assert_eq!(
            metrics.count(ReceiptOperation::Ack, ReceiptOutcome::Error),
            1
        );

        assert_eq!(
            metrics.count(ReceiptOperation::Read, ReceiptOutcome::Advanced),
            1
        );
        assert_eq!(
            metrics.count(ReceiptOperation::Read, ReceiptOutcome::Unchanged),
            1
        );
        assert_eq!(
            metrics.count(ReceiptOperation::Read, ReceiptOutcome::Rejected),
            2
        );
        assert_eq!(
            metrics.count(ReceiptOperation::Read, ReceiptOutcome::ResetRequired),
            0
        );
        assert_eq!(
            metrics.count(ReceiptOperation::Read, ReceiptOutcome::Inactive),
            2
        );
        assert_eq!(
            metrics.count(ReceiptOperation::Read, ReceiptOutcome::Error),
            1
        );
        assert_eq!(metrics.total(), 13);
    }

    #[tokio::test]
    async fn dropped_in_flight_request_is_not_counted() {
        let entered = Arc::new(Notify::new());
        let metrics = Arc::new(InMemoryReceiptMetrics::default());
        let writer = MeteredReceipts::new(
            ScriptedWriter {
                ack_results: Mutex::new(VecDeque::new()),
                read_results: Mutex::new(VecDeque::new()),
                block_ack: Some(Arc::clone(&entered)),
            },
            Arc::clone(&metrics),
        );

        {
            let fut = writer.ack_cursor(uid(), did(), EventSeq(1));
            tokio::pin!(fut);
            assert!(futures_util::poll!(&mut fut).is_pending());
            entered.notified().await;
        }

        assert_eq!(metrics.total(), 0);
    }
}

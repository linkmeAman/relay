//! Server-local Prometheus/OpenMetrics instrumentation (`ADR-028`, `OPS-017`, `SEC-001`).

pub mod http;

use std::{
    fmt::{self, Write as _},
    sync::atomic::AtomicU64,
    time::Duration,
};

use prometheus_client::{
    encoding::{EncodeLabelSet, EncodeLabelValue, LabelValueEncoder, prometheus_text, text},
    metrics::{counter::Counter, family::Family, gauge::Gauge, histogram::Histogram},
    registry::Registry,
};

use crate::{
    infrastructure::outbox::{
        HandoverSkipReason, publisher::OutboxMetrics, push_handover::HandoverMetrics,
    },
    modules::deletion::DeletionMetrics,
    transport::ws::{
        CloseOutcome, CloseReason, ReceiptMetrics, ReceiptOperation, ReceiptOutcome,
        SafetyPollMetrics, SafetyPollOutcome, WsCloseMetrics,
    },
};

/// Bucket bounds in seconds for `relay_ws_close_duration_seconds`, dense around the
/// 2-second close deadline (`ADR-052`).
const WS_CLOSE_DURATION_BUCKETS: [f64; 8] = [0.005, 0.025, 0.1, 0.5, 1.0, 1.9, 2.1, 5.0];

/// Every `reason` label value, used to pre-register the close series.
const CLOSE_REASONS: [CloseReason; 9] = [
    CloseReason::Unauthorized,
    CloseReason::SessionRevoked,
    CloseReason::ProtocolViolation,
    CloseReason::SlowConsumer,
    CloseReason::RateLimited,
    CloseReason::ServerDraining,
    CloseReason::ConnectionReplaced,
    CloseReason::IdleTimeout,
    CloseReason::PeerClosed,
];

/// Every `outcome` label value, used to pre-register the close series.
const CLOSE_OUTCOMES: [CloseOutcome; 3] = [
    CloseOutcome::Completed,
    CloseOutcome::DeadlineExpired,
    CloseOutcome::Error,
];

/// Every receipt `operation` label value, used to pre-register series (`ADR-028` §4).
const RECEIPT_OPERATIONS: [ReceiptOperation; 2] = [ReceiptOperation::Ack, ReceiptOperation::Read];

/// Every receipt `outcome` label value, used to pre-register series (`ADR-028` §4).
const RECEIPT_OUTCOMES: [ReceiptOutcome; 6] = [
    ReceiptOutcome::Advanced,
    ReceiptOutcome::Unchanged,
    ReceiptOutcome::Rejected,
    ReceiptOutcome::ResetRequired,
    ReceiptOutcome::Inactive,
    ReceiptOutcome::Error,
];

const POLL_OUTCOMES: [SafetyPollOutcome; 5] = [
    SafetyPollOutcome::Current,
    SafetyPollOutcome::Behind,
    SafetyPollOutcome::Reset,
    SafetyPollOutcome::NoPosition,
    SafetyPollOutcome::Error,
];

impl EncodeLabelValue for SafetyPollOutcome {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> Result<(), fmt::Error> {
        encoder.write_str(match self {
            Self::Current => "current",
            Self::Behind => "behind",
            Self::Reset => "reset",
            Self::NoPosition => "no_position",
            Self::Error => "error",
        })
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct SafetyPollLabels {
    outcome: SafetyPollOutcome,
}

impl EncodeLabelValue for CloseReason {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> Result<(), fmt::Error> {
        encoder.write_str(match self {
            Self::Unauthorized => "unauthorized",
            Self::SessionRevoked => "session_revoked",
            Self::ProtocolViolation => "protocol_violation",
            Self::SlowConsumer => "slow_consumer",
            Self::RateLimited => "rate_limited",
            Self::ServerDraining => "server_draining",
            Self::ConnectionReplaced => "connection_replaced",
            Self::IdleTimeout => "idle_timeout",
            Self::PeerClosed => "peer_closed",
        })
    }
}

impl EncodeLabelValue for CloseOutcome {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> Result<(), fmt::Error> {
        encoder.write_str(match self {
            Self::Completed => "completed",
            Self::DeadlineExpired => "deadline_expired",
            Self::Error => "error",
        })
    }
}

impl EncodeLabelValue for ReceiptOperation {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> Result<(), fmt::Error> {
        encoder.write_str(self.as_str())
    }
}

impl EncodeLabelValue for ReceiptOutcome {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> Result<(), fmt::Error> {
        encoder.write_str(match self {
            Self::Advanced => "advanced",
            Self::Unchanged => "unchanged",
            Self::Rejected => "rejected",
            Self::ResetRequired => "reset_required",
            Self::Inactive => "inactive",
            Self::Error => "error",
        })
    }
}

/// Typed label set for `relay_receipt_requests_total` (`ADR-028` §4, `SEC-001`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct ReceiptRequestLabels {
    pub operation: ReceiptOperation,
    pub outcome: ReceiptOutcome,
}

/// Typed label set for `relay_ws_closes_total` (`ADR-028` §4, `ADR-052`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct WsCloseLabels {
    pub reason: CloseReason,
    pub outcome: CloseOutcome,
}

/// Typed label set for `relay_ws_close_duration_seconds` (`ADR-028` §4, `ADR-052`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct WsCloseDurationLabels {
    pub outcome: CloseOutcome,
}

fn ws_close_duration_histogram() -> Histogram {
    Histogram::new(WS_CLOSE_DURATION_BUCKETS)
}

/// Closed outcome label values for `relay_outbox_attempts_total` (`SEC-001`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum AttemptOutcome {
    Published,
    Failed,
}

impl EncodeLabelValue for AttemptOutcome {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> Result<(), fmt::Error> {
        encoder.write_str(match self {
            Self::Published => "published",
            Self::Failed => "failed",
        })
    }
}

/// Typed label set for `relay_outbox_attempts_total` (`ADR-028` §4).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct AttemptLabels {
    pub outcome: AttemptOutcome,
}

/// Closed reason label values for `relay_push_handovers_without_attempt_total` (`SEC-001`).
impl EncodeLabelValue for HandoverSkipReason {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> Result<(), fmt::Error> {
        encoder.write_str(match self {
            Self::NotConfigured => "not_configured",
            Self::BeforeStart => "before_start",
            Self::NotAMessage => "not_a_message",
            Self::EventMissing => "event_missing",
            Self::NoDevice => "no_device",
        })
    }
}

/// Typed label set for `relay_push_handovers_without_attempt_total` (`ADR-059`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct HandoverSkipLabels {
    pub reason: HandoverSkipReason,
}

/// Closed job label values for `relay_retention_runs_total` (`SEC-001`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum RetentionJob {
    OutboxCleanup,
    PushCleanup,
    PushAddressCleanup,
}

impl EncodeLabelValue for RetentionJob {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> Result<(), fmt::Error> {
        encoder.write_str(match self {
            Self::OutboxCleanup => "outbox_cleanup",
            Self::PushCleanup => "push_cleanup",
            Self::PushAddressCleanup => "push_address_cleanup",
        })
    }
}

/// Closed outcome label values for `relay_retention_runs_total` (`SEC-001`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum RetentionOutcome {
    Ok,
    Error,
}

impl EncodeLabelValue for RetentionOutcome {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> Result<(), fmt::Error> {
        encoder.write_str(match self {
            Self::Ok => "ok",
            Self::Error => "error",
        })
    }
}

/// Typed label set for `relay_retention_runs_total` (`ADR-028` §2, §7).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct RetentionRunLabels {
    pub job: RetentionJob,
    pub outcome: RetentionOutcome,
}

/// Explicit per-server metrics registry and pre-registered metric handles (`ARC-025`, `ADR-028`).
#[derive(Debug)]
pub struct ServerMetrics {
    registry: Registry,
    pub(crate) auth_response_boundary_overruns: Counter,
    deletion_open: Gauge,
    deletion_oldest_seconds: Gauge,
    deletion_failed_batches: Counter,
    outbox_attempts: Family<AttemptLabels, Counter>,
    outbox_batch_errors: Counter,
    outbox_dead_letter: Counter,
    outbox_dead_letter_rows: Gauge,
    outbox_lag_seconds: Gauge<f64, AtomicU64>,
    outbox_purged: Counter,
    push_without_attempt: Family<HandoverSkipLabels, Counter>,
    push_oldest_due: Gauge<f64, AtomicU64>,
    push_purged: Counter,
    retention_runs: Family<RetentionRunLabels, Counter>,
    ws_closes: Family<WsCloseLabels, Counter>,
    ws_close_duration: Family<WsCloseDurationLabels, Histogram, fn() -> Histogram>,
    receipt_requests: Family<ReceiptRequestLabels, Counter>,
    safety_polls: Family<SafetyPollLabels, Counter>,
}

impl Default for ServerMetrics {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerMetrics {
    /// Creates an isolated `Registry` and registers all v1 outbox, retention and WebSocket close metrics.
    pub fn new() -> Self {
        let mut registry = Registry::default();

        let auth_response_boundary_overruns = Counter::default();
        registry.register(
            "relay_auth_response_boundary_overruns",
            "Account response handlers exceeding the first boundary (ADR-071)",
            auth_response_boundary_overruns.clone(),
        );

        let deletion_open = Gauge::default();
        registry.register(
            "relay_deletion_open_jobs",
            "Current number of open account deletion jobs",
            deletion_open.clone(),
        );
        let deletion_oldest_seconds = Gauge::default();
        registry.register(
            "relay_deletion_oldest_open_job_seconds",
            "Age in seconds of the oldest open account deletion job",
            deletion_oldest_seconds.clone(),
        );
        let deletion_failed_batches = Counter::default();
        registry.register(
            "relay_deletion_failed_batches",
            "Total failed account deletion batches",
            deletion_failed_batches.clone(),
        );

        let outbox_attempts = Family::<AttemptLabels, Counter>::default();
        let _ = outbox_attempts.get_or_create(&AttemptLabels {
            outcome: AttemptOutcome::Published,
        });
        let _ = outbox_attempts.get_or_create(&AttemptLabels {
            outcome: AttemptOutcome::Failed,
        });
        registry.register(
            "relay_outbox_attempts",
            "Total outbox publish attempts by outcome",
            outbox_attempts.clone(),
        );

        let outbox_batch_errors = Counter::default();
        registry.register(
            "relay_outbox_batch_errors",
            "Total failed outbox batch executions",
            outbox_batch_errors.clone(),
        );

        let outbox_dead_letter = Counter::default();
        registry.register(
            "relay_outbox_dead_letter",
            "Total outbox rows moved to dead-letter state",
            outbox_dead_letter.clone(),
        );

        let outbox_dead_letter_rows = Gauge::default();
        registry.register(
            "relay_outbox_dead_letter_rows",
            "Current number of dead-lettered rows in the outbox",
            outbox_dead_letter_rows.clone(),
        );

        let outbox_lag_seconds = Gauge::<f64, AtomicU64>::default();
        registry.register(
            "relay_outbox_lag_seconds",
            "Age in seconds of the oldest pending outbox row",
            outbox_lag_seconds.clone(),
        );

        let outbox_purged = Counter::default();
        registry.register(
            "relay_outbox_purged",
            "Total published outbox rows deleted by retention cleanup",
            outbox_purged.clone(),
        );

        let push_without_attempt = Family::<HandoverSkipLabels, Counter>::default();
        for reason in HandoverSkipReason::ALL {
            let _ = push_without_attempt.get_or_create(&HandoverSkipLabels { reason });
        }
        registry.register(
            "relay_push_handovers_without_attempt",
            "Total push jobs settled without a send attempt, by reason; no alert was sent for them",
            push_without_attempt.clone(),
        );

        let retention_runs = Family::<RetentionRunLabels, Counter>::default();
        for outcome in [RetentionOutcome::Ok, RetentionOutcome::Error] {
            let _ = retention_runs.get_or_create(&RetentionRunLabels {
                job: RetentionJob::PushCleanup,
                outcome,
            });
        }
        for outcome in [RetentionOutcome::Ok, RetentionOutcome::Error] {
            let _ = retention_runs.get_or_create(&RetentionRunLabels {
                job: RetentionJob::PushAddressCleanup,
                outcome,
            });
        }
        let _ = retention_runs.get_or_create(&RetentionRunLabels {
            job: RetentionJob::OutboxCleanup,
            outcome: RetentionOutcome::Ok,
        });
        let _ = retention_runs.get_or_create(&RetentionRunLabels {
            job: RetentionJob::OutboxCleanup,
            outcome: RetentionOutcome::Error,
        });
        registry.register(
            "relay_retention_runs",
            "Total retention job executions by job and outcome",
            retention_runs.clone(),
        );

        let push_oldest_due = Gauge::<f64, AtomicU64>::default();
        registry.register(
            "relay_push_oldest_due_waiting_age_seconds",
            "Age of the oldest due waiting push attempt, or zero while disabled",
            push_oldest_due.clone(),
        );
        let push_purged = Counter::default();
        registry.register(
            "relay_push_attempts_purged",
            "Final push attempts deleted by retention cleanup",
            push_purged.clone(),
        );

        let ws_closes = Family::<WsCloseLabels, Counter>::default();
        for reason in CLOSE_REASONS {
            for outcome in CLOSE_OUTCOMES {
                let _ = ws_closes.get_or_create(&WsCloseLabels { reason, outcome });
            }
        }
        registry.register(
            "relay_ws_closes",
            "Total WebSocket close attempts by close reason and outcome",
            ws_closes.clone(),
        );

        let ws_close_duration =
            Family::<WsCloseDurationLabels, Histogram, fn() -> Histogram>::new_with_constructor(
                ws_close_duration_histogram,
            );
        for outcome in CLOSE_OUTCOMES {
            let _ = ws_close_duration.get_or_create(&WsCloseDurationLabels { outcome });
        }
        registry.register(
            "relay_ws_close_duration_seconds",
            "Seconds from the close trigger until the WebSocket close finished, by outcome",
            ws_close_duration.clone(),
        );

        let receipt_requests = Family::<ReceiptRequestLabels, Counter>::default();
        for operation in RECEIPT_OPERATIONS {
            for outcome in RECEIPT_OUTCOMES {
                let _ =
                    receipt_requests.get_or_create(&ReceiptRequestLabels { operation, outcome });
            }
        }
        registry.register(
            "relay_receipt_requests",
            "Total receipt requests by operation and outcome",
            receipt_requests.clone(),
        );

        let safety_polls = Family::<SafetyPollLabels, Counter>::default();
        for outcome in POLL_OUTCOMES {
            let _ = safety_polls.get_or_create(&SafetyPollLabels { outcome });
        }
        registry.register(
            "relay_ws_safety_polls",
            "Total completed WebSocket safety polls by outcome",
            safety_polls.clone(),
        );

        Self {
            registry,
            auth_response_boundary_overruns,
            deletion_open,
            deletion_oldest_seconds,
            deletion_failed_batches,
            outbox_attempts,
            outbox_batch_errors,
            outbox_dead_letter,
            outbox_dead_letter_rows,
            outbox_lag_seconds,
            outbox_purged,
            push_without_attempt,
            push_oldest_due,
            push_purged,
            retention_runs,
            ws_closes,
            ws_close_duration,
            receipt_requests,
            safety_polls,
        }
    }

    /// Returns a read-only reference to the underlying Prometheus registry.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Returns the account deletion metrics adapter.
    pub fn deletion(&self) -> PrometheusDeletionMetrics {
        PrometheusDeletionMetrics {
            open: self.deletion_open.clone(),
            oldest_seconds: self.deletion_oldest_seconds.clone(),
            failed_batches: self.deletion_failed_batches.clone(),
        }
    }

    /// Returns a lightweight `OutboxMetrics` adapter backed by this registry's handles.
    pub fn outbox(&self) -> PrometheusOutboxMetrics {
        PrometheusOutboxMetrics {
            attempts: self.outbox_attempts.clone(),
            batch_errors: self.outbox_batch_errors.clone(),
            dead_letter: self.outbox_dead_letter.clone(),
            dead_letter_rows: self.outbox_dead_letter_rows.clone(),
            lag_seconds: self.outbox_lag_seconds.clone(),
            purged: self.outbox_purged.clone(),
            push_without_attempt: self.push_without_attempt.clone(),
            retention_runs: self.retention_runs.clone(),
        }
    }

    pub fn push_age(&self, milliseconds: i64) {
        self.push_oldest_due
            .set(milliseconds.max(0) as f64 / 1000.0);
    }

    pub fn push_address_cleanup(&self, ok: bool) {
        self.retention_runs
            .get_or_create(&RetentionRunLabels {
                job: RetentionJob::PushAddressCleanup,
                outcome: if ok {
                    RetentionOutcome::Ok
                } else {
                    RetentionOutcome::Error
                },
            })
            .inc();
    }

    pub fn push_cleanup(&self, deleted: u64, ok: bool) {
        self.push_purged.inc_by(deleted);
        self.retention_runs
            .get_or_create(&RetentionRunLabels {
                job: RetentionJob::PushCleanup,
                outcome: if ok {
                    RetentionOutcome::Ok
                } else {
                    RetentionOutcome::Error
                },
            })
            .inc();
    }

    /// Returns a lightweight [`WsCloseMetrics`] adapter backed by this registry's handles.
    pub fn ws_close(&self) -> PrometheusWsCloseMetrics {
        PrometheusWsCloseMetrics {
            closes: self.ws_closes.clone(),
            duration: self.ws_close_duration.clone(),
        }
    }

    /// Returns a lightweight [`ReceiptMetrics`] adapter backed by this registry's handles.
    pub fn receipts(&self) -> PrometheusReceiptMetrics {
        PrometheusReceiptMetrics {
            requests: self.receipt_requests.clone(),
        }
    }

    /// Returns the aggregate safety poll metrics adapter.
    pub fn safety_polls(&self) -> PrometheusSafetyPollMetrics {
        PrometheusSafetyPollMetrics {
            polls: self.safety_polls.clone(),
        }
    }

    /// Encodes all registered metrics in OpenMetrics 1.0 text format.
    pub fn encode_openmetrics(&self) -> Result<String, fmt::Error> {
        let mut body = String::new();
        text::encode(&mut body, &self.registry)?;
        Ok(body)
    }

    /// Encodes all registered metrics in Prometheus 0.0.4 text format.
    pub fn encode_prometheus_text(&self) -> Result<String, fmt::Error> {
        let mut body = String::new();
        prometheus_text::encode(&mut body, &self.registry)?;
        Ok(body)
    }
}

/// Prometheus implementation of [`OutboxMetrics`] wired in `bootstrap::run()` (`ADR-028` §2).
#[derive(Clone, Debug)]
pub struct PrometheusOutboxMetrics {
    attempts: Family<AttemptLabels, Counter>,
    batch_errors: Counter,
    dead_letter: Counter,
    dead_letter_rows: Gauge,
    lag_seconds: Gauge<f64, AtomicU64>,
    purged: Counter,
    push_without_attempt: Family<HandoverSkipLabels, Counter>,
    retention_runs: Family<RetentionRunLabels, Counter>,
}

impl HandoverMetrics for PrometheusOutboxMetrics {
    fn without_attempt(&self, reason: HandoverSkipReason) {
        self.push_without_attempt
            .get_or_create(&HandoverSkipLabels { reason })
            .inc();
    }
}

impl OutboxMetrics for PrometheusOutboxMetrics {
    fn published(&self, n: u64) {
        self.attempts
            .get_or_create(&AttemptLabels {
                outcome: AttemptOutcome::Published,
            })
            .inc_by(n);
    }

    fn failed(&self, n: u64) {
        self.attempts
            .get_or_create(&AttemptLabels {
                outcome: AttemptOutcome::Failed,
            })
            .inc_by(n);
    }

    fn dead_lettered(&self, n: u64) {
        self.dead_letter.inc_by(n);
        self.dead_letter_rows
            .inc_by(i64::try_from(n).unwrap_or(i64::MAX));
    }

    fn dead_letter_rows(&self, count: u64) {
        self.dead_letter_rows
            .set(i64::try_from(count).unwrap_or(i64::MAX));
    }

    fn lag(&self, duration: Duration) {
        self.lag_seconds.set(duration.as_secs_f64());
    }

    fn batch_failed(&self) {
        self.batch_errors.inc();
    }

    fn purged(&self, n: u64) {
        self.purged.inc_by(n);
    }

    fn purge_succeeded(&self) {
        self.retention_runs
            .get_or_create(&RetentionRunLabels {
                job: RetentionJob::OutboxCleanup,
                outcome: RetentionOutcome::Ok,
            })
            .inc();
    }

    fn purge_failed(&self) {
        self.retention_runs
            .get_or_create(&RetentionRunLabels {
                job: RetentionJob::OutboxCleanup,
                outcome: RetentionOutcome::Error,
            })
            .inc();
    }
}

/// Prometheus implementation of [`WsCloseMetrics`] wired in `bootstrap::run()` (`ADR-052`).
#[derive(Clone, Debug)]
pub struct PrometheusWsCloseMetrics {
    closes: Family<WsCloseLabels, Counter>,
    duration: Family<WsCloseDurationLabels, Histogram, fn() -> Histogram>,
}

impl WsCloseMetrics for PrometheusWsCloseMetrics {
    fn record_close(&self, reason: CloseReason, outcome: CloseOutcome, duration: Duration) {
        self.closes
            .get_or_create(&WsCloseLabels { reason, outcome })
            .inc();
        self.duration
            .get_or_create(&WsCloseDurationLabels { outcome })
            .observe(duration.as_secs_f64());
    }
}

/// Prometheus implementation of [`ReceiptMetrics`] wired in `bootstrap::run()` (`ADR-028` §4).
#[derive(Clone, Debug)]
pub struct PrometheusReceiptMetrics {
    requests: Family<ReceiptRequestLabels, Counter>,
}

impl ReceiptMetrics for PrometheusReceiptMetrics {
    fn record(&self, operation: ReceiptOperation, outcome: ReceiptOutcome) {
        self.requests
            .get_or_create(&ReceiptRequestLabels { operation, outcome })
            .inc();
    }
}

/// Prometheus adapter for completed safety polls.
#[derive(Clone, Debug)]
pub struct PrometheusSafetyPollMetrics {
    polls: Family<SafetyPollLabels, Counter>,
}

impl SafetyPollMetrics for PrometheusSafetyPollMetrics {
    fn record_poll(&self, outcome: SafetyPollOutcome) {
        self.polls
            .get_or_create(&SafetyPollLabels { outcome })
            .inc();
    }
}

/// Registry-backed aggregate account deletion metrics.
#[derive(Clone, Debug)]
pub struct PrometheusDeletionMetrics {
    open: Gauge,
    oldest_seconds: Gauge,
    failed_batches: Counter,
}

impl DeletionMetrics for PrometheusDeletionMetrics {
    fn set_open(&self, count: u64, oldest_seconds: u64) {
        self.open.set(count.min(i64::MAX as u64) as i64);
        self.oldest_seconds
            .set(oldest_seconds.min(i64::MAX as u64) as i64);
    }

    fn batch_failed(&self) {
        self.failed_batches.inc();
    }
}

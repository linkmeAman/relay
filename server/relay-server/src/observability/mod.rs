//! Server-local Prometheus/OpenMetrics instrumentation (`ADR-028`, `OPS-017`, `SEC-001`).

pub mod http;

use std::{
    fmt::{self, Write as _},
    sync::atomic::AtomicU64,
    time::Duration,
};

use prometheus_client::{
    encoding::{EncodeLabelSet, EncodeLabelValue, LabelValueEncoder, prometheus_text, text},
    metrics::{counter::Counter, family::Family, gauge::Gauge},
    registry::Registry,
};

use crate::infrastructure::outbox::publisher::OutboxMetrics;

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

/// Closed job label values for `relay_retention_runs_total` (`SEC-001`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum RetentionJob {
    OutboxCleanup,
}

impl EncodeLabelValue for RetentionJob {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> Result<(), fmt::Error> {
        encoder.write_str(match self {
            Self::OutboxCleanup => "outbox_cleanup",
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
    outbox_attempts: Family<AttemptLabels, Counter>,
    outbox_batch_errors: Counter,
    outbox_dead_letter: Counter,
    outbox_dead_letter_rows: Gauge,
    outbox_lag_seconds: Gauge<f64, AtomicU64>,
    outbox_purged: Counter,
    retention_runs: Family<RetentionRunLabels, Counter>,
}

impl Default for ServerMetrics {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerMetrics {
    /// Creates an isolated `Registry` and registers all v1 outbox and retention metrics.
    pub fn new() -> Self {
        let mut registry = Registry::default();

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

        let retention_runs = Family::<RetentionRunLabels, Counter>::default();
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

        Self {
            registry,
            outbox_attempts,
            outbox_batch_errors,
            outbox_dead_letter,
            outbox_dead_letter_rows,
            outbox_lag_seconds,
            outbox_purged,
            retention_runs,
        }
    }

    /// Returns a read-only reference to the underlying Prometheus registry.
    pub fn registry(&self) -> &Registry {
        &self.registry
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
            retention_runs: self.retention_runs.clone(),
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
    retention_runs: Family<RetentionRunLabels, Counter>,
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

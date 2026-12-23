//! Aggregate WebSocket close metrics port and in-memory adapter (`ADR-052`, `SEC-001`).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Result of one completed safety poll (`ADR-057`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SafetyPollOutcome {
    /// The position matched the head.
    Current,
    /// Events were queued from the durable log.
    Behind,
    /// The connection must reset its cursor.
    Reset,
    /// No successful hello has established a position.
    NoPosition,
    /// The comparison or a subsequent page failed.
    Error,
}

/// Records completed safety polls without connection identifiers.
pub trait SafetyPollMetrics: Send + Sync {
    fn record_poll(&self, outcome: SafetyPollOutcome);
}

pub(super) struct NoopSafetyPollMetrics;

impl SafetyPollMetrics for NoopSafetyPollMetrics {
    fn record_poll(&self, _: SafetyPollOutcome) {}
}

/// Documented WebSocket close reason used as a bounded metric label (`ADR-052`, `SEC-001`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CloseReason {
    /// `4001`: access token expired past refresh grace or invalid in-band refresh.
    Unauthorized,
    /// `4002`: session, family, device, or user revoked.
    SessionRevoked,
    /// `4003`: unsupported protocol version or protocol violation.
    ProtocolViolation,
    /// `4008`: outbound buffer overflow.
    SlowConsumer,
    /// `4009`: inbound frame rate limit exceeded.
    RateLimited,
    /// `4010`: server draining.
    ServerDraining,
    /// `4012`: replaced by a newer connection of the same device.
    ConnectionReplaced,
    /// `1000`: server 60-second idle timeout.
    IdleTimeout,
    /// Peer-initiated close frame.
    PeerClosed,
}

impl CloseReason {
    /// Maps a numeric WebSocket close code to its documented close reason.
    pub fn from_code(code: Option<u16>) -> Self {
        match code {
            Some(4001) => Self::Unauthorized,
            Some(4002) => Self::SessionRevoked,
            Some(4003) => Self::ProtocolViolation,
            Some(4008) => Self::SlowConsumer,
            Some(4009) => Self::RateLimited,
            Some(4010) => Self::ServerDraining,
            Some(4012) => Self::ConnectionReplaced,
            _ => Self::PeerClosed,
        }
    }
}

/// Bounded outcome of a WebSocket close attempt (`ADR-052`, `SEC-001`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CloseOutcome {
    /// Close frame write/flush completed before the 2-second deadline.
    Completed,
    /// The 2-second deadline expired; pending operation cancelled and socket dropped.
    DeadlineExpired,
    /// Transport returned an I/O error before the 2-second deadline.
    Error,
}

/// Internal port recording aggregate WebSocket close counts, deadline expiries,
/// and durations without coupling `transport::ws` to a concrete exporter (`ADR-052`, `SEC-001`).
pub trait WsCloseMetrics: Send + Sync {
    fn record_close(&self, reason: CloseReason, outcome: CloseOutcome, duration: Duration);
}

impl<T: WsCloseMetrics + ?Sized> WsCloseMetrics for Arc<T> {
    fn record_close(&self, reason: CloseReason, outcome: CloseOutcome, duration: Duration) {
        (**self).record_close(reason, outcome, duration);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CloseBucket {
    attempts: u64,
    total_duration: Duration,
    last_duration: Option<Duration>,
}

/// In-memory [`WsCloseMetrics`] adapter for unit tests, and the default when no sink is
/// wired; `bootstrap::run()` wires the Prometheus adapter instead.
#[derive(Debug, Default)]
pub struct InMemoryCloseMetrics {
    buckets: Mutex<HashMap<(CloseReason, CloseOutcome), CloseBucket>>,
}

impl InMemoryCloseMetrics {
    /// Number of close attempts recorded for `(reason, outcome)`.
    pub fn attempts(&self, reason: CloseReason, outcome: CloseOutcome) -> u64 {
        self.buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(reason, outcome))
            .map_or(0, |b| b.attempts)
    }

    /// Number of deadline expirations recorded for `reason`.
    pub fn deadline_expiries(&self, reason: CloseReason) -> u64 {
        self.attempts(reason, CloseOutcome::DeadlineExpired)
    }

    /// Total number of close attempts recorded across all reasons and outcomes.
    pub fn total_attempts(&self) -> u64 {
        self.buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .map(|b| b.attempts)
            .sum()
    }

    /// Total number of deadline expirations recorded across all reasons.
    pub fn total_deadline_expiries(&self) -> u64 {
        self.buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|((_, outcome), _)| *outcome == CloseOutcome::DeadlineExpired)
            .map(|(_, b)| b.attempts)
            .sum()
    }

    /// Sum of close durations recorded for `(reason, outcome)`.
    pub fn total_duration(&self, reason: CloseReason, outcome: CloseOutcome) -> Duration {
        self.buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(reason, outcome))
            .map_or(Duration::ZERO, |b| b.total_duration)
    }

    /// Most recent close duration recorded for `(reason, outcome)`.
    pub fn last_duration(&self, reason: CloseReason, outcome: CloseOutcome) -> Option<Duration> {
        self.buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(reason, outcome))
            .and_then(|b| b.last_duration)
    }
}

impl WsCloseMetrics for InMemoryCloseMetrics {
    fn record_close(&self, reason: CloseReason, outcome: CloseOutcome, duration: Duration) {
        let mut buckets = self
            .buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = buckets.entry((reason, outcome)).or_default();
        entry.attempts = entry.attempts.saturating_add(1);
        entry.total_duration = entry.total_duration.saturating_add(duration);
        entry.last_duration = Some(duration);
    }
}

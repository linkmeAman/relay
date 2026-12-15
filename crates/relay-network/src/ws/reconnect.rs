//! Pure exponential-backoff reconnect policy with full jitter (`PRO-029`, `PRO-030`, `CE-044`).

use std::time::Duration;

/// Initial reconnect backoff ceiling (`PRO-029`, `CE-044`).
pub const RECONNECT_BASE_DELAY: Duration = Duration::from_secs(1);
/// Exponential multiplier per failed attempt (`PRO-029`, `CE-044`).
pub const RECONNECT_FACTOR: u32 = 2;
/// Maximum reconnect backoff ceiling (`PRO-029`, `CE-044`).
pub const RECONNECT_MAX_DELAY: Duration = Duration::from_secs(60);
/// Healthy uptime required before resetting backoff (`PRO-029`, `CE-044`).
pub const RECONNECT_HEALTHY_RESET: Duration = Duration::from_secs(30);

/// Pure backoff schedule configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconnectSchedule {
    /// First retry delay before jitter.
    pub base: Duration,
    /// Exponential multiplier applied per consecutive failure.
    pub factor: u32,
    /// Ceiling for the computed delay (`PRO-029`).
    pub max_delay: Duration,
    /// Uptime after which the failure count resets (`CE-044`).
    pub healthy_reset: Duration,
}

impl Default for ReconnectSchedule {
    fn default() -> Self {
        Self {
            base: RECONNECT_BASE_DELAY,
            factor: RECONNECT_FACTOR,
            max_delay: RECONNECT_MAX_DELAY,
            healthy_reset: RECONNECT_HEALTHY_RESET,
        }
    }
}

/// Pure reconnect backoff state machine with injected clock timestamps and RNG samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconnector {
    schedule: ReconnectSchedule,
    attempt: u32,
    connected_at: Option<Duration>,
    resume_pending: bool,
}

impl Default for Reconnector {
    fn default() -> Self {
        Self::new(ReconnectSchedule::default())
    }
}

impl Reconnector {
    /// Create a reconnector with the given schedule.
    pub fn new(schedule: ReconnectSchedule) -> Self {
        Self {
            schedule,
            attempt: 0,
            connected_at: None,
            resume_pending: false,
        }
    }

    /// Number of consecutive failed reconnect attempts since the last healthy reset.
    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// Current deterministic exponential backoff ceiling before jitter (`PRO-029`, `CE-044`).
    pub fn ceiling(&self) -> Duration {
        let factor = self.schedule.factor.saturating_pow(self.attempt);
        self.schedule
            .base
            .saturating_mul(factor)
            .min(self.schedule.max_delay)
    }

    /// Mark that the app resumed from background so the next reconnect is immediate (`PRO-030`).
    pub fn on_resume(&mut self) {
        self.resume_pending = true;
    }

    /// Compute the next reconnect delay with full jitter in `[0, ceiling]` (`CE-044`).
    ///
    /// `sample_ms` receives the inclusive ceiling in milliseconds and returns a sampled
    /// delay in `0..=max_ms` (clamped if the caller exceeds `max_ms`).
    pub fn next_delay(&mut self, mut sample_ms: impl FnMut(u64) -> u64) -> Duration {
        if self.resume_pending {
            self.resume_pending = false;
            return Duration::ZERO;
        }
        let ceiling = self.ceiling();
        self.attempt = self.attempt.saturating_add(1);
        let max_ms = u64::try_from(ceiling.as_millis()).unwrap_or(u64::MAX);
        let jitter_ms = sample_ms(max_ms).min(max_ms);
        Duration::from_millis(jitter_ms)
    }

    /// Record when a connection became healthy (`CE-044`).
    pub fn on_connected(&mut self, now: Duration) {
        self.connected_at = Some(now);
        self.resume_pending = false;
    }

    /// Reset backoff if the current connection has stayed healthy for at least `healthy_reset`.
    pub fn maybe_reset_if_healthy(&mut self, now: Duration) -> bool {
        let Some(since) = self.connected_at else {
            return false;
        };
        if now.saturating_sub(since) >= self.schedule.healthy_reset {
            self.attempt = 0;
            true
        } else {
            false
        }
    }

    /// Record disconnect at monotonic `now`, resetting backoff only if the session was healthy
    /// for at least `healthy_reset` (`PRO-029`, `CE-044`).
    pub fn on_disconnected(&mut self, now: Duration) {
        let _ = self.maybe_reset_if_healthy(now);
        self.connected_at = None;
    }

    /// Clear all attempt and connection state.
    pub fn reset(&mut self) {
        self.attempt = 0;
        self.connected_at = None;
        self.resume_pending = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exponential_ceiling_doubles_and_caps_at_60s() {
        let mut r = Reconnector::default();
        let expected_secs = [1, 2, 4, 8, 16, 32, 60, 60, 60];
        for secs in expected_secs {
            let delay = r.next_delay(|max_ms| max_ms);
            assert_eq!(delay, Duration::from_secs(secs));
        }
        assert_eq!(r.ceiling(), Duration::from_secs(60));
    }

    #[test]
    fn full_jitter_spans_zero_to_ceiling_and_clamps_rng() {
        let mut r = Reconnector::default();
        assert_eq!(r.next_delay(|_| 0), Duration::ZERO);
        assert_eq!(r.next_delay(|max_ms| max_ms / 2), Duration::from_secs(1));
        assert_eq!(
            r.next_delay(|max_ms| max_ms + 99_999),
            Duration::from_secs(4)
        );
    }

    #[test]
    fn healthy_period_resets_only_after_30_seconds() {
        let mut r = Reconnector::default();
        assert_eq!(r.next_delay(|max_ms| max_ms), Duration::from_secs(1));
        assert_eq!(r.next_delay(|max_ms| max_ms), Duration::from_secs(2));
        assert_eq!(r.attempt(), 2);

        // Short-lived connection (< 30 s) keeps backoff state.
        r.on_connected(Duration::from_secs(10));
        r.on_disconnected(Duration::from_secs(39) + Duration::from_millis(999));
        assert_eq!(r.attempt(), 2);
        assert_eq!(r.next_delay(|max_ms| max_ms), Duration::from_secs(4));

        // Healthy connection (>= 30 s) resets backoff state.
        r.on_connected(Duration::from_secs(100));
        assert!(!r.maybe_reset_if_healthy(Duration::from_secs(129)));
        assert!(r.maybe_reset_if_healthy(Duration::from_secs(130)));
        assert_eq!(r.attempt(), 0);
        r.on_disconnected(Duration::from_secs(131));
        assert_eq!(r.next_delay(|max_ms| max_ms), Duration::from_secs(1));
    }

    #[test]
    fn background_resume_triggers_one_immediate_attempt_then_backoff() {
        let mut r = Reconnector::default();
        assert_eq!(r.next_delay(|max_ms| max_ms), Duration::from_secs(1));
        r.on_resume();
        assert_eq!(r.next_delay(|max_ms| max_ms), Duration::ZERO);
        assert_eq!(r.next_delay(|max_ms| max_ms), Duration::from_secs(2));
    }
}

//! In-process token buckets shared by the WebSocket (`SEC-020`, `SEC-022`) and HTTP
//! (`SEC-018`, `SEC-019`, `SEC-021`) rate limits.
//!
//! Each bucket is a token bucket kept as one "theoretical arrival time" (`tat`), the
//! GCRA form: a take admits while `tat - now` stays within the burst tolerance, then
//! moves `tat` one refill interval on. A bucket with `tat <= now` is full, so dropping
//! it is indistinguishable from a fresh one; idle-bucket eviction relies on that.
//! Limits are per process, as ADR-049 allows while one server instance serves traffic;
//! per-user, per-handle and per-IP counters move to Redis before a second one does.

use std::{
    collections::HashMap,
    hash::Hash,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use tokio::time::Instant;

/// A token bucket holding `burst` tokens and regaining one every `interval`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub(crate) burst: u32,
    pub(crate) interval: Duration,
}

impl Rate {
    pub(crate) const fn per_second(burst: u32, refill_per_second: u64) -> Self {
        Self {
            burst,
            interval: Duration::from_nanos(1_000_000_000 / refill_per_second),
        }
    }

    /// `burst` takes at once, refilled at `burst` per `window` (one every
    /// `window / burst`). A `burst` of zero is treated as one.
    pub const fn per_window(burst: u32, window: Duration) -> Self {
        let burst = if burst == 0 { 1 } else { burst };
        Self {
            burst,
            interval: match window.checked_div(burst) {
                Some(interval) => interval,
                None => window,
            },
        }
    }

    /// How far `tat` may run ahead of now while a take is still admitted.
    pub(crate) fn tolerance(self) -> Duration {
        self.interval * self.burst.saturating_sub(1)
    }
}

/// Full (idle) buckets are swept at most once per interval, whatever the load, so
/// the whole-map scan under the shared lock is amortised over every call in between.
pub(crate) const SWEEP_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug)]
pub(crate) struct Bucket {
    tat: Instant,
}

impl Bucket {
    pub(crate) fn new(now: Instant) -> Self {
        Self { tat: now }
    }

    /// Takes one token, or returns how long until one is available.
    pub(crate) fn try_take(&mut self, rate: Rate, now: Instant) -> Result<(), Duration> {
        let tat = self.tat.max(now);
        let ahead = tat - now;
        if ahead > rate.tolerance() {
            return Err(ahead - rate.tolerance());
        }
        self.tat = tat + rate.interval;
        Ok(())
    }

    fn is_full(&self, now: Instant) -> bool {
        self.tat <= now
    }
}

/// The time source of a limiter; production reads [`Instant::now`].
pub(crate) type Now = Arc<dyn Fn() -> Instant + Send + Sync>;

/// A bounded map of per-key buckets. Callers hold it under one lock and read the
/// clock only after taking that lock, so critical sections see non-decreasing times.
pub(crate) struct KeyedBuckets<K> {
    pub(crate) buckets: HashMap<K, Bucket>,
    next_sweep: Option<Instant>,
    pub(crate) sweeps: u64,
}

impl<K> Default for KeyedBuckets<K> {
    fn default() -> Self {
        Self {
            buckets: HashMap::new(),
            next_sweep: None,
            sweeps: 0,
        }
    }
}

impl<K: Eq + Hash> KeyedBuckets<K> {
    /// Takes one token for `key`, or returns how long until one is available.
    ///
    /// Idle buckets are swept at most once per [`SWEEP_INTERVAL`]; every other call is
    /// O(1). When the map holds `capacity` keys, a key without a bucket is refused until
    /// the next sweep may free space, so many new keys at the bound never trigger extra
    /// scans.
    pub(crate) fn check(
        &mut self,
        key: K,
        rate: Rate,
        capacity: usize,
        now: Instant,
    ) -> Result<(), Duration> {
        let next_sweep = match self.next_sweep {
            Some(at) if now < at => at,
            _ => {
                self.buckets.retain(|_, bucket| !bucket.is_full(now));
                self.sweeps += 1;
                let at = now + SWEEP_INTERVAL;
                self.next_sweep = Some(at);
                at
            }
        };
        if let Some(bucket) = self.buckets.get_mut(&key) {
            return bucket.try_take(rate, now);
        }
        if self.buckets.len() >= capacity {
            return Err(next_sweep - now);
        }
        let mut bucket = Bucket::new(now);
        let taken = bucket.try_take(rate, now);
        self.buckets.insert(key, bucket);
        taken
    }
}

/// A process-wide limiter of one [`Rate`] per key, bounded to `capacity` keys.
pub struct KeyedLimiter<K> {
    keys: Arc<Mutex<KeyedBuckets<K>>>,
    rate: Rate,
    capacity: usize,
    now: Now,
}

impl<K> Clone for KeyedLimiter<K> {
    fn clone(&self) -> Self {
        Self {
            keys: Arc::clone(&self.keys),
            rate: self.rate,
            capacity: self.capacity,
            now: Arc::clone(&self.now),
        }
    }
}

impl<K> std::fmt::Debug for KeyedLimiter<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyedLimiter")
            .field("rate", &self.rate)
            .field("capacity", &self.capacity)
            .finish_non_exhaustive()
    }
}

impl<K: Eq + Hash> KeyedLimiter<K> {
    pub(crate) fn new(rate: Rate, capacity: usize, now: Now) -> Self {
        Self {
            keys: Arc::new(Mutex::new(KeyedBuckets::default())),
            rate,
            capacity,
            now,
        }
    }

    /// Takes one token for `key`, or returns how long until one is available.
    pub fn check(&self, key: K) -> Result<(), Duration> {
        let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        // Read the clock only under the lock (see `SendLimiter::check`).
        let now = (self.now)();
        keys.check(key, self.rate, self.capacity, now)
    }

    /// Returns `(tracked keys, sweeps so far)`.
    #[cfg(test)]
    pub(crate) fn stats(&self) -> (usize, u64) {
        let keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        (keys.buckets.len(), keys.sweeps)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn manual_clock() -> (Now, Arc<AtomicU64>) {
        let start = Instant::now();
        let offset = Arc::new(AtomicU64::new(0));
        let read = Arc::clone(&offset);
        (
            Arc::new(move || start + Duration::from_millis(read.load(Ordering::SeqCst))),
            offset,
        )
    }

    #[test]
    fn per_window_spreads_the_refill_over_the_window() {
        let rate = Rate::per_window(10, Duration::from_secs(15 * 60));
        assert_eq!(rate.burst, 10);
        assert_eq!(rate.interval, Duration::from_secs(90));
        assert_eq!(Rate::per_window(0, Duration::from_secs(1)).burst, 1);
    }

    #[test]
    fn keyed_limiter_is_per_key_and_stays_bounded_with_eviction() {
        let (now, clock) = manual_clock();
        let limiter = KeyedLimiter::new(Rate::per_window(2, Duration::from_secs(2)), 2, now);
        limiter.check("a").unwrap();
        limiter.check("a").unwrap();
        assert_eq!(limiter.check("a").unwrap_err(), Duration::from_secs(1));
        limiter.check("b").unwrap();
        // At the bound a new key is refused in O(1) until the next sweep, untracked.
        assert_eq!(limiter.check("c").unwrap_err(), SWEEP_INTERVAL);
        assert_eq!(limiter.stats(), (2, 1));
        // After a full window both buckets are idle; the next sweep evicts them.
        clock.store(2_000, Ordering::SeqCst);
        limiter.check("c").unwrap();
        assert_eq!(limiter.stats(), (1, 2));
    }
}

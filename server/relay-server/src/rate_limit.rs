//! In-process rate limits shared by the WebSocket (`SEC-020`, `SEC-022`) and HTTP
//! (`SEC-018`, `SEC-019`, `SEC-021`) transports.
//!
//! Two shapes, each matching its rule:
//!
//! - [`Bucket`]: a token bucket for `SEC-020` and `SEC-022`, which specify burst and
//!   refill. It is kept as one "theoretical arrival time" (`tat`), the GCRA form: a take
//!   admits while `tat - now` stays within the burst tolerance, then moves `tat` one
//!   refill interval on. A bucket with `tat <= now` is full, so dropping it is
//!   indistinguishable from a fresh one.
//! - [`Admissions`]: a rolling (sliding-log) window for `SEC-018`, `SEC-019` and
//!   `SEC-021`, which specify "N per window". It keeps the last N admission instants and
//!   refuses while N of them fall inside the window, so no window of that length ever
//!   admits more than N. A log whose newest instant left the window is empty in effect.
//!
//! Both live in a [`KeyedBuckets`] map that is bounded, sweeps only expired entries, and
//! refuses a new key in O(1) when full.
//!
//! Limits are per process, as ADR-049 allows while one server instance serves traffic;
//! per-user, per-handle and per-IP counters move to Redis before a second one does.

use std::{
    collections::{HashMap, VecDeque, hash_map::Entry},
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

    /// How far `tat` may run ahead of now while a take is still admitted.
    pub(crate) fn tolerance(self) -> Duration {
        self.interval * self.burst.saturating_sub(1)
    }
}

/// At most `limit` admissions in any rolling `window`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub(crate) limit: u32,
    pub(crate) window: Duration,
}

impl Window {
    /// `limit` admissions per rolling `window`; a `limit` of zero is treated as one.
    pub const fn new(limit: u32, window: Duration) -> Self {
        Self {
            limit: if limit == 0 { 1 } else { limit },
            window,
        }
    }
}

/// Expired entries are swept at most once per interval, whatever the load, so the
/// whole-map scan under the shared lock is amortised over every call in between.
pub(crate) const SWEEP_INTERVAL: Duration = Duration::from_secs(1);

/// An entry the bounded map may drop once it no longer limits anything.
pub(crate) trait Expiring {
    /// Whether dropping the entry now is indistinguishable from keeping it.
    fn is_expired(&self, now: Instant) -> bool;
}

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
}

impl Expiring for Bucket {
    fn is_expired(&self, now: Instant) -> bool {
        self.tat <= now
    }
}

/// The admission instants of one key inside its rolling window, oldest first.
#[derive(Debug)]
pub(crate) struct Admissions {
    at: VecDeque<Instant>,
    window: Duration,
}

impl Admissions {
    fn new(rate: Window) -> Self {
        Self {
            at: VecDeque::new(),
            window: rate.window,
        }
    }

    /// Admits one request, or returns how long until the oldest admission leaves the
    /// window. Callers pass non-decreasing `now`, so the log stays sorted.
    fn try_admit(&mut self, rate: Window, now: Instant) -> Result<(), Duration> {
        while let Some(&oldest) = self.at.front() {
            if oldest + rate.window > now {
                break;
            }
            self.at.pop_front();
        }
        if self.at.len() < rate.limit as usize {
            self.at.push_back(now);
            return Ok(());
        }
        let oldest = self.at.front().copied().unwrap_or(now);
        Err(oldest + rate.window - now)
    }
}

impl Expiring for Admissions {
    fn is_expired(&self, now: Instant) -> bool {
        self.at.back().is_none_or(|&last| last + self.window <= now)
    }
}

/// The time source of a limiter; production reads [`Instant::now`].
pub(crate) type Now = Arc<dyn Fn() -> Instant + Send + Sync>;

/// A bounded map of per-key limiter entries. Callers hold it under one lock and read
/// the clock only after taking that lock, so critical sections see non-decreasing times.
pub(crate) struct KeyedBuckets<K, V = Bucket> {
    pub(crate) buckets: HashMap<K, V>,
    next_sweep: Option<Instant>,
    pub(crate) sweeps: u64,
}

impl<K, V> Default for KeyedBuckets<K, V> {
    fn default() -> Self {
        Self {
            buckets: HashMap::new(),
            next_sweep: None,
            sweeps: 0,
        }
    }
}

impl<K: Eq + Hash, V: Expiring> KeyedBuckets<K, V> {
    /// The entry for `key`, created with `new` if absent, or how long until the next
    /// sweep may free space.
    ///
    /// Expired entries are swept at most once per [`SWEEP_INTERVAL`]; every other call
    /// is O(1). When the map holds `capacity` keys, a key without an entry is refused
    /// until the next sweep, so many new keys at the bound never trigger extra scans.
    fn entry(
        &mut self,
        key: K,
        capacity: usize,
        now: Instant,
        new: impl FnOnce() -> V,
    ) -> Result<&mut V, Duration> {
        let next_sweep = match self.next_sweep {
            Some(at) if now < at => at,
            _ => {
                self.buckets.retain(|_, entry| !entry.is_expired(now));
                self.sweeps += 1;
                let at = now + SWEEP_INTERVAL;
                self.next_sweep = Some(at);
                at
            }
        };
        let tracked = self.buckets.len();
        match self.buckets.entry(key) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(_) if tracked >= capacity => Err(next_sweep - now),
            Entry::Vacant(entry) => Ok(entry.insert(new())),
        }
    }
}

impl<K: Eq + Hash> KeyedBuckets<K, Bucket> {
    /// Takes one token for `key`, or returns how long until one is available.
    pub(crate) fn check(
        &mut self,
        key: K,
        rate: Rate,
        capacity: usize,
        now: Instant,
    ) -> Result<(), Duration> {
        self.entry(key, capacity, now, || Bucket::new(now))?
            .try_take(rate, now)
    }
}

/// A process-wide rolling-window limiter per key, bounded to `capacity` keys.
pub struct WindowLimiter<K> {
    keys: Arc<Mutex<KeyedBuckets<K, Admissions>>>,
    rate: Window,
    capacity: usize,
    now: Now,
}

impl<K> Clone for WindowLimiter<K> {
    fn clone(&self) -> Self {
        Self {
            keys: Arc::clone(&self.keys),
            rate: self.rate,
            capacity: self.capacity,
            now: Arc::clone(&self.now),
        }
    }
}

impl<K> std::fmt::Debug for WindowLimiter<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowLimiter")
            .field("rate", &self.rate)
            .field("capacity", &self.capacity)
            .finish_non_exhaustive()
    }
}

impl<K: Eq + Hash> WindowLimiter<K> {
    pub(crate) fn new(rate: Window, capacity: usize, now: Now) -> Self {
        Self {
            keys: Arc::new(Mutex::new(KeyedBuckets::default())),
            rate,
            capacity,
            now,
        }
    }

    /// Admits one request for `key`, or returns how long until one may be admitted.
    pub fn check(&self, key: K) -> Result<(), Duration> {
        let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        // Read the clock only under the lock (see `SendLimiter::check`).
        let now = (self.now)();
        let rate = self.rate;
        keys.entry(key, self.capacity, now, || Admissions::new(rate))?
            .try_admit(rate, now)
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

    const WINDOW_MS: u64 = 60_000;

    fn window_limiter(
        limit: u32,
        capacity: usize,
    ) -> (WindowLimiter<&'static str>, Arc<AtomicU64>) {
        let start = Instant::now();
        let offset = Arc::new(AtomicU64::new(0));
        let read = Arc::clone(&offset);
        let now: Now = Arc::new(move || start + Duration::from_millis(read.load(Ordering::SeqCst)));
        let rate = Window::new(limit, Duration::from_millis(WINDOW_MS));
        (WindowLimiter::new(rate, capacity, now), offset)
    }

    #[test]
    fn window_admits_n_refuses_until_the_oldest_leaves_and_admits_at_the_boundary() {
        let (limiter, clock) = window_limiter(5, 8);
        for _ in 0..5 {
            limiter.check("a").unwrap();
        }
        assert_eq!(
            limiter.check("a").unwrap_err(),
            Duration::from_millis(WINDOW_MS)
        );
        clock.store(WINDOW_MS - 1, Ordering::SeqCst);
        assert_eq!(limiter.check("a").unwrap_err(), Duration::from_millis(1));
        clock.store(WINDOW_MS, Ordering::SeqCst);
        for _ in 0..5 {
            limiter.check("a").unwrap();
        }
        assert!(limiter.check("a").is_err());
        assert_eq!(Window::new(0, Duration::from_secs(1)).limit, 1);
    }

    #[test]
    fn window_never_admits_more_than_n_in_any_window_under_a_spread_pattern() {
        // One request a second for four windows: 5 per window plus one at 240 s. A token
        // bucket with burst 5 and refill 5 per window would admit 9 in the first window.
        let (limiter, clock) = window_limiter(5, 8);
        let mut admitted = Vec::new();
        let mut t = 0;
        while t <= 4 * WINDOW_MS {
            clock.store(t, Ordering::SeqCst);
            if limiter.check("a").is_ok() {
                admitted.push(t);
            }
            t += 1_000;
        }
        assert_eq!(admitted.len(), 21, "{admitted:?}");
        for (i, start) in admitted.iter().enumerate() {
            let inside = admitted[i..]
                .iter()
                .take_while(|&&at| at < start + WINDOW_MS)
                .count();
            assert!(inside <= 5, "{inside} admitted from {start} ms");
        }
        // Retry-After tracks the oldest admission still inside the window.
        let (limiter, clock) = window_limiter(2, 8);
        limiter.check("b").unwrap();
        clock.store(10_000, Ordering::SeqCst);
        limiter.check("b").unwrap();
        clock.store(30_000, Ordering::SeqCst);
        assert_eq!(
            limiter.check("b").unwrap_err(),
            Duration::from_millis(WINDOW_MS - 30_000)
        );
        clock.store(WINDOW_MS, Ordering::SeqCst);
        limiter.check("b").unwrap();
        assert_eq!(
            limiter.check("b").unwrap_err(),
            Duration::from_millis(10_000)
        );
    }

    #[test]
    fn window_limiter_is_per_key_and_stays_bounded_with_expired_only_eviction() {
        let (limiter, clock) = window_limiter(2, 2);
        limiter.check("a").unwrap();
        limiter.check("a").unwrap();
        assert!(limiter.check("a").is_err());
        clock.store(30_000, Ordering::SeqCst);
        limiter.check("b").unwrap();
        // At the bound a new key is refused in O(1) until the next sweep, untracked.
        assert_eq!(limiter.check("c").unwrap_err(), SWEEP_INTERVAL);
        assert_eq!(limiter.stats(), (2, 2));
        // At 60 s "a" has left its window and is swept; "b" still counts, so it stays.
        clock.store(WINDOW_MS, Ordering::SeqCst);
        limiter.check("c").unwrap();
        assert_eq!(limiter.stats(), (2, 3));
        limiter.check("b").unwrap();
        assert!(limiter.check("b").is_err(), "b kept its budget");
        // Capacity exhaustion: "a" is new again and refused while "b" and "c" are live.
        assert!(limiter.check("a").is_err());
    }
}

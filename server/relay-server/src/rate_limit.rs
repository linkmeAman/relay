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
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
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
        prune(&mut self.at, rate.window, now);
        if let Some(wait) = self.full_wait(rate, now) {
            return Err(wait);
        }
        self.at.push_back(now);
        Ok(())
    }

    /// With a pruned log: how long until the oldest admission leaves a full window.
    fn full_wait(&self, rate: Window, now: Instant) -> Option<Duration> {
        if self.at.len() < rate.limit as usize {
            return None;
        }
        let oldest = self.at.front().copied().unwrap_or(now);
        Some(oldest + rate.window - now)
    }
}

/// Drops the instants of a sorted log that have left the window ending at `now`.
fn prune(log: &mut VecDeque<Instant>, window: Duration, now: Instant) {
    while let Some(&oldest) = log.front() {
        if oldest + window > now {
            break;
        }
        log.pop_front();
    }
}

impl Expiring for Admissions {
    fn is_expired(&self, now: Instant) -> bool {
        self.at.back().is_none_or(|&last| last + self.window <= now)
    }
}

/// The wait reported while another attempt for the same login key is in flight.
const IN_FLIGHT_RETRY: Duration = Duration::from_secs(1);

/// ADR-047: after the nth credential failure in the window, the next attempt waits
/// `min(2^(n-1), 30)` seconds: 1, 2, 4, 8, 16, then 30 s.
pub(crate) fn failure_delay(failures: usize) -> Duration {
    match failures {
        0 => Duration::ZERO,
        n => Duration::from_secs((1_u64 << (n - 1).min(5)).min(30)),
    }
}

/// One login key's rolling-window admissions (`SEC-018`) and its credential failures
/// inside the same window, which gate the next attempt (ADR-047).
#[derive(Debug)]
pub(crate) struct LoginAttempts {
    admissions: Admissions,
    /// Failures since the last success, oldest first; failures that leave the window
    /// drop out, so window expiry ends the streak.
    failures: VecDeque<Instant>,
    /// Set when the entry is created; a [`LoginGuard`] only touches the entry it was
    /// admitted by, never a later one for the same key.
    generation: u64,
    /// One attempt per key may be in flight, so concurrent guesses cannot all pass
    /// before the first failure sets the delay.
    in_flight: bool,
}

impl LoginAttempts {
    fn new(rate: Window, generation: u64) -> Self {
        Self {
            admissions: Admissions::new(rate),
            failures: VecDeque::new(),
            generation,
            in_flight: false,
        }
    }

    fn prune(&mut self, window: Duration, now: Instant) {
        prune(&mut self.admissions.at, window, now);
        prune(&mut self.failures, window, now);
    }

    /// The instant before which no attempt is admitted after the latest failure.
    fn not_before(&self) -> Option<Instant> {
        let last = self.failures.back()?;
        Some(*last + failure_delay(self.failures.len()))
    }

    /// Admits one attempt, or returns how long to wait: 1 s while another attempt is in
    /// flight, else the longer of the failure delay and the wait for the window. A
    /// refused attempt is not admitted, so it neither counts toward the ceiling nor
    /// extends the streak.
    fn try_admit(&mut self, rate: Window, now: Instant, delay: bool) -> Result<(), Duration> {
        if self.in_flight {
            return Err(IN_FLIGHT_RETRY);
        }
        self.prune(rate.window, now);
        let gate = self
            .not_before()
            .filter(|&at| delay && at > now)
            .map(|at| at - now);
        if let Some(wait) = gate.max(self.admissions.full_wait(rate, now)) {
            return Err(wait);
        }
        self.admissions.at.push_back(now);
        self.in_flight = true;
        Ok(())
    }

    fn record_failure(&mut self, rate: Window, now: Instant) {
        self.prune(rate.window, now);
        // Each admitted attempt has one outcome, so this only guards the bound.
        if self.failures.len() >= rate.limit as usize {
            self.failures.pop_front();
        }
        self.failures.push_back(now);
    }
}

impl Expiring for LoginAttempts {
    fn is_expired(&self, now: Instant) -> bool {
        !self.in_flight
            && self.admissions.is_expired(now)
            && self
                .failures
                .back()
                .is_none_or(|&last| last + self.admissions.window <= now)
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

/// The process-wide login limiter: a rolling window per key (`SEC-018`), the ADR-047
/// failure delay and one attempt in flight per key, bounded to `capacity` keys like
/// [`WindowLimiter`].
pub struct LoginLimiter<K> {
    keys: Arc<Mutex<KeyedBuckets<K, LoginAttempts>>>,
    generations: Arc<AtomicU64>,
    rate: Window,
    capacity: usize,
    now: Now,
    delay: bool,
}

impl<K> Clone for LoginLimiter<K> {
    fn clone(&self) -> Self {
        Self {
            keys: Arc::clone(&self.keys),
            generations: Arc::clone(&self.generations),
            rate: self.rate,
            capacity: self.capacity,
            now: Arc::clone(&self.now),
            delay: self.delay,
        }
    }
}

impl<K> std::fmt::Debug for LoginLimiter<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginLimiter")
            .field("rate", &self.rate)
            .field("capacity", &self.capacity)
            .field("delay", &self.delay)
            .finish_non_exhaustive()
    }
}

impl<K: Eq + Hash + Clone> LoginLimiter<K> {
    pub(crate) fn new(rate: Window, capacity: usize, now: Now) -> Self {
        Self {
            keys: Arc::new(Mutex::new(KeyedBuckets::default())),
            generations: Arc::new(AtomicU64::new(0)),
            rate,
            capacity,
            now,
            delay: true,
        }
    }

    /// Turns the ADR-047 failure delay off; for test setup only.
    pub(crate) fn without_delay(mut self) -> Self {
        self.delay = false;
        self
    }

    /// Admits one attempt for `key` and marks it in flight until the returned guard
    /// drops, or returns how long until an attempt may be admitted.
    pub fn check(&self, key: K) -> Result<LoginGuard<K>, Duration> {
        let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        let now = (self.now)();
        let (rate, delay) = (self.rate, self.delay);
        let attempts = keys.entry(key.clone(), self.capacity, now, || {
            LoginAttempts::new(rate, self.generations.fetch_add(1, Ordering::Relaxed))
        })?;
        attempts.try_admit(rate, now, delay)?;
        Ok(LoginGuard {
            keys: Arc::clone(&self.keys),
            key,
            generation: attempts.generation,
            rate,
            now: Arc::clone(&self.now),
            outcome: None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoginOutcome {
    Failure,
    Success,
}

/// One admitted login attempt. Dropping it ends the attempt on every path (outcome,
/// early return, client disconnect, panic); only [`LoginGuard::fail`] and
/// [`LoginGuard::succeed`] record an outcome.
#[must_use = "the attempt stays in flight until the guard drops"]
pub struct LoginGuard<K: Eq + Hash> {
    keys: Arc<Mutex<KeyedBuckets<K, LoginAttempts>>>,
    key: K,
    generation: u64,
    rate: Window,
    now: Now,
    outcome: Option<LoginOutcome>,
}

impl<K: Eq + Hash> LoginGuard<K> {
    /// Ends the attempt as a credential failure, extending the streak (ADR-047).
    pub fn fail(mut self) {
        self.outcome = Some(LoginOutcome::Failure);
    }

    /// Ends the attempt as a successful login: the failure streak ends, the admitted
    /// attempt still counts toward the ceiling.
    pub fn succeed(mut self) {
        self.outcome = Some(LoginOutcome::Success);
    }
}

/// Redacted: the key holds a handle and an IP (`SEC-001`).
impl<K: Eq + Hash> std::fmt::Debug for LoginGuard<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginGuard")
            .field("outcome", &self.outcome)
            .finish_non_exhaustive()
    }
}

impl<K: Eq + Hash> Drop for LoginGuard<K> {
    fn drop(&mut self) {
        let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        let now = (self.now)();
        // Only the entry that admitted this attempt; a recreated one is left alone.
        let Some(attempts) = keys
            .buckets
            .get_mut(&self.key)
            .filter(|attempts| attempts.generation == self.generation)
        else {
            return;
        };
        attempts.in_flight = false;
        match self.outcome {
            Some(LoginOutcome::Failure) => attempts.record_failure(self.rate, now),
            Some(LoginOutcome::Success) => attempts.failures.clear(),
            None => {}
        }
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
    fn failure_delay_follows_adr_047_and_caps_at_thirty_seconds() {
        let secs: Vec<u64> = (0..9).map(|n| failure_delay(n).as_secs()).collect();
        assert_eq!(secs, [0, 1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(failure_delay(usize::MAX), Duration::from_secs(30));
    }

    fn login_limiter(capacity: usize) -> (LoginLimiter<&'static str>, Arc<AtomicU64>) {
        let start = Instant::now();
        let offset = Arc::new(AtomicU64::new(0));
        let read = Arc::clone(&offset);
        let now: Now = Arc::new(move || start + Duration::from_millis(read.load(Ordering::SeqCst)));
        let rate = Window::new(10, Duration::from_millis(WINDOW_MS));
        (LoginLimiter::new(rate, capacity, now), offset)
    }

    #[test]
    fn login_attempts_stay_until_failures_leave_the_window_and_respect_the_bound() {
        let (limiter, offset) = login_limiter(1);
        let attempt = limiter.check("a").unwrap();
        offset.store(500, Ordering::SeqCst);
        attempt.fail();
        // At capacity a new key is refused; the failing key is still tracked.
        assert!(limiter.check("b").is_err());
        // The admission left the window at 60 s but the failure at 60.5 s has not.
        offset.store(WINDOW_MS + 100, Ordering::SeqCst);
        assert!(limiter.check("b").is_err());
        // The next sweep, a second later, finds both outside the window.
        offset.store(WINDOW_MS + 1_100, Ordering::SeqCst);
        drop(limiter.check("b").unwrap());
        let keys = limiter.keys.lock().unwrap();
        assert_eq!(keys.buckets.len(), 1);
        assert!(keys.buckets.contains_key("b"));
    }

    #[test]
    fn login_allows_one_attempt_in_flight_and_a_dropped_guard_releases_it() {
        let (limiter, offset) = login_limiter(8);
        let first = limiter.check("a").unwrap();
        // Concurrent attempts are refused for 1 s and are not admitted.
        for _ in 0..20 {
            assert_eq!(limiter.check("a").unwrap_err(), IN_FLIGHT_RETRY);
        }
        drop(limiter.check("b").unwrap());
        // A dropped guard (disconnect, early return) ends the attempt with no outcome.
        drop(first);
        let second = limiter.check("a").unwrap();
        second.fail();
        assert_eq!(limiter.check("a").unwrap_err(), Duration::from_secs(1));
        offset.store(1_000, Ordering::SeqCst);
        // Two admitted, twenty refused: eight of the ten still fit.
        for _ in 0..8 {
            limiter.check("a").unwrap().succeed();
        }
        assert!(limiter.check("a").is_err());
    }

    #[test]
    fn login_entry_in_flight_is_not_evicted_and_a_stale_guard_changes_nothing() {
        let (limiter, offset) = login_limiter(1);
        let slow = limiter.check("a").unwrap();
        // Long after the window, the in-flight entry survives sweeps and holds its slot.
        offset.store(3 * WINDOW_MS, Ordering::SeqCst);
        assert!(limiter.check("b").is_err());
        assert_eq!(limiter.keys.lock().unwrap().buckets.len(), 1);
        // Defence in depth: if the entry were replaced anyway, the old guard's late
        // outcome must not touch the new entry.
        limiter.keys.lock().unwrap().buckets.remove("a");
        let fresh = limiter.check("a").unwrap();
        slow.fail();
        {
            let keys = limiter.keys.lock().unwrap();
            let entry = &keys.buckets["a"];
            assert!(entry.in_flight);
            assert!(entry.failures.is_empty());
        }
        fresh.succeed();
        drop(limiter.check("a").unwrap());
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

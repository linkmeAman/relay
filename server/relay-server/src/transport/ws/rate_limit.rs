//! In-process WebSocket rate limits: a per-user `message.send` bucket shared by all of a
//! user's connections (`SEC-020`) and a per-connection inbound frame bucket (`SEC-022`).
//!
//! Each bucket is a token bucket kept as one "theoretical arrival time" (`tat`), the
//! GCRA form: a take admits while `tat - now` stays within the burst tolerance, then
//! moves `tat` one refill interval on. A bucket with `tat <= now` is full, so dropping
//! it is indistinguishable from a fresh one; idle-bucket eviction relies on that.
//! Limits are per process; cross-instance counters arrive with Redis (`ADR-008`).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use relay_domain::UserId;
use tokio::time::Instant;

/// A token bucket holding `burst` tokens and regaining one every `interval`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rate {
    burst: u32,
    interval: Duration,
}

impl Rate {
    const fn per_second(burst: u32, refill_per_second: u64) -> Self {
        Self {
            burst,
            interval: Duration::from_nanos(1_000_000_000 / refill_per_second),
        }
    }

    /// How far `tat` may run ahead of now while a take is still admitted.
    fn tolerance(self) -> Duration {
        self.interval * self.burst.saturating_sub(1)
    }
}

/// `SEC-020`: `message.send` per user, burst 20, refill 5 per second.
pub(super) const MESSAGE_SEND_RATE: Rate = Rate::per_second(20, 5);
/// `SEC-022`: inbound frames per connection, 50 per second sustained, burst 100.
pub(super) const FRAME_RATE: Rate = Rate::per_second(100, 50);

/// Most users whose send buckets are tracked at once.
const MAX_TRACKED_USERS: usize = 65_536;
/// Full (idle) send buckets are swept at most once per interval, whatever the load, so
/// the whole-map scan under the shared lock is amortised over every call in between.
const SWEEP_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug)]
struct Bucket {
    tat: Instant,
}

impl Bucket {
    fn new(now: Instant) -> Self {
        Self { tat: now }
    }

    /// Takes one token, or returns how long until one is available.
    fn try_take(&mut self, rate: Rate, now: Instant) -> Result<(), Duration> {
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

/// Converts a wait into a protocol `retry_after_ms`, rounded up and at least 1 ms (`PRO-025`).
pub(super) fn retry_after_ms(wait: Duration) -> u64 {
    u64::try_from(wait.as_nanos().div_ceil(1_000_000))
        .unwrap_or(u64::MAX)
        .max(1)
}

type Now = Arc<dyn Fn() -> Instant + Send + Sync>;

/// Per-user `message.send` limiter shared by every connection of the process (`SEC-020`).
#[derive(Clone)]
pub struct SendLimiter {
    users: Arc<Mutex<Users>>,
    now: Now,
    capacity: usize,
}

struct Users {
    buckets: HashMap<UserId, Bucket>,
    next_sweep: Option<Instant>,
    sweeps: u64,
}

impl Default for SendLimiter {
    fn default() -> Self {
        Self::with_clock(Instant::now)
    }
}

impl std::fmt::Debug for SendLimiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SendLimiter")
            .field("capacity", &self.capacity)
            .finish_non_exhaustive()
    }
}

impl SendLimiter {
    /// Builds a limiter reading time from `now`; production uses [`SendLimiter::default`].
    pub fn with_clock(now: impl Fn() -> Instant + Send + Sync + 'static) -> Self {
        Self::build(Arc::new(now), MAX_TRACKED_USERS)
    }

    fn build(now: Now, capacity: usize) -> Self {
        Self {
            users: Arc::new(Mutex::new(Users {
                buckets: HashMap::new(),
                next_sweep: None,
                sweeps: 0,
            })),
            now,
            capacity,
        }
    }

    /// Takes one send token for `user`, or returns how long until one is available.
    ///
    /// Idle buckets are swept at most once per [`SWEEP_INTERVAL`]; every other call is
    /// O(1). When the map is full, a user without a bucket is refused until the next
    /// sweep may free space, so many new users at the bound never trigger extra scans.
    pub fn check(&self, user: UserId) -> Result<(), Duration> {
        let mut users = self.users.lock().unwrap_or_else(PoisonError::into_inner);
        // Read the clock only under the lock: critical sections then see non-decreasing
        // times, so a caller delayed on the lock cannot sweep again with a stale
        // timestamp or overstate `retry_after`.
        let now = (self.now)();
        let next_sweep = match users.next_sweep {
            Some(at) if now < at => at,
            _ => {
                users.buckets.retain(|_, bucket| !bucket.is_full(now));
                users.sweeps += 1;
                let at = now + SWEEP_INTERVAL;
                users.next_sweep = Some(at);
                at
            }
        };
        if let Some(bucket) = users.buckets.get_mut(&user) {
            return bucket.try_take(MESSAGE_SEND_RATE, now);
        }
        if users.buckets.len() >= self.capacity {
            return Err(next_sweep - now);
        }
        let mut bucket = Bucket::new(now);
        let taken = bucket.try_take(MESSAGE_SEND_RATE, now);
        users.buckets.insert(user, bucket);
        taken
    }

    /// Returns `(tracked users, sweeps so far)`.
    #[cfg(test)]
    fn stats(&self) -> (usize, u64) {
        let users = self.users.lock().unwrap_or_else(PoisonError::into_inner);
        (users.buckets.len(), users.sweeps)
    }
}

/// Outcome of offering one inbound frame to a [`FrameLimiter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FrameVerdict {
    Admit,
    /// First refusal of a streak: reply `rate_limited` with this wait.
    Reject(Duration),
    /// Later refusals of the same streak are dropped without a reply: answering each
    /// one would turn a flood into an equal flood of error frames (amplification). The
    /// one reply is enough, because the client waits at least `retry_after_ms` before
    /// resending (PRO-018); the 4009 close for persistent floods awaits ADR-045.
    Drop,
}

/// Per-connection inbound frame limiter (`SEC-022`, `PRO-025`).
#[derive(Debug)]
pub(super) struct FrameLimiter {
    bucket: Bucket,
    rejecting: bool,
}

impl FrameLimiter {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            bucket: Bucket::new(now),
            rejecting: false,
        }
    }

    pub(super) fn check(&mut self, now: Instant) -> FrameVerdict {
        match self.bucket.try_take(FRAME_RATE, now) {
            Ok(()) => {
                self.rejecting = false;
                FrameVerdict::Admit
            }
            Err(_) if self.rejecting => FrameVerdict::Drop,
            Err(wait) => {
                self.rejecting = true;
                FrameVerdict::Reject(wait)
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use sqlx::types::Uuid;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn user(n: u128) -> UserId {
        UserId(Uuid::from_u128(n))
    }

    /// Manual clock: `start + offset_ms`.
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
    fn rates_match_sec_020_and_sec_022() {
        assert_eq!(MESSAGE_SEND_RATE.burst, 20);
        assert_eq!(MESSAGE_SEND_RATE.interval, Duration::from_millis(200));
        assert_eq!(FRAME_RATE.burst, 100);
        assert_eq!(FRAME_RATE.interval, Duration::from_millis(20));
    }

    #[test]
    fn message_send_rate_limit_bursts_twenty_then_refills_five_per_second() {
        let (now, clock) = manual_clock();
        let limiter = SendLimiter::build(now, MAX_TRACKED_USERS);
        for _ in 0..20 {
            limiter.check(user(1)).unwrap();
        }
        let wait = limiter.check(user(1)).unwrap_err();
        assert_eq!(wait, Duration::from_millis(200));
        assert_eq!(retry_after_ms(wait), 200);
        clock.store(199, Ordering::SeqCst);
        assert_eq!(
            limiter.check(user(1)).unwrap_err(),
            Duration::from_millis(1)
        );
        clock.store(200, Ordering::SeqCst);
        limiter.check(user(1)).unwrap();
        assert!(limiter.check(user(1)).is_err());
        // One second refills exactly five sends.
        clock.store(1_200, Ordering::SeqCst);
        for _ in 0..5 {
            limiter.check(user(1)).unwrap();
        }
        assert!(limiter.check(user(1)).is_err());
        // A quiet burst window refills the whole burst, and no more.
        clock.store(60_000, Ordering::SeqCst);
        for _ in 0..20 {
            limiter.check(user(1)).unwrap();
        }
        assert!(limiter.check(user(1)).is_err());
    }

    #[test]
    fn message_send_rate_limit_is_per_user_and_shared_by_clones() {
        let (now, _) = manual_clock();
        let limiter = SendLimiter::build(now, MAX_TRACKED_USERS);
        let other_connection = limiter.clone();
        for _ in 0..10 {
            limiter.check(user(1)).unwrap();
            other_connection.check(user(1)).unwrap();
        }
        assert!(limiter.check(user(1)).is_err());
        assert!(other_connection.check(user(1)).is_err());
        for _ in 0..20 {
            limiter.check(user(2)).unwrap();
        }
    }

    #[test]
    fn message_send_rate_limit_stays_bounded_and_refuses_new_users_until_next_sweep() {
        let (now, clock) = manual_clock();
        let limiter = SendLimiter::build(now, 3);
        for n in 1..=3 {
            limiter.check(user(n)).unwrap();
        }
        // The first call swept the empty map; the bound is now full of active buckets.
        assert_eq!(limiter.stats(), (3, 1));
        // A new user is refused until the next sweep may free space, and is not tracked.
        assert_eq!(limiter.check(user(4)).unwrap_err(), SWEEP_INTERVAL);
        clock.store(400, Ordering::SeqCst);
        assert_eq!(
            limiter.check(user(4)).unwrap_err(),
            SWEEP_INTERVAL - Duration::from_millis(400)
        );
        // Known users keep using their own buckets at the bound.
        for _ in 0..10 {
            limiter.check(user(1)).unwrap();
        }
        assert_eq!(limiter.stats(), (3, 1));
        // At the sweep, users 2 and 3 are idle (full) and are evicted; busy user 1 is not.
        clock.store(1_000, Ordering::SeqCst);
        limiter.check(user(4)).unwrap();
        assert_eq!(limiter.stats(), (2, 2));
    }

    #[test]
    fn message_send_rate_limit_reads_the_clock_under_the_lock_so_waiters_cannot_resweep() {
        // Two callers race: A reads "t = 0" while B holds the lock, B is still in its
        // critical section at "t = 1 s". With a pre-lock read, A would then sweep a
        // second time on a stale time; the clock must only be read under the lock.
        let start = Instant::now();
        let offset = Arc::new(AtomicU64::new(0));
        let mut limiter = SendLimiter::build(Arc::new(move || start), 8);
        let users = Arc::clone(&limiter.users);
        let reads = Arc::clone(&offset);
        let unlocked_reads = Arc::new(AtomicU64::new(0));
        let unlocked = Arc::clone(&unlocked_reads);
        limiter.now = Arc::new(move || {
            if users.try_lock().is_ok() {
                unlocked.fetch_add(1, Ordering::SeqCst);
            }
            start + Duration::from_millis(reads.load(Ordering::SeqCst))
        });
        let racer = limiter.clone();
        let other = std::thread::spawn(move || {
            for n in 0..1_000 {
                let _ = racer.check(user(n % 8));
            }
        });
        for step in 0..1_000 {
            offset.store(step, Ordering::SeqCst);
            let _ = limiter.check(user(100 + u128::from(step % 8)));
        }
        other.join().unwrap();
        assert_eq!(unlocked_reads.load(Ordering::SeqCst), 0);
        // Under 1 s of virtual time passed, so only the initial sweep ran.
        assert_eq!(limiter.stats().1, 1);
    }

    #[test]
    fn message_send_rate_limit_many_new_users_at_the_bound_scan_once_per_interval() {
        let (now, clock) = manual_clock();
        let limiter = SendLimiter::build(now, 100);
        for n in 0..100 {
            limiter.check(user(n)).unwrap();
        }
        assert_eq!(limiter.stats(), (100, 1));
        // 10,000 unknown users across most of an interval: O(1) refusals, no extra scan.
        for step in 0..10 {
            clock.store(step * 90, Ordering::SeqCst);
            for n in 0..1_000 {
                let wait = limiter.check(user(1_000 + u128::from(step) * 1_000 + n));
                assert_eq!(
                    wait.unwrap_err(),
                    SWEEP_INTERVAL - Duration::from_millis(step * 90)
                );
            }
        }
        assert_eq!(limiter.stats(), (100, 1));
        // The next interval's single sweep evicts the now-idle buckets; returning users
        // refill the map, and a new user is again refused without another scan.
        clock.store(1_000, Ordering::SeqCst);
        for n in 0..100 {
            limiter.check(user(n)).unwrap();
        }
        assert!(limiter.check(user(5_000)).is_err());
        assert_eq!(limiter.stats(), (100, 2));
        // A quiet burst window later, the next sweep frees every idle bucket.
        clock.store(10_000, Ordering::SeqCst);
        limiter.check(user(5_000)).unwrap();
        assert_eq!(limiter.stats(), (1, 3));
    }

    #[test]
    fn frame_rate_limit_bursts_one_hundred_replies_once_per_streak_and_recovers() {
        let start = Instant::now();
        let mut limiter = FrameLimiter::new(start);
        for _ in 0..100 {
            assert_eq!(limiter.check(start), FrameVerdict::Admit);
        }
        assert_eq!(
            limiter.check(start),
            FrameVerdict::Reject(Duration::from_millis(20))
        );
        assert_eq!(limiter.check(start), FrameVerdict::Drop);
        let later = start + Duration::from_millis(20);
        assert_eq!(limiter.check(later), FrameVerdict::Admit);
        assert!(matches!(limiter.check(later), FrameVerdict::Reject(_)));
        // Sustained 50 per second is admitted indefinitely.
        let mut at = later;
        for _ in 0..500 {
            at += Duration::from_millis(20);
            assert_eq!(limiter.check(at), FrameVerdict::Admit);
        }
    }

    #[test]
    fn retry_after_ms_rounds_up_and_is_never_zero() {
        assert_eq!(retry_after_ms(Duration::ZERO), 1);
        assert_eq!(retry_after_ms(Duration::from_micros(1)), 1);
        assert_eq!(retry_after_ms(Duration::from_micros(1_001)), 2);
        assert_eq!(retry_after_ms(Duration::from_millis(200)), 200);
    }
}

//! Taste data removal for account deletion and left membership cleanup (`ADR-062`, `ADR-064`, `ADR-065`).

use std::{fmt, future::Future};

use relay_domain::{Clock, UserId};
use sqlx::types::Uuid;
use time::OffsetDateTime;

use super::TasteError;
use crate::modules::{
    uow::{EligibilityBarrier, StorageError, UnitOfWork},
    users::CleanupUsers,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CleanupResult {
    pub removed: u64,
    pub failures: u64,
}

#[derive(Default)]
struct CleanupCursor {
    period: Option<LeftPeriodCursor>,
    introduction: Option<Uuid>,
    introductions_first: bool,
}

/// Closed membership period candidate for `TasteRemoval::clean_up`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LeftPeriod {
    pub id: Uuid,
    pub user_id: UserId,
    pub left_at: OffsetDateTime,
}

/// Keyset cursor for scanning closed membership periods oldest first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LeftPeriodCursor {
    pub left_at: OffsetDateTime,
    pub id: Uuid,
}

/// Expired unmatched introduction candidate whose sides/scores/likes can be pruned.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExpiredIntroduction {
    pub id: Uuid,
    pub user_a: UserId,
    pub user_b: UserId,
}

macro_rules! redacted_debug {
    ($($ty:ty),+) => { $(impl fmt::Debug for $ty {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(concat!(stringify!($ty), "([redacted])"))
        }
    })+ };
}
redacted_debug!(LeftPeriod, LeftPeriodCursor, ExpiredIntroduction);

/// Taste-owned removal and cleanup persistence port (`ARC-022`).
pub trait TasteRemovalRepository<Tx: Send>: Send + Sync {
    /// Removes every taste row about `user` inside the caller's open deletion transaction.
    ///
    /// Shared rows (`taste_matches`, `taste_introductions`) are locked and deleted in primary key
    /// order so concurrent deletions cannot deadlock without taking pair locks or the other
    /// user's row.
    fn remove_all(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;

    /// Counts remaining taste rows about `user` across every user-scoped taste table.
    fn left_over(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<i64, StorageError>> + Send;

    /// Lists up to `limit` periods with `left_at` set, oldest first (`left_at ASC, id ASC`),
    /// skipping already-scrubbed periods that are only waiting on an open introduction.
    fn left_periods(
        &self,
        tx: &mut Tx,
        now: OffsetDateTime,
        after: Option<LeftPeriodCursor>,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<LeftPeriod>, StorageError>> + Send;

    /// Cleans one closed membership period inside its transaction, returning `true` when the
    /// `taste_memberships` row itself was deleted.
    fn clean_left_period(
        &self,
        tx: &mut Tx,
        period: Uuid,
        user: UserId,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;

    /// Lists up to `limit` expired unmatched introductions not owned by any `left_at` period
    /// whose sides, scores, likes, or null-membership rows still remain.
    fn expired_open_introductions(
        &self,
        tx: &mut Tx,
        now: OffsetDateTime,
        after: Option<Uuid>,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<ExpiredIntroduction>, StorageError>> + Send;

    /// Strips sides, scores, and likes from an expired unmatched introduction whose memberships
    /// are both still open (keeping the `taste_introductions` pair-history row), or deletes the
    /// introduction completely if either membership is closed or null.
    fn clean_expired_introduction(
        &self,
        tx: &mut Tx,
        introduction_id: Uuid,
        now: OffsetDateTime,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;
}

/// Removes taste data for account deletion (`ADR-062`) and cleans up left periods (`ADR-064`).
///
/// # What stays on purpose
///
/// - **Ordinary chats** (`conversations`, `conversation_members`, `conversation_counters`,
///   `messages`): match conversations remain normal one-to-one Relay chats (`ADR-062`, `ADR-064`).
/// - **Common deck and rounds** (`taste_rounds`, `taste_cards`, card pictures): shared non-personal
///   assets remain (`ADR-064`).
/// - **Future reports**: safety reports (to be added later) stay as safety evidence.
/// - **Adult `"refused"` answer** during `clean_up`: leaving keeps `"refused"` so rejoining stays
///   blocked (`ADR-064`); only full account deletion (`remove_all`) deletes `"refused"`.
///
/// # Reserved rounds whose snapshot loses a person
///
/// `taste_round_snapshot` rows are keyed by `(round_number, membership_id)` with
/// `ON DELETE CASCADE`, so deleting a person's membership removes only that person's snapshot row
/// without blocking the round. A worker that already holds the snapshot can still save: under
/// `EligibilityBarrier::lock_exclusive` it rechecks every pair against live memberships and
/// generations (`ADR-065`), drops any pair whose member was removed via
/// `taste_engine::round::invalidate`, increments the surviving partner's wait, and writes
/// `taste_waits` only for memberships that still exist.
///
/// After a crash the stored snapshot is incomplete and cannot be resumed. The run that takes the
/// expired reservation over then discards it and reserves the same number again with a new seed
/// and the people who are eligible now, in one transaction. If too few are left, the run fails and
/// nothing stays reserved.
pub struct TasteRemoval<U: UnitOfWork, R, B, US, C> {
    uow: U,
    repo: R,
    barrier: B,
    users: US,
    clock: C,
    // In memory only: after a restart the scan starts again from the oldest.
    cursor: tokio::sync::Mutex<CleanupCursor>,
}

impl<U: UnitOfWork, R, B, US, C> TasteRemoval<U, R, B, US, C> {
    pub fn new(uow: U, repo: R, barrier: B, users: US, clock: C) -> Self {
        Self {
            uow,
            repo,
            barrier,
            users,
            clock,
            cursor: tokio::sync::Mutex::new(CleanupCursor::default()),
        }
    }
}

impl<U, R, B, US, C> TasteRemoval<U, R, B, US, C>
where
    U: UnitOfWork,
    R: TasteRemovalRepository<U::Tx>,
{
    /// Deletes every taste row about `user` inside the caller's open transaction (`ADR-062`,
    /// `ADR-064`). Repeatable.
    ///
    /// Emits no events: the account is gone (tombstoned, with credentials/sessions removed).
    ///
    /// # Caller lock contract
    ///
    /// The account deletion worker MUST call this inside its open transaction **after** holding:
    /// 1. `EligibilityBarrier::lock_shared`, and
    /// 2. `users(user)` `FOR NO KEY UPDATE`,
    ///
    /// It must run **before** deleting devices (because `taste_answer_revisions` references `devices`).
    /// It takes no pair lock and never locks the other person's `users` row; shared rows
    /// (`taste_matches`, `taste_introductions`) are locked and deleted in primary key order,
    /// avoiding cycles with S4's `reply` (`barrier shared -> pair lock -> both user rows -> taste rows`)
    /// and with concurrent deletions.
    pub async fn remove_all(&self, tx: &mut U::Tx, user: UserId) -> Result<(), TasteError> {
        self.repo.remove_all(tx, user).await?;
        Ok(())
    }

    /// Counts remaining taste rows about `user` across every user-scoped table; called in the
    /// transaction that closes the deletion job (`ADR-062`).
    pub async fn left_over(&self, tx: &mut U::Tx, user: UserId) -> Result<i64, TasteError> {
        Ok(self.repo.left_over(tx, user).await?)
    }
}

impl<U, R, B, US, C> TasteRemoval<U, R, B, US, C>
where
    U: UnitOfWork,
    R: TasteRemovalRepository<U::Tx>,
    B: EligibilityBarrier<U::Tx>,
    US: CleanupUsers<U::Tx>,
    C: Clock + Send + Sync,
{
    /// Cleans up membership periods with `left_at` set, oldest first, in one small transaction per
    /// period (`EligibilityBarrier::lock_shared`, `users(user) FOR NO KEY UPDATE`, then taste rows),
    /// returning how many periods were completely removed (at most `limit`).
    ///
    /// Also strips sides, scores, and likes from expired unmatched introductions when both
    /// memberships remain open (preserving pair history), or deletes them completely otherwise.
    /// Interrupted and repeated runs converge to the same state.
    pub async fn clean_up(&self, limit: usize) -> Result<CleanupResult, TasteError> {
        let mut result = CleanupResult::default();
        if limit == 0 {
            return Ok(result);
        }
        let now = OffsetDateTime::from(self.clock.now().0);
        let mut cursor = self.cursor.lock().await;
        let half = limit / 2;
        let period_limit =
            half + usize::from(!limit.is_multiple_of(2) && !cursor.introductions_first);
        let intro_limit = limit - period_limit;
        cursor.introductions_first = !cursor.introductions_first;
        let mut tx = self.uow.begin().await?;
        let periods = self
            .repo
            .left_periods(&mut tx, now, cursor.period, period_limit)
            .await?;
        self.uow.commit(tx).await?;
        if period_limit > 0 && periods.len() < period_limit {
            cursor.period = None;
        } else if let Some(last) = periods.last() {
            cursor.period = Some(LeftPeriodCursor {
                left_at: last.left_at,
                id: last.id,
            });
        }
        for period in periods {
            let attempt = async {
                let mut tx = self.uow.begin().await?;
                self.barrier.lock_shared(&mut tx).await?;
                let deleted = if self
                    .users
                    .lock_deleted(&mut tx, period.user_id)
                    .await?
                    .is_some()
                {
                    self.repo
                        .clean_left_period(&mut tx, period.id, period.user_id, now)
                        .await?
                } else {
                    false
                };
                self.uow.commit(tx).await?;
                Ok::<bool, StorageError>(deleted)
            }
            .await;
            match attempt {
                Ok(true) => result.removed += 1,
                Ok(false) => {}
                Err(_) => result.failures += 1,
            }
        }

        let mut tx = self.uow.begin().await?;
        let intros = self
            .repo
            .expired_open_introductions(&mut tx, now, cursor.introduction, intro_limit)
            .await?;
        self.uow.commit(tx).await?;
        if intro_limit > 0 && intros.len() < intro_limit {
            cursor.introduction = None;
        } else if let Some(last) = intros.last() {
            cursor.introduction = Some(last.id);
        }
        for intro in intros {
            let attempt = async {
                let mut tx = self.uow.begin().await?;
                self.barrier.lock_shared(&mut tx).await?;
                let mut people = [intro.user_a, intro.user_b];
                people.sort_unstable_by_key(|user| user.0);
                for person in people {
                    self.users.lock_deleted(&mut tx, person).await?;
                }
                self.repo
                    .clean_expired_introduction(&mut tx, intro.id, now)
                    .await?;
                self.uow.commit(tx).await?;
                Ok::<(), StorageError>(())
            }
            .await;
            if attempt.is_err() {
                result.failures += 1;
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use relay_domain::Timestamp;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, UNIX_EPOCH};

    struct FixedClock(Timestamp);

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            self.0
        }
    }

    #[derive(Clone, Default)]
    struct State {
        events: Vec<String>,
        periods: Vec<LeftPeriod>,
        deleted_periods: Vec<Uuid>,
        open_intros: Vec<ExpiredIntroduction>,
        fail_on_period: Option<Uuid>,
        fail_on_intro: Option<Uuid>,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<State>>);

    struct Tx(State);

    impl UnitOfWork for Fake {
        type Tx = Tx;
        async fn begin(&self) -> Result<Tx, StorageError> {
            Ok(Tx(self.0.lock().unwrap().clone()))
        }
        async fn commit(&self, tx: Tx) -> Result<(), StorageError> {
            *self.0.lock().unwrap() = tx.0;
            Ok(())
        }
    }

    impl EligibilityBarrier<Tx> for Fake {
        async fn lock_shared(&self, tx: &mut Tx) -> Result<(), StorageError> {
            tx.0.events.push("barrier_shared".into());
            Ok(())
        }
        async fn lock_exclusive(&self, _: &mut Tx) -> Result<(), StorageError> {
            unreachable!()
        }
    }

    impl CleanupUsers<Tx> for Fake {
        async fn lock_deleted(
            &self,
            tx: &mut Tx,
            user: UserId,
        ) -> Result<Option<bool>, StorageError> {
            tx.0.events.push(format!("lock_user:{}", user.0));
            Ok(Some(false))
        }
    }

    impl TasteRemovalRepository<Tx> for Fake {
        async fn remove_all(&self, tx: &mut Tx, user: UserId) -> Result<(), StorageError> {
            tx.0.events.push(format!("remove_all:{}", user.0));
            Ok(())
        }

        async fn left_over(&self, tx: &mut Tx, user: UserId) -> Result<i64, StorageError> {
            tx.0.events.push(format!("left_over:{}", user.0));
            Ok(0)
        }

        async fn left_periods(
            &self,
            tx: &mut Tx,
            _: OffsetDateTime,
            after: Option<LeftPeriodCursor>,
            limit: usize,
        ) -> Result<Vec<LeftPeriod>, StorageError> {
            Ok(tx
                .0
                .periods
                .iter()
                .filter(|p| !tx.0.deleted_periods.contains(&p.id))
                .filter(|p| after.is_none_or(|c| (p.left_at, p.id) > (c.left_at, c.id)))
                .take(limit)
                .copied()
                .collect())
        }

        async fn clean_left_period(
            &self,
            tx: &mut Tx,
            period: Uuid,
            _: UserId,
            _: OffsetDateTime,
        ) -> Result<bool, StorageError> {
            if tx.0.fail_on_period == Some(period) {
                return Err(StorageError);
            }
            tx.0.events.push(format!("clean_period:{period}"));
            tx.0.deleted_periods.push(period);
            Ok(true)
        }

        async fn expired_open_introductions(
            &self,
            tx: &mut Tx,
            _: OffsetDateTime,
            after: Option<Uuid>,
            limit: usize,
        ) -> Result<Vec<ExpiredIntroduction>, StorageError> {
            Ok(tx
                .0
                .open_intros
                .iter()
                .filter(|i| after.is_none_or(|c| i.id > c))
                .take(limit)
                .copied()
                .collect())
        }

        async fn clean_expired_introduction(
            &self,
            tx: &mut Tx,
            introduction_id: Uuid,
            _: OffsetDateTime,
        ) -> Result<(), StorageError> {
            if tx.0.fail_on_intro == Some(introduction_id) {
                return Err(StorageError);
            }
            tx.0.events.push(format!("clean_intro:{introduction_id}"));
            Ok(())
        }
    }

    #[tokio::test]
    async fn clean_up_locks_barrier_then_user_and_recovers_after_interruption() {
        let p1 = Uuid::from_u128(1);
        let p2 = Uuid::from_u128(2);
        let u1 = UserId(Uuid::from_u128(10));
        let u2 = UserId(Uuid::from_u128(20));
        let t1 = OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(10);
        let t2 = OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(20);
        let fake = Fake::default();
        {
            let mut s = fake.0.lock().unwrap();
            s.periods = vec![
                LeftPeriod {
                    id: p1,
                    user_id: u1,
                    left_at: t1,
                },
                LeftPeriod {
                    id: p2,
                    user_id: u2,
                    left_at: t2,
                },
            ];
            s.fail_on_period = Some(p2);
            s.open_intros = vec![ExpiredIntroduction {
                id: Uuid::from_u128(100),
                user_a: u2,
                user_b: u1,
            }];
        }
        let clock = FixedClock(Timestamp(UNIX_EPOCH + Duration::from_secs(1000)));
        let svc = TasteRemoval::new(
            fake.clone(),
            fake.clone(),
            fake.clone(),
            fake.clone(),
            clock,
        );

        assert_eq!(svc.clean_up(0).await.unwrap(), CleanupResult::default());
        // Fails on second period after committing the first.
        assert_eq!(
            svc.clean_up(10).await.unwrap(),
            CleanupResult {
                removed: 1,
                failures: 1
            }
        );
        assert_eq!(fake.0.lock().unwrap().deleted_periods, vec![p1]);

        // Clearing the failure finishes the remaining period and expired intro cleanly.
        fake.0.lock().unwrap().fail_on_period = None;
        assert_eq!(svc.clean_up(10).await.unwrap().removed, 1);
        assert_eq!(svc.clean_up(10).await.unwrap().removed, 0);
        let events = fake.0.lock().unwrap().events.clone();
        assert_eq!(
            events,
            vec![
                "barrier_shared".to_string(),
                format!("lock_user:{}", u1.0),
                format!("clean_period:{p1}"),
                "barrier_shared".to_string(),
                format!("lock_user:{}", u1.0),
                format!("lock_user:{}", u2.0),
                format!("clean_intro:{}", Uuid::from_u128(100)),
                "barrier_shared".to_string(),
                format!("lock_user:{}", u2.0),
                format!("clean_period:{p2}"),
                "barrier_shared".to_string(),
                format!("lock_user:{}", u1.0),
                format!("lock_user:{}", u2.0),
                format!("clean_intro:{}", Uuid::from_u128(100)),
                "barrier_shared".to_string(),
                format!("lock_user:{}", u1.0),
                format!("lock_user:{}", u2.0),
                format!("clean_intro:{}", Uuid::from_u128(100)),
            ]
        );
    }

    #[tokio::test]
    async fn failed_first_period_does_not_starve_later_periods() {
        let fake = Fake::default();
        let user = UserId(Uuid::from_u128(10));
        let at = OffsetDateTime::UNIX_EPOCH;
        let ids = [Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3)];
        {
            let mut state = fake.0.lock().unwrap();
            state.periods = ids
                .into_iter()
                .map(|id| LeftPeriod {
                    id,
                    user_id: user,
                    left_at: at,
                })
                .collect();
            state.fail_on_period = Some(ids[0]);
        }
        let svc = TasteRemoval::new(
            fake.clone(),
            fake.clone(),
            fake.clone(),
            fake.clone(),
            FixedClock(Timestamp(UNIX_EPOCH + Duration::from_secs(100))),
        );
        assert_eq!(
            svc.clean_up(4).await.unwrap(),
            CleanupResult {
                removed: 1,
                failures: 1
            }
        );
        assert_eq!(
            svc.clean_up(4).await.unwrap(),
            CleanupResult {
                removed: 1,
                failures: 0
            }
        );
        assert_eq!(
            svc.clean_up(4).await.unwrap(),
            CleanupResult {
                removed: 0,
                failures: 1
            }
        );
        assert_eq!(fake.0.lock().unwrap().deleted_periods, vec![ids[1], ids[2]]);
    }

    #[tokio::test]
    async fn failed_introduction_does_not_starve_later_introductions() {
        let fake = Fake::default();
        let user = UserId(Uuid::from_u128(10));
        let ids = [Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3)];
        {
            let mut state = fake.0.lock().unwrap();
            state.open_intros = ids
                .into_iter()
                .map(|id| ExpiredIntroduction {
                    id,
                    user_a: user,
                    user_b: user,
                })
                .collect();
            state.fail_on_intro = Some(ids[0]);
        }
        let svc = TasteRemoval::new(
            fake.clone(),
            fake.clone(),
            fake.clone(),
            fake.clone(),
            FixedClock(Timestamp(UNIX_EPOCH + Duration::from_secs(100))),
        );
        assert_eq!(svc.clean_up(4).await.unwrap().failures, 1);
        assert_eq!(svc.clean_up(4).await.unwrap().failures, 0);
        assert_eq!(svc.clean_up(4).await.unwrap().failures, 1);
        let events = &fake.0.lock().unwrap().events;
        assert!(events.contains(&format!("clean_intro:{}", ids[1])));
        assert!(events.contains(&format!("clean_intro:{}", ids[2])));
    }

    #[test]
    fn debug_redacts_identifiers() {
        let period = LeftPeriod {
            id: Uuid::from_u128(42),
            user_id: UserId(Uuid::from_u128(43)),
            left_at: OffsetDateTime::UNIX_EPOCH,
        };
        let cursor = LeftPeriodCursor {
            left_at: OffsetDateTime::UNIX_EPOCH,
            id: Uuid::from_u128(44),
        };
        let intro = ExpiredIntroduction {
            id: Uuid::from_u128(45),
            user_a: UserId(Uuid::from_u128(46)),
            user_b: UserId(Uuid::from_u128(47)),
        };
        for (dbg, forbidden) in [
            (format!("{period:?}"), "0000002a"),
            (format!("{cursor:?}"), "0000002c"),
            (format!("{intro:?}"), "0000002d"),
        ] {
            assert!(dbg.contains("[redacted]"));
            assert!(!dbg.contains(forbidden));
        }
    }
}

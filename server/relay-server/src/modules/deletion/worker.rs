//! Bounded account cleanup and its background worker.
use super::{
    ChatCleanupService, CleanupError, DeletionJobs, Remaining, RemainingPushAttempts,
    RemovalMatching, RemovalPushAttempts, nothing_left, remove_access_in, remove_events_in,
};
use crate::{
    infrastructure::outbox::{OutboxWriter, RemainingOutbox, RemovalOutbox},
    modules::{
        auth::ports::{RemainingCredentials, RemovalSessions},
        conversations::{CleanupConversations, ContactStopRepository, RemainingNotices},
        devices::{RemainingDevices, RemovalDevices},
        messaging::{CleanupMessages, RemainingMessages, RemovalMessages},
        sync::{CleanupEvents, RemainingEvents, RemovalEvents, SyncRepository},
        uow::{EligibilityBarrier, StorageError, UnitOfWork},
        users::CleanupUsers,
    },
};
use relay_domain::UserId;
use std::{future::Future, sync::Arc, time::Duration};
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;

/// Locks the tombstone and creates the job inside the caller's transaction.
pub async fn create_job_in<Tx: Send>(
    tx: &mut Tx,
    user: UserId,
    now: OffsetDateTime,
    users: &impl CleanupUsers<Tx>,
    jobs: &impl DeletionJobs<Tx>,
) -> Result<(), CleanupError> {
    if !users.lock_deleted(tx, user).await?.unwrap_or(false) {
        return Err(CleanupError::AuthorNotDeleted);
    }
    jobs.create(tx, user, now).await?;
    Ok(())
}

/// Maximum batches per pass.
const DELETION_BATCHES: usize = 50;
/// Retry interval while jobs remain or a pass fails.
const DELETION_BUSY_INTERVAL: Duration = Duration::from_secs(60);
/// Interval when no jobs remain.
const DELETION_IDLE_INTERVAL: Duration = Duration::from_secs(3600);

/// Aggregate deletion metrics, without identifying labels.
pub trait DeletionMetrics: Send + Sync {
    /// Updates the number and age of open jobs.
    fn set_open(&self, count: u64, oldest_seconds: u64);
    /// Records a failed batch.
    fn batch_failed(&self);
}

trait DeletionPass: Send + Sync {
    fn pass(&self) -> impl Future<Output = Result<(usize, u64), CleanupError>> + Send;
}

async fn run_loop(job: &impl DeletionPass, cancel: CancellationToken, wake: &tokio::sync::Notify) {
    loop {
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => return,
            result = job.pass() => result,
        };
        let delay = match result {
            Ok((DELETION_BATCHES, _)) => continue,
            Ok((_, 0)) => DELETION_IDLE_INTERVAL,
            Ok(_) => DELETION_BUSY_INTERVAL,
            Err(error) => {
                tracing::warn!(target: "relay::deletion", kind = %error, "deletion pass failed");
                DELETION_BUSY_INTERVAL
            }
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep(delay) => {},
            _ = wake.notified() => {}
        }
    }
}

/// A lease covers one batch. Every batch locks its rows and is repeatable, so a stale batch
/// is harmless; only the holder of the current unexpired token may release, fail or finish.
///
/// | Transaction | Locks in order |
/// | --- | --- |
/// | create | user, job insert |
/// | claim, release, failure | job only |
/// | chat | barrier, pair, users, chat, members, event counters |
/// | matching | shared eligibility barrier, user, matching rows |
/// | remaining | reads only |
/// | access | user, devices, sessions, push attempts |
/// | events | user, event counter, outbox, events |
/// | close | shared eligibility barrier, user, reads, job |
pub struct DeletionWorker<U: UnitOfWork, C, M, US, S, O, D, A, E, P, RM, J> {
    pub uow: U,
    pub chats: C,
    pub messages: M,
    pub users: US,
    pub sync: S,
    pub outbox: O,
    pub devices: D,
    pub sessions: A,
    pub credentials: E,
    pub push: P,
    pub matching: RM,
    pub jobs: J,
    pub metrics: Arc<dyn DeletionMetrics>,
}

impl<U, C, M, US, S, O, D, A, E, P, RM, J> DeletionWorker<U, C, M, US, S, O, D, A, E, P, RM, J>
where
    U: UnitOfWork + Clone,
    C: CleanupConversations<U::Tx>
        + ContactStopRepository<U::Tx>
        + EligibilityBarrier<U::Tx>
        + RemainingNotices<U::Tx>
        + Clone,
    M: CleanupMessages<U::Tx> + RemainingMessages<U::Tx> + RemovalMessages<U::Tx> + Clone,
    US: CleanupUsers<U::Tx> + Clone,
    S: CleanupEvents<U::Tx>
        + SyncRepository<U::Tx>
        + RemainingEvents<U::Tx>
        + RemovalEvents<U::Tx>
        + Clone,
    O: OutboxWriter<U::Tx> + RemainingOutbox<U::Tx> + RemovalOutbox<U::Tx> + Clone,
    D: RemovalDevices<U::Tx> + RemainingDevices<U::Tx>,
    A: RemovalSessions<U::Tx>,
    E: RemainingCredentials<U::Tx>,
    P: RemovalPushAttempts<U::Tx> + RemainingPushAttempts<U::Tx>,
    RM: RemovalMatching<U::Tx>,
    J: DeletionJobs<U::Tx>,
{
    /// Runs immediately and repeats until cancelled. Cancelling during a batch rolls back its
    /// uncommitted transaction; its lease expires before another worker can claim it.
    pub async fn run(self, cancel: CancellationToken) {
        run_loop(&self, cancel, &tokio::sync::Notify::new()).await;
    }

    /// Runs with a shared notification for newly committed jobs.
    pub async fn run_with_wake(self, cancel: CancellationToken, wake: Arc<tokio::sync::Notify>) {
        run_loop(&self, cancel, &wake).await;
    }

    pub async fn run_once(&self, limit: usize) -> Result<usize, CleanupError> {
        let mut done = 0;
        while done < limit {
            let Some((user, token, failures)) = self.jobs.claim().await? else {
                break;
            };
            done += 1;
            match self.batch(user, token).await {
                Ok(Batch::Finished) => {}
                Ok(Batch::More(wait)) => {
                    if !self.jobs.release(user, token, wait).await? {
                        break;
                    }
                }
                Err(error) => {
                    tracing::warn!(target: "relay::deletion", kind = %error, "deletion batch failed");
                    self.metrics.batch_failed();
                    if !self
                        .jobs
                        .fail(
                            user,
                            token,
                            1_i32
                                .checked_shl(failures.clamp(0, 6) as u32)
                                .unwrap_or(60)
                                .min(60),
                        )
                        .await?
                    {
                        break;
                    }
                }
            }
        }
        Ok(done)
    }

    async fn batch(&self, user: UserId, token: i64) -> Result<Batch, CleanupError> {
        let cleanup = ChatCleanupService::new(
            self.uow.clone(),
            self.chats.clone(),
            self.messages.clone(),
            self.users.clone(),
            self.sync.clone(),
            self.outbox.clone(),
        );
        let chats = cleanup.next_chats(user, None, 1).await?;
        if let Some(chat) = chats.first().copied() {
            cleanup.clean_chat(user, chat, 100).await?;
            return Ok(Batch::More(false));
        }
        let mut tx = self.uow.begin().await?;
        self.chats.lock_shared(&mut tx).await?;
        if !self
            .users
            .lock_deleted(&mut tx, user)
            .await?
            .ok_or(StorageError)?
        {
            return Err(CleanupError::AuthorNotDeleted);
        }
        if self.matching.left(&mut tx, user).await? {
            self.matching.remove_all(&mut tx, user).await?;
            self.uow.commit(tx).await?;
            return Ok(Batch::More(false));
        }
        self.uow.commit(tx).await?;
        let mut tx = self.uow.begin().await?;
        let remaining = nothing_left(
            &mut tx,
            user,
            &self.messages,
            &self.chats,
            &self.credentials,
            &self.devices,
            &self.push,
            &self.sync,
            &self.outbox,
        )
        .await?;
        self.uow.commit(tx).await?;
        if remaining.sessions || remaining.devices || remaining.push_attempts {
            let mut tx = self.uow.begin().await?;
            let now = self.jobs.now(&mut tx).await?;
            match remove_access_in(
                &mut tx,
                user,
                now,
                &self.users,
                &self.devices,
                &self.sessions,
                &self.messages,
                &self.push,
            )
            .await
            {
                Ok(_) => {
                    self.uow.commit(tx).await?;
                    return Ok(Batch::More(false));
                }
                Err(CleanupError::PushStillRunning) => return Ok(Batch::More(true)),
                Err(error) => return Err(error),
            }
        }
        if remaining.events || remaining.counter || remaining.outbox {
            let mut tx = self.uow.begin().await?;
            remove_events_in(&mut tx, user, 100, &self.users, &self.sync, &self.outbox).await?;
            self.uow.commit(tx).await?;
            return Ok(Batch::More(false));
        }
        let mut tx = self.uow.begin().await?;
        self.chats.lock_shared(&mut tx).await?;
        if !self
            .users
            .lock_deleted(&mut tx, user)
            .await?
            .ok_or(StorageError)?
        {
            return Err(CleanupError::AuthorNotDeleted);
        }
        let remaining = nothing_left(
            &mut tx,
            user,
            &self.messages,
            &self.chats,
            &self.credentials,
            &self.devices,
            &self.push,
            &self.sync,
            &self.outbox,
        )
        .await?;
        if remaining != Remaining::default() || self.matching.left(&mut tx, user).await? {
            return Ok(Batch::More(true));
        }
        if !self.jobs.finish(&mut tx, user, token).await? {
            return Ok(Batch::More(false));
        }
        self.uow.commit(tx).await?;
        Ok(Batch::Finished)
    }
}

enum Batch {
    More(bool),
    Finished,
}

impl<U, C, M, US, S, O, D, A, E, P, RM, J> DeletionPass
    for DeletionWorker<U, C, M, US, S, O, D, A, E, P, RM, J>
where
    U: UnitOfWork + Clone,
    C: CleanupConversations<U::Tx>
        + ContactStopRepository<U::Tx>
        + EligibilityBarrier<U::Tx>
        + RemainingNotices<U::Tx>
        + Clone,
    M: CleanupMessages<U::Tx> + RemainingMessages<U::Tx> + RemovalMessages<U::Tx> + Clone,
    US: CleanupUsers<U::Tx> + Clone,
    S: CleanupEvents<U::Tx>
        + SyncRepository<U::Tx>
        + RemainingEvents<U::Tx>
        + RemovalEvents<U::Tx>
        + Clone,
    O: OutboxWriter<U::Tx> + RemainingOutbox<U::Tx> + RemovalOutbox<U::Tx> + Clone,
    D: RemovalDevices<U::Tx> + RemainingDevices<U::Tx>,
    A: RemovalSessions<U::Tx>,
    E: RemainingCredentials<U::Tx>,
    P: RemovalPushAttempts<U::Tx> + RemainingPushAttempts<U::Tx>,
    RM: RemovalMatching<U::Tx>,
    J: DeletionJobs<U::Tx>,
{
    async fn pass(&self) -> Result<(usize, u64), CleanupError> {
        let ran = self.run_once(DELETION_BATCHES).await;
        // The alerts need both, also when no job could be claimed.
        let counted = self.jobs.counts().await;
        if let Ok((open, age)) = counted {
            self.metrics.set_open(open, age);
        }
        if ran.is_err() || counted.is_err() {
            self.metrics.batch_failed();
        }
        Ok((ran?, counted?.0))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, sync::Mutex};

    struct Fake {
        responses: Mutex<VecDeque<Result<(usize, u64), CleanupError>>>,
        calls: Mutex<usize>,
        cancel_after_pass: Option<CancellationToken>,
    }

    impl DeletionPass for Fake {
        async fn pass(&self) -> Result<(usize, u64), CleanupError> {
            *self.calls.lock().unwrap() += 1;
            if let Some(cancel) = &self.cancel_after_pass {
                cancel.cancel();
            }
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok((0, 0)))
        }
    }

    fn fake(responses: impl IntoIterator<Item = Result<(usize, u64), CleanupError>>) -> Arc<Fake> {
        Arc::new(Fake {
            responses: Mutex::new(responses.into_iter().collect()),
            calls: Mutex::new(0),
            cancel_after_pass: None,
        })
    }

    #[tokio::test(start_paused = true)]
    async fn schedules_passes_and_cancels_while_waiting() {
        let job = fake([
            Ok((DELETION_BATCHES, 1)),
            Ok((1, 1)),
            Ok((0, 0)),
            Err(CleanupError::Storage(StorageError)),
            Ok((0, 0)),
        ]);
        let cancel = CancellationToken::new();
        let task = {
            let job = job.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move {
                run_loop(job.as_ref(), cancel, &tokio::sync::Notify::new()).await
            })
        };
        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 2);
        tokio::time::advance(Duration::from_secs(59)).await;
        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 2);
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 3);
        tokio::time::advance(Duration::from_secs(3599)).await;
        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 3);
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 4);
        tokio::time::advance(Duration::from_secs(59)).await;
        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 4);
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 5);
        cancel.cancel();
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn notification_wakes_idle_worker() {
        let job = fake([Ok((0, 0)), Ok((0, 0))]);
        let cancel = CancellationToken::new();
        let wake = Arc::new(tokio::sync::Notify::new());
        let task = {
            let job = job.clone();
            let cancel = cancel.clone();
            let wake = wake.clone();
            tokio::spawn(async move { run_loop(job.as_ref(), cancel, &wake).await })
        };
        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 1);
        wake.notify_one();
        tokio::task::yield_now().await;
        assert_eq!(*job.calls.lock().unwrap(), 2);
        cancel.cancel();
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_between_full_passes_stops_worker() {
        let cancel = CancellationToken::new();
        let job = Fake {
            responses: Mutex::new([Ok((DELETION_BATCHES, 1))].into()),
            calls: Mutex::new(0),
            cancel_after_pass: Some(cancel.clone()),
        };
        run_loop(&job, cancel, &tokio::sync::Notify::new()).await;
        assert_eq!(*job.calls.lock().unwrap(), 1);
    }
}

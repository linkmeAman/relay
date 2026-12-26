//! Bounded account cleanup. No worker is started by this module.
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
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use time::OffsetDateTime;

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

#[derive(Default)]
pub struct DeletionMetrics {
    open: AtomicU64,
    oldest_seconds: AtomicU64,
    failed: AtomicU64,
}
impl DeletionMetrics {
    pub fn snapshot(&self) -> (u64, u64, u64) {
        (
            self.open.load(Ordering::Relaxed),
            self.oldest_seconds.load(Ordering::Relaxed),
            self.failed.load(Ordering::Relaxed),
        )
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
    pub metrics: Arc<DeletionMetrics>,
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
    pub async fn run_once(&self, limit: usize) -> Result<usize, CleanupError> {
        let (open, age) = self.jobs.counts().await?;
        self.metrics.open.store(open, Ordering::Relaxed);
        self.metrics.oldest_seconds.store(age, Ordering::Relaxed);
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
                    self.metrics.failed.fetch_add(1, Ordering::Relaxed);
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

use relay_domain::{ConversationId, UserId};

use super::{CleanupError, Remaining, RemainingPushAttempts, RemovalPushAttempts};
use crate::{
    infrastructure::outbox::{
        OutboxRow, OutboxWriter, RemainingOutbox, RemovalOutbox, Topic, WakePayload,
    },
    modules::{
        auth::ports::{RemainingCredentials, RemovalSessions},
        conversations::{CleanupConversations, ContactStopRepository, RemainingNotices},
        devices::{RemainingDevices, RemovalDevices},
        messaging::{CleanupMessages, RemainingMessages, RemovalMessages},
        sync::{
            CleanupEvents, EventType, NewUserEvent, RemainingEvents, RemovalEvents, SyncRepository,
            SyncService,
        },
        uow::{EligibilityBarrier, StorageError, UnitOfWork},
        users::CleanupUsers,
    },
};

/// Coordinates owner ports in the lock order documented by `ReceiptsService`.
pub struct ChatCleanupService<U: UnitOfWork, C, M, US, S, O> {
    uow: U,
    conversations: C,
    messages: M,
    users: US,
    sync: S,
    outbox: O,
}

impl<U, C, M, US, S, O> ChatCleanupService<U, C, M, US, S, O>
where
    U: UnitOfWork + Clone,
    C: CleanupConversations<U::Tx> + ContactStopRepository<U::Tx> + EligibilityBarrier<U::Tx>,
    M: CleanupMessages<U::Tx>,
    US: CleanupUsers<U::Tx>,
    S: CleanupEvents<U::Tx> + SyncRepository<U::Tx> + Clone,
    O: OutboxWriter<U::Tx>,
{
    pub fn new(uow: U, conversations: C, messages: M, users: US, sync: S, outbox: O) -> Self {
        Self {
            uow,
            conversations,
            messages,
            users,
            sync,
            outbox,
        }
    }

    /// Returns true when more messages still need parking. Locks the shared eligibility
    /// barrier, pair, users by ID, chat counter, members, and event counters by ID.
    pub async fn clean_chat(
        &self,
        author: UserId,
        chat: ConversationId,
        batch: usize,
    ) -> Result<bool, CleanupError> {
        if batch == 0 || i64::try_from(batch).is_err() {
            return Err(CleanupError::InvalidBatch);
        }
        let mut tx = self.uow.begin().await?;
        self.conversations.lock_shared(&mut tx).await?;
        let mut members = self.conversations.cleanup_members(&mut tx, chat).await?;
        if members.len() != 2 || !members.contains(&author) {
            return Err(CleanupError::NotMember);
        }
        members.sort_unstable_by_key(|user| user.0);
        self.conversations
            .lock_pair(&mut tx, members[0], members[1])
            .await?;
        let mut live_peer = None;
        for user in members {
            let deleted = self
                .users
                .lock_deleted(&mut tx, user)
                .await?
                .ok_or(StorageError)?;
            if user == author && !deleted {
                return Err(CleanupError::AuthorNotDeleted);
            }
            if user != author && !deleted {
                live_peer = Some(user);
            }
        }
        let head = self.conversations.lock_cleanup_chat(&mut tx, chat).await?;
        let more = self
            .messages
            .park_batch(&mut tx, author, chat, batch)
            .await?;
        if !more
            && let Some(peer) = live_peer
            && !self.sync.parked_exists(&mut tx, peer, chat, author).await?
        {
            let event = NewUserEvent {
                event_type: EventType::MessageParked,
                conversation_id: Some(chat),
                message_id: None,
                sequence_number: head,
                actor_id: Some(author),
            };
            let seq = SyncService::new(self.uow.clone(), self.sync.clone())
                .append(&mut tx, peer, event)
                .await
                .map_err(|_| StorageError)?;
            self.outbox
                .insert_rows(
                    &mut tx,
                    &[OutboxRow {
                        topic: Topic::Wake,
                        user_id: peer,
                        payload: WakePayload { event_head: seq },
                    }],
                )
                .await
                .map_err(|_| StorageError)?;
        }
        self.uow.commit(tx).await?;
        Ok(more)
    }

    /// Returns at most `limit` unfinished conversations, strictly after `after`.
    pub async fn next_chats(
        &self,
        author: UserId,
        after: Option<ConversationId>,
        limit: usize,
    ) -> Result<Vec<ConversationId>, CleanupError> {
        if limit == 0 || i64::try_from(limit).is_err() {
            return Err(CleanupError::InvalidBatch);
        }
        let mut tx = self.uow.begin().await?;
        let chats = self
            .conversations
            .next_cleanup_chats(&mut tx, author, after, limit)
            .await?;
        self.uow.commit(tx).await?;
        Ok(chats)
    }
}

/// Remove one bounded batch in a transaction dedicated to event removal. The caller commits
/// or rolls back. `true` means another transaction is needed; a held outbox row only delays the end.
pub async fn remove_events_in<Tx: Send>(
    tx: &mut Tx,
    user: UserId,
    limit: usize,
    users: &impl CleanupUsers<Tx>,
    sync: &impl RemovalEvents<Tx>,
    outbox: &impl RemovalOutbox<Tx>,
) -> Result<bool, CleanupError> {
    let limit = i64::try_from(limit).map_err(|_| CleanupError::InvalidBatch)?;
    if limit == 0 {
        return Err(CleanupError::InvalidBatch);
    }
    if !users.lock_deleted(tx, user).await?.ok_or(StorageError)? {
        return Err(CleanupError::AuthorNotDeleted);
    }
    sync.lock_counter(tx, user).await?;
    let outbox_left = outbox.remove_batch(tx, user, limit).await?;
    let events_left = sync.remove_batch(tx, user, limit).await?;
    if !outbox_left && !events_left {
        sync.remove_counter(tx, user).await?;
    }
    Ok(outbox_left || events_left)
}

/// Remove access in the caller's transaction. On error the caller must roll back.
/// Returns true when another transaction is needed for the bounded session batch.
#[allow(clippy::too_many_arguments)]
pub async fn remove_access_in<Tx: Send>(
    tx: &mut Tx,
    user: UserId,
    now: time::OffsetDateTime,
    users: &impl CleanupUsers<Tx>,
    devices: &impl RemovalDevices<Tx>,
    sessions: &impl RemovalSessions<Tx>,
    messages: &impl RemovalMessages<Tx>,
    push: &impl RemovalPushAttempts<Tx>,
) -> Result<bool, CleanupError> {
    if !users.lock_deleted(tx, user).await?.ok_or(StorageError)? {
        return Err(CleanupError::AuthorNotDeleted);
    }
    devices.lock_all(tx, user).await?;
    sessions.lock_batch(tx, user).await?;
    if messages.devices_referenced(tx, user).await? {
        return Err(CleanupError::MessagesLeft);
    }
    if push.remove_settled(tx, user, now).await? {
        return Err(CleanupError::PushStillRunning);
    }
    if sessions.remove_batch(tx, user).await? {
        return Ok(true);
    }
    devices.remove_all(tx, user).await?;
    Ok(false)
}

/// Verify remaining work in the caller's transaction. Stops and Memes are checked by their owner later.
#[allow(clippy::too_many_arguments)]
pub async fn nothing_left<Tx: Send>(
    tx: &mut Tx,
    user: UserId,
    messages: &impl RemainingMessages<Tx>,
    chats: &impl RemainingNotices<Tx>,
    credentials: &impl RemainingCredentials<Tx>,
    devices: &impl RemainingDevices<Tx>,
    push: &impl RemainingPushAttempts<Tx>,
    events: &impl RemainingEvents<Tx>,
    outbox: &impl RemainingOutbox<Tx>,
) -> Result<Remaining, StorageError> {
    let messages = messages.remaining(tx, user).await?;
    let chats_without_notice = chats.remaining(tx, user).await?;
    let (sessions, email_codes_and_tokens) = credentials.remaining(tx, user).await?;
    let devices = devices.remaining(tx, user).await?;
    let push_attempts = push.remaining(tx, user).await?;
    let (events, counter) = events.remaining(tx, user).await?;
    let outbox = outbox.remaining(tx, user).await?;
    Ok(Remaining {
        messages,
        chats_without_notice,
        sessions,
        devices,
        push_attempts,
        email_codes_and_tokens,
        events,
        counter,
        outbox,
    })
}

use relay_domain::{ConversationId, UserId};

use super::CleanupError;
use crate::{
    infrastructure::outbox::{OutboxRow, OutboxWriter, Topic, WakePayload},
    modules::{
        conversations::{CleanupConversations, ContactStopRepository},
        messaging::CleanupMessages,
        sync::{CleanupEvents, EventType, NewUserEvent, SyncRepository, SyncService},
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

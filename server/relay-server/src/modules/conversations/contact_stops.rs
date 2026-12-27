//! Application service that creates and removes contact stops (ADR-063, ARC-019).
use super::{
    BlockedPeoplePage, BlockedPeopleReader, BlockedPersonCursor, ChatReportsRepository,
    ContactStop, ContactStopReason, ContactStopRemoval, ContactStopRepository, ConversationListing,
    ConversationRepository, ConversationsError, DirectKey, ReceiptPositions,
};
use crate::infrastructure::outbox::{OutboxRow, OutboxWriter, Topic, WakePayload};
use crate::modules::{
    sync::{EventType, NewUserEvent, SyncRepository, SyncService},
    uow::{EligibilityBarrier, StorageError, UnitOfWork},
    users::{UserRepository, UserService},
};
use relay_domain::{ConversationId, UserId};

/// The only writer of contact stops (`ADR-063`). `RELAY_CONTACT_STOPS` keeps new stops off until
/// every server enforces them. The lock order is in the table on `ReceiptsService` (`BE-006`).
pub struct ContactStopsService<U: UnitOfWork, R, US, S, O> {
    uow: U,
    repo: R,
    users: UserService<US, U::Tx>,
    sync: SyncService<U, S>,
    outbox: O,
}

fn contact_changed(owner: UserId, chat: ConversationId) -> (UserId, NewUserEvent) {
    (
        owner,
        NewUserEvent {
            event_type: EventType::ContactChanged,
            conversation_id: Some(chat),
            message_id: None,
            sequence_number: None,
            actor_id: None,
        },
    )
}

/// A transaction that holds every lock a stop change needs.
struct ChatLocked {
    /// The creator's true positions, or `None` without a chat.
    positions: Option<ReceiptPositions>,
    chat: Option<ConversationId>,
}

impl<U: UnitOfWork, R, US, S, O> ContactStopsService<U, R, US, S, O> {
    pub fn new(
        uow: U,
        repo: R,
        users: UserService<US, U::Tx>,
        sync: SyncService<U, S>,
        outbox: O,
    ) -> Self {
        Self {
            uow,
            repo,
            users,
            sync,
            outbox,
        }
    }
}

impl<U, R, US, S, O> ContactStopsService<U, R, US, S, O>
where
    U: UnitOfWork,
    R: BlockedPeopleReader<U::Tx>,
{
    /// Lists one keyset page of people `caller` has blocked (`ADR-063`), newest first then user ID ascending.
    pub async fn blocked_people(
        &self,
        caller: UserId,
        limit: usize,
        cursor: Option<BlockedPersonCursor>,
    ) -> Result<BlockedPeoplePage, ConversationsError> {
        if !(1..=(relay_protocol::http::BLOCKED_CONTACTS_MAX_LIMIT as usize)).contains(&limit) {
            return Err(ConversationsError::InvalidRequest);
        }
        let mut tx = self.uow.begin().await?;
        let mut rows = self
            .repo
            .blocked_people_page(&mut tx, caller, limit + 1, cursor)
            .await?;
        let next_cursor = rows.get(limit).map(|row| BlockedPersonCursor {
            created_at: row.created_at,
            user_id: row.user_id,
        });
        rows.truncate(limit);
        self.uow.commit(tx).await?;
        Ok(BlockedPeoplePage {
            people: rows,
            next_cursor,
        })
    }
}

impl<U, R, US, S, O> ContactStopsService<U, R, US, S, O>
where
    U: UnitOfWork,
    R: ConversationRepository<U::Tx> + ContactStopRepository<U::Tx> + EligibilityBarrier<U::Tx>,
    US: UserRepository<U::Tx>,
    S: SyncRepository<U::Tx>,
    O: OutboxWriter<U::Tx>,
{
    /// Stops contact between both people. Returns false when `creator` already had this stop;
    /// nothing changes then. An unknown, deleted or unverified person is `NotFound`.
    pub async fn create(
        &self,
        creator: UserId,
        other: UserId,
        reason: ContactStopReason,
    ) -> Result<bool, ConversationsError> {
        let _ = DirectKey::new(creator, other)?;
        let mut tx = self.uow.begin().await?;
        self.repo.lock_shared(&mut tx).await?;
        let other_reachable = self.lock_pair_and_users(&mut tx, creator, other).await?;
        if !other_reachable {
            return Err(ConversationsError::NotFound);
        }
        let changed = self
            .create_after_users_locked(&mut tx, creator, other, reason)
            .await?;
        self.uow.commit(tx).await?;
        Ok(changed)
    }

    /// Reports a direct chat and creates the caller's block in the same transaction (ADR-072).
    pub async fn report_chat(
        &self,
        caller: UserId,
        chat: ConversationId,
        reason: relay_protocol::taste::ReportReason,
    ) -> Result<bool, ConversationsError>
    where
        R: ChatReportsRepository<U::Tx> + ConversationListing<U::Tx>,
    {
        if reason == relay_protocol::taste::ReportReason::Unknown {
            return Err(ConversationsError::InvalidRequest);
        }
        let mut tx = self.uow.begin().await?;
        self.repo.lock_shared(&mut tx).await?;
        let members = self.repo.members(&mut tx, chat).await?;
        if members.len() != 2 || !members.contains(&caller) {
            return Err(ConversationsError::NotFound);
        }
        let other = *members
            .iter()
            .find(|&&user| user != caller)
            .ok_or(ConversationsError::NotFound)?;
        let reachable = self.lock_pair_and_users(&mut tx, caller, other).await?;
        let key = DirectKey::new(caller, other)?;
        if self
            .repo
            .find_direct(&mut tx, &key)
            .await?
            .is_none_or(|row| row.id != chat)
            || self.repo.members(&mut tx, chat).await? != members
        {
            return Err(ConversationsError::NotFound);
        }
        let blocked = if reachable {
            self.create_after_users_locked(&mut tx, caller, other, ContactStopReason::Block)
                .await?;
            true
        } else {
            self.repo
                .summary(&mut tx, chat, caller)
                .await?
                .is_some_and(|summary| summary.blocked_by_me)
        };
        self.repo
            .insert_report(&mut tx, caller, other, chat, reason)
            .await?;
        self.uow.commit(tx).await?;
        Ok(blocked)
    }

    /// Takes the pair lock and both user rows in UUID order (`FOR NO KEY UPDATE`), inside a
    /// transaction that already holds the shared eligibility barrier (`ADR-063`, `BE-006`).
    /// Returns whether `other` is active and email-verified; a deleted `creator` is `NotFound`.
    pub async fn lock_pair_and_users(
        &self,
        tx: &mut U::Tx,
        creator: UserId,
        other: UserId,
    ) -> Result<bool, ConversationsError> {
        let _ = DirectKey::new(creator, other)?;
        self.repo.lock_pair(tx, creator, other).await?;

        let mut other_reachable = false;
        let mut people = [creator, other];
        people.sort_unstable_by_key(|user| user.0);
        for person in people {
            let row = self
                .users
                .lock_active(tx, person)
                .await
                .map_err(|_| StorageError)?;
            if person == other {
                other_reachable = row.is_some_and(|user| user.email_verified);
            } else if row.is_none() {
                return Err(ConversationsError::NotFound);
            }
        }
        Ok(other_reachable)
    }

    /// Locks the direct chat counter and `creator`'s member row (if a chat exists), writes
    /// `stop`, and appends `contact.changed` plus an outbox wake on change, inside a caller's
    /// transaction that already holds the barrier, pair lock and both user rows (`ADR-063`).
    pub async fn create_after_users_locked(
        &self,
        tx: &mut U::Tx,
        creator: UserId,
        other: UserId,
        reason: ContactStopReason,
    ) -> Result<bool, ConversationsError> {
        let key = DirectKey::new(creator, other)?;
        let locked = self.lock_chat_positions(tx, creator, &key).await?;
        let stop = ContactStop {
            from_user: creator,
            to_user: other,
            reason,
            frozen_delivered_sequence: locked.positions.map(|p| p.delivered),
            frozen_read_sequence: locked.positions.map(|p| p.read),
        };
        let changed = self.repo.insert_stop(tx, stop).await?;
        if changed {
            self.notify(tx, creator, locked.chat).await?;
        }
        Ok(changed)
    }

    /// Removes only this stop of `creator`, whether or not the other account still exists.
    /// Returns false when there was none.
    pub async fn remove(
        &self,
        creator: UserId,
        other: UserId,
        reason: ContactStopReason,
    ) -> Result<bool, ConversationsError> {
        let key = DirectKey::new(creator, other)?;
        let mut tx = self.uow.begin().await?;
        self.repo.lock_shared(&mut tx).await?;
        let _other_reachable = self.lock_pair_and_users(&mut tx, creator, other).await?;
        let locked = self.lock_chat_positions(&mut tx, creator, &key).await?;
        let changed = self
            .repo
            .remove_stop(&mut tx, creator, other, reason)
            .await?;
        if changed {
            self.notify(&mut tx, creator, locked.chat).await?;
        }
        self.uow.commit(tx).await?;
        Ok(changed)
    }

    async fn lock_chat_positions(
        &self,
        tx: &mut U::Tx,
        creator: UserId,
        key: &DirectKey,
    ) -> Result<ChatLocked, ConversationsError> {
        let chat = self.repo.find_direct(tx, key).await?;
        let positions = match &chat {
            Some(chat) => {
                self.repo.lock_chat_counter(tx, chat.id).await?;
                Some(
                    self.repo
                        .lock_receipt_positions(tx, chat.id, creator)
                        .await?,
                )
            }
            None => None,
        };
        Ok(ChatLocked {
            positions,
            chat: chat.map(|chat| chat.id),
        })
    }

    async fn notify(
        &self,
        tx: &mut U::Tx,
        owner: UserId,
        chat: Option<ConversationId>,
    ) -> Result<(), ConversationsError> {
        if let Some(chat) = chat {
            let (owner, event) = contact_changed(owner, chat);
            let event_head = self
                .sync
                .append(tx, owner, event)
                .await
                .map_err(|_| StorageError)?;
            self.outbox
                .insert_rows(
                    tx,
                    &[OutboxRow {
                        topic: Topic::Wake,
                        user_id: owner,
                        payload: WakePayload { event_head },
                    }],
                )
                .await
                .map_err(|_| StorageError)?;
        }
        Ok(())
    }
}

impl<U, R, US, S, O> ContactStopsService<U, R, US, S, O>
where
    U: UnitOfWork,
    R: ContactStopRemoval<U::Tx>,
{
    /// Deletes every stop made by or against `user` inside the caller's open transaction,
    /// returning how many rows were removed (`ADR-062`, `ADR-063`).
    ///
    /// Emits no `contact.changed` events because the account is gone (tombstoned, with
    /// credentials and sessions removed); peers simply stop seeing the deleted user's stops.
    ///
    /// Caller lock contract: the caller MUST already hold inside `tx` the shared eligibility
    /// barrier (`EligibilityBarrier::lock_shared`) and `users(user)` `FOR NO KEY UPDATE` (before
    /// deleting devices). Takes no pair lock, does not lock the other user's row, and deletes
    /// rows in `(from_user, to_user, reason)` primary key order.
    pub async fn remove_stops_of(
        &self,
        tx: &mut U::Tx,
        user: UserId,
    ) -> Result<u64, ConversationsError> {
        Ok(self.repo.remove_stops_of(tx, user).await?)
    }

    /// Counts remaining `contact_stops` rows made by or against `user` inside the closing
    /// deletion verification transaction (`ADR-062`).
    pub async fn stops_left(
        &self,
        tx: &mut U::Tx,
        user: UserId,
    ) -> Result<i64, ConversationsError> {
        Ok(self.repo.stops_left(tx, user).await?)
    }
}

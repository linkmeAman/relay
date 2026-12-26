//! Application service that creates and removes contact stops (ADR-063, ARC-019).
use super::{
    ContactStop, ContactStopReason, ContactStopRepository, ConversationRepository,
    ConversationsError, DirectKey, ReceiptPositions,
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
struct Locked<Tx> {
    tx: Tx,
    /// False when the other person is unknown, deleted or not verified.
    other_reachable: bool,
    /// The creator's true positions, or `None` without a chat.
    positions: Option<ReceiptPositions>,
    chat: Option<ConversationId>,
}

impl<U, R, US, S, O> ContactStopsService<U, R, US, S, O>
where
    U: UnitOfWork,
    R: ConversationRepository<U::Tx> + ContactStopRepository<U::Tx> + EligibilityBarrier<U::Tx>,
    US: UserRepository<U::Tx>,
    S: SyncRepository<U::Tx>,
    O: OutboxWriter<U::Tx>,
{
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

    /// Stops contact between both people. Returns false when `creator` already had this stop;
    /// nothing changes then. An unknown, deleted or unverified person is `NotFound`.
    pub async fn create(
        &self,
        creator: UserId,
        other: UserId,
        reason: ContactStopReason,
    ) -> Result<bool, ConversationsError> {
        let mut locked = self.begin_locked(creator, other).await?;
        if !locked.other_reachable {
            return Err(ConversationsError::NotFound);
        }
        let stop = ContactStop {
            from_user: creator,
            to_user: other,
            reason,
            frozen_delivered_sequence: locked.positions.map(|p| p.delivered),
            frozen_read_sequence: locked.positions.map(|p| p.read),
        };
        let changed = self.repo.insert_stop(&mut locked.tx, stop).await?;
        if changed {
            self.notify(&mut locked.tx, creator, locked.chat).await?;
        }
        self.uow.commit(locked.tx).await?;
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
        let mut locked = self.begin_locked(creator, other).await?;
        let changed = self
            .repo
            .remove_stop(&mut locked.tx, creator, other, reason)
            .await?;
        if changed {
            self.notify(&mut locked.tx, creator, locked.chat).await?;
        }
        self.uow.commit(locked.tx).await?;
        Ok(changed)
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

    /// Takes the eligibility barrier, pair, both user rows by UUID, chat counter,
    /// `creator`'s member row. A deleted creator is `NotFound`.
    async fn begin_locked(
        &self,
        creator: UserId,
        other: UserId,
    ) -> Result<Locked<U::Tx>, ConversationsError> {
        let key = DirectKey::new(creator, other)?;
        let mut tx = self.uow.begin().await?;
        self.repo.lock_shared(&mut tx).await?;
        self.repo.lock_pair(&mut tx, creator, other).await?;

        let mut other_reachable = false;
        let mut people = [creator, other];
        people.sort_unstable_by_key(|user| user.0);
        for person in people {
            let row = self
                .users
                .lock_active(&mut tx, person)
                .await
                .map_err(|_| StorageError)?;
            if person == other {
                other_reachable = row.is_some_and(|user| user.email_verified);
            } else if row.is_none() {
                return Err(ConversationsError::NotFound);
            }
        }

        let chat = self.repo.find_direct(&mut tx, &key).await?;
        let positions = match &chat {
            Some(chat) => {
                self.repo.lock_chat_counter(&mut tx, chat.id).await?;
                Some(
                    self.repo
                        .lock_receipt_positions(&mut tx, chat.id, creator)
                        .await?,
                )
            }
            None => None,
        };
        Ok(Locked {
            tx,
            other_reachable,
            positions,
            chat: chat.map(|chat| chat.id),
        })
    }
}

//! Application service that creates and removes contact stops (ADR-063, ARC-019).
use super::{
    ContactStop, ContactStopReason, ContactStopRepository, ConversationRepository,
    ConversationsError, DirectKey, ReceiptPositions,
};
use crate::modules::{
    uow::{StorageError, UnitOfWork},
    users::{UserRepository, UserService},
};
use relay_domain::UserId;

/// The only writer of contact stops (`ADR-063`). No route calls it before every server enforces
/// stops. The lock order is in the table on `ReceiptsService` (`BE-006`).
pub struct ContactStopsService<U: UnitOfWork, R, US> {
    uow: U,
    repo: R,
    users: UserService<US, U::Tx>,
}

/// A transaction that holds every lock a stop change needs.
struct Locked<Tx> {
    tx: Tx,
    /// False when the other person is unknown, deleted or not verified.
    other_reachable: bool,
    /// The creator's true positions, or `None` without a chat.
    positions: Option<ReceiptPositions>,
}

impl<U, R, US> ContactStopsService<U, R, US>
where
    U: UnitOfWork,
    R: ConversationRepository<U::Tx> + ContactStopRepository<U::Tx>,
    US: UserRepository<U::Tx>,
{
    pub fn new(uow: U, repo: R, users: UserService<US, U::Tx>) -> Self {
        Self { uow, repo, users }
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
        self.uow.commit(locked.tx).await?;
        Ok(changed)
    }

    /// Takes the locks in the order of `ADR-063`: pair, both user rows by UUID, chat counter,
    /// `creator`'s member row. A deleted creator is `NotFound`.
    async fn begin_locked(
        &self,
        creator: UserId,
        other: UserId,
    ) -> Result<Locked<U::Tx>, ConversationsError> {
        let key = DirectKey::new(creator, other)?;
        let mut tx = self.uow.begin().await?;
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

        let positions = match self.repo.find_direct(&mut tx, &key).await? {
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
        })
    }
}

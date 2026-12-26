//! Introduction presentation and atomic matching (ADR-065, ADR-069).
use std::future::Future;

use relay_domain::{ConversationId, IdGenerator, UserId};
use relay_protocol::taste::{NoIntroduction, Reply};
use sqlx::types::Uuid;
use time::OffsetDateTime;

use super::{Card, TasteError};
use crate::{
    config::MatchingAccess,
    infrastructure::outbox::{OutboxRow, OutboxWriter, Topic, WakePayload},
    modules::{
        conversations::{ContactStopRepository, ConversationRepository, ConversationsService},
        sync::{EventType, NewUserEvent, SyncRepository, SyncService},
        uow::{EligibilityBarrier, StorageError, UnitOfWork},
        users::{UserRepository, UserService},
    },
};

#[derive(Clone, PartialEq, Eq)]
pub struct Introduction {
    pub id: Uuid,
    pub nickname: String,
    pub shared: Vec<Card>,
    pub closes_at: OffsetDateTime,
    pub reply: Option<Reply>,
    /// The ordinary chat, once both were interested. Both people may know it then.
    pub conversation: Option<ConversationId>,
}
#[derive(Clone, PartialEq, Eq)]
pub enum Current {
    Introduction(Introduction),
    Reason(NoIntroduction),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ReplyOutcome {
    pub matched: bool,
    pub conversation: Option<ConversationId>,
}
macro_rules! redacted {
    ($($ty:ty),+) => { $(impl std::fmt::Debug for $ty {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(concat!(stringify!($ty), "([redacted])"))
        }
    })+ };
}
redacted!(Introduction, Current, ReplyOutcome);

/// Data read again after taking the pair and user locks.
pub struct IntroductionState {
    pub peer: UserId,
    pub eligible: bool,
    pub peer_interested: bool,
    pub matched: Option<ConversationId>,
}

pub trait IntroductionRepository<Tx: Send>: Send + Sync {
    fn current(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<Option<Introduction>, StorageError>> + Send;
    fn reason(
        &self,
        tx: &mut Tx,
        user: UserId,
    ) -> impl Future<Output = Result<Option<NoIntroduction>, StorageError>> + Send;
    fn peer(
        &self,
        tx: &mut Tx,
        user: UserId,
        id: Uuid,
    ) -> impl Future<Output = Result<Option<UserId>, StorageError>> + Send;
    fn state(
        &self,
        tx: &mut Tx,
        user: UserId,
        id: Uuid,
    ) -> impl Future<Output = Result<Option<IntroductionState>, StorageError>> + Send;
    fn save_reply(
        &self,
        tx: &mut Tx,
        user: UserId,
        id: Uuid,
        reply: Reply,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
    fn insert_match(
        &self,
        tx: &mut Tx,
        id: Uuid,
        a: UserId,
        b: UserId,
        conversation: ConversationId,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
}

pub struct IntroductionService<U: UnitOfWork, R, C, US, I, S, O> {
    uow: U,
    repo: R,
    locks: C,
    users: UserService<US, U::Tx>,
    conversations: ConversationsService<U, C, I>,
    sync: SyncService<U, S>,
    outbox: O,
    access: MatchingAccess,
}
impl<U, R, C, US, I, S, O> IntroductionService<U, R, C, US, I, S, O>
where
    U: UnitOfWork,
    R: IntroductionRepository<U::Tx>,
    C: ConversationRepository<U::Tx> + ContactStopRepository<U::Tx> + EligibilityBarrier<U::Tx>,
    US: UserRepository<U::Tx>,
    I: IdGenerator + Send + Sync,
    S: SyncRepository<U::Tx>,
    O: OutboxWriter<U::Tx>,
{
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        uow: U,
        repo: R,
        locks: C,
        users: UserService<US, U::Tx>,
        conversations: ConversationsService<U, C, I>,
        sync: SyncService<U, S>,
        outbox: O,
        access: MatchingAccess,
    ) -> Self {
        Self {
            uow,
            repo,
            locks,
            users,
            conversations,
            sync,
            outbox,
            access,
        }
    }
    pub async fn current(&self, user: UserId) -> Result<Current, TasteError> {
        let mut tx = self.uow.begin().await?;
        let result = if let Some(introduction) = self.repo.current(&mut tx, user).await? {
            Current::Introduction(introduction)
        } else {
            Current::Reason(
                self.repo
                    .reason(&mut tx, user)
                    .await?
                    .ok_or(TasteError::NotMember)?,
            )
        };
        self.uow.commit(tx).await?;
        Ok(result)
    }
    pub async fn reply(
        &self,
        user: UserId,
        id: Uuid,
        reply: Reply,
    ) -> Result<ReplyOutcome, TasteError> {
        if !matches!(reply, Reply::Interested | Reply::NotNow) {
            return Err(TasteError::InvalidInput);
        }
        let mut tx = self.uow.begin().await?;
        self.locks.lock_shared(&mut tx).await?;
        let peer = self
            .repo
            .peer(&mut tx, user, id)
            .await?
            .ok_or(TasteError::NotFound)?;
        self.locks.lock_pair(&mut tx, user, peer).await?;
        let mut people = [user, peer];
        people.sort_unstable_by_key(|person| person.0);
        let mut active = [false; 2];
        for (index, person) in people.iter().enumerate() {
            active[index] = self
                .users
                .lock_active(&mut tx, *person)
                .await
                .map_err(|_| StorageError)?
                .is_some();
        }
        let state = self
            .repo
            .state(&mut tx, user, id)
            .await?
            .ok_or(TasteError::NotFound)?;
        if state.peer != peer || !active[usize::from(people[1] == user)] {
            return Err(TasteError::NotFound);
        }
        if let Some(conversation) = state.matched {
            let mut members = self.locks.members(&mut tx, conversation).await?;
            members.sort_unstable_by_key(|person| person.0);
            if members != people {
                return Err(StorageError.into());
            }
            self.uow.commit(tx).await?;
            return Ok(ReplyOutcome {
                matched: true,
                conversation: Some(conversation),
            });
        }
        let can_match = reply == Reply::Interested
            && state.peer_interested
            && state.eligible
            && active.into_iter().all(|value| value)
            && self.access.may_use_memes(user)
            && self.access.may_use_memes(peer)
            && self
                .locks
                .stops_between(&mut tx, user, peer)
                .await?
                .is_empty();
        let conversation = if can_match {
            let (chat, created) = self
                .conversations
                .open_locked(&mut tx, user, peer)
                .await
                .map_err(|_| StorageError)?;
            let mut members = self.locks.members(&mut tx, chat.id).await?;
            members.sort_unstable_by_key(|person| person.0);
            if members != people {
                return Err(StorageError.into());
            }
            if created {
                for person in people {
                    let head = self
                        .sync
                        .append(
                            &mut tx,
                            person,
                            NewUserEvent {
                                event_type: EventType::ConversationCreated,
                                conversation_id: Some(chat.id),
                                message_id: None,
                                sequence_number: None,
                                actor_id: None,
                            },
                        )
                        .await
                        .map_err(|_| StorageError)?;
                    self.outbox
                        .insert_rows(
                            &mut tx,
                            &[OutboxRow {
                                topic: Topic::Wake,
                                user_id: person,
                                payload: WakePayload { event_head: head },
                            }],
                        )
                        .await
                        .map_err(|_| StorageError)?;
                }
            }
            if !self
                .repo
                .insert_match(&mut tx, id, people[0], people[1], chat.id)
                .await?
            {
                return Err(TasteError::NotFound);
            }
            Some(chat.id)
        } else {
            None
        };
        if !self.repo.save_reply(&mut tx, user, id, reply).await? {
            return Err(TasteError::NotFound);
        }
        self.uow.commit(tx).await?;
        Ok(ReplyOutcome {
            matched: conversation.is_some(),
            conversation,
        })
    }
}

use super::{
    ContactStopRepository, Conversation, ConversationRepository, ConversationSummary,
    ConversationsError, CreateDirectError, DirectKey,
};
use crate::modules::uow::UnitOfWork;
use relay_domain::{ConversationId, IdGenerator, UserId};

pub struct ConversationsService<U, R, I> {
    uow: U,
    repo: R,
    ids: I,
}
impl<U: UnitOfWork, R: ConversationRepository<U::Tx>, I: IdGenerator + Send + Sync>
    ConversationsService<U, R, I>
{
    pub fn new(uow: U, repo: R, ids: I) -> Self {
        Self { uow, repo, ids }
    }
    pub async fn open_direct<US: UserRepository<U::Tx>>(
        &self,
        caller: UserId,
        peer: UserId,
        users: &UserService<US, U::Tx>,
    ) -> Result<(Conversation, bool), ConversationsError>
    where
        R: ContactStopRepository<U::Tx>,
    {
        let (tx, row, created) = self.open_pending(caller, peer, users).await?;
        self.uow.commit(tx).await?;
        Ok((row, created))
    }
    async fn open_pending<US: UserRepository<U::Tx>>(
        &self,
        caller: UserId,
        peer: UserId,
        users: &UserService<US, U::Tx>,
    ) -> Result<(U::Tx, Conversation, bool), ConversationsError>
    where
        R: ContactStopRepository<U::Tx>,
    {
        let key = DirectKey::new(caller, peer)?;
        let mut tx = self.uow.begin().await?;
        let result = if let Some(found) = self.repo.find_direct(&mut tx, &key).await? {
            (found, false)
        } else {
            self.repo.lock_pair(&mut tx, caller, peer).await?;
            let mut people = [caller, peer];
            people.sort_unstable_by_key(|user| user.0);
            let mut caller_active = false;
            let mut peer_reachable = false;
            for person in people {
                let row = users
                    .lock_active(&mut tx, person)
                    .await
                    .map_err(|_| StorageError)?;
                if person == caller {
                    caller_active = row.is_some();
                } else {
                    peer_reachable = row.is_some_and(|user| user.email_verified);
                }
            }
            if let Some(found) = self.repo.find_direct(&mut tx, &key).await? {
                return Ok((tx, found, false));
            }
            if !caller_active
                || !peer_reachable
                || !self
                    .repo
                    .stops_between(&mut tx, caller, peer)
                    .await?
                    .is_empty()
            {
                return Err(ConversationsError::NotFound);
            }
            match self.open_locked(&mut tx, caller, peer).await {
                Ok(result) => result,
                // A writer bypassing the pair lock can still win the unique-key race.
                Err(CreateDirectError::AlreadyExists) => {
                    drop(tx);
                    tx = self.uow.begin().await?;
                    (
                        self.repo
                            .find_direct(&mut tx, &key)
                            .await?
                            .ok_or(crate::modules::uow::StorageError)?,
                        false,
                    )
                }
                Err(CreateDirectError::Storage(error)) => return Err(error.into()),
            }
        };
        Ok((tx, result.0, result.1))
    }
    /// Reuses or creates a direct chat after the caller holds the pair and user locks.
    pub async fn open_locked(
        &self,
        tx: &mut U::Tx,
        caller: UserId,
        peer: UserId,
    ) -> Result<(Conversation, bool), CreateDirectError> {
        let key = DirectKey::new(caller, peer).map_err(|_| StorageError)?;
        if let Some(found) = self.repo.find_direct(tx, &key).await? {
            return Ok((found, false));
        }
        let created = self
            .repo
            .create_direct(tx, ConversationId(self.ids.new_id()), &key, caller, peer)
            .await?;
        Ok((created, true))
    }
    pub async fn list(
        &self,
        caller: UserId,
        limit: i64,
    ) -> Result<Vec<ConversationSummary>, ConversationsError> {
        let mut tx = self.uow.begin().await?;
        let rows = self.repo.list_for_user(&mut tx, caller, limit).await?;
        self.uow.commit(tx).await?;
        Ok(rows)
    }
    pub async fn require_member(
        &self,
        tx: &mut U::Tx,
        id: ConversationId,
        user: UserId,
    ) -> Result<(), ConversationsError> {
        if self.repo.is_member(tx, id, user).await? {
            Ok(())
        } else {
            Err(ConversationsError::NotFound)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::modules::{conversations::ConversationKind, uow::StorageError};
    use relay_domain::UuidV7Generator;
    use std::sync::Mutex;
    use time::OffsetDateTime;
    use uuid::Uuid;

    struct Uow;
    impl UnitOfWork for Uow {
        type Tx = ();
        async fn begin(&self) -> Result<(), StorageError> {
            Ok(())
        }
        async fn commit(&self, _: ()) -> Result<(), StorageError> {
            Ok(())
        }
    }
    #[derive(Default)]
    struct Repo {
        row: Mutex<Option<Conversation>>,
        race: bool,
    }
    impl ConversationRepository<()> for Repo {
        async fn next_sequence(
            &self,
            _: &mut (),
            _: ConversationId,
        ) -> Result<relay_domain::SequenceNumber, StorageError> {
            Err(StorageError)
        }
        async fn find_direct(
            &self,
            _: &mut (),
            _: &DirectKey,
        ) -> Result<Option<Conversation>, StorageError> {
            Ok(self.row.lock().unwrap().clone())
        }
        async fn create_direct(
            &self,
            _: &mut (),
            id: ConversationId,
            key: &DirectKey,
            _: UserId,
            _: UserId,
        ) -> Result<Conversation, CreateDirectError> {
            let row = Conversation {
                id,
                kind: ConversationKind::Direct,
                direct_key: key.clone(),
                created_at: OffsetDateTime::UNIX_EPOCH,
            };
            *self.row.lock().unwrap() = Some(row.clone());
            if self.race {
                Err(CreateDirectError::AlreadyExists)
            } else {
                Ok(row)
            }
        }
        async fn members(
            &self,
            _: &mut (),
            _: ConversationId,
        ) -> Result<Vec<UserId>, StorageError> {
            Ok(vec![])
        }
        async fn is_member(
            &self,
            _: &mut (),
            _: ConversationId,
            _: UserId,
        ) -> Result<bool, StorageError> {
            Ok(false)
        }
        async fn list_for_user(
            &self,
            _: &mut (),
            _: UserId,
            _: i64,
        ) -> Result<Vec<ConversationSummary>, StorageError> {
            Ok(vec![])
        }
    }
    impl ContactStopRepository<()> for Repo {
        async fn lock_pair(&self, _: &mut (), _: UserId, _: UserId) -> Result<(), StorageError> {
            Ok(())
        }
        async fn lock_chat_counter(
            &self,
            _: &mut (),
            _: ConversationId,
        ) -> Result<(), StorageError> {
            unreachable!()
        }
        async fn lock_receipt_positions(
            &self,
            _: &mut (),
            _: ConversationId,
            _: UserId,
        ) -> Result<super::super::ReceiptPositions, StorageError> {
            unreachable!()
        }
        async fn stops_between(
            &self,
            _: &mut (),
            _: UserId,
            _: UserId,
        ) -> Result<Vec<super::super::ContactStop>, StorageError> {
            Ok(vec![])
        }
        async fn insert_stop(
            &self,
            _: &mut (),
            _: super::super::ContactStop,
        ) -> Result<bool, StorageError> {
            unreachable!()
        }
        async fn remove_stop(
            &self,
            _: &mut (),
            _: UserId,
            _: UserId,
            _: super::super::ContactStopReason,
        ) -> Result<bool, StorageError> {
            unreachable!()
        }
    }
    struct Users;
    impl UserRepository<()> for Users {
        async fn create(
            &self,
            _: &mut (),
            _: crate::modules::users::NewUser,
        ) -> Result<crate::modules::users::CreateUserOutcome, crate::modules::users::UsersError>
        {
            unreachable!()
        }
        async fn find(
            &self,
            _: crate::modules::users::UserLookup<'_>,
        ) -> Result<Option<crate::modules::users::UserRecord>, crate::modules::users::UsersError>
        {
            unreachable!()
        }
        async fn find_public_by_handle(
            &self,
            _: &Handle,
        ) -> Result<Option<(UserId, Handle)>, crate::modules::users::UsersError> {
            unreachable!()
        }
        async fn lock_active(
            &self,
            _: &mut (),
            _: UserId,
        ) -> Result<Option<crate::modules::users::LockedUser>, crate::modules::users::UsersError>
        {
            Ok(Some(crate::modules::users::LockedUser {
                handle: Handle::parse("user").unwrap(),
                password_hash: String::new(),
                email_verified: true,
            }))
        }
        async fn lock_active_share(
            &self,
            _: &mut (),
            _: UserId,
        ) -> Result<bool, crate::modules::users::UsersError> {
            Ok(true)
        }
        async fn claim_and_verify(
            &self,
            _: &mut (),
            _: UserId,
            _: &Handle,
            _: String,
            _: OffsetDateTime,
        ) -> Result<crate::modules::users::ClaimHandleOutcome, crate::modules::users::UsersError>
        {
            unreachable!()
        }
        async fn update_password_hash(
            &self,
            _: &mut (),
            _: UserId,
            _: String,
        ) -> Result<bool, crate::modules::users::UsersError> {
            unreachable!()
        }
    }
    fn user(n: u128) -> UserId {
        UserId(Uuid::from_u128(n))
    }
    #[tokio::test]
    async fn create_then_find_and_reject_self_or_nonmember() {
        let svc = ConversationsService::new(Uow, Repo::default(), UuidV7Generator);
        let (first, created) = svc
            .open_direct(user(1), user(2), &UserService::new(Users))
            .await
            .unwrap();
        assert!(created);
        let (second, created) = svc
            .open_direct(user(2), user(1), &UserService::new(Users))
            .await
            .unwrap();
        assert!(!created);
        assert_eq!(first, second);
        assert_eq!(
            svc.open_direct(user(1), user(1), &UserService::new(Users))
                .await,
            Err(ConversationsError::SelfPair)
        );
        assert_eq!(
            svc.require_member(&mut (), first.id, user(3)).await,
            Err(ConversationsError::NotFound)
        );
    }
    #[tokio::test]
    async fn concurrent_insert_returns_winner() {
        let svc = ConversationsService::new(
            Uow,
            Repo {
                race: true,
                ..Repo::default()
            },
            UuidV7Generator,
        );
        let (winner, created) = svc
            .open_direct(user(1), user(2), &UserService::new(Users))
            .await
            .unwrap();
        assert!(!created);
        assert_eq!(svc.repo.row.lock().unwrap().as_ref(), Some(&winner));
    }
}

use super::{ConversationApi, ConversationCursor, ConversationListing, ConversationPage};
use crate::{
    infrastructure::outbox::{OutboxRow, OutboxWriter, Topic, WakePayload},
    modules::{
        messaging::{HistoryPage, MessageRepository},
        sync::{EventType, NewUserEvent, SyncRepository, SyncService},
        uow::StorageError,
        users::{Handle, UserRepository, UserService},
    },
};
use relay_domain::SequenceNumber;

/// ADR-027 use cases; all creation writes share the pending conversation transaction.
pub struct ConversationHttpService<U: UnitOfWork, R, I, US, S, O, M> {
    conversations: ConversationsService<U, R, I>,
    users: UserService<US, U::Tx>,
    sync: SyncService<U, S>,
    outbox: O,
    messages: M,
}
impl<U: UnitOfWork, R, I, US, S, O, M> ConversationHttpService<U, R, I, US, S, O, M> {
    pub fn new(
        conversations: ConversationsService<U, R, I>,
        users: UserService<US, U::Tx>,
        sync: SyncService<U, S>,
        outbox: O,
        messages: M,
    ) -> Self {
        Self {
            conversations,
            users,
            sync,
            outbox,
            messages,
        }
    }
}
impl<U, R, I, US, S, O, M> ConversationApi for ConversationHttpService<U, R, I, US, S, O, M>
where
    U: UnitOfWork + 'static,
    R: ConversationRepository<U::Tx>
        + ContactStopRepository<U::Tx>
        + ConversationListing<U::Tx>
        + 'static,
    I: IdGenerator + Send + Sync + 'static,
    US: UserRepository<U::Tx> + 'static,
    S: SyncRepository<U::Tx> + 'static,
    O: OutboxWriter<U::Tx> + 'static,
    M: MessageRepository<U::Tx> + 'static,
{
    async fn open_direct_by_handle(
        &self,
        caller: UserId,
        handle: Handle,
    ) -> Result<(ConversationSummary, bool), ConversationsError> {
        let (peer, _) = self
            .users
            .find_public_by_handle(&handle)
            .await
            .map_err(|_| StorageError)?
            .ok_or(ConversationsError::NotFound)?;
        let svc = &self.conversations;
        let (mut tx, conversation, created) = svc.open_pending(caller, peer, &self.users).await?;
        if created {
            let mut members = [caller, peer];
            members.sort_by_key(|id| id.0);
            for user_id in members {
                let event_head = self
                    .sync
                    .append(
                        &mut tx,
                        user_id,
                        NewUserEvent {
                            event_type: EventType::ConversationCreated,
                            conversation_id: Some(conversation.id),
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
                            user_id,
                            payload: WakePayload { event_head },
                        }],
                    )
                    .await
                    .map_err(|_| StorageError)?;
                if user_id != caller {
                    self.outbox
                        .insert_rows(
                            &mut tx,
                            &[OutboxRow {
                                topic: Topic::Push,
                                user_id,
                                payload: WakePayload { event_head },
                            }],
                        )
                        .await
                        .map_err(|_| StorageError)?;
                }
            }
        }
        let summary = svc
            .repo
            .summary(&mut tx, conversation.id, caller)
            .await?
            .ok_or(StorageError)?;
        svc.uow.commit(tx).await?;
        Ok((summary, created))
    }
    async fn page(
        &self,
        caller: UserId,
        limit: usize,
        cursor: Option<ConversationCursor>,
    ) -> Result<ConversationPage, ConversationsError> {
        if !(1..=100).contains(&limit) {
            return Err(ConversationsError::InvalidRequest);
        }
        let svc = &self.conversations;
        let mut tx = svc.uow.begin().await?;
        let mut rows = svc
            .repo
            .page_for_user(&mut tx, caller, limit + 1, cursor)
            .await?;
        let next_cursor = rows.get(limit).map(|row| ConversationCursor {
            activity_at: row.activity_at,
            conversation_id: row.id,
        });
        rows.truncate(limit);
        svc.uow.commit(tx).await?;
        Ok(ConversationPage {
            conversations: rows,
            next_cursor,
        })
    }
    async fn summary(
        &self,
        caller: UserId,
        id: ConversationId,
    ) -> Result<ConversationSummary, ConversationsError> {
        let svc = &self.conversations;
        let mut tx = svc.uow.begin().await?;
        let row = svc
            .repo
            .summary(&mut tx, id, caller)
            .await?
            .ok_or(ConversationsError::NotFound)?;
        svc.uow.commit(tx).await?;
        Ok(row)
    }
    async fn history(
        &self,
        caller: UserId,
        id: ConversationId,
        before: Option<SequenceNumber>,
        limit: usize,
    ) -> Result<HistoryPage, ConversationsError> {
        if !(1..=100).contains(&limit) || before.is_some_and(|seq| seq.0 == 0) {
            return Err(ConversationsError::InvalidRequest);
        }
        let svc = &self.conversations;
        let mut tx = svc.uow.begin().await?;
        svc.require_member(&mut tx, id, caller).await?;
        let page = self.messages.history(&mut tx, id, before, limit).await?;
        svc.uow.commit(tx).await?;
        Ok(page)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod http_service_tests {
    use super::*;
    use crate::modules::{
        conversations::ConversationKind,
        messaging::{InsertMessageError, NewMessage, StoredMessage},
        sync::{SyncError, UserEvent},
        users::{CreateUserOutcome, LockedUser, NewUser, UserLookup, UserRecord, UsersError},
    };
    use relay_domain::{ClientMessageId, EventSeq, UuidV7Generator};
    use std::sync::{Arc, Mutex};
    use time::OffsetDateTime;
    use uuid::Uuid;

    #[derive(Clone, Default)]
    struct State {
        row: Option<Conversation>,
        events: Vec<(UserId, NewUserEvent)>,
        order: Vec<UserId>,
        wakes: Vec<OutboxRow>,
        failure: Option<&'static str>,
        commits: usize,
    }
    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<State>>);
    struct Tx(State);
    fn user(n: u128) -> UserId {
        UserId(Uuid::from_u128(n))
    }
    impl UnitOfWork for Fake {
        type Tx = Tx;
        async fn begin(&self) -> Result<Tx, StorageError> {
            Ok(Tx(self.0.lock().unwrap().clone()))
        }
        async fn commit(&self, mut tx: Tx) -> Result<(), StorageError> {
            if tx.0.failure == Some("commit") {
                return Err(StorageError);
            }
            tx.0.commits += 1;
            *self.0.lock().unwrap() = tx.0;
            Ok(())
        }
    }
    impl ConversationRepository<Tx> for Fake {
        async fn next_sequence(
            &self,
            _: &mut Tx,
            _: ConversationId,
        ) -> Result<SequenceNumber, StorageError> {
            Err(StorageError)
        }
        async fn find_direct(
            &self,
            tx: &mut Tx,
            _: &DirectKey,
        ) -> Result<Option<Conversation>, StorageError> {
            Ok(tx.0.row.clone())
        }
        async fn create_direct(
            &self,
            tx: &mut Tx,
            id: ConversationId,
            key: &DirectKey,
            _: UserId,
            _: UserId,
        ) -> Result<Conversation, CreateDirectError> {
            let row = Conversation {
                id,
                kind: ConversationKind::Direct,
                direct_key: key.clone(),
                created_at: OffsetDateTime::UNIX_EPOCH,
            };
            tx.0.row = Some(row.clone());
            Ok(row)
        }
        async fn members(
            &self,
            _: &mut Tx,
            _: ConversationId,
        ) -> Result<Vec<UserId>, StorageError> {
            Ok(vec![user(1), user(2)])
        }
        async fn is_member(
            &self,
            _: &mut Tx,
            _: ConversationId,
            caller: UserId,
        ) -> Result<bool, StorageError> {
            Ok(caller == user(1) || caller == user(2))
        }
        async fn list_for_user(
            &self,
            _: &mut Tx,
            _: UserId,
            _: i64,
        ) -> Result<Vec<ConversationSummary>, StorageError> {
            Ok(vec![])
        }
    }
    impl ContactStopRepository<Tx> for Fake {
        async fn lock_pair(&self, _: &mut Tx, _: UserId, _: UserId) -> Result<(), StorageError> {
            Ok(())
        }
        async fn lock_chat_counter(
            &self,
            _: &mut Tx,
            _: ConversationId,
        ) -> Result<(), StorageError> {
            unreachable!()
        }
        async fn lock_receipt_positions(
            &self,
            _: &mut Tx,
            _: ConversationId,
            _: UserId,
        ) -> Result<super::super::ReceiptPositions, StorageError> {
            unreachable!()
        }
        async fn stops_between(
            &self,
            _: &mut Tx,
            _: UserId,
            _: UserId,
        ) -> Result<Vec<super::super::ContactStop>, StorageError> {
            Ok(vec![])
        }
        async fn insert_stop(
            &self,
            _: &mut Tx,
            _: super::super::ContactStop,
        ) -> Result<bool, StorageError> {
            unreachable!()
        }
        async fn remove_stop(
            &self,
            _: &mut Tx,
            _: UserId,
            _: UserId,
            _: super::super::ContactStopReason,
        ) -> Result<bool, StorageError> {
            unreachable!()
        }
    }
    impl ConversationListing<Tx> for Fake {
        async fn page_for_user(
            &self,
            _: &mut Tx,
            _: UserId,
            _: usize,
            _: Option<ConversationCursor>,
        ) -> Result<Vec<ConversationSummary>, StorageError> {
            Ok(vec![])
        }
        async fn summary(
            &self,
            tx: &mut Tx,
            _: ConversationId,
            caller: UserId,
        ) -> Result<Option<ConversationSummary>, StorageError> {
            Ok(tx.0.row.as_ref().map(|row| ConversationSummary {
                id: row.id,
                peer_user_id: if caller == user(1) { user(2) } else { user(1) },
                peer_handle: if caller == user(1) { "bob" } else { "alice" }.into(),
                peer_deleted: false,
                last_sequence: 0,
                last_read_sequence: Some(0),
                peer_delivered_sequence: Some(0),
                peer_read_sequence: Some(0),
                blocked_by_me: false,
                ended_by_me: false,
                created_at: row.created_at,
                activity_at: row.created_at,
            }))
        }
    }
    impl UserRepository<Tx> for Fake {
        async fn create(&self, _: &mut Tx, _: NewUser) -> Result<CreateUserOutcome, UsersError> {
            Err(StorageError.into())
        }
        async fn find(&self, _: UserLookup<'_>) -> Result<Option<UserRecord>, UsersError> {
            Err(StorageError.into())
        }
        async fn find_public_by_handle(
            &self,
            handle: &Handle,
        ) -> Result<Option<(UserId, Handle)>, UsersError> {
            Ok(match handle.as_str() {
                "alice" => Some((user(1), handle.clone())),
                "bob" => Some((user(2), handle.clone())),
                _ => None,
            })
        }
        async fn lock_active(
            &self,
            _: &mut Tx,
            _: UserId,
        ) -> Result<Option<LockedUser>, UsersError> {
            Ok(Some(LockedUser {
                handle: Handle::parse("user").unwrap(),
                password_hash: String::new(),
                email_verified: true,
            }))
        }
        async fn lock_active_share(&self, _: &mut Tx, _: UserId) -> Result<bool, UsersError> {
            Err(StorageError.into())
        }
        async fn claim_and_verify(
            &self,
            _: &mut Tx,
            _: UserId,
            _: &Handle,
            _: String,
            _: OffsetDateTime,
        ) -> Result<crate::modules::users::ClaimHandleOutcome, UsersError> {
            Err(StorageError.into())
        }
        async fn update_password_hash(
            &self,
            _: &mut Tx,
            _: UserId,
            _: String,
        ) -> Result<bool, UsersError> {
            Err(StorageError.into())
        }
    }
    impl SyncRepository<Tx> for Fake {
        async fn next_event_seq(&self, tx: &mut Tx, user: UserId) -> Result<EventSeq, SyncError> {
            tx.0.order.push(user);
            Ok(EventSeq(1))
        }
        async fn insert_event(
            &self,
            tx: &mut Tx,
            user: UserId,
            _: EventSeq,
            event: &NewUserEvent,
        ) -> Result<(), SyncError> {
            if tx.0.failure == Some("sync") {
                return Err(StorageError.into());
            }
            tx.0.events.push((user, event.clone()));
            Ok(())
        }
        async fn page_events(
            &self,
            _: &mut Tx,
            _: UserId,
            _: EventSeq,
            _: usize,
        ) -> Result<Vec<UserEvent>, SyncError> {
            Ok(vec![])
        }
        async fn head(&self, _: &mut Tx, _: UserId) -> Result<EventSeq, SyncError> {
            Ok(EventSeq(0))
        }
    }
    impl OutboxWriter<Tx> for Fake {
        async fn insert_rows(
            &self,
            tx: &mut Tx,
            rows: &[OutboxRow],
        ) -> Result<(), crate::infrastructure::outbox::OutboxError> {
            if tx.0.failure == Some("outbox") {
                return Err(crate::infrastructure::outbox::OutboxError::Storage(
                    StorageError,
                ));
            }
            tx.0.wakes.extend_from_slice(rows);
            Ok(())
        }
    }
    impl MessageRepository<Tx> for Fake {
        async fn find_by_idempotency_key(
            &self,
            _: &mut Tx,
            _: UserId,
            _: ClientMessageId,
        ) -> Result<Option<StoredMessage>, StorageError> {
            Err(StorageError)
        }
        async fn insert_message(
            &self,
            _: &mut Tx,
            _: &NewMessage,
            _: SequenceNumber,
        ) -> Result<StoredMessage, InsertMessageError> {
            Err(StorageError.into())
        }
        async fn history(
            &self,
            _: &mut Tx,
            _: ConversationId,
            _: Option<SequenceNumber>,
            _: usize,
        ) -> Result<HistoryPage, StorageError> {
            // A nonmember must be rejected before reaching the repository.
            Err(StorageError)
        }
    }
    fn service(fake: &Fake) -> impl ConversationApi {
        ConversationHttpService::new(
            ConversationsService::new(fake.clone(), fake.clone(), UuidV7Generator),
            UserService::new(fake.clone()),
            SyncService::new(fake.clone(), fake.clone()),
            fake.clone(),
            fake.clone(),
        )
    }
    #[tokio::test]
    async fn creation_commits_sorted_pointer_events_once_and_rejects_nonmembers() {
        let fake = Fake::default();
        let svc = service(&fake);
        let (row, created) = svc
            .open_direct_by_handle(user(2), Handle::parse("alice").unwrap())
            .await
            .unwrap();
        assert!(created);
        let (reverse, created) = svc
            .open_direct_by_handle(user(1), Handle::parse("bob").unwrap())
            .await
            .unwrap();
        assert!(!created);
        assert_eq!(row.id, reverse.id);
        let state = fake.0.lock().unwrap().clone();
        assert_eq!(state.order, vec![user(1), user(2)]);
        assert_eq!(state.events.len(), 2);
        assert_eq!(state.wakes.len(), 3);
        assert_eq!(state.commits, 2);
        for (user, event) in &state.events {
            assert_eq!(event.event_type, EventType::ConversationCreated);
            assert_eq!(event.conversation_id, Some(row.id));
            assert_eq!(event.message_id, None);
            assert_eq!(event.sequence_number, None);
            assert!(state.wakes.contains(&OutboxRow {
                topic: Topic::Wake,
                user_id: *user,
                payload: WakePayload {
                    event_head: EventSeq(1)
                },
            }));
        }
        assert!(state.wakes.contains(&OutboxRow {
            topic: Topic::Push,
            user_id: user(1),
            payload: WakePayload {
                event_head: EventSeq(1)
            },
        }));
        assert_eq!(
            svc.history(user(3), row.id, None, 50).await,
            Err(ConversationsError::NotFound)
        );
        assert_eq!(
            svc.open_direct_by_handle(user(1), Handle::parse("alice").unwrap())
                .await,
            Err(ConversationsError::SelfPair)
        );
        assert_eq!(
            svc.open_direct_by_handle(user(1), Handle::parse("nobody").unwrap())
                .await,
            Err(ConversationsError::NotFound)
        );
    }
    #[tokio::test]
    async fn event_wake_and_commit_failures_leave_no_partial_conversation() {
        for failure in ["sync", "outbox", "commit"] {
            let fake = Fake::default();
            fake.0.lock().unwrap().failure = Some(failure);
            assert_eq!(
                service(&fake)
                    .open_direct_by_handle(user(2), Handle::parse("alice").unwrap())
                    .await,
                Err(ConversationsError::Storage(StorageError))
            );
            let state = fake.0.lock().unwrap();
            assert!(state.row.is_none(), "{failure}");
            assert!(state.events.is_empty(), "{failure}");
            assert!(state.wakes.is_empty(), "{failure}");
            assert_eq!(state.commits, 0);
        }
    }
}

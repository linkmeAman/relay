use relay_domain::{
    ClientMessageId, Clock, ConversationId, DeviceId, IdGenerator, MessageId, SequenceNumber,
    UserId,
};
use time::OffsetDateTime;

use super::{
    ContentType, InsertMessageError, MessageBody, MessageRepository, MessagingError, NewMessage,
    StoredMessage,
};
use crate::{
    infrastructure::outbox::{OutboxRow, OutboxWriter, Topic, WakePayload},
    modules::{
        conversations::{ContactStopRepository, ConversationRepository},
        sync::{EventType, NewUserEvent, SyncRepository},
        uow::{StorageError, UnitOfWork},
        users::{UserRepository, UserService},
    },
};

type Tx<P> = <<P as MessagingPorts>::Uow as UnitOfWork>::Tx;

pub trait MessagingPorts: Send + Sync {
    type Uow: UnitOfWork;
    type Messages: MessageRepository<Tx<Self>>;
    type Conversations: ConversationRepository<Tx<Self>> + ContactStopRepository<Tx<Self>>;
    type Users: UserRepository<Tx<Self>>;
    type Sync: SyncRepository<Tx<Self>>;
    type Outbox: OutboxWriter<Tx<Self>>;
    type Ids: IdGenerator + Send + Sync;
    type Clock: Clock + Send + Sync;
    fn uow(&self) -> &Self::Uow;
    fn messages(&self) -> &Self::Messages;
    fn conversations(&self) -> &Self::Conversations;
    fn users(&self) -> &UserService<Self::Users, Tx<Self>>;
    fn sync(&self) -> &Self::Sync;
    fn outbox(&self) -> &Self::Outbox;
    fn ids(&self) -> &Self::Ids;
    fn clock(&self) -> &Self::Clock;
}

#[derive(Debug, Clone)]
pub struct SendCommand {
    pub conversation_id: ConversationId,
    pub client_message_id: ClientMessageId,
    pub content_type: ContentType,
    pub body: MessageBody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendOutcome {
    pub message_id: MessageId,
    pub conversation_id: ConversationId,
    pub sequence_number: SequenceNumber,
    pub created_at: OffsetDateTime,
    pub duplicate: bool,
}

pub struct MessagingService<P: MessagingPorts> {
    ports: P,
}
impl<P: MessagingPorts> MessagingService<P> {
    pub fn new(ports: P) -> Self {
        Self { ports }
    }

    fn outcome(
        stored: &StoredMessage,
        message: &NewMessage,
    ) -> Result<SendOutcome, MessagingError> {
        if !stored.same_payload(message) {
            return Err(MessagingError::IdempotencyConflict);
        }
        Ok(SendOutcome {
            message_id: stored.id,
            conversation_id: stored.conversation_id,
            sequence_number: stored.sequence_number,
            created_at: stored.created_at,
            duplicate: true,
        })
    }

    async fn lookup(&self, message: &NewMessage) -> Result<Option<StoredMessage>, MessagingError> {
        let mut tx = self.ports.uow().begin().await?;
        let found = self
            .ports
            .messages()
            .find_by_idempotency_key(&mut tx, message.sender_id, message.client_message_id)
            .await?;
        self.ports.uow().commit(tx).await?;
        Ok(found)
    }

    pub async fn send(
        &self,
        caller: UserId,
        caller_device: DeviceId,
        cmd: SendCommand,
    ) -> Result<SendOutcome, MessagingError> {
        let message = NewMessage {
            id: MessageId(self.ports.ids().new_id()),
            conversation_id: cmd.conversation_id,
            sender_id: caller,
            sender_device_id: caller_device,
            client_message_id: cmd.client_message_id,
            content_type: cmd.content_type,
            body: cmd.body,
        };
        if let Some(stored) = self.lookup(&message).await? {
            return Self::outcome(&stored, &message);
        }
        let mut tx = self.ports.uow().begin().await?;
        let mut members = self
            .ports
            .conversations()
            .members(&mut tx, message.conversation_id)
            .await?;
        if !members.contains(&caller) {
            return Err(MessagingError::NotFound);
        }
        if members.len() != 2 {
            return Err(StorageError.into());
        }
        let peer = members
            .iter()
            .copied()
            .find(|&user| user != caller)
            .ok_or(StorageError)?;

        self.ports
            .conversations()
            .lock_pair(&mut tx, caller, peer)
            .await?;
        if let Some(stored) = self
            .ports
            .messages()
            .find_by_idempotency_key(&mut tx, message.sender_id, message.client_message_id)
            .await?
        {
            return Self::outcome(&stored, &message);
        }

        let mut people = [caller, peer];
        people.sort_unstable_by_key(|user| user.0);
        for person in people {
            if !self
                .ports
                .users()
                .lock_active_share(&mut tx, person)
                .await
                .map_err(|_| StorageError)?
            {
                return Err(MessagingError::NotFound);
            }
        }

        if !self
            .ports
            .conversations()
            .stops_between(&mut tx, caller, peer)
            .await?
            .is_empty()
        {
            return Err(MessagingError::NotFound);
        }

        let sequence = self
            .ports
            .conversations()
            .next_sequence(&mut tx, message.conversation_id)
            .await?;
        let stored = match self
            .ports
            .messages()
            .insert_message(&mut tx, &message, sequence)
            .await
        {
            Ok(stored) => stored,
            Err(InsertMessageError::Storage(err)) => return Err(err.into()),
            Err(InsertMessageError::DuplicateKey) => {
                drop(tx);
                let winner = self.lookup(&message).await?.ok_or(StorageError)?;
                return Self::outcome(&winner, &message);
            }
        };
        members.sort_unstable_by_key(|user| user.0);
        let event = NewUserEvent {
            event_type: EventType::MessageNew,
            conversation_id: Some(message.conversation_id),
            message_id: Some(stored.id),
            sequence_number: Some(sequence),
            actor_id: None,
        };
        let mut rows = Vec::with_capacity(members.len());
        for user in members {
            let head = self
                .ports
                .sync()
                .next_event_seq(&mut tx, user)
                .await
                .map_err(|_| StorageError)?;
            self.ports
                .sync()
                .insert_event(&mut tx, user, head, &event)
                .await
                .map_err(|_| StorageError)?;
            rows.push(OutboxRow {
                topic: Topic::Wake,
                user_id: user,
                payload: WakePayload { event_head: head },
            });
            if user != caller {
                rows.push(OutboxRow {
                    topic: Topic::Push,
                    user_id: user,
                    payload: WakePayload { event_head: head },
                });
            }
        }
        self.ports
            .outbox()
            .insert_rows(&mut tx, &rows)
            .await
            .map_err(|_| StorageError)?;
        self.ports.uow().commit(tx).await?;
        Ok(SendOutcome {
            message_id: stored.id,
            conversation_id: stored.conversation_id,
            sequence_number: stored.sequence_number,
            created_at: stored.created_at,
            duplicate: false,
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn send_errors_distinguish_missing_membership_and_conflicting_retries() {
        assert_ne!(
            super::MessagingError::NotFound,
            super::MessagingError::IdempotencyConflict
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod send_tests {
    use super::*;
    use crate::modules::{
        conversations::{
            ContactStop, ContactStopReason, ContactStopRepository, Conversation,
            ConversationSummary, CreateDirectError, DirectKey, ReceiptPositions,
        },
        messaging::HistoryPage,
        sync::{SyncError, UserEvent},
        users::{
            ClaimHandleOutcome, CreateUserOutcome, Handle, LockedUser, NewUser, UserLookup,
            UserRecord, UserRepository, UsersError,
        },
    };
    use relay_domain::{EventSeq, SystemClock, UuidV7Generator};
    use std::sync::{Arc, Mutex};
    use uuid::Uuid;

    #[derive(Default, Clone)]
    struct State {
        stored: Option<StoredMessage>,
        sequence: u64,
        events: Vec<UserId>,
        rows: Vec<OutboxRow>,
        member: bool,
        members_override: Option<Vec<UserId>>,
        race: Option<StoredMessage>,
        in_tx_race: Option<StoredMessage>,
        deleted: Vec<UserId>,
        stops: Vec<ContactStop>,
        fail_outbox: bool,
    }
    #[derive(Default)]
    struct Log {
        steps: Vec<&'static str>,
        locked_users: Vec<UserId>,
    }
    #[derive(Clone, Default)]
    struct Fake {
        state: Arc<Mutex<State>>,
        log: Arc<Mutex<Log>>,
    }
    impl Fake {
        fn step(&self, name: &'static str) {
            self.log.lock().unwrap().steps.push(name);
        }
        fn clear_log(&self) {
            let mut log = self.log.lock().unwrap();
            log.steps.clear();
            log.locked_users.clear();
        }
    }
    struct Tx {
        state: State,
        shared: Fake,
    }
    impl UnitOfWork for Fake {
        type Tx = Tx;
        async fn begin(&self) -> Result<Tx, StorageError> {
            Ok(Tx {
                state: self.state.lock().unwrap().clone(),
                shared: self.clone(),
            })
        }
        async fn commit(&self, tx: Tx) -> Result<(), StorageError> {
            self.step("commit");
            *tx.shared.state.lock().unwrap() = tx.state;
            Ok(())
        }
    }
    impl MessageRepository<Tx> for Fake {
        async fn find_by_idempotency_key(
            &self,
            tx: &mut Tx,
            _: UserId,
            _: ClientMessageId,
        ) -> Result<Option<StoredMessage>, StorageError> {
            self.step("find_key");
            Ok(tx.state.stored.clone())
        }
        async fn insert_message(
            &self,
            tx: &mut Tx,
            m: &NewMessage,
            sequence: SequenceNumber,
        ) -> Result<StoredMessage, InsertMessageError> {
            self.step("insert_message");
            if let Some(winner) = tx.state.race.take() {
                self.state.lock().unwrap().stored = Some(winner);
                return Err(InsertMessageError::DuplicateKey);
            }
            let stored = StoredMessage {
                id: m.id,
                conversation_id: m.conversation_id,
                sender_id: m.sender_id,
                sender_device_id: Some(m.sender_device_id),
                client_message_id: m.client_message_id,
                content_type: m.content_type,
                body: m.body.clone(),
                sequence_number: sequence,
                created_at: OffsetDateTime::UNIX_EPOCH,
                parked_at: None,
                author_deleted: false,
            };
            tx.state.stored = Some(stored.clone());
            Ok(stored)
        }
        async fn history(
            &self,
            _: &mut Tx,
            _: ConversationId,
            _: Option<SequenceNumber>,
            _: usize,
        ) -> Result<HistoryPage, StorageError> {
            unreachable!()
        }
    }
    impl ConversationRepository<Tx> for Fake {
        async fn next_sequence(
            &self,
            tx: &mut Tx,
            _: ConversationId,
        ) -> Result<SequenceNumber, StorageError> {
            self.step("next_sequence");
            tx.state.sequence += 1;
            Ok(SequenceNumber(tx.state.sequence))
        }
        async fn find_direct(
            &self,
            _: &mut Tx,
            _: &DirectKey,
        ) -> Result<Option<Conversation>, StorageError> {
            unreachable!()
        }
        async fn create_direct(
            &self,
            _: &mut Tx,
            _: ConversationId,
            _: &DirectKey,
            _: UserId,
            _: UserId,
        ) -> Result<Conversation, CreateDirectError> {
            unreachable!()
        }
        async fn members(
            &self,
            tx: &mut Tx,
            _: ConversationId,
        ) -> Result<Vec<UserId>, StorageError> {
            self.step("members");
            if let Some(members) = &tx.state.members_override {
                return Ok(members.clone());
            }
            if tx.state.member {
                Ok(vec![user(2), user(1)])
            } else {
                Ok(Vec::new())
            }
        }
        async fn is_member(
            &self,
            tx: &mut Tx,
            _: ConversationId,
            _: UserId,
        ) -> Result<bool, StorageError> {
            self.step("is_member");
            Ok(tx.state.member)
        }
        async fn list_for_user(
            &self,
            _: &mut Tx,
            _: UserId,
            _: i64,
        ) -> Result<Vec<ConversationSummary>, StorageError> {
            unreachable!()
        }
    }
    impl ContactStopRepository<Tx> for Fake {
        async fn lock_pair(&self, tx: &mut Tx, _: UserId, _: UserId) -> Result<(), StorageError> {
            self.step("lock_pair");
            if let Some(winner) = tx.state.in_tx_race.take()
                && tx.state.stored.is_none()
            {
                tx.state.stored = Some(winner);
            }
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
        ) -> Result<ReceiptPositions, StorageError> {
            unreachable!()
        }
        async fn stops_between(
            &self,
            tx: &mut Tx,
            a: UserId,
            b: UserId,
        ) -> Result<Vec<ContactStop>, StorageError> {
            self.step("stops_between");
            Ok(tx
                .state
                .stops
                .iter()
                .copied()
                .filter(|s| {
                    (s.from_user == a && s.to_user == b) || (s.from_user == b && s.to_user == a)
                })
                .collect())
        }
        async fn insert_stop(&self, _: &mut Tx, _: ContactStop) -> Result<bool, StorageError> {
            unreachable!()
        }
        async fn remove_stop(
            &self,
            _: &mut Tx,
            _: UserId,
            _: UserId,
            _: ContactStopReason,
        ) -> Result<bool, StorageError> {
            unreachable!()
        }
    }
    impl UserRepository<Tx> for Fake {
        async fn create(&self, _: &mut Tx, _: NewUser) -> Result<CreateUserOutcome, UsersError> {
            unreachable!()
        }
        async fn find(&self, _: UserLookup<'_>) -> Result<Option<UserRecord>, UsersError> {
            unreachable!()
        }
        async fn find_public_by_handle(
            &self,
            _: &Handle,
        ) -> Result<Option<(UserId, Handle)>, UsersError> {
            unreachable!()
        }
        async fn lock_active(
            &self,
            _: &mut Tx,
            _: UserId,
        ) -> Result<Option<LockedUser>, UsersError> {
            unreachable!()
        }
        async fn lock_active_share(
            &self,
            tx: &mut Tx,
            user_id: UserId,
        ) -> Result<bool, UsersError> {
            self.step("lock_active_share");
            self.log.lock().unwrap().locked_users.push(user_id);
            Ok(!tx.state.deleted.contains(&user_id))
        }
        async fn claim_and_verify(
            &self,
            _: &mut Tx,
            _: UserId,
            _: &Handle,
            _: String,
            _: OffsetDateTime,
        ) -> Result<ClaimHandleOutcome, UsersError> {
            unreachable!()
        }
        async fn update_password_hash(
            &self,
            _: &mut Tx,
            _: UserId,
            _: String,
        ) -> Result<bool, UsersError> {
            unreachable!()
        }
    }
    impl SyncRepository<Tx> for Fake {
        async fn next_event_seq(&self, _: &mut Tx, _: UserId) -> Result<EventSeq, SyncError> {
            self.step("next_event_seq");
            Ok(EventSeq(1))
        }
        async fn insert_event(
            &self,
            tx: &mut Tx,
            user: UserId,
            _: EventSeq,
            _: &NewUserEvent,
        ) -> Result<(), SyncError> {
            self.step("insert_event");
            tx.state.events.push(user);
            Ok(())
        }
        async fn page_events(
            &self,
            _: &mut Tx,
            _: UserId,
            _: EventSeq,
            _: usize,
        ) -> Result<Vec<UserEvent>, SyncError> {
            unreachable!()
        }
        async fn head(&self, _: &mut Tx, _: UserId) -> Result<EventSeq, SyncError> {
            unreachable!()
        }
    }
    impl OutboxWriter<Tx> for Fake {
        async fn insert_rows(
            &self,
            tx: &mut Tx,
            rows: &[OutboxRow],
        ) -> Result<(), crate::infrastructure::outbox::OutboxError> {
            self.step("insert_rows");
            if tx.state.fail_outbox {
                return Err(StorageError.into());
            }
            tx.state.rows.extend_from_slice(rows);
            Ok(())
        }
    }
    struct Ports {
        fake: Fake,
        users: UserService<Fake, Tx>,
        ids: UuidV7Generator,
        clock: SystemClock,
    }
    impl MessagingPorts for Ports {
        type Uow = Fake;
        type Messages = Fake;
        type Conversations = Fake;
        type Users = Fake;
        type Sync = Fake;
        type Outbox = Fake;
        type Ids = UuidV7Generator;
        type Clock = SystemClock;
        fn uow(&self) -> &Fake {
            &self.fake
        }
        fn messages(&self) -> &Fake {
            &self.fake
        }
        fn conversations(&self) -> &Fake {
            &self.fake
        }
        fn users(&self) -> &UserService<Fake, Tx> {
            &self.users
        }
        fn sync(&self) -> &Fake {
            &self.fake
        }
        fn outbox(&self) -> &Fake {
            &self.fake
        }
        fn ids(&self) -> &UuidV7Generator {
            &self.ids
        }
        fn clock(&self) -> &SystemClock {
            &self.clock
        }
    }
    fn user(n: u128) -> UserId {
        UserId(Uuid::from_u128(n))
    }
    fn command() -> SendCommand {
        SendCommand {
            conversation_id: ConversationId(Uuid::from_u128(3)),
            client_message_id: ClientMessageId(Uuid::from_u128(4)),
            content_type: ContentType::TextPlain,
            body: MessageBody::new("hello".into()).unwrap(),
        }
    }
    fn service(fake: &Fake) -> MessagingService<Ports> {
        MessagingService::new(Ports {
            fake: fake.clone(),
            users: UserService::new(fake.clone()),
            ids: UuidV7Generator,
            clock: SystemClock,
        })
    }
    async fn send_as(
        fake: &Fake,
        caller: UserId,
        cmd: SendCommand,
    ) -> Result<SendOutcome, MessagingError> {
        service(fake)
            .send(caller, DeviceId(Uuid::from_u128(5)), cmd)
            .await
    }
    async fn send(fake: &Fake, cmd: SendCommand) -> Result<SendOutcome, MessagingError> {
        send_as(fake, user(1), cmd).await
    }
    #[tokio::test]
    async fn send_commits_ordered_events_and_duplicate_does_not_write() {
        let fake = Fake::default();
        fake.state.lock().unwrap().member = true;
        let cmd = command();
        let first = send(&fake, cmd.clone()).await.unwrap();
        assert!(!first.duplicate);
        {
            let state = fake.state.lock().unwrap();
            assert_eq!(state.events, vec![user(1), user(2)]);
            assert_eq!(
                state
                    .rows
                    .iter()
                    .filter(|r| r.topic == Topic::Wake)
                    .map(|r| r.user_id)
                    .collect::<Vec<_>>(),
                state.events
            );
            assert!(
                state
                    .rows
                    .iter()
                    .all(|r| r.payload.event_head == EventSeq(1))
            );
            assert_eq!(
                state
                    .rows
                    .iter()
                    .filter(|r| r.topic == Topic::Push)
                    .map(|r| r.user_id)
                    .collect::<Vec<_>>(),
                vec![user(2)]
            );
        }
        fake.clear_log();
        let duplicate = send(&fake, cmd.clone()).await.unwrap();
        assert!(duplicate.duplicate);
        assert_eq!(duplicate.message_id, first.message_id);
        assert_eq!(fake.log.lock().unwrap().steps, vec!["find_key", "commit"]);

        fake.clear_log();
        let mut changed = cmd;
        changed.body = MessageBody::new("different".into()).unwrap();
        assert_eq!(
            send(&fake, changed).await,
            Err(MessagingError::IdempotencyConflict)
        );
        assert_eq!(fake.log.lock().unwrap().steps, vec!["find_key", "commit"]);
        let state = fake.state.lock().unwrap();
        assert_eq!(state.sequence, 1);
        assert_eq!(state.rows.len(), 3);
    }
    #[tokio::test]
    async fn nonmember_and_write_failure_leave_no_effects() {
        let fake = Fake::default();
        assert_eq!(send(&fake, command()).await, Err(MessagingError::NotFound));
        assert_eq!(
            fake.log.lock().unwrap().steps,
            vec!["find_key", "commit", "members"]
        );

        let non_member = Fake::default();
        non_member.state.lock().unwrap().members_override = Some(vec![user(2), user(3)]);
        assert_eq!(
            send(&non_member, command()).await,
            Err(MessagingError::NotFound)
        );
        assert_eq!(
            non_member.log.lock().unwrap().steps,
            vec!["find_key", "commit", "members"]
        );

        {
            let mut state = fake.state.lock().unwrap();
            state.member = true;
            state.fail_outbox = true;
        }
        assert_eq!(
            send(&fake, command()).await,
            Err(MessagingError::Storage(StorageError))
        );
        let state = fake.state.lock().unwrap();
        assert!(state.stored.is_none());
        assert_eq!(state.sequence, 0);
        assert!(state.events.is_empty());
        assert!(state.rows.is_empty());
    }
    #[tokio::test]
    async fn duplicate_race_rolls_back_and_compares_winner() {
        let seed = Fake::default();
        seed.state.lock().unwrap().member = true;
        send(&seed, command()).await.unwrap();
        let winner = seed.state.lock().unwrap().stored.clone().unwrap();
        for conflict in [false, true] {
            let fake = Fake::default();
            {
                let mut state = fake.state.lock().unwrap();
                state.member = true;
                state.race = Some(winner.clone());
            }
            let mut cmd = command();
            if conflict {
                cmd.body = MessageBody::new("different".into()).unwrap();
            }
            let result = send(&fake, cmd).await;
            if conflict {
                assert_eq!(result, Err(MessagingError::IdempotencyConflict));
            } else {
                assert_eq!(result.unwrap().message_id, winner.id);
            }
            let state = fake.state.lock().unwrap();
            assert_eq!(state.sequence, 0);
            assert!(state.events.is_empty());
            assert!(state.rows.is_empty());
        }
    }
    #[tokio::test]
    async fn refusal_order_locks_users_ascending_checks_stops_and_writes_nothing() {
        // 1. In-tx idempotency hit under lock_pair wins before deleted/stop checks.
        let seed = Fake::default();
        seed.state.lock().unwrap().member = true;
        send(&seed, command()).await.unwrap();
        let winner = seed.state.lock().unwrap().stored.clone().unwrap();
        for conflict in [false, true] {
            let fake = Fake::default();
            {
                let mut state = fake.state.lock().unwrap();
                state.member = true;
                state.in_tx_race = Some(winner.clone());
                state.deleted = vec![user(1), user(2)];
                state.stops.push(ContactStop {
                    from_user: user(1),
                    to_user: user(2),
                    reason: ContactStopReason::Block,
                    frozen_delivered_sequence: None,
                    frozen_read_sequence: None,
                });
            }
            let mut cmd = command();
            if conflict {
                cmd.body = MessageBody::new("different".into()).unwrap();
            }
            let res = send(&fake, cmd).await;
            if conflict {
                assert_eq!(res, Err(MessagingError::IdempotencyConflict));
            } else {
                assert_eq!(res.unwrap().message_id, winner.id);
            }
            assert_eq!(
                fake.log.lock().unwrap().steps,
                vec!["find_key", "commit", "members", "lock_pair", "find_key",]
            );
            let state = fake.state.lock().unwrap();
            assert!(state.stored.is_none());
            assert_eq!(state.sequence, 0);
            assert!(state.events.is_empty());
            assert!(state.rows.is_empty());
        }

        // 2. Deleted user stops before stops_between and locks users in ascending UUID order.
        for (caller, deleted, expected_locked) in [
            (user(1), user(1), vec![user(1)]),
            (user(2), user(1), vec![user(1)]),
            (user(1), user(2), vec![user(1), user(2)]),
            (user(2), user(2), vec![user(1), user(2)]),
        ] {
            let fake = Fake::default();
            {
                let mut state = fake.state.lock().unwrap();
                state.member = true;
                state.deleted = vec![deleted];
            }
            assert_eq!(
                send_as(&fake, caller, command()).await,
                Err(MessagingError::NotFound)
            );
            assert_eq!(fake.log.lock().unwrap().locked_users, expected_locked);
            assert!(!fake.log.lock().unwrap().steps.contains(&"stops_between"));
            assert!(!fake.log.lock().unwrap().steps.contains(&"next_sequence"));
            let state = fake.state.lock().unwrap();
            assert!(state.stored.is_none());
            assert_eq!(state.sequence, 0);
            assert!(state.events.is_empty());
            assert!(state.rows.is_empty());
        }

        // 3. Any stop direction or reason refuses before sequence allocation and writes nothing.
        for (from_user, to_user, reason) in [
            (user(1), user(2), ContactStopReason::Block),
            (user(2), user(1), ContactStopReason::Block),
            (user(1), user(2), ContactStopReason::Ended),
            (user(2), user(1), ContactStopReason::Ended),
        ] {
            let fake = Fake::default();
            {
                let mut state = fake.state.lock().unwrap();
                state.member = true;
                state.stops.push(ContactStop {
                    from_user,
                    to_user,
                    reason,
                    frozen_delivered_sequence: None,
                    frozen_read_sequence: None,
                });
            }
            assert_eq!(send(&fake, command()).await, Err(MessagingError::NotFound));
            assert_eq!(
                fake.log.lock().unwrap().steps,
                vec![
                    "find_key",
                    "commit",
                    "members",
                    "lock_pair",
                    "find_key",
                    "lock_active_share",
                    "lock_active_share",
                    "stops_between",
                ]
            );
            assert_eq!(
                fake.log.lock().unwrap().locked_users,
                vec![user(1), user(2)]
            );
            let state = fake.state.lock().unwrap();
            assert!(state.stored.is_none());
            assert_eq!(state.sequence, 0);
            assert!(state.events.is_empty());
            assert!(state.rows.is_empty());
        }
    }
}

#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Contact stop writer against real receipts on PostgreSQL (ADR-063, BE-006).
//! Every wait is a barrier seen in `pg_locks`. PostgreSQL ends a deadlock with an error, so
//! unwrapping each result also proves that there was none.

use relay_domain::{
    ClientMessageId, ConversationId, DeviceId, EventSeq, SequenceNumber, UserId, UuidV7Generator,
};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgTx, PgUnitOfWork,
        conversations::PgConversationRepository,
        ports::{PgMessagingPorts, PgReceiptsPorts},
        users::PgUserRepository,
    },
    modules::{
        conversations::{
            ContactStopReason::{self, Block, Ended},
            ContactStopRepository, ContactStopsService, ConversationsError, ConversationsService,
        },
        messaging::{ContentType, MessageBody, MessagingService, SendCommand},
        receipts::ReceiptsService,
        users::UserService,
    },
};
use sqlx::{AssertSqlSafe, PgPool};
use std::{future::Future, sync::Arc, time::Duration};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use tokio::task::JoinHandle;
use uuid::Uuid;

/// Advisory keys of the test triggers: a stop pauses with all its locks and its written row, a
/// receipt pauses with its member rows locked and moved.
const STOP_WRITTEN: i64 = 771;
const RECEIPT_MOVED: i64 = 772;
const TRIGGERS: &str = "
    CREATE FUNCTION pause() RETURNS trigger LANGUAGE plpgsql AS $$
    BEGIN PERFORM pg_advisory_xact_lock_shared(TG_ARGV[0]::bigint); RETURN NULL; END $$;
    CREATE TRIGGER pause AFTER INSERT OR DELETE ON contact_stops
        FOR EACH ROW EXECUTE FUNCTION pause(771);
    CREATE TRIGGER pause AFTER UPDATE ON conversation_members
        FOR EACH STATEMENT EXECUTE FUNCTION pause(772);";

/// The waiter of a row lock queues on the row itself, which names the table.
const WAITS_FOR_ROW: &str = "SELECT EXISTS (
    SELECT 1 FROM pg_locks waiting JOIN pg_locks queued USING (pid)
    WHERE waiting.locktype = 'transactionid' AND NOT waiting.granted
      AND queued.locktype = 'tuple' AND queued.granted AND queued.relation = $1::text::regclass)";
const PAUSED: &str = "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory'
    AND NOT granted AND classid = 0 AND objid::bigint = $1::text::bigint)";
/// Pair locks carry the namespace 0x524c in their high bits; `$1` is whether the lock is held.
const PAIR_LOCK: &str = "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory'
    AND classid::bigint >> 16 = 21068 AND granted = $1::text::boolean)";

#[derive(Clone, Copy)]
struct Person(UserId, DeviceId);

#[derive(Clone, Copy, Debug)]
enum Receipt {
    Ack,
    Read,
}

#[derive(Clone)]
struct World {
    pool: PgPool,
    stops: Arc<
        ContactStopsService<
            PgUnitOfWork,
            PgConversationRepository,
            PgUserRepository,
            postgres::sync::PgSyncRepository,
            postgres::outbox::PgOutboxWriter,
        >,
    >,
    receipts: Arc<ReceiptsService<PgReceiptsPorts>>,
}

impl World {
    async fn start() -> (ContainerAsync<Postgres>, Self) {
        let c = Postgres::default()
            .with_tag("17-alpine")
            .start()
            .await
            .unwrap();
        let url = format!(
            "postgres://postgres:postgres@{}:{}/postgres",
            c.get_host().await.unwrap(),
            c.get_host_port_ipv4(5432).await.unwrap()
        );
        let cfg =
            DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
        let pool = postgres::connect_pool(&cfg).await.unwrap();
        postgres::run_migrations(&pool).await.unwrap();
        sqlx::raw_sql(TRIGGERS).execute(&pool).await.unwrap();
        let world = Self {
            stops: Arc::new(ContactStopsService::new(
                PgUnitOfWork::new(pool.clone()),
                PgConversationRepository,
                UserService::new(PgUserRepository::new(pool.clone())),
                relay_server::modules::sync::SyncService::new(
                    PgUnitOfWork::new(pool.clone()),
                    postgres::sync::PgSyncRepository,
                ),
                postgres::outbox::PgOutboxWriter,
            )),
            receipts: Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone()))),
            pool,
        };
        (c, world)
    }

    /// New verified people with one device each, in rising UUID order.
    async fn people<const N: usize>(&self) -> [Person; N] {
        let people = [(); N].map(|()| Person(UserId(Uuid::now_v7()), DeviceId(Uuid::now_v7())));
        for Person(user, device) in people {
            sqlx::raw_sql(AssertSqlSafe(format!(
                "INSERT INTO users (id, handle, email, email_verified_at, password_hash)
                 VALUES ('{user}', 'u{0}', 'u{0}@example.com', now(), 'hash');
                 INSERT INTO devices (id, user_id, platform) VALUES ('{device}', '{user}', 'android')",
                &user.0.simple().to_string()[4..]
            )))
            .execute(&self.pool)
            .await
            .unwrap();
        }
        people
    }

    /// A chat with five messages from `peer`: `me` got three and read two.
    async fn chat(&self, me: Person, peer: Person) -> ConversationId {
        let uow = PgUnitOfWork::new(self.pool.clone());
        let chats = ConversationsService::new(uow, PgConversationRepository, UuidV7Generator);
        let (chat, _) = chats
            .open_direct(
                me.0,
                peer.0,
                &UserService::new(PgUserRepository::new(self.pool.clone())),
            )
            .await
            .unwrap();
        self.send(peer, chat.id, 3).await;
        self.ack(me).await;
        self.read(me, chat.id, 2).await;
        self.send(peer, chat.id, 2).await;
        assert_eq!(self.positions(chat.id, me).await, (3, 2));
        chat.id
    }

    async fn send(&self, from: Person, conversation_id: ConversationId, count: usize) {
        let messaging = MessagingService::new(PgMessagingPorts::new(self.pool.clone()));
        for _ in 0..count {
            let command = SendCommand {
                conversation_id,
                client_message_id: ClientMessageId(Uuid::now_v7()),
                content_type: ContentType::TextPlain,
                body: MessageBody::new("hello".into()).unwrap(),
            };
            messaging.send(from.0, from.1, command).await.unwrap();
        }
    }

    /// Acknowledges everything in all chats of `me`.
    async fn ack(&self, me: Person) {
        let head: i64 =
            sqlx::query_scalar("SELECT last_event_seq FROM user_event_counters WHERE user_id = $1")
                .bind(me.0.0)
                .fetch_one(&self.pool)
                .await
                .unwrap();
        let cursor = EventSeq(head.try_into().unwrap());
        self.receipts.ack_cursor(me.0, me.1, cursor).await.unwrap();
    }

    async fn read(&self, me: Person, chat: ConversationId, sequence: u64) {
        let sequence = SequenceNumber(sequence);
        let read = self.receipts.mark_read(me.0, me.1, chat, sequence).await;
        assert!(read.unwrap().advanced);
    }

    /// Moves one position of `me`: delivered from 3 to 5, or read from 2 to 4.
    async fn receipt(&self, kind: Receipt, me: Person, chat: ConversationId) {
        match kind {
            Receipt::Ack => self.ack(me).await,
            Receipt::Read => self.read(me, chat, 4).await,
        }
    }

    async fn create(&self, from: Person, to: Person, reason: ContactStopReason) -> bool {
        self.stops.create(from.0, to.0, reason).await.unwrap()
    }

    async fn remove(&self, from: Person, to: Person, reason: ContactStopReason) -> bool {
        self.stops.remove(from.0, to.0, reason).await.unwrap()
    }

    /// Creates or removes a block.
    async fn change(&self, creating: bool, from: Person, to: Person) -> bool {
        if creating {
            self.create(from, to, Block).await
        } else {
            self.remove(from, to, Block).await
        }
    }

    async fn positions(&self, chat: ConversationId, user: Person) -> (i64, i64) {
        sqlx::query_as("SELECT last_delivered_sequence, last_read_sequence FROM conversation_members WHERE conversation_id = $1 AND user_id = $2")
            .bind(chat.0).bind(user.0.0).fetch_one(&self.pool).await.unwrap()
    }

    /// The stops of one creator as (reason, delivered, read), `block` first.
    async fn frozen(&self, from: Person, to: Person) -> Vec<(String, Option<i64>, Option<i64>)> {
        sqlx::query_as("SELECT reason, frozen_delivered_sequence, frozen_read_sequence FROM contact_stops WHERE from_user = $1 AND to_user = $2 ORDER BY reason")
            .bind(from.0.0).bind(to.0.0).fetch_all(&self.pool).await.unwrap()
    }

    /// Holds a trigger's key: operations that reach it pause until this transaction ends.
    async fn hold(&self, key: i64) -> PgTx {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(key)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx
    }

    async fn until(&self, condition: &'static str, arg: impl ToString) {
        let arg = arg.to_string();
        let reached = async {
            while !sqlx::query_scalar::<_, bool>(condition)
                .bind(&arg)
                .fetch_one(&self.pool)
                .await
                .unwrap()
            {
                tokio::task::yield_now().await;
            }
        };
        bounded(reached).await;
    }
}

/// Hang detector only: a passing test never comes near it.
async fn bounded<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), work)
        .await
        .expect("must not hang")
}

async fn done<T>(task: JoinHandle<T>) -> T {
    bounded(task).await.unwrap()
}

/// Runs an operation of a cloned `World` in its own task.
macro_rules! spawn {
    ($world:expr, $w:ident => $work:expr) => {{
        let $w = $world.clone();
        tokio::spawn(async move { $work.await })
    }};
}

fn marks(reason: &str, delivered: i64, read: i64) -> (String, Option<i64>, Option<i64>) {
    (reason.into(), Some(delivered), Some(read))
}

#[tokio::test]
async fn a_stop_change_and_a_receipt_wait_for_each_other_and_never_mix_positions() {
    let (_c, world) = World::start().await;
    for (kind, moved) in [(Receipt::Ack, (5, 2)), (Receipt::Read, (3, 4))] {
        for (creating, first, frozen) in [
            (true, STOP_WRITTEN, vec![marks("block", 3, 2)]),
            (true, RECEIPT_MOVED, vec![marks("block", moved.0, moved.1)]),
            (false, STOP_WRITTEN, vec![]),
            (false, RECEIPT_MOVED, vec![]),
        ] {
            let case = format!("{kind:?}, creating {creating}, first {first}");
            let [alice, bob] = world.people().await;
            let chat = world.chat(alice, bob).await;
            if !creating {
                // Nothing pauses yet: nobody holds a trigger's key here.
                assert!(world.create(alice, bob, Block).await);
            }
            let start_change = || spawn!(world, w => w.change(creating, alice, bob));
            let start_receipt = || spawn!(world, w => w.receipt(kind, alice, chat));

            // The first one pauses with its locks; the second one must wait at Alice's member row.
            let pause = world.hold(first).await;
            let (change, receipt) = if first == STOP_WRITTEN {
                let change = start_change();
                world.until(PAUSED, first).await;
                (change, start_receipt())
            } else {
                let receipt = start_receipt();
                world.until(PAUSED, first).await;
                (start_change(), receipt)
            };
            world.until(WAITS_FOR_ROW, "conversation_members").await;
            pause.commit().await.unwrap();
            assert!(done(change).await, "{case}");
            done(receipt).await;
            assert_eq!(world.frozen(alice, bob).await, frozen, "{case}");
            assert_eq!(world.positions(chat, alice).await, moved, "{case}");
        }
    }
}

/// Blocks each lock in turn: everything earlier is held by then and everything later is free.
#[tokio::test]
async fn create_and_remove_take_their_locks_in_the_same_fixed_order() {
    let (_c, world) = World::start().await;
    let [low, high] = world.people().await;
    let chat = world.chat(low, high).await;
    let user = |id: UserId| ("users", format!("id = '{id}' FOR NO KEY UPDATE"));
    let in_chat = format!("conversation_id = '{chat}'");
    for (creator, other, creating) in [
        (low, high, true),
        (low, high, false),
        (high, low, true),
        (high, low, false),
    ] {
        let member = format!("{in_chat} AND user_id = '{}' FOR UPDATE", creator.0);
        let rows = [
            user(low.0),
            user(high.0),
            (
                "conversation_counters",
                format!("{in_chat} FOR NO KEY UPDATE"),
            ),
            ("conversation_members", member),
        ]
        .map(|(table, row)| (table, format!("SELECT 1 FROM {table} WHERE {row}")));
        for blocked in [None, Some(0), Some(1), Some(2), Some(3)] {
            if !creating {
                assert!(world.create(creator, other, Block).await);
            }
            let mut blocker = world.pool.begin().await.unwrap();
            if let Some(row) = blocked {
                let lock = AssertSqlSafe(rows[row].1.clone());
                sqlx::query(lock).execute(&mut *blocker).await.unwrap();
            } else {
                let repo = PgConversationRepository;
                let locked = repo.lock_pair(&mut blocker, low.0, high.0).await;
                locked.unwrap();
            }
            let change = spawn!(world, w => w.change(creating, creator, other));
            if let Some(row) = blocked {
                world.until(WAITS_FOR_ROW, rows[row].0).await;
            }
            // Held by the change, or still awaited behind the blocker.
            world.until(PAIR_LOCK, blocked.is_some()).await;
            let mut probe = world.pool.begin().await.unwrap();
            for (index, (table, lock)) in rows.iter().enumerate() {
                if Some(index) != blocked {
                    let sql = AssertSqlSafe(format!("{lock} SKIP LOCKED"));
                    let free = sqlx::query(sql).fetch_optional(&mut *probe).await.unwrap();
                    assert_eq!(free.is_some(), Some(index) > blocked, "{table} {blocked:?}");
                    // User and counter rows stay open to foreign keys, held or not.
                    let weak = lock.replace("FOR NO KEY UPDATE", "FOR KEY SHARE SKIP LOCKED");
                    if weak != *lock {
                        let open = sqlx::query(AssertSqlSafe(weak)).fetch_optional(&mut *probe);
                        assert!(
                            open.await.unwrap().is_some(),
                            "{table} {blocked:?} too strong"
                        );
                    }
                }
            }
            probe.rollback().await.unwrap();
            blocker.rollback().await.unwrap();
            assert!(done(change).await);
            if creating {
                assert!(world.remove(creator, other, Block).await);
            }
        }
    }
}

#[tokio::test]
async fn reciprocal_stops_meet_at_the_pair_lock_and_freeze_their_own_creators_marks() {
    let (_c, world) = World::start().await;
    let [alice, bob] = world.people().await;
    world.chat(alice, bob).await;
    let pause = world.hold(STOP_WRITTEN).await;
    let first = spawn!(world, w => w.create(alice, bob, Block));
    world.until(PAUSED, STOP_WRITTEN).await;
    let second = spawn!(world, w => w.create(bob, alice, Block));
    world.until(PAIR_LOCK, false).await;
    pause.commit().await.unwrap();
    assert!(done(first).await && done(second).await);
    assert_eq!(world.frozen(alice, bob).await, [marks("block", 3, 2)]);
    assert_eq!(world.frozen(bob, alice).await, [marks("block", 0, 0)]);

    // One person's removal leaves the other person's stop.
    assert!(world.remove(bob, alice, Block).await);
    assert!(!world.remove(bob, alice, Block).await);
    assert_eq!(world.frozen(alice, bob).await, [marks("block", 3, 2)]);
}

#[tokio::test]
async fn reasons_are_independent_and_share_the_first_positions_until_the_last_is_gone() {
    let (_c, world) = World::start().await;
    let [alice, bob, carol] = world.people().await;
    let chat = world.chat(alice, bob).await;
    let (block, ended) = (|| marks("block", 3, 2), || marks("ended", 3, 2));
    assert!(world.create(alice, bob, Block).await);
    world.receipt(Receipt::Ack, alice, chat).await;
    world.receipt(Receipt::Read, alice, chat).await;
    assert!(!world.create(alice, bob, Block).await);
    assert_eq!(world.frozen(alice, bob).await, [block()]);
    assert!(world.create(alice, bob, Ended).await);
    assert_eq!(world.frozen(alice, bob).await, [block(), ended()]);
    assert!(world.remove(alice, bob, Block).await);
    assert!(!world.remove(alice, bob, Block).await);
    assert_eq!(world.frozen(alice, bob).await, [ended()]);
    assert!(world.create(alice, bob, Block).await);
    assert_eq!(world.frozen(alice, bob).await, [block(), ended()]);
    assert!(world.remove(alice, bob, Ended).await);
    assert!(world.remove(alice, bob, Block).await);
    assert!(world.create(alice, bob, Ended).await);
    assert_eq!(world.frozen(alice, bob).await, [marks("ended", 5, 4)]);

    // Without a chat there are no positions.
    assert!(world.create(alice, carol, Block).await);
    assert!(!world.create(alice, carol, Block).await);
    let chatless = [("block".into(), None, None)];
    assert_eq!(world.frozen(alice, carol).await, chatless);
    assert!(world.remove(alice, carol, Block).await);
}

#[tokio::test]
async fn an_ack_over_two_chats_and_stops_against_both_people_all_finish() {
    let (_c, world) = World::start().await;
    let [alice, bob, carol] = world.people().await;
    // The ack locks the chat with Carol first, because it is older.
    let with_carol = world.chat(alice, carol).await;
    let with_bob = world.chat(alice, bob).await;
    assert!(with_carol.0 < with_bob.0);
    world.send(alice, with_bob, 1).await;
    world.send(alice, with_carol, 1).await;

    let pause = world.hold(STOP_WRITTEN).await;
    let stop_bob = spawn!(world, w => w.create(alice, bob, Block));
    world.until(PAUSED, STOP_WRITTEN).await;
    // Everyone else goes on, also in Bob's own chat and with events for Alice.
    bounded(world.read(bob, with_bob, 6)).await;
    bounded(world.read(carol, with_carol, 6)).await;
    bounded(world.read(alice, with_carol, 4)).await;
    let ack = spawn!(world, w => w.ack(alice));
    world.until(WAITS_FOR_ROW, "conversation_members").await;
    let stop_carol = spawn!(world, w => w.create(alice, carol, Block));
    world.until(WAITS_FOR_ROW, "users").await;
    pause.commit().await.unwrap();
    assert!(done(stop_bob).await && done(stop_carol).await);
    done(ack).await;
    assert_eq!(world.frozen(alice, bob).await, [marks("block", 3, 2)]);
    assert_eq!(world.frozen(alice, carol).await, [marks("block", 6, 4)]);
    assert_eq!(world.positions(with_bob, alice).await, (6, 2));
}

#[tokio::test]
async fn deleted_unknown_and_unverified_people_get_no_stop_but_can_be_unblocked() {
    let (_c, world) = World::start().await;
    let [alice, bob, carol] = world.people().await;
    let create = |from: Person, to: UserId| {
        let stops = world.stops.clone();
        async move { stops.create(from.0, to, Block).await }
    };
    let not_found = Err(ConversationsError::NotFound);
    assert_eq!(
        create(alice, alice.0).await,
        Err(ConversationsError::SelfPair)
    );
    assert_eq!(create(alice, UserId(Uuid::now_v7())).await, not_found);
    assert!(world.create(alice, bob, Ended).await);

    // The deletion is still running when the stop starts; the stop must see its result.
    let mut deletion = world.pool.begin().await.unwrap();
    sqlx::query("UPDATE users SET deleted_at = now() WHERE id = $1")
        .bind(bob.0.0)
        .execute(&mut *deletion)
        .await
        .unwrap();
    let late = tokio::spawn(create(alice, bob.0));
    world.until(WAITS_FOR_ROW, "users").await;
    deletion.commit().await.unwrap();
    assert_eq!(done(late).await, not_found);
    assert_eq!(create(bob, alice.0).await, not_found);
    assert!(world.remove(alice, bob, Ended).await);
    assert!(!world.remove(alice, bob, Ended).await);

    sqlx::query("UPDATE users SET email_verified_at = NULL WHERE id = $1")
        .bind(carol.0.0)
        .execute(&world.pool)
        .await
        .unwrap();
    assert_eq!(create(alice, carol.0).await, not_found);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM contact_stops")
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn acknowledgement_over_contact_change_does_not_move_delivery() {
    use relay_server::{
        infrastructure::postgres::sync::PgSyncRepository,
        modules::{
            sync::{EventType, NewUserEvent, SyncService},
            uow::UnitOfWork,
        },
    };
    let (_container, world) = World::start().await;
    let [owner, peer] = world.people().await;
    let chat = world.chat(owner, peer).await;
    world.ack(owner).await;
    let before = world.positions(chat, owner).await;
    assert_eq!(before, (5, 2));
    let uow = PgUnitOfWork::new(world.pool.clone());
    let sync = SyncService::new(uow.clone(), PgSyncRepository);
    let mut tx = uow.begin().await.unwrap();
    let cursor = sync
        .append(
            &mut tx,
            owner.0,
            NewUserEvent {
                event_type: EventType::ContactChanged,
                conversation_id: Some(chat),
                message_id: None,
                sequence_number: None,
                actor_id: None,
            },
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    world.send(peer, chat, 1).await;
    let message_cursor: i64 = sqlx::query_scalar(
        "SELECT max(event_seq) FROM user_events WHERE user_id = $1 AND conversation_id = $2 AND event_type = 'message.new'",
    )
    .bind(owner.0.0)
    .bind(chat.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert!(u64::try_from(message_cursor).unwrap() > cursor.0);
    // An ack that uses the latest message instead of the acknowledged cursor moves too far.
    let ack = world
        .receipts
        .ack_cursor(owner.0, owner.1, cursor)
        .await
        .unwrap();
    assert_eq!(ack.advanced_conversations, 0);
    assert_eq!(ack.receipts_emitted, 0);
    assert_eq!(world.positions(chat, owner).await, before);
    let ack = world
        .receipts
        .ack_cursor(
            owner.0,
            owner.1,
            EventSeq(message_cursor.try_into().unwrap()),
        )
        .await
        .unwrap();
    assert_eq!(ack.advanced_conversations, 1);
    assert_eq!(ack.receipts_emitted, 1);
    assert_eq!(world.positions(chat, owner).await, (before.0 + 1, before.1));
}

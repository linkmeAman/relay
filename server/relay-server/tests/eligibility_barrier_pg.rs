#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Eligibility barrier concurrency against PostgreSQL (ADR-065, BE-006).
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
            ContactStopReason::{self, Block},
            ContactStopsService, ConversationsService,
        },
        messaging::{ContentType, MessageBody, MessagingService, SendCommand},
        receipts::ReceiptsService,
        uow::EligibilityBarrier,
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

/// A stop pauses after writing its row, with its locks held.
const STOP_WRITTEN: i64 = 771;
const TRIGGERS: &str = "
    CREATE FUNCTION pause() RETURNS trigger LANGUAGE plpgsql AS $$
    BEGIN PERFORM pg_advisory_xact_lock_shared(TG_ARGV[0]::bigint); RETURN NULL; END $$;
    CREATE TRIGGER pause AFTER INSERT OR DELETE ON contact_stops
        FOR EACH ROW EXECUTE FUNCTION pause(771);
    CREATE TRIGGER pause AFTER UPDATE ON conversation_members
        FOR EACH STATEMENT EXECUTE FUNCTION pause(772);";

const PAUSED: &str = "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory'
    AND NOT granted AND classid = 0 AND objid::bigint = $1::text::bigint)";
/// Pair locks carry the namespace 0x524c in their high bits; `$1` is whether the lock is held.
const PAIR_LOCK: &str = "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory'
    AND classid::bigint >> 16 = 21068 AND granted = $1::text::boolean)";

#[derive(Clone, Copy)]
struct Person(UserId, DeviceId);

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

// The namespace distinguishes these waits from pair and test-trigger advisory locks.
const BARRIER_WAIT: &str = "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory'
    AND classid::bigint >> 16 = 21069 AND NOT granted AND mode = $1::text)";

async fn round(pool: PgPool) {
    let mut tx = pool.begin().await.unwrap();
    PgConversationRepository
        .lock_exclusive(&mut tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

async fn send_result(
    world: &World,
    from: Person,
    chat: ConversationId,
) -> Result<(), relay_server::modules::messaging::MessagingError> {
    let messaging = MessagingService::new(PgMessagingPorts::new(world.pool.clone()));
    let command = SendCommand {
        conversation_id: chat,
        client_message_id: ClientMessageId(Uuid::now_v7()),
        content_type: ContentType::TextPlain,
        body: MessageBody::new("hello".into()).unwrap(),
    };
    messaging.send(from.0, from.1, command).await.map(|_| ())
}

// Catches a missing barrier, including on idempotent create and remove.
#[tokio::test]
async fn round_blocks_each_stop_write_and_repeats_until_commit() {
    let (_c, world) = World::start().await;
    let [a, b] = world.people().await;
    for (creating, expected) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut tx = world.pool.begin().await.unwrap();
        PgConversationRepository
            .lock_exclusive(&mut tx)
            .await
            .unwrap();
        let change = spawn!(world, w => w.change(creating, a, b));
        world.until(BARRIER_WAIT, "ShareLock").await;
        tx.commit().await.unwrap();
        assert_eq!(done(change).await, expected);
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2",
        )
        .bind(a.0.0)
        .bind(b.0.0)
        .fetch_one(&world.pool)
        .await
        .unwrap();
        assert_eq!(count, if creating { 1 } else { 0 });
    }
}

// Catches a missing barrier and exclusive acquisition by stops on unrelated pairs.
#[tokio::test]
async fn stop_blocks_round_but_not_another_stop() {
    let (_c, world) = World::start().await;
    let [a, b, c, d] = world.people().await;
    let pause = world.hold(STOP_WRITTEN).await;
    let first = spawn!(world, w => w.create(a, b, Block));
    world.until(PAUSED, STOP_WRITTEN).await;
    // The second stop reaches the same trigger while the first still owns its locks.
    let second = spawn!(world, w => w.create(c, d, Block));
    world.until("SELECT count(*) >= 2 FROM pg_locks WHERE locktype = 'advisory' AND NOT granted AND classid = 0 AND objid::bigint = $1::text::bigint", STOP_WRITTEN).await;
    let saving = tokio::spawn(round(world.pool.clone()));
    world.until(BARRIER_WAIT, "ExclusiveLock").await;
    pause.commit().await.unwrap();
    assert!(done(first).await);
    assert!(done(second).await);
    done(saving).await;
}

// Catches accidentally taking the barrier in operations that do not change eligibility.
#[tokio::test]
async fn ordinary_chat_operations_continue_during_round() {
    let (_c, world) = World::start().await;
    let [a, b, c] = world.people().await;
    let chat = world.chat(a, b).await;
    let mut tx = world.pool.begin().await.unwrap();
    PgConversationRepository
        .lock_exclusive(&mut tx)
        .await
        .unwrap();
    bounded(world.send(b, chat, 1)).await;
    bounded(world.ack(a)).await;
    bounded(world.read(a, chat, 4)).await;
    let chats = ConversationsService::new(
        PgUnitOfWork::new(world.pool.clone()),
        PgConversationRepository,
        UuidV7Generator,
    );
    let users = UserService::new(PgUserRepository::new(world.pool.clone()));
    bounded(chats.open_direct(a.0, c.0, &users)).await.unwrap();
    assert_eq!(bounded(chats.list(a.0, 20)).await.unwrap().len(), 2);
    tx.commit().await.unwrap();
}

// Catches barrier-after-pair ordering: the queued round must not form a cycle with send and stop.
#[tokio::test]
async fn send_and_stop_in_both_orders_with_round_waiting_do_not_deadlock() {
    let (_c, world) = World::start().await;
    sqlx::raw_sql("CREATE TRIGGER pause_msg AFTER INSERT ON messages FOR EACH ROW EXECUTE FUNCTION pause(773)")
        .execute(&world.pool).await.unwrap();
    let [a, b] = world.people().await;
    let chat = world.chat(a, b).await;

    let pause = world.hold(773).await;
    let sending = spawn!(world, w => send_result(&w, b, chat));
    world.until(PAUSED, 773).await;
    let stopping = spawn!(world, w => w.create(a, b, Block));
    world.until(PAIR_LOCK, false).await;
    let saving = tokio::spawn(round(world.pool.clone()));
    world.until(BARRIER_WAIT, "ExclusiveLock").await;
    pause.commit().await.unwrap();
    assert!(done(sending).await.is_ok());
    assert!(done(stopping).await);
    done(saving).await;
    assert!(world.remove(a, b, Block).await);

    let pause = world.hold(STOP_WRITTEN).await;
    let stopping = spawn!(world, w => w.create(a, b, Block));
    world.until(PAUSED, STOP_WRITTEN).await;
    let saving = tokio::spawn(round(world.pool.clone()));
    world.until(BARRIER_WAIT, "ExclusiveLock").await;
    let sending = spawn!(world, w => send_result(&w, b, chat));
    world.until(PAIR_LOCK, false).await;
    pause.commit().await.unwrap();
    assert!(done(stopping).await);
    assert_eq!(
        done(sending).await,
        Err(relay_server::modules::messaging::MessagingError::NotFound)
    );
    done(saving).await;
}

#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Contact stop writer against real receipts on PostgreSQL (ADR-063, BE-006).
//! Every wait is a barrier seen in `pg_locks`. PostgreSQL ends a deadlock with an error, so
//! unwrapping each result also proves that there was none.

use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{
    ClientMessageId, ConversationId, DeviceId, EventSeq, SequenceNumber, UserId, UuidV7Generator,
};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgTx, PgUnitOfWork,
        conversations::PgConversationRepository,
        ports::{PgAuthPorts, PgMessagingPorts, PgReceiptsPorts},
        sync::PgSyncRepository,
        users::PgUserRepository,
    },
    modules::{
        auth::{
            AuthService, PasswordHasherPool, SessionKicker, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        conversations::{
            ContactStopReason::{self, Block, Ended},
            ContactStopsService, ConversationListing, ConversationsService,
        },
        devices::{InactiveCause, Platform},
        messaging::{ContentType, MessageBody, MessagingService, SendCommand},
        receipts::{ReceiptsError, ReceiptsService},
        sync::{EventType, SyncService},
        users::{Email, Handle, Password, UserService},
    },
};
use sqlx::{AssertSqlSafe, PgPool};
use std::{
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};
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
    stops: Arc<ContactStopsService<PgUnitOfWork, PgConversationRepository, PgUserRepository>>,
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
        let users = UserService::new(PgUserRepository::new(self.pool.clone()));
        let (chat, _) = chats.open_direct(me.0, peer.0, &users).await.unwrap();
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

async fn summary(world: &World, chat: ConversationId, viewer: Person) -> (i64, i64, i64) {
    let mut tx = world.pool.begin().await.unwrap();
    let row = PgConversationRepository
        .summary(&mut tx, chat, viewer.0)
        .await
        .unwrap()
        .unwrap();
    (
        row.peer_delivered_sequence.unwrap(),
        row.peer_read_sequence.unwrap(),
        row.last_read_sequence.unwrap(),
    )
}

async fn events(world: &World, viewer: Person, actor: Person, kind: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM user_events WHERE user_id = $1 AND actor_id = $2 AND event_type = $3",
    )
    .bind(viewer.0.0)
    .bind(actor.0.0)
    .bind(kind)
    .fetch_one(&world.pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn freezes_are_independent_and_last_until_the_last_reason_is_removed() {
    let (_c, world) = World::start().await;
    let [a, b] = world.people().await;
    let chat = world.chat(a, b).await;
    let prior_wakes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE user_id = $1 AND topic = 'wake'",
    )
    .bind(b.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    let prior_delivery = events(&world, b, a, "message.delivered").await;
    let prior_read = events(&world, b, a, "message.read").await;
    assert!(world.create(a, b, Block).await);
    assert!(world.create(a, b, Ended).await);
    let mut tx = world.pool.begin().await.unwrap();
    let rows = PgConversationRepository
        .page_for_user(&mut tx, b.0, 100, None)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, chat);
    assert_eq!(
        (rows[0].peer_delivered_sequence, rows[0].peer_read_sequence),
        (Some(3), Some(2))
    );
    tx.commit().await.unwrap();
    assert!(world.create(b, a, Block).await);
    world.ack(a).await;
    world.read(a, chat, 4).await;
    world.read(b, chat, 1).await;
    assert_eq!(world.positions(chat, a).await, (5, 4));
    assert_eq!(summary(&world, chat, b).await, (3, 2, 1));
    assert_eq!(summary(&world, chat, a).await, (0, 0, 4));
    assert_eq!(
        events(&world, b, a, "message.delivered").await,
        prior_delivery
    );
    assert_eq!(events(&world, b, a, "message.read").await, prior_read);
    let wakes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE user_id = $1 AND topic = 'wake'",
    )
    .bind(b.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(wakes, prior_wakes + 1);
    assert!(events(&world, a, a, "message.read").await >= 2);
    assert_eq!(events(&world, a, b, "message.read").await, 0);
    assert!(world.remove(a, b, Block).await);
    assert_eq!(summary(&world, chat, b).await, (3, 2, 1));
    // Seed a message that arrived despite the stop, to exercise receipts under `ended` alone.
    let message = Uuid::now_v7();
    sqlx::query("UPDATE conversation_counters SET last_sequence = 6 WHERE conversation_id = $1")
        .bind(chat.0)
        .execute(&world.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO messages (id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, body) VALUES ($1, $2, 6, $3, $4, $5, 'text/plain', '\\x6869')")
        .bind(message).bind(chat.0).bind(b.0.0).bind(b.1.0).bind(Uuid::now_v7())
        .execute(&world.pool).await.unwrap();
    let event_seq: i64 = sqlx::query_scalar("UPDATE user_event_counters SET last_event_seq = last_event_seq + 1 WHERE user_id = $1 RETURNING last_event_seq")
        .bind(a.0.0).fetch_one(&world.pool).await.unwrap();
    sqlx::query("INSERT INTO user_events (user_id, event_seq, event_type, conversation_id, message_id, sequence_number) VALUES ($1, $2, 'message.new', $3, $4, 6)")
        .bind(a.0.0).bind(event_seq).bind(chat.0).bind(message).execute(&world.pool).await.unwrap();
    world.ack(a).await;
    world.read(a, chat, 5).await;
    assert_eq!(world.positions(chat, a).await, (6, 5));
    assert_eq!(summary(&world, chat, b).await, (3, 2, 1));
    assert_eq!(
        events(&world, b, a, "message.delivered").await,
        prior_delivery
    );
    assert_eq!(events(&world, b, a, "message.read").await, prior_read);
    let wakes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE user_id = $1 AND topic = 'wake'",
    )
    .bind(b.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(wakes, prior_wakes + 1);
    assert!(world.remove(a, b, Ended).await);
    assert_eq!(summary(&world, chat, b).await, (6, 5, 1));
    assert_eq!(
        events(&world, b, a, "message.delivered").await,
        prior_delivery
    );
    assert_eq!(events(&world, b, a, "message.read").await, prior_read);
    world.read(a, chat, 6).await;
    assert_eq!(events(&world, b, a, "message.read").await, prior_read + 1);
    assert!(world.remove(b, a, Block).await);
    world.send(b, chat, 1).await;
    world.ack(a).await;
    assert_eq!(
        events(&world, b, a, "message.delivered").await,
        prior_delivery + 1
    );
    assert_eq!(summary(&world, chat, b).await, (7, 6, 1));
}

#[tokio::test]
async fn zero_freeze_and_one_ack_across_stopped_and_open_chats() {
    let (_c, world) = World::start().await;
    let [a, b, c] = world.people().await;
    let uow = PgUnitOfWork::new(world.pool.clone());
    let chats = ConversationsService::new(uow, PgConversationRepository, UuidV7Generator);
    let users = UserService::new(PgUserRepository::new(world.pool.clone()));
    let (stopped, _) = chats.open_direct(a.0, b.0, &users).await.unwrap();
    let (open, _) = chats.open_direct(a.0, c.0, &users).await.unwrap();
    world.send(b, stopped.id, 1).await;
    world.send(c, open.id, 1).await;
    assert!(world.create(a, b, Block).await);
    world.ack(a).await;
    world.read(a, stopped.id, 1).await;
    world.read(a, open.id, 1).await;
    assert_eq!(world.positions(stopped.id, a).await, (1, 1));
    assert_eq!(summary(&world, stopped.id, b).await, (0, 0, 0));
    assert_eq!(summary(&world, open.id, c).await.0, 1);
    assert_eq!(events(&world, b, a, "message.delivered").await, 0);
    assert_eq!(events(&world, b, a, "message.read").await, 0);
    assert_eq!(events(&world, c, a, "message.delivered").await, 1);
    assert_eq!(events(&world, c, a, "message.read").await, 1);
}

#[tokio::test]
async fn stop_and_receipt_order_decides_whether_the_whole_event_is_visible() {
    let (_c, world) = World::start().await;
    for kind in [Receipt::Ack, Receipt::Read] {
        for first in [STOP_WRITTEN, RECEIPT_MOVED] {
            let [a, b] = world.people().await;
            let chat = world.chat(a, b).await;
            let event_type = match kind {
                Receipt::Ack => "message.delivered",
                Receipt::Read => "message.read",
            };
            let before = events(&world, b, a, event_type).await;
            let pause = world.hold(first).await;
            let (stop, receipt) = if first == STOP_WRITTEN {
                let stop = spawn!(world, w => w.create(a, b, Block));
                world.until(PAUSED, first).await;
                (stop, spawn!(world, w => w.receipt(kind, a, chat)))
            } else {
                let receipt = spawn!(world, w => w.receipt(kind, a, chat));
                world.until(PAUSED, first).await;
                (spawn!(world, w => w.create(a, b, Block)), receipt)
            };
            world.until(WAITS_FOR_ROW, "conversation_members").await;
            pause.commit().await.unwrap();
            assert!(done(stop).await);
            done(receipt).await;
            assert_eq!(
                events(&world, b, a, event_type).await,
                before + i64::from(first == RECEIPT_MOVED)
            );
            let expected = match (kind, first == STOP_WRITTEN) {
                (Receipt::Ack, true) | (Receipt::Read, true) => (3, 2),
                (Receipt::Ack, false) => (5, 2),
                (Receipt::Read, false) => (3, 4),
            };
            let visible = summary(&world, chat, b).await;
            assert_eq!((visible.0, visible.1), expected);
        }
    }
}

#[tokio::test]
async fn replay_keeps_old_receipts_and_own_other_device_sees_new_read() {
    let (_c, world) = World::start().await;
    let [a, b] = world.people().await;
    let chat = world.chat(a, b).await;
    let second = DeviceId(Uuid::now_v7());
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(second.0)
        .bind(a.0.0)
        .execute(&world.pool)
        .await
        .unwrap();
    assert!(world.create(a, b, Block).await);
    world.read(a, chat, 4).await;
    let sync = SyncService::new(PgUnitOfWork::new(world.pool.clone()), PgSyncRepository);
    let replay = sync.page(b.0, EventSeq(0), 100).await.unwrap();
    assert!(replay.events.iter().any(|e| e.actor_id == Some(a.0)
        && e.event_type == EventType::MessageRead
        && e.sequence_number == Some(SequenceNumber(2))));
    assert!(!replay.events.iter().any(|e| e.actor_id == Some(a.0)
        && e.event_type == EventType::MessageRead
        && e.sequence_number == Some(SequenceNumber(4))));
    let own_replay = sync.page(a.0, EventSeq(0), 100).await.unwrap();
    assert!(own_replay.events.iter().any(|e| e.actor_id == Some(a.0)
        && e.event_type == EventType::MessageRead
        && e.sequence_number == Some(SequenceNumber(4))));
    world
        .receipts
        .mark_read(a.0, second, chat, SequenceNumber(4))
        .await
        .unwrap();
}

#[tokio::test]
async fn summary_uses_one_snapshot_during_stop_commit() {
    let (_c, world) = World::start().await;
    let [a, b] = world.people().await;
    let chat = world.chat(a, b).await;
    assert!(world.create(a, b, Block).await);
    world.ack(a).await;
    world.read(a, chat, 4).await;
    let pause = world.hold(STOP_WRITTEN).await;
    let stop = spawn!(world, w => w.create(a, b, Ended));
    world.until(PAUSED, STOP_WRITTEN).await;
    assert_eq!(summary(&world, chat, b).await, (3, 2, 0));
    pause.commit().await.unwrap();
    assert!(done(stop).await);
    assert!(world.remove(a, b, Block).await);
    let pause = world.hold(STOP_WRITTEN).await;
    let removal = spawn!(world, w => w.remove(a, b, Ended));
    world.until(PAUSED, STOP_WRITTEN).await;
    assert_eq!(summary(&world, chat, b).await, (3, 2, 0));
    pause.commit().await.unwrap();
    assert!(done(removal).await);
    assert_eq!(summary(&world, chat, b).await, (5, 4, 0));
}

#[tokio::test]
async fn summary_snapshot_cannot_mix_a_new_stop_with_new_positions() {
    let (_c, world) = World::start().await;
    let [a, b] = world.people().await;
    let chat = world.chat(a, b).await;
    let mut tx = world.pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE conversation_members IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO contact_stops (from_user, to_user, reason, frozen_delivered_sequence, frozen_read_sequence) VALUES ($1, $2, 'block', 3, 2)")
        .bind(a.0.0).bind(b.0.0).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE conversation_members SET last_delivered_sequence = 5, last_read_sequence = 4 WHERE conversation_id = $1 AND user_id = $2")
        .bind(chat.0).bind(a.0.0).execute(&mut *tx).await.unwrap();
    let reading = spawn!(world, w => summary(&w, chat, b));
    world.until("SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'relation' AND relation = $1::text::regclass AND NOT granted)", "conversation_members").await;
    tx.commit().await.unwrap();
    assert_eq!(done(reading).await, (3, 2, 0));
}

#[tokio::test]
async fn stop_without_positions_reports_zero() {
    let (_c, world) = World::start().await;
    let [a, b] = world.people().await;
    let chat = world.chat(a, b).await;
    assert!(world.create(a, b, Block).await);
    sqlx::query("UPDATE contact_stops SET frozen_delivered_sequence = NULL, frozen_read_sequence = NULL WHERE from_user = $1 AND to_user = $2")
        .bind(a.0.0).bind(b.0.0).execute(&world.pool).await.unwrap();
    assert_eq!(summary(&world, chat, b).await, (0, 0, 0));
}

#[derive(Clone, Default)]
struct Mail(Arc<Mutex<Vec<OutgoingEmail>>>);
impl EmailSender for Mail {
    async fn send(&self, message: OutgoingEmail) -> Result<(), EmailError> {
        self.0.lock().unwrap().push(message);
        Ok(())
    }
}
#[derive(Clone)]
struct Kicker;
impl SessionKicker for Kicker {
    fn kick_session(&self, _: relay_domain::SessionId) {}
    fn kick_family(&self, _: relay_server::modules::auth::SessionFamily) {}
    fn kick_device(&self, _: DeviceId) {}
    fn kick_user(&self, _: UserId) {}
}

#[tokio::test]
async fn stopped_ack_and_password_reset_serialize_in_both_orders() {
    for ack_first in [true, false] {
        let (_c, world) = World::start().await;
        let mail = Mail::default();
        let key = AsymmetricKeyPair::<V4>::generate().unwrap();
        let auth = Arc::new(AuthService::new(
            PgAuthPorts::new(world.pool.clone(), mail.clone(), Kicker),
            PasswordHasherPool::new(2),
            TokenKeyring::new("k1".into(), vec![("k1".into(), key.secret)]).unwrap(),
            "https://relay.example".into(),
        ));
        let email = "reset@example.com";
        auth.register(
            Handle::parse("reset_user").unwrap(),
            Email::parse(email).unwrap(),
            Password::parse("valid password").unwrap(),
        )
        .await
        .unwrap();
        auth.flush_email().await;
        let verify = mail
            .0
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .subject
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned();
        auth.verify_email(email, &verify, "valid password", None)
            .await
            .unwrap();
        let login = auth
            .login(
                Handle::parse("reset_user").unwrap(),
                Password::parse("valid password").unwrap(),
                Platform::Android,
                None,
            )
            .await
            .unwrap();
        let a = Person(login.user_id, login.device_id);
        let [b] = world.people().await;
        let _chat = world.chat(a, b).await;
        assert!(world.create(a, b, Block).await);
        sqlx::query("UPDATE email_codes SET created_at = created_at - interval '1 hour'")
            .execute(&world.pool)
            .await
            .unwrap();
        auth.request_password_reset(email).await.unwrap();
        auth.flush_email().await;
        let code = mail
            .0
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m.subject == "Reset your Relay password")
            .unwrap()
            .text_body
            .lines()
            .next()
            .unwrap()
            .to_owned();
        sqlx::raw_sql("CREATE FUNCTION pause_device() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN PERFORM pg_advisory_xact_lock_shared(773); RETURN NEW; END $$;
            CREATE TRIGGER pause_ack AFTER UPDATE OF acked_event_seq ON devices FOR EACH ROW EXECUTE FUNCTION pause_device();
            CREATE TRIGGER pause_reset AFTER UPDATE OF revoked_at ON devices FOR EACH ROW EXECUTE FUNCTION pause_device();")
            .execute(&world.pool).await.unwrap();
        let head: i64 =
            sqlx::query_scalar("SELECT last_event_seq FROM user_event_counters WHERE user_id = $1")
                .bind(a.0.0)
                .fetch_one(&world.pool)
                .await
                .unwrap();
        let pause = world.hold(773).await;
        let start_ack = || {
            let w = world.clone();
            tokio::spawn(
                async move { w.receipts.ack_cursor(a.0, a.1, EventSeq(head as u64)).await },
            )
        };
        let start_reset = || {
            let auth = auth.clone();
            let code = code.clone();
            tokio::spawn(async move {
                auth.confirm_password_reset(
                    email,
                    &code,
                    Password::parse("new valid password").unwrap(),
                )
                .await
            })
        };
        let (ack, reset) = if ack_first {
            let ack = start_ack();
            world.until(PAUSED, 773).await;
            (ack, start_reset())
        } else {
            let reset = start_reset();
            world.until(PAUSED, 773).await;
            (start_ack(), reset)
        };
        world.until(WAITS_FOR_ROW, "devices").await;
        pause.commit().await.unwrap();
        let ack = done(ack).await;
        done(reset).await.unwrap();
        if ack_first {
            assert_eq!(ack.unwrap().receipts_emitted, 0);
        } else {
            assert_eq!(
                ack,
                Err(ReceiptsError::Inactive(InactiveCause::DeviceRevoked))
            );
        }
    }
}

#[tokio::test]
async fn the_other_persons_receipts_still_reach_the_creator() {
    let (_c, world) = World::start().await;
    let [a, b] = world.people().await;
    let chat = world.chat(a, b).await;
    world.send(a, chat, 1).await;
    assert!(world.create(a, b, Block).await);
    world.ack(b).await;
    assert_eq!(events(&world, a, b, "message.delivered").await, 1);
    world.read(b, chat, 1).await;
    assert_eq!(events(&world, a, b, "message.read").await, 1);
    assert_eq!(summary(&world, chat, a).await.1, 1);
}

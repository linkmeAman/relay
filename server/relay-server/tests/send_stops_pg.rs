#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Message sending against contact stops, account deletion, auth, and receipts on PostgreSQL
//! (`ADR-063`, `BE-006`). Every wait is a barrier observed in `pg_locks` / `pg_stat_activity`,
//! never a sleep.

#[path = "common/database.rs"]
mod database;

mod common;

use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{
    ClientMessageId, ConversationId, DeviceId, EventSeq, SequenceNumber, SessionId, UserId,
    UuidV7Generator,
};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgTx, PgUnitOfWork,
        conversations::PgConversationRepository,
        outbox::PgOutboxWriter,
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
            ContactStopRepository, ContactStopsService, ConversationsService,
        },
        devices::Platform,
        messaging::{ContentType, MessageBody, MessagingError, MessagingService, SendCommand},
        receipts::ReceiptsService,
        sync::SyncService,
        users::{Email, Handle, Password, UserService},
    },
};
use sqlx::{AssertSqlSafe, PgPool};
use std::{
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::task::JoinHandle;
use uuid::Uuid;

const WAITS_FOR_ROW: &str = "SELECT EXISTS (
    SELECT 1 FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) waiting JOIN (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) queued USING (pid)
    WHERE waiting.locktype = 'transactionid' AND NOT waiting.granted
      AND queued.locktype = 'tuple' AND queued.granted AND queued.relation = $1::text::regclass)";
const WAITS_FOR_INSERT: &str = "SELECT EXISTS (
    SELECT 1
    FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) waiting
    JOIN (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) wrel ON wrel.pid = waiting.pid
    JOIN (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) holder ON holder.locktype = 'transactionid'
        AND holder.granted
        AND holder.transactionid = waiting.transactionid
    JOIN (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) hrel ON hrel.pid = holder.pid
    WHERE waiting.locktype = 'transactionid' AND NOT waiting.granted
      AND wrel.locktype = 'relation' AND wrel.granted
      AND wrel.mode = 'RowExclusiveLock' AND wrel.relation = $1::text::regclass
      AND hrel.locktype = 'relation' AND hrel.granted
      AND hrel.mode = 'RowExclusiveLock' AND hrel.relation = $1::text::regclass)";
const PAUSED: &str = "SELECT EXISTS (SELECT 1 FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) AS scoped_locks WHERE locktype = 'advisory'
    AND NOT granted AND classid = 0 AND objid::bigint = $1::text::bigint)";
const PAIR_LOCK: &str = "SELECT EXISTS (SELECT 1 FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) AS scoped_locks WHERE locktype = 'advisory'
    AND classid::bigint >> 16 = 21068 AND granted = $1::text::boolean)";
const PAIR_WAIT_COUNT: &str = "SELECT count(*) >= $1::text::bigint FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) AS scoped_locks
    WHERE locktype = 'advisory' AND classid::bigint >> 16 = 21068 AND NOT granted";

#[derive(Clone, Copy)]
struct Person(UserId, DeviceId);

#[derive(Clone, Default)]
struct RecordingEmailSender {
    messages: Arc<Mutex<Vec<OutgoingEmail>>>,
}

impl EmailSender for RecordingEmailSender {
    async fn send(&self, msg: OutgoingEmail) -> Result<(), EmailError> {
        self.messages.lock().unwrap().push(msg);
        Ok(())
    }
}

impl RecordingEmailSender {
    fn last_verify_code(&self) -> String {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m.subject.ends_with("is your Relay code"))
            .unwrap()
            .subject
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    }

    fn last_reset_code(&self) -> String {
        self.messages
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
            .to_owned()
    }
}

#[derive(Clone, Default)]
struct NoopKicker;

impl SessionKicker for NoopKicker {
    fn kick_session(&self, _: SessionId) {}
    fn kick_family(&self, _: relay_server::modules::auth::SessionFamily) {}
    fn kick_device(&self, _: DeviceId) {}
    fn kick_user(&self, _: UserId) {}
}

#[derive(Clone)]
struct World {
    pool: PgPool,
    email: RecordingEmailSender,
    auth: Arc<AuthService<PgAuthPorts<RecordingEmailSender, NoopKicker>>>,
    stops: Arc<
        ContactStopsService<
            PgUnitOfWork,
            PgConversationRepository,
            PgUserRepository,
            PgSyncRepository,
            PgOutboxWriter,
        >,
    >,
    messaging: Arc<MessagingService<PgMessagingPorts>>,
    receipts: Arc<ReceiptsService<PgReceiptsPorts>>,
}

impl World {
    async fn start() -> (database::Guard, Self) {
        let (container, url) = database::start().await;
        let cfg =
            DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
        let pool = postgres::connect_pool(&cfg).await.unwrap();
        postgres::run_migrations(&pool).await.unwrap();
        sqlx::raw_sql(
            "CREATE FUNCTION pause() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN PERFORM pg_advisory_xact_lock_shared(TG_ARGV[0]::bigint); RETURN NULL; END $$;",
        )
        .execute(&pool)
        .await
        .unwrap();

        let email = RecordingEmailSender::default();
        let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
        let keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret)]).unwrap();
        let auth = Arc::new(AuthService::new(
            PgAuthPorts::new(pool.clone(), email.clone(), NoopKicker),
            PasswordHasherPool::new(2),
            keys,
            "https://relay.example".into(),
        ));
        let world = Self {
            email,
            auth,
            stops: Arc::new(ContactStopsService::new(
                PgUnitOfWork::new(pool.clone()),
                PgConversationRepository,
                UserService::new(PgUserRepository::new(pool.clone())),
                SyncService::new(PgUnitOfWork::new(pool.clone()), PgSyncRepository),
                PgOutboxWriter,
            )),
            messaging: Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone()))),
            receipts: Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone()))),
            pool,
        };
        (container, world)
    }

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

    async fn verified_auth_person(&self, tag: &str) -> (Person, String) {
        let handle_str = format!("u_{tag}");
        let email_str = format!("{tag}@example.com");
        self.auth
            .register(
                Handle::parse(&handle_str).unwrap(),
                Email::parse(&email_str).unwrap(),
                Password::parse("valid password").unwrap(),
            )
            .await
            .unwrap();
        self.auth.flush_email().await;
        self.auth
            .verify_email(
                &email_str,
                &self.email.last_verify_code(),
                "valid password",
                None,
            )
            .await
            .unwrap();
        let login = self
            .auth
            .login(
                Handle::parse(&handle_str).unwrap(),
                Password::parse("valid password").unwrap(),
                Platform::Android,
                None,
            )
            .await
            .unwrap();
        (Person(login.user_id, login.device_id), login.refresh_token)
    }

    async fn open_chat(&self, a: Person, b: Person) -> ConversationId {
        self.open_chat_outcome(a, b).await.0
    }

    async fn open_chat_outcome(&self, a: Person, b: Person) -> (ConversationId, bool) {
        let chats = ConversationsService::new(
            PgUnitOfWork::new(self.pool.clone()),
            PgConversationRepository,
            UuidV7Generator,
        );
        let users = UserService::new(PgUserRepository::new(self.pool.clone()));
        let (chat, created) = chats.open_direct(a.0, b.0, &users).await.unwrap();
        (chat.id, created)
    }

    fn cmd(conversation_id: ConversationId, key: ClientMessageId, text: &str) -> SendCommand {
        SendCommand {
            conversation_id,
            client_message_id: key,
            content_type: ContentType::TextPlain,
            body: MessageBody::new(text.into()).unwrap(),
        }
    }

    async fn send_ok(&self, from: Person, chat: ConversationId, text: &str) -> u64 {
        self.messaging
            .send(
                from.0,
                from.1,
                Self::cmd(chat, ClientMessageId(Uuid::now_v7()), text),
            )
            .await
            .unwrap()
            .sequence_number
            .0
    }

    async fn send_with_key(
        &self,
        from: Person,
        chat: ConversationId,
        key: ClientMessageId,
        text: &str,
    ) -> Result<relay_server::modules::messaging::SendOutcome, MessagingError> {
        self.messaging
            .send(from.0, from.1, Self::cmd(chat, key, text))
            .await
    }

    async fn create_stop(&self, from: Person, to: Person, reason: ContactStopReason) -> bool {
        self.stops.create(from.0, to.0, reason).await.unwrap()
    }

    async fn remove_stop(&self, from: Person, to: Person, reason: ContactStopReason) -> bool {
        self.stops.remove(from.0, to.0, reason).await.unwrap()
    }

    async fn ack_all(&self, me: Person) {
        let head: i64 =
            sqlx::query_scalar("SELECT last_event_seq FROM user_event_counters WHERE user_id = $1")
                .bind(me.0.0)
                .fetch_one(&self.pool)
                .await
                .unwrap();
        self.receipts
            .ack_cursor(me.0, me.1, EventSeq(head.try_into().unwrap()))
            .await
            .unwrap();
    }

    async fn effects(&self, chat: ConversationId, a: Person, b: Person) -> [i64; 5] {
        let row: Vec<i64> = sqlx::query_scalar(
            "SELECT ARRAY[
                (SELECT count(*) FROM messages WHERE conversation_id = $1),
                (SELECT last_sequence FROM conversation_counters WHERE conversation_id = $1),
                (SELECT count(*) FROM user_events WHERE conversation_id = $1),
                (SELECT coalesce(sum(last_event_seq), 0)::bigint FROM user_event_counters WHERE user_id IN ($2, $3)),
                (SELECT count(*) FROM outbox_events WHERE user_id IN ($2, $3))]",
        )
        .bind(chat.0)
        .bind(a.0.0)
        .bind(b.0.0)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        row.try_into().unwrap()
    }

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

    async fn deadlock_count(&self) -> i64 {
        sqlx::query_scalar(
            "SELECT deadlocks FROM pg_stat_database WHERE datname = current_database()",
        )
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }
}

async fn bounded<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), work)
        .await
        .expect("must not hang")
}

async fn done<T>(task: JoinHandle<T>) -> T {
    bounded(task).await.unwrap()
}

macro_rules! spawn {
    ($world:expr, $w:ident => $work:expr) => {{
        let $w = $world.clone();
        tokio::spawn(async move { $work.await })
    }};
}

#[tokio::test]
async fn stop_and_send_wait_at_pair_lock_in_both_orders() {
    let (_c, world) = World::start().await;
    sqlx::raw_sql(
        "CREATE TRIGGER pause_stop AFTER INSERT ON contact_stops
            FOR EACH ROW EXECUTE FUNCTION pause(781);
         CREATE TRIGGER pause_msg AFTER INSERT ON messages
            FOR EACH ROW EXECUTE FUNCTION pause(782);",
    )
    .execute(&world.pool)
    .await
    .unwrap();

    // 1. Stop first, send second: send waits at pair lock and is refused without writing anything.
    let [user_a, user_b] = world.people().await;
    let chat = world.open_chat(user_a, user_b).await;
    let [msgs, seq, events, seqs, outbox] = world.effects(chat, user_a, user_b).await;

    let pause = world.hold(781).await;
    let stop = spawn!(world, w => w.create_stop(user_a, user_b, Block));
    world.until(PAUSED, 781).await;
    let send = spawn!(world, w =>
        w.send_with_key(user_b, chat, ClientMessageId(Uuid::now_v7()), "blocked")
    );
    world.until(PAIR_LOCK, false).await;
    pause.commit().await.unwrap();
    assert!(done(stop).await);
    assert_eq!(done(send).await, Err(MessagingError::NotFound));
    // The stop adds one owner event and wake; the refused send adds nothing.
    assert_eq!(
        world.effects(chat, user_a, user_b).await,
        [msgs, seq, events + 1, seqs + 1, outbox + 1]
    );

    // 2. Send first, stop second: stop waits at pair lock and the first send delivers completely.
    let [user_c, user_d] = world.people().await;
    let chat2 = world.open_chat(user_c, user_d).await;
    let [msgs_before, seq_before, ev_before, seqs_before, out_before] =
        world.effects(chat2, user_c, user_d).await;

    let pause = world.hold(782).await;
    let first_key = ClientMessageId(Uuid::now_v7());
    let first_send = spawn!(world, w => w.send_with_key(user_c, chat2, first_key, "delivered"));
    world.until(PAUSED, 782).await;
    let late_stop = spawn!(world, w => w.create_stop(user_d, user_c, Block));
    world.until(PAIR_LOCK, false).await;
    pause.commit().await.unwrap();

    let outcome = done(first_send).await.unwrap();
    assert_eq!(outcome.sequence_number, SequenceNumber(1));
    assert!(!outcome.duplicate);
    assert!(done(late_stop).await);
    // The stop adds one owner event and wake alongside the accepted send.
    assert_eq!(
        world.effects(chat2, user_c, user_d).await,
        [
            msgs_before + 1,
            seq_before + 1,
            ev_before + 3,
            seqs_before + 3,
            out_before + 4,
        ]
    );
    assert_eq!(
        world
            .send_with_key(user_c, chat2, ClientMessageId(Uuid::now_v7()), "after")
            .await,
        Err(MessagingError::NotFound)
    );
    assert_eq!(world.deadlock_count().await, 0);
}

#[tokio::test]
async fn both_directions_reasons_reciprocal_and_gapless_after_removal() {
    let (_c, world) = World::start().await;
    let [user_a, user_b] = world.people().await;
    let chat = world.open_chat(user_a, user_b).await;
    assert_eq!(world.send_ok(user_a, chat, "first").await, 1);

    let reused_key = ClientMessageId(Uuid::now_v7());

    // Block in one direction stops both sides; removing restores, then Ended stops both sides.
    for reason in [Block, Ended] {
        assert!(world.create_stop(user_a, user_b, reason).await);
        assert_eq!(
            world.send_with_key(user_a, chat, reused_key, "held").await,
            Err(MessagingError::NotFound)
        );
        assert_eq!(
            world
                .send_with_key(user_b, chat, ClientMessageId(Uuid::now_v7()), "peer")
                .await,
            Err(MessagingError::NotFound)
        );
        assert!(world.remove_stop(user_a, user_b, reason).await);
    }

    // Reciprocal and combined reasons remain independent until the very last stop is gone.
    assert!(world.create_stop(user_a, user_b, Block).await);
    assert!(world.create_stop(user_a, user_b, Ended).await);
    assert!(world.create_stop(user_b, user_a, Block).await);

    assert!(world.remove_stop(user_a, user_b, Block).await);
    assert_eq!(
        world.send_with_key(user_a, chat, reused_key, "held").await,
        Err(MessagingError::NotFound)
    );
    assert!(world.remove_stop(user_a, user_b, Ended).await);
    assert_eq!(
        world.send_with_key(user_b, chat, reused_key, "held").await,
        Err(MessagingError::NotFound)
    );
    assert!(world.remove_stop(user_b, user_a, Block).await);

    // Same refused client_message_id succeeds now and gets the next gapless sequence (#2).
    let accepted = world
        .send_with_key(user_a, chat, reused_key, "held")
        .await
        .unwrap();
    assert!(!accepted.duplicate);
    assert_eq!(accepted.sequence_number, SequenceNumber(2));

    let seqs: Vec<i64> = sqlx::query_scalar(
        "SELECT sequence_number FROM messages WHERE conversation_id = $1 ORDER BY sequence_number",
    )
    .bind(chat.0)
    .fetch_all(&world.pool)
    .await
    .unwrap();
    assert_eq!(seqs, vec![1, 2]);
}

#[tokio::test]
async fn accepted_retry_conflict_and_concurrent_identical_sends_during_stop() {
    let (_c, world) = World::start().await;
    sqlx::raw_sql(
        "CREATE TRIGGER pause_msg AFTER INSERT ON messages
            FOR EACH ROW EXECUTE FUNCTION pause(783);",
    )
    .execute(&world.pool)
    .await
    .unwrap();

    let [user_a, user_b, user_c] = world.people().await;
    let chat_ab = world.open_chat(user_a, user_b).await;
    let chat_ac = world.open_chat(user_a, user_c).await;

    let key = ClientMessageId(Uuid::now_v7());
    let first = world
        .send_with_key(user_a, chat_ab, key, "hello")
        .await
        .unwrap();
    assert!(world.create_stop(user_b, user_a, Block).await);
    let snapshot = world.effects(chat_ab, user_a, user_b).await;

    // Identical retry during a stop -> accepted duplicate; changed payload -> conflict.
    let retry = world
        .send_with_key(user_a, chat_ab, key, "hello")
        .await
        .unwrap();
    assert!(retry.duplicate);
    assert_eq!(retry.message_id, first.message_id);
    assert_eq!(retry.sequence_number, SequenceNumber(1));
    assert_eq!(
        world.send_with_key(user_a, chat_ab, key, "changed").await,
        Err(MessagingError::IdempotencyConflict)
    );
    assert_eq!(
        world.send_with_key(user_a, chat_ac, key, "hello").await,
        Err(MessagingError::IdempotencyConflict)
    );
    assert_eq!(world.effects(chat_ab, user_a, user_b).await, snapshot);

    // Two identical sends at the same time -> one message.
    assert!(world.remove_stop(user_b, user_a, Block).await);
    let race_key = ClientMessageId(Uuid::now_v7());
    let pause = world.hold(783).await;
    let s1 = spawn!(world, w => w.send_with_key(user_a, chat_ab, race_key, "concurrent"));
    world.until(PAUSED, 783).await;
    let s2 = spawn!(world, w => w.send_with_key(user_a, chat_ab, race_key, "concurrent"));
    world.until(PAIR_LOCK, false).await;
    pause.commit().await.unwrap();

    let o1 = done(s1).await.unwrap();
    let o2 = done(s2).await.unwrap();
    assert_eq!(o1.message_id, o2.message_id);
    assert_eq!(o1.sequence_number, SequenceNumber(2));
    assert_eq!(o2.sequence_number, SequenceNumber(2));
    assert_ne!(o1.duplicate, o2.duplicate);

    // Queue a real stop between two identical sends: first is accepted, stop is applied,
    // second misses the initial lookup, waits behind the stop, and is answered as an accepted
    // duplicate from the second lookup under the pair lock.
    let race_key_2 = ClientMessageId(Uuid::now_v7());
    let pause = world.hold(783).await;
    let s1 = spawn!(world, w => w.send_with_key(user_a, chat_ab, race_key_2, "queued-stop"));
    world.until(PAUSED, 783).await;
    let queued_stop = spawn!(world, w => w.create_stop(user_b, user_a, Block));
    world.until(PAIR_WAIT_COUNT, 1).await;
    let s2 = spawn!(world, w => w.send_with_key(user_a, chat_ab, race_key_2, "queued-stop"));
    world.until(PAIR_WAIT_COUNT, 2).await;
    pause.commit().await.unwrap();

    let o1 = done(s1).await.unwrap();
    assert!(!o1.duplicate);
    assert_eq!(o1.sequence_number, SequenceNumber(3));
    assert!(done(queued_stop).await);
    let o2 = done(s2).await.unwrap();
    assert!(o2.duplicate);
    assert_eq!(o2.message_id, o1.message_id);
    assert_eq!(o2.sequence_number, SequenceNumber(3));
    assert_eq!(
        world
            .send_with_key(user_a, chat_ab, ClientMessageId(Uuid::now_v7()), "after")
            .await,
        Err(MessagingError::NotFound)
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM messages WHERE conversation_id = $1")
        .bind(chat_ab.0)
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!(count, 3);
}

#[tokio::test]
async fn same_key_in_two_chats_with_one_stopped_or_both_open() {
    let (_c, world) = World::start().await;
    sqlx::raw_sql(
        "CREATE TRIGGER pause_msg AFTER INSERT ON messages
            FOR EACH ROW EXECUTE FUNCTION pause(784);",
    )
    .execute(&world.pool)
    .await
    .unwrap();

    let [user_a, user_b, user_c, user_d] = world.people().await;
    let chat_open = world.open_chat(user_a, user_b).await;
    let chat_stopped = world.open_chat(user_a, user_c).await;
    let chat_open_2 = world.open_chat(user_a, user_d).await;
    assert!(world.create_stop(user_c, user_a, Block).await);

    // 1. Open chat inserts and pauses; stopped chat runs concurrently without waiting on the other
    // pair lock and refuses; open chat commits cleanly.
    let key1 = ClientMessageId(Uuid::now_v7());
    let pause = world.hold(784).await;
    let open_send = spawn!(world, w => w.send_with_key(user_a, chat_open, key1, "same"));
    world.until(PAUSED, 784).await;
    let stopped_res = bounded(world.send_with_key(user_a, chat_stopped, key1, "same")).await;
    assert_eq!(stopped_res, Err(MessagingError::NotFound));
    pause.commit().await.unwrap();
    assert_eq!(
        done(open_send).await.unwrap().sequence_number,
        SequenceNumber(1)
    );

    // 2. First lookup misses while open_send is uncommitted, then stopped_send waits at its
    // pair lock until open_send commits; the second lookup under the pair lock finds the
    // committed message and conflicts before checking stops.
    let key_race = ClientMessageId(Uuid::now_v7());
    let pause = world.hold(784).await;
    let open_send = spawn!(world, w => w.send_with_key(user_a, chat_open, key_race, "second-hit"));
    world.until(PAUSED, 784).await;
    let mut blocker = world.pool.begin().await.unwrap();
    PgConversationRepository
        .lock_pair(&mut blocker, user_a.0, user_c.0)
        .await
        .unwrap();
    let stopped_send =
        spawn!(world, w => w.send_with_key(user_a, chat_stopped, key_race, "second-hit"));
    world.until(PAIR_LOCK, false).await;
    pause.commit().await.unwrap();
    assert_eq!(
        done(open_send).await.unwrap().sequence_number,
        SequenceNumber(2)
    );
    blocker.rollback().await.unwrap();
    assert_eq!(
        done(stopped_send).await,
        Err(MessagingError::IdempotencyConflict)
    );

    // 3. Two open chats with the same key at the same time: unique key conflict rolls back the
    // loser's counter increment.
    let key2 = ClientMessageId(Uuid::now_v7());
    let pause = world.hold(784).await;
    let winner = spawn!(world, w => w.send_with_key(user_a, chat_open, key2, "shared"));
    world.until(PAUSED, 784).await;
    let loser = spawn!(world, w => w.send_with_key(user_a, chat_open_2, key2, "shared"));
    world.until(WAITS_FOR_INSERT, "messages").await;
    pause.commit().await.unwrap();
    assert_eq!(
        done(winner).await.unwrap().sequence_number,
        SequenceNumber(3)
    );
    assert_eq!(done(loser).await, Err(MessagingError::IdempotencyConflict));

    let loser_seq: i64 = sqlx::query_scalar(
        "SELECT last_sequence FROM conversation_counters WHERE conversation_id = $1",
    )
    .bind(chat_open_2.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(loser_seq, 0);
    let stopped_msgs: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE conversation_id = $1")
            .bind(chat_stopped.0)
            .fetch_one(&world.pool)
            .await
            .unwrap();
    assert_eq!(stopped_msgs, 0);
}

#[tokio::test]
async fn account_deletion_against_send_in_both_orders() {
    let (_c, world) = World::start().await;
    sqlx::raw_sql(
        "CREATE TRIGGER pause_msg AFTER INSERT ON messages
            FOR EACH ROW EXECUTE FUNCTION pause(785);",
    )
    .execute(&world.pool)
    .await
    .unwrap();

    // Test both orders for both sender deletion and peer deletion.
    for delete_sender in [true, false] {
        // Order A: deletion starts first (uncommitted); send waits on users row and is refused.
        let [sender, peer] = world.people().await;
        let chat = world.open_chat(sender, peer).await;
        let target = if delete_sender { sender } else { peer };
        let baseline = world.effects(chat, sender, peer).await;

        let mut del_tx = world.pool.begin().await.unwrap();
        common::delete_user(&mut *del_tx, target.0).await.unwrap();
        let late_send = spawn!(world, w =>
            w.send_with_key(sender, chat, ClientMessageId(Uuid::now_v7()), "after-del")
        );
        world.until(WAITS_FOR_ROW, "users").await;
        del_tx.commit().await.unwrap();
        assert_eq!(done(late_send).await, Err(MessagingError::NotFound));
        assert_eq!(world.effects(chat, sender, peer).await, baseline);

        // Order B: send holds users FOR SHARE and pauses; deletion waits on users row and commits
        // only after send finishes completely.
        let [sender2, peer2] = world.people().await;
        let chat2 = world.open_chat(sender2, peer2).await;
        let target2 = if delete_sender { sender2 } else { peer2 };
        let [msgs_b, seq_b, ev_b, seqs_b, out_b] = world.effects(chat2, sender2, peer2).await;

        let pause = world.hold(785).await;
        let first_send = spawn!(world, w =>
            w.send_with_key(sender2, chat2, ClientMessageId(Uuid::now_v7()), "before-del")
        );
        world.until(PAUSED, 785).await;
        let pool = world.pool.clone();
        let deletion = tokio::spawn(async move {
            common::delete_user(&pool, target2.0).await.unwrap();
        });
        world.until(WAITS_FOR_ROW, "users").await;
        pause.commit().await.unwrap();
        assert_eq!(
            done(first_send).await.unwrap().sequence_number,
            SequenceNumber(1)
        );
        done(deletion).await;
        assert_eq!(
            world.effects(chat2, sender2, peer2).await,
            [msgs_b + 1, seq_b + 1, ev_b + 2, seqs_b + 2, out_b + 3]
        );
        assert_eq!(
            world
                .send_with_key(sender2, chat2, ClientMessageId(Uuid::now_v7()), "too-late")
                .await,
            Err(MessagingError::NotFound)
        );
    }
    assert_eq!(world.deadlock_count().await, 0);
}

#[tokio::test]
async fn send_against_refresh_and_password_reset_in_both_orders_without_deadlock() {
    let (_c, world) = World::start().await;
    sqlx::raw_sql(
        "CREATE FUNCTION pause_session_rotate() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF NEW.rotated_at IS NOT NULL AND OLD.rotated_at IS NULL THEN
                 PERFORM pg_advisory_xact_lock_shared(786);
             END IF;
             RETURN NEW;
         END $$;
         CREATE TRIGGER pause_session_rotate AFTER UPDATE ON sessions
             FOR EACH ROW EXECUTE FUNCTION pause_session_rotate();
         CREATE FUNCTION pause_auth_code_consume() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF NEW.used_at IS NOT NULL AND OLD.used_at IS NULL THEN
                 PERFORM pg_advisory_xact_lock_shared(787);
             END IF;
             RETURN NEW;
         END $$;
         CREATE TRIGGER pause_auth_code_consume AFTER UPDATE OF used_at ON email_codes
             FOR EACH ROW EXECUTE FUNCTION pause_auth_code_consume();
         CREATE TRIGGER pause_msg AFTER INSERT ON messages
             FOR EACH ROW EXECUTE FUNCTION pause(788);",
    )
    .execute(&world.pool)
    .await
    .unwrap();

    let (sender, mut refresh_tok) = world.verified_auth_person("sender").await;
    let (peer, _) = world.verified_auth_person("peer").await;
    let chat = world.open_chat(sender, peer).await;

    // 1a. Refresh first (holds devices FOR UPDATE), send second (waits on devices FK KEY SHARE).
    let pause = world.hold(786).await;
    let tok = refresh_tok.clone();
    let refresh = spawn!(world, w => w.auth.refresh(&tok));
    world.until(PAUSED, 786).await;
    let send = spawn!(world, w =>
        w.send_with_key(sender, chat, ClientMessageId(Uuid::now_v7()), "vs-refresh-1")
    );
    world.until(WAITS_FOR_ROW, "devices").await;
    pause.commit().await.unwrap();
    refresh_tok = done(refresh).await.unwrap().refresh_token;
    assert_eq!(done(send).await.unwrap().sequence_number, SequenceNumber(1));

    // 1b. Send first (holds devices FK KEY SHARE), refresh second (waits on devices FOR UPDATE).
    let pause = world.hold(788).await;
    let send = spawn!(world, w =>
        w.send_with_key(sender, chat, ClientMessageId(Uuid::now_v7()), "vs-refresh-2")
    );
    world.until(PAUSED, 788).await;
    let tok = refresh_tok.clone();
    let refresh = spawn!(world, w => w.auth.refresh(&tok));
    world.until(WAITS_FOR_ROW, "devices").await;
    pause.commit().await.unwrap();
    assert_eq!(done(send).await.unwrap().sequence_number, SequenceNumber(2));
    let _ = done(refresh).await.unwrap();

    // 2a. Password reset first (holds users FOR NO KEY UPDATE), send second (waits on users FOR SHARE).
    sqlx::query("UPDATE email_codes SET created_at = created_at - interval '1 hour'")
        .execute(&world.pool)
        .await
        .unwrap();
    world
        .auth
        .request_password_reset("sender@example.com")
        .await
        .unwrap();
    world.auth.flush_email().await;
    let code1 = world.email.last_reset_code();

    let pause = world.hold(787).await;
    let reset = spawn!(world, w => w.auth.confirm_password_reset(
        "sender@example.com",
        &code1,
        Password::parse("valid password").unwrap(),
    ));
    world.until(PAUSED, 787).await;
    let send = spawn!(world, w =>
        w.send_with_key(sender, chat, ClientMessageId(Uuid::now_v7()), "vs-reset-1")
    );
    world.until(WAITS_FOR_ROW, "users").await;
    pause.commit().await.unwrap();
    done(reset).await.unwrap();
    assert_eq!(done(send).await.unwrap().sequence_number, SequenceNumber(3));

    // 2b. Send first (holds users FOR SHARE and devices KEY SHARE), password reset second
    // (waits on users FOR NO KEY UPDATE before locking devices FOR UPDATE).
    for target_email in ["sender@example.com", "peer@example.com"] {
        sqlx::query("UPDATE email_codes SET created_at = created_at - interval '1 hour'")
            .execute(&world.pool)
            .await
            .unwrap();
        world
            .auth
            .request_password_reset(target_email)
            .await
            .unwrap();
        world.auth.flush_email().await;
        let code = world.email.last_reset_code();

        let pause = world.hold(788).await;
        let send = spawn!(world, w =>
            w.send_with_key(sender, chat, ClientMessageId(Uuid::now_v7()), "vs-reset-2")
        );
        world.until(PAUSED, 788).await;
        let reset = spawn!(world, w => w.auth.confirm_password_reset(
            target_email,
            &code,
            Password::parse("valid password").unwrap(),
        ));
        world.until(WAITS_FOR_ROW, "users").await;
        pause.commit().await.unwrap();
        assert!(done(send).await.is_ok());
        done(reset).await.unwrap();
    }

    assert_eq!(world.deadlock_count().await, 0);
}

#[tokio::test]
async fn send_against_ack_and_read_finish_in_both_orders() {
    let (_c, world) = World::start().await;
    sqlx::raw_sql(
        "CREATE TRIGGER pause_send_push AFTER INSERT ON outbox_events
            FOR EACH ROW WHEN (NEW.topic = 'push') EXECUTE FUNCTION pause(789);
         CREATE TRIGGER pause_receipt_ev AFTER INSERT ON user_events
            FOR EACH ROW WHEN (NEW.event_type IN ('message.delivered', 'message.read'))
            EXECUTE FUNCTION pause(790);",
    )
    .execute(&world.pool)
    .await
    .unwrap();

    let [user_a, user_b] = world.people().await;
    let chat = world.open_chat(user_a, user_b).await;
    assert_eq!(world.send_ok(user_a, chat, "m1").await, 1);
    world.ack_all(user_b).await;
    world
        .receipts
        .mark_read(user_b.0, user_b.1, chat, SequenceNumber(1))
        .await
        .unwrap();

    // 1. Send first (paused at push outbox, holding user_event_counters) vs ack.
    assert_eq!(world.send_ok(user_a, chat, "m2").await, 2);
    let pause = world.hold(789).await;
    let send = spawn!(world, w => w.send_ok(user_a, chat, "m3"));
    world.until(PAUSED, 789).await;
    let ack = spawn!(world, w => w.ack_all(user_b));
    world.until(WAITS_FOR_INSERT, "user_event_counters").await;
    pause.commit().await.unwrap();
    assert_eq!(done(send).await, 3);
    done(ack).await;

    // 2. Send first (paused at push outbox, holding user_event_counters) vs read.
    let pause = world.hold(789).await;
    let send = spawn!(world, w => w.send_ok(user_a, chat, "m4"));
    world.until(PAUSED, 789).await;
    let read =
        spawn!(world, w => w.receipts.mark_read(user_b.0, user_b.1, chat, SequenceNumber(3)));
    world.until(WAITS_FOR_INSERT, "user_event_counters").await;
    pause.commit().await.unwrap();
    assert_eq!(done(send).await, 4);
    assert!(done(read).await.unwrap().advanced);

    // 3. Ack first (paused at message.delivered event) vs send.
    let pause = world.hold(790).await;
    let ack = spawn!(world, w => w.ack_all(user_b));
    world.until(PAUSED, 790).await;
    let send = spawn!(world, w => w.send_ok(user_a, chat, "m5"));
    world.until(WAITS_FOR_INSERT, "user_event_counters").await;
    pause.commit().await.unwrap();
    done(ack).await;
    assert_eq!(done(send).await, 5);

    // 4. Read first (paused at message.read event) vs send.
    let pause = world.hold(790).await;
    let read =
        spawn!(world, w => w.receipts.mark_read(user_b.0, user_b.1, chat, SequenceNumber(5)));
    world.until(PAUSED, 790).await;
    let send = spawn!(world, w => w.send_ok(user_a, chat, "m6"));
    world.until(WAITS_FOR_INSERT, "user_event_counters").await;
    pause.commit().await.unwrap();
    assert!(done(read).await.unwrap().advanced);
    assert_eq!(done(send).await, 6);
    assert_eq!(world.deadlock_count().await, 0);

    // Stored effects must all exist (not dropped by triggers).
    assert_eq!(
        world.effects(chat, user_a, user_b).await,
        [6, 6, 21, 21, 27]
    );
    let push_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE user_id = $1 AND topic = 'push'",
    )
    .bind(user_b.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(push_count, 6);
    let delivered_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_events WHERE user_id = $1 AND event_type = 'message.delivered'",
    )
    .bind(user_a.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(delivered_count, 3);
    let read_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_events WHERE user_id = $1 AND event_type = 'message.read'",
    )
    .bind(user_a.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(read_count, 3);
    let positions: (i64, i64) = sqlx::query_as(
        "SELECT last_delivered_sequence, last_read_sequence FROM conversation_members
         WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(chat.0)
    .bind(user_b.0.0)
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert_eq!(positions, (4, 5));
}

#[tokio::test]
async fn two_sends_of_one_person_to_two_people_do_not_wait_for_each_other() {
    let (_c, world) = World::start().await;
    let [sender, peer_1, peer_2] = world.people().await;
    let chat_1 = world.open_chat(sender, peer_1).await;
    let chat_2 = world.open_chat(sender, peer_2).await;

    sqlx::raw_sql(AssertSqlSafe(format!(
        "CREATE TRIGGER pause_chat_1 AFTER INSERT ON messages
         FOR EACH ROW WHEN (NEW.conversation_id = '{}') EXECUTE FUNCTION pause(791);",
        chat_1.0
    )))
    .execute(&world.pool)
    .await
    .unwrap();

    // First send holds pair_lock(sender, peer_1), users(sender) FOR SHARE, users(peer_1) FOR SHARE,
    // conversation_counters(chat_1), and devices(sender) FK KEY SHARE.
    let pause = world.hold(791).await;
    let first = spawn!(world, w => w.send_ok(sender, chat_1, "to-peer-1"));
    world.until(PAUSED, 791).await;

    // Second send by the same sender and device to peer_2 must finish completely while the first
    // send is still paused.
    assert_eq!(bounded(world.send_ok(sender, chat_2, "to-peer-2")).await, 1);

    pause.commit().await.unwrap();
    assert_eq!(done(first).await, 1);
}

#[tokio::test]
async fn send_against_open_direct_same_pair_and_shared_person_both_finish() {
    let (_c, world) = World::start().await;
    sqlx::raw_sql(
        "CREATE TRIGGER pause_send_msg AFTER INSERT ON messages
            FOR EACH ROW EXECUTE FUNCTION pause(792);
         CREATE TRIGGER pause_open_conv AFTER INSERT ON conversations
            FOR EACH ROW EXECUTE FUNCTION pause(793);",
    )
    .execute(&world.pool)
    .await
    .unwrap();

    let [user_a, user_b, user_c, user_d] = world.people().await;
    let chat_ab = world.open_chat(user_a, user_b).await;

    // 1. Same pair: open_direct hits find_direct without waiting on send's pair/user locks.
    let pause = world.hold(792).await;
    let send = spawn!(world, w => w.send_ok(user_a, chat_ab, "same-pair"));
    world.until(PAUSED, 792).await;
    let (opened_id, created) = bounded(world.open_chat_outcome(user_a, user_b)).await;
    assert_eq!(opened_id, chat_ab);
    assert!(!created);
    pause.commit().await.unwrap();
    assert_eq!(done(send).await, 1);

    // 2a. Shared person (send first): open_direct(A, C) waits on users(A), then both finish.
    let pause = world.hold(792).await;
    let send = spawn!(world, w => w.send_ok(user_a, chat_ab, "shared-send-first"));
    world.until(PAUSED, 792).await;
    let open = spawn!(world, w => w.open_chat_outcome(user_a, user_c));
    world.until(WAITS_FOR_ROW, "users").await;
    pause.commit().await.unwrap();
    assert_eq!(done(send).await, 2);
    let (_chat_ac, created) = done(open).await;
    assert!(created);

    // 2b. Shared person (open_direct first): send waits on users(A), then both finish.
    let pause = world.hold(793).await;
    let open = spawn!(world, w => w.open_chat_outcome(user_a, user_d));
    world.until(PAUSED, 793).await;
    let send = spawn!(world, w => w.send_ok(user_a, chat_ab, "shared-open-first"));
    world.until(WAITS_FOR_ROW, "users").await;
    pause.commit().await.unwrap();
    let (_chat_ad, created) = done(open).await;
    assert!(created);
    assert_eq!(done(send).await, 3);
    assert_eq!(world.deadlock_count().await, 0);
}

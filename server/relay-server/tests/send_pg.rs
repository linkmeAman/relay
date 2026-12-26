#![allow(clippy::unwrap_used, clippy::expect_used)]
use relay_domain::{
    ClientMessageId, ConversationId, DeviceId, SystemClock, UserId, UuidV7Generator,
};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgTx, PgUnitOfWork, conversations::PgConversationRepository,
        messaging::PgMessageRepository, outbox::PgOutboxWriter, sync::PgSyncRepository,
        users::PgUserRepository,
    },
    modules::{
        messaging::{
            ContentType, MessageBody, MessagingError, MessagingPorts, MessagingService, SendCommand,
        },
        users::UserService,
    },
};
use sqlx::PgPool;
use std::{sync::Arc, time::Duration};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

struct Ports {
    uow: PgUnitOfWork,
    messages: PgMessageRepository,
    conversations: PgConversationRepository,
    users: UserService<PgUserRepository, PgTx>,
    sync: PgSyncRepository,
    outbox: PgOutboxWriter,
    ids: UuidV7Generator,
    clock: SystemClock,
}
impl MessagingPorts for Ports {
    type Uow = PgUnitOfWork;
    type Messages = PgMessageRepository;
    type Conversations = PgConversationRepository;
    type Users = PgUserRepository;
    type Sync = PgSyncRepository;
    type Outbox = PgOutboxWriter;
    type Ids = UuidV7Generator;
    type Clock = SystemClock;
    fn uow(&self) -> &Self::Uow {
        &self.uow
    }
    fn messages(&self) -> &Self::Messages {
        &self.messages
    }
    fn conversations(&self) -> &Self::Conversations {
        &self.conversations
    }
    fn users(&self) -> &UserService<Self::Users, PgTx> {
        &self.users
    }
    fn sync(&self) -> &Self::Sync {
        &self.sync
    }
    fn outbox(&self) -> &Self::Outbox {
        &self.outbox
    }
    fn ids(&self) -> &Self::Ids {
        &self.ids
    }
    fn clock(&self) -> &Self::Clock {
        &self.clock
    }
}
fn command(conversation_id: ConversationId) -> SendCommand {
    SendCommand {
        conversation_id,
        client_message_id: ClientMessageId(Uuid::now_v7()),
        content_type: ContentType::TextPlain,
        body: MessageBody::new("hello".into()).unwrap(),
    }
}
type Service = Arc<MessagingService<Ports>>;
type Fixture = (
    ContainerAsync<Postgres>,
    PgPool,
    [UserId; 3],
    DeviceId,
    ConversationId,
    Service,
);
/// Alice with one device, Bob in her conversation and an outsider.
async fn fixture() -> Fixture {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.unwrap(),
        container.get_host_port_ipv4(5432).await.unwrap()
    );
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let alice = UserId(Uuid::now_v7());
    let bob = UserId(Uuid::now_v7());
    let outsider = UserId(Uuid::now_v7());
    let device = DeviceId(Uuid::now_v7());
    let conversation = ConversationId(Uuid::now_v7());
    for (id, handle) in [(alice, "alice_1"), (bob, "bob_1"), (outsider, "outsider")] {
        sqlx::query(
            "INSERT INTO users (id, handle, email, password_hash) VALUES ($1, $2, $3, 'hash')",
        )
        .bind(id.0)
        .bind(handle)
        .bind(format!("{handle}@example.com"))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(device.0)
        .bind(alice.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', 'test')")
        .bind(conversation.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversation_counters (conversation_id) VALUES ($1)")
        .bind(conversation.0)
        .execute(&pool)
        .await
        .unwrap();
    for user in [alice, bob] {
        sqlx::query("INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2)")
            .bind(conversation.0)
            .bind(user.0)
            .execute(&pool)
            .await
            .unwrap();
    }
    let service = Arc::new(MessagingService::new(Ports {
        uow: PgUnitOfWork::new(pool.clone()),
        messages: PgMessageRepository,
        conversations: PgConversationRepository,
        users: UserService::new(PgUserRepository::new(pool.clone())),
        sync: PgSyncRepository,
        outbox: PgOutboxWriter,
        ids: UuidV7Generator,
        clock: SystemClock,
    }));
    let users = [alice, bob, outsider];
    (container, pool, users, device, conversation, service)
}
#[tokio::test]
async fn send_is_atomic_idempotent_and_gapless_under_concurrency() {
    let (_container, pool, [alice, bob, outsider], device, conversation, service) = fixture().await;
    let first = command(conversation);
    let accepted = service.send(alice, device, first.clone()).await.unwrap();
    assert_eq!(accepted.sequence_number.0, 1);
    let retry = service.send(alice, device, first.clone()).await.unwrap();
    assert!(retry.duplicate);
    assert_eq!(retry.message_id, accepted.message_id);
    let mut changed = first;
    changed.body = MessageBody::new("changed".into()).unwrap();
    assert_eq!(
        service.send(alice, device, changed).await,
        Err(MessagingError::IdempotencyConflict)
    );
    assert_eq!(
        service.send(outsider, device, command(conversation)).await,
        Err(MessagingError::NotFound)
    );
    for (query, expected) in [
        ("SELECT count(*) FROM messages", 1),
        ("SELECT count(*) FROM user_events", 2),
        ("SELECT count(*) FROM outbox_events", 3),
    ] {
        let count: i64 = sqlx::query_scalar(query).fetch_one(&pool).await.unwrap();
        assert_eq!(count, expected);
    }
    let rows: Vec<(String, Uuid, serde_json::Value)> =
        sqlx::query_as("SELECT topic, user_id, payload FROM outbox_events ORDER BY topic, user_id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let mut expected = vec![
        (
            "wake".to_string(),
            alice.0,
            serde_json::json!({"event_head": 1}),
        ),
        (
            "wake".to_string(),
            bob.0,
            serde_json::json!({"event_head": 1}),
        ),
        (
            "push".to_string(),
            bob.0,
            serde_json::json!({"event_head": 1}),
        ),
    ];
    expected.sort_by_key(|row| (row.0.clone(), row.1));
    assert_eq!(rows, expected);
    let concurrent_conversation = ConversationId(Uuid::now_v7());
    sqlx::query(
        "INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', 'parallel')",
    )
    .bind(concurrent_conversation.0)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO conversation_counters (conversation_id) VALUES ($1)")
        .bind(concurrent_conversation.0)
        .execute(&pool)
        .await
        .unwrap();
    for user in [alice, bob] {
        sqlx::query("INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2)")
            .bind(concurrent_conversation.0)
            .bind(user.0)
            .execute(&pool)
            .await
            .unwrap();
    }
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..100 {
        let service = service.clone();
        tasks.spawn(async move {
            service
                .send(alice, device, command(concurrent_conversation))
                .await
                .unwrap()
                .sequence_number
                .0
        });
    }
    let mut seqs = Vec::new();
    while let Some(result) = tasks.join_next().await {
        seqs.push(result.unwrap());
    }
    seqs.sort_unstable();
    assert_eq!(seqs, (1..=100).collect::<Vec<_>>());
}

/// Counts messages, events, outbox rows, Bob's `message.new` events and his push jobs, then both
/// sequence counters.
async fn send_effects(pool: &PgPool, bob: UserId) -> Vec<i64> {
    sqlx::query_scalar(
        "SELECT ARRAY[
             (SELECT count(*) FROM messages),
             (SELECT count(*) FROM user_events),
             (SELECT count(*) FROM outbox_events),
             (SELECT count(*) FROM user_events WHERE user_id = $1 AND event_type = 'message.new'),
             (SELECT count(*) FROM outbox_events WHERE user_id = $1 AND topic = 'push'),
             (SELECT coalesce(sum(last_sequence), 0)::bigint FROM conversation_counters),
             (SELECT coalesce(sum(last_event_seq), 0)::bigint FROM user_event_counters)]",
    )
    .bind(bob.0)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A send commits its message, events and push job together or not at all (BE-005, ADR-059).
/// Catches: a push job or message committed on its own, visible early, or doubled per device.
#[tokio::test]
async fn send_and_its_push_job_commit_together_or_not_at_all() {
    let (_container, pool, [alice, bob, _], device, conversation, service) = fixture().await;
    let nothing = [0; 7];
    let one_send = [1, 2, 3, 1, 1, 1, 2];
    sqlx::query(
        "INSERT INTO devices (id, user_id, platform) VALUES ($1, $3, 'ios'), ($2, $3, 'ios')",
    )
    .bind(Uuid::now_v7())
    .bind(Uuid::now_v7())
    .bind(bob.0)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::raw_sql(
        "CREATE FUNCTION fail_send() RETURNS trigger LANGUAGE plpgsql AS
         $$ BEGIN RAISE EXCEPTION 'injected fault'; END $$;
         CREATE FUNCTION hold_send() RETURNS trigger LANGUAGE plpgsql AS
         $$ BEGIN PERFORM pg_advisory_xact_lock(59); RETURN NULL; END $$;",
    )
    .execute(&pool)
    .await
    .unwrap();

    let cmd = command(conversation);
    for trigger in [
        // The message and its events are written; the first outbox row fails.
        "CREATE TRIGGER fault BEFORE INSERT ON outbox_events
         FOR EACH ROW EXECUTE FUNCTION fail_send()",
        // Deferred, so every write succeeds and the commit itself fails.
        "CREATE CONSTRAINT TRIGGER fault AFTER INSERT ON outbox_events DEFERRABLE
         INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION fail_send()",
    ] {
        sqlx::query(trigger).execute(&pool).await.unwrap();
        assert!(
            matches!(
                service.send(alice, device, cmd.clone()).await,
                Err(MessagingError::Storage(_))
            ),
            "{trigger}"
        );
        assert_eq!(send_effects(&pool, bob).await, nothing, "{trigger}");
        sqlx::query("DROP TRIGGER fault ON outbox_events")
            .execute(&pool)
            .await
            .unwrap();
    }

    // The retry of the same message is held inside its commit: nothing is visible outside.
    sqlx::query(
        "CREATE CONSTRAINT TRIGGER hold AFTER INSERT ON outbox_events DEFERRABLE
         INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION hold_send()",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(59)")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let (sender, held) = (service.clone(), cmd.clone());
    let send = tokio::spawn(async move { sender.send(alice, device, held).await });
    // Hang detector only; the lock is the synchronization.
    tokio::time::timeout(Duration::from_secs(60), async {
        while !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory' AND NOT granted)",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the send must reach its commit");
    assert_eq!(send_effects(&pool, bob).await, nothing, "before commit");
    blocker.rollback().await.unwrap();
    assert!(!send.await.unwrap().unwrap().duplicate);
    assert_eq!(send_effects(&pool, bob).await, one_send);

    // One push job for the recipient, not one per device, and none for a repeat.
    let repeat = service.send(alice, device, cmd).await.unwrap();
    assert!(repeat.duplicate);
    assert_eq!(send_effects(&pool, bob).await, one_send);
}

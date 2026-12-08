#![allow(clippy::unwrap_used, clippy::expect_used)]
use relay_domain::{
    ClientMessageId, ConversationId, DeviceId, SystemClock, UserId, UuidV7Generator,
};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository,
        messaging::PgMessageRepository, outbox::PgOutboxWriter, sync::PgSyncRepository,
    },
    modules::messaging::{
        ContentType, MessageBody, MessagingError, MessagingPorts, MessagingService, SendCommand,
    },
};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

struct Ports {
    uow: PgUnitOfWork,
    messages: PgMessageRepository,
    conversations: PgConversationRepository,
    sync: PgSyncRepository,
    outbox: PgOutboxWriter,
    ids: UuidV7Generator,
    clock: SystemClock,
}
impl MessagingPorts for Ports {
    type Uow = PgUnitOfWork;
    type Messages = PgMessageRepository;
    type Conversations = PgConversationRepository;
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
#[tokio::test]
async fn send_is_atomic_idempotent_and_gapless_under_concurrency() {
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
    let service = std::sync::Arc::new(MessagingService::new(Ports {
        uow: PgUnitOfWork::new(pool.clone()),
        messages: PgMessageRepository,
        conversations: PgConversationRepository,
        sync: PgSyncRepository,
        outbox: PgOutboxWriter,
        ids: UuidV7Generator,
        clock: SystemClock,
    }));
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

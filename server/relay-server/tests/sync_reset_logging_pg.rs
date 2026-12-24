//! One test, alone in this file on purpose. Cargo runs each file as its own process, and `tracing`
//! caches per process whether a callsite is of interest. If another test's thread without a
//! subscriber is the first to reach the `warn!` after this test has installed its own, the callsite
//! is cached as "never" and this test captures nothing.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_domain::{ConversationId, EventSeq, MessageId, SequenceNumber, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{self, PgUnitOfWork, sync::PgSyncRepository},
    modules::{
        sync::{EventType, NewUserEvent, SyncError, SyncRepository, SyncService},
        uow::UnitOfWork,
    },
    telemetry::RedactingMakeWriter,
};
use sqlx::PgPool;
use std::{
    io,
    sync::{Arc, Mutex},
};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

const UNKNOWN_TYPE: &str = "future.secret.event";

async fn setup_db() -> (ContainerAsync<Postgres>, PgPool) {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let db_url = format!("postgres://postgres:postgres@{host}:{port}/postgres");
    let config = DatabaseConfig::from_env(|key| match key {
        "RELAY_DATABASE_URL" => Some(db_url.clone()),
        _ => None,
    })
    .unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    (container, pool)
}

async fn insert_user(pool: &PgPool, handle: &str, email: &str) -> UserId {
    let user_id = UserId(Uuid::now_v7());
    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(user_id.0)
    .bind(handle)
    .bind(email)
    .bind("$argon2id$v=19$m=19456,t=2,p=1$salt$hash")
    .execute(pool)
    .await
    .unwrap();
    user_id
}

/// Commits a good event through the real append path.
async fn commit_good(pool: &PgPool, user: UserId) -> EventSeq {
    let uow = PgUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.unwrap();
    let seq = SyncService::new(uow.clone(), PgSyncRepository)
        .append(
            &mut tx,
            user,
            NewUserEvent {
                event_type: EventType::MessageNew,
                conversation_id: Some(ConversationId(Uuid::now_v7())),
                message_id: Some(MessageId(Uuid::now_v7())),
                sequence_number: Some(SequenceNumber(1)),
                actor_id: None,
            },
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    seq
}

/// Commits an event of a type that this server does not know, as a newer writer would.
async fn commit_unknown_type(pool: &PgPool, user: UserId) -> EventSeq {
    let uow = PgUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.unwrap();
    let seq = PgSyncRepository
        .next_event_seq(&mut tx, user)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO user_events (user_id, event_seq, event_type, conversation_id)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(user.0)
    .bind(i64::try_from(seq.0).unwrap())
    .bind(UNKNOWN_TYPE)
    .bind(Uuid::now_v7())
    .execute(&mut *tx)
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();
    seq
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl io::Write for Captured {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// SEC-001: the stored type and the conversation stay out of the logs. The exact fields prove that
/// nothing else, like a device, is added.
#[tokio::test]
async fn page_reset_logs_only_the_user_the_sequence_and_a_fixed_reason() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_log", "alice.log@example.com").await;
    commit_good(&pool, alice).await;
    commit_unknown_type(&pool, alice).await;
    let conversation: Uuid = sqlx::query_scalar(
        "SELECT conversation_id FROM user_events WHERE user_id = $1 AND event_seq = 2",
    )
    .bind(alice.0)
    .fetch_one(&pool)
    .await
    .unwrap();

    let logs = Captured::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_writer(RedactingMakeWriter::new(move || writer.clone()))
        .finish();
    let guard = tracing::dispatcher::set_default(&tracing::Dispatch::new(subscriber));
    let service = SyncService::new(PgUnitOfWork::new(pool.clone()), PgSyncRepository);
    assert_eq!(
        service.page(alice, EventSeq(0), 100).await,
        Err(SyncError::ResetRequired { head: EventSeq(2) })
    );
    drop(guard);

    let captured = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(!captured.contains(UNKNOWN_TYPE), "{captured}");
    assert!(!captured.contains(&conversation.to_string()), "{captured}");
    let decisions: Vec<serde_json::Value> = captured
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|line| line["target"] == "relay_server::modules::sync::service")
        .collect();
    assert_eq!(decisions.len(), 1, "{captured}");
    assert_eq!(decisions[0]["level"], "WARN");
    let mut fields = decisions[0]["fields"].as_object().unwrap().clone();
    assert!(fields.remove("message").is_some());
    assert_eq!(
        serde_json::Value::Object(fields),
        serde_json::json!({
            "user_id": alice.to_string(),
            "event_seq": 2,
            "reason": "unknown_event_type",
        })
    );

    pool.close().await;
}

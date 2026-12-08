#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_server::{config::DatabaseConfig, infrastructure::postgres};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

#[tokio::test]
async fn chat_schema_enforces_constraints() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let url = format!("postgres://postgres:postgres@{host}:{port}/postgres");
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();

    let user = Uuid::now_v7();
    let device = Uuid::now_v7();
    let conversation = Uuid::now_v7();
    let key = format!("{}:{}", user, Uuid::now_v7());
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'alice', 'alice@example.com', 'hash')").bind(user).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(device)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', $2)")
        .bind(conversation)
        .bind(&key)
        .execute(&pool)
        .await
        .unwrap();
    let duplicate =
        sqlx::query("INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', $2)")
            .bind(Uuid::now_v7())
            .bind(&key)
            .execute(&pool)
            .await
            .unwrap_err();
    assert_eq!(
        duplicate.as_database_error().unwrap().code().as_deref(),
        Some("23505")
    );
    let missing = sqlx::query("INSERT INTO conversations (id, kind) VALUES ($1, 'direct')")
        .bind(Uuid::now_v7())
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(
        missing.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );

    let client_id = Uuid::now_v7();
    let insert = "INSERT INTO messages (id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, body) VALUES ($1, $2, $3, $4, $5, $6, 'text/plain', $7)";
    sqlx::query(insert)
        .bind(Uuid::now_v7())
        .bind(conversation)
        .bind(1_i64)
        .bind(user)
        .bind(device)
        .bind(client_id)
        .bind(b"hello".as_slice())
        .execute(&pool)
        .await
        .unwrap();
    for (seq, client) in [(1_i64, Uuid::now_v7()), (2, client_id)] {
        let error = sqlx::query(insert)
            .bind(Uuid::now_v7())
            .bind(conversation)
            .bind(seq)
            .bind(user)
            .bind(device)
            .bind(client)
            .bind(b"hello".as_slice())
            .execute(&pool)
            .await
            .unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some("23505")
        );
    }
    let columns: Vec<String> = sqlx::query_scalar("SELECT column_name::text FROM information_schema.columns WHERE table_schema = current_schema() AND table_name = 'messages'").fetch_all(&pool).await.unwrap();
    assert!(columns.iter().any(|c| c == "parked_at"));
    assert!(columns.iter().any(|c| c == "parked_by"));
    assert!(!columns.iter().any(|c| c == "deleted_at"));
    for expected in 1_i64..=2 {
        let seq: i64 = sqlx::query_scalar("INSERT INTO user_event_counters (user_id, last_event_seq) VALUES ($1, 1) ON CONFLICT (user_id) DO UPDATE SET last_event_seq = user_event_counters.last_event_seq + 1 RETURNING last_event_seq").bind(user).fetch_one(&pool).await.unwrap();
        assert_eq!(seq, expected);
    }
    let error = sqlx::query(
        "INSERT INTO outbox_events (topic, user_id, payload) VALUES ('other', $1, '{}')",
    )
    .bind(user)
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );
    let index: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE schemaname = current_schema() AND tablename = 'outbox_events' AND indexname = 'outbox_pending')").fetch_one(&pool).await.unwrap();
    assert!(index);
}

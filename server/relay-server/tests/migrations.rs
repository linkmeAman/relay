#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "common/database.rs"]
mod database;

use std::collections::{BTreeMap, BTreeSet};

use relay_server::{config::DatabaseConfig, infrastructure::postgres};
use serde_json::{Value, json};
use sqlx::Row;

use uuid::Uuid;

#[tokio::test]
async fn identity_migration_schema_constraints_and_idempotency() {
    let (_container, db_url) = database::start().await;

    let db_config = DatabaseConfig::from_env(|key| match key {
        "RELAY_DATABASE_URL" => Some(db_url.clone()),
        _ => None,
    })
    .unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    let migrator = sqlx::migrate::Migrator {
        migrations: postgres::MIGRATOR
            .migrations
            .iter()
            .filter(|migration| migration.version == 1)
            .cloned()
            .collect(),
        ..sqlx::migrate::Migrator::DEFAULT
    };

    // First run applies 0001_identity.sql.
    migrator.run(&pool).await.unwrap();

    // Second run is a no-op (BE-041).
    migrator.run(&pool).await.unwrap();

    // Assert exact tables exist (including _sqlx_migrations, excluding user_event_counters).
    let tables: BTreeSet<String> = sqlx::query(
        "SELECT table_name
           FROM information_schema.tables
          WHERE table_schema = 'public'",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .into_iter()
    .map(|row| row.get::<String, _>("table_name"))
    .collect();

    for expected in ["users", "devices", "sessions", "email_tokens"] {
        assert!(
            tables.contains(expected),
            "missing table {expected}; found {tables:?}"
        );
    }
    assert!(
        !tables.contains("user_event_counters"),
        "user_event_counters must not be created in C1"
    );

    // Assert expected columns, types, nullability, and absence of UUID DB defaults.
    let rows = sqlx::query(
        "SELECT table_name, column_name, data_type, is_nullable, column_default
           FROM information_schema.columns
          WHERE table_schema = 'public'
            AND table_name IN ('users', 'devices', 'sessions', 'email_tokens')",
    )
    .fetch_all(&pool)
    .await
    .unwrap();

    let mut columns: BTreeMap<(&'static str, String), (String, String, Option<String>)> =
        BTreeMap::new();
    for row in rows {
        let table_name: String = row.get("table_name");
        let table = match table_name.as_str() {
            "users" => "users",
            "devices" => "devices",
            "sessions" => "sessions",
            "email_tokens" => "email_tokens",
            _ => continue,
        };
        let column_name: String = row.get("column_name");
        let data_type: String = row.get("data_type");
        let is_nullable: String = row.get("is_nullable");
        let column_default: Option<String> = row.get("column_default");
        columns.insert(
            (table, column_name),
            (data_type, is_nullable, column_default),
        );
    }

    let expected_columns: &[(&str, &str, &str, &str, bool)] = &[
        // (table, column, data_type, is_nullable, has_default)
        ("users", "id", "uuid", "NO", false),
        ("users", "handle", "text", "NO", false),
        ("users", "email", "text", "NO", false),
        (
            "users",
            "email_verified_at",
            "timestamp with time zone",
            "YES",
            false,
        ),
        ("users", "password_hash", "text", "NO", false),
        (
            "users",
            "created_at",
            "timestamp with time zone",
            "NO",
            true,
        ),
        (
            "users",
            "deleted_at",
            "timestamp with time zone",
            "YES",
            false,
        ),
        ("devices", "id", "uuid", "NO", false),
        ("devices", "user_id", "uuid", "NO", false),
        ("devices", "platform", "text", "NO", false),
        ("devices", "name", "text", "YES", false),
        ("devices", "push_provider", "text", "YES", false),
        ("devices", "push_token", "text", "YES", false),
        ("devices", "acked_event_seq", "bigint", "NO", true),
        (
            "devices",
            "created_at",
            "timestamp with time zone",
            "NO",
            true,
        ),
        (
            "devices",
            "last_seen_at",
            "timestamp with time zone",
            "YES",
            false,
        ),
        (
            "devices",
            "revoked_at",
            "timestamp with time zone",
            "YES",
            false,
        ),
        ("sessions", "id", "uuid", "NO", false),
        ("sessions", "device_id", "uuid", "NO", false),
        ("sessions", "family_id", "uuid", "NO", false),
        ("sessions", "refresh_token_hash", "bytea", "NO", false),
        (
            "sessions",
            "expires_at",
            "timestamp with time zone",
            "NO",
            false,
        ),
        (
            "sessions",
            "rotated_at",
            "timestamp with time zone",
            "YES",
            false,
        ),
        (
            "sessions",
            "revoked_at",
            "timestamp with time zone",
            "YES",
            false,
        ),
        (
            "sessions",
            "created_at",
            "timestamp with time zone",
            "NO",
            true,
        ),
        ("email_tokens", "id", "uuid", "NO", false),
        ("email_tokens", "user_id", "uuid", "NO", false),
        ("email_tokens", "purpose", "text", "NO", false),
        ("email_tokens", "token_hash", "bytea", "NO", false),
        (
            "email_tokens",
            "expires_at",
            "timestamp with time zone",
            "NO",
            false,
        ),
        (
            "email_tokens",
            "used_at",
            "timestamp with time zone",
            "YES",
            false,
        ),
        (
            "email_tokens",
            "created_at",
            "timestamp with time zone",
            "NO",
            true,
        ),
    ];

    for &(table, col, expected_type, expected_nullable, expect_default) in expected_columns {
        assert!(
            columns.contains_key(&(table, col.to_owned())),
            "missing column {table}.{col}"
        );
        let (data_type, is_nullable, default) = &columns[&(table, col.to_owned())];
        assert_eq!(data_type, expected_type, "{table}.{col} data_type");
        assert_eq!(is_nullable, expected_nullable, "{table}.{col} is_nullable");
        assert_eq!(
            default.is_some(),
            expect_default,
            "{table}.{col} default mismatch: {default:?}"
        );
    }

    // Assert indexes exist: unique lower(email) on users, family_id on sessions.
    let lower_email_idx = sqlx::query(
        "SELECT indexdef
           FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'users'",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .into_iter()
    .map(|row| row.get::<String, _>("indexdef"))
    .collect::<Vec<_>>();
    assert!(
        lower_email_idx
            .iter()
            .any(|def| def.contains("UNIQUE") && def.contains("lower(email)")),
        "missing unique index on lower(email): {lower_email_idx:?}"
    );

    let session_idx = sqlx::query(
        "SELECT indexdef
           FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'sessions'",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .into_iter()
    .map(|row| row.get::<String, _>("indexdef"))
    .collect::<Vec<_>>();
    assert!(
        session_idx.iter().any(|def| def.contains("(family_id)")),
        "missing index on sessions(family_id): {session_idx:?}"
    );

    // Insert valid user (UUIDv7 generated in Rust).
    let user_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(user_id)
    .bind("alice_01")
    .bind("Alice@Example.com")
    .bind("$argon2id$v=19$m=19456,t=2,p=1$salt$hash")
    .execute(&pool)
    .await
    .unwrap();

    // Unique lower(email) rejects case-variant duplicate.
    let dup_email_err = sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(Uuid::now_v7())
    .bind("alice_02")
    .bind("alice@example.com")
    .bind("$argon2id$v=19$m=19456,t=2,p=1$salt$hash")
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        dup_email_err.as_database_error().unwrap().code().as_deref(),
        Some("23505"),
        "expected unique_violation for case-variant email: {dup_email_err:?}"
    );

    // Handle check rejects 'Bad Handle' (and short handles).
    for bad_handle in ["Bad Handle", "ab", "UPPER", "has-dash"] {
        let bad_handle_err = sqlx::query(
            "INSERT INTO users (id, handle, email, password_hash)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(Uuid::now_v7())
        .bind(bad_handle)
        .bind(format!("{bad_handle}@example.com"))
        .bind("$argon2id$v=19$m=19456,t=2,p=1$salt$hash")
        .execute(&pool)
        .await
        .unwrap_err();
        assert_eq!(
            bad_handle_err
                .as_database_error()
                .unwrap()
                .code()
                .as_deref(),
            Some("23514"),
            "expected check_violation for handle {bad_handle:?}: {bad_handle_err:?}"
        );
    }

    // email_tokens purpose check accepts 'verify_email' and 'reset_password', rejects others.
    for (idx, purpose) in ["verify_email", "reset_password"].iter().enumerate() {
        sqlx::query(
            "INSERT INTO email_tokens (id, user_id, purpose, token_hash, expires_at)
             VALUES ($1, $2, $3, $4, now() + interval '1 hour')",
        )
        .bind(Uuid::now_v7())
        .bind(user_id)
        .bind(purpose)
        .bind(vec![idx as u8; 32])
        .execute(&pool)
        .await
        .unwrap();
    }

    let bad_purpose_err = sqlx::query(
        "INSERT INTO email_tokens (id, user_id, purpose, token_hash, expires_at)
         VALUES ($1, $2, $3, $4, now() + interval '1 hour')",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .bind("other_purpose")
    .bind(vec![99_u8; 32])
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        bad_purpose_err
            .as_database_error()
            .unwrap()
            .code()
            .as_deref(),
        Some("23514"),
        "expected check_violation for email_tokens.purpose: {bad_purpose_err:?}"
    );

    // devices platform check rejects unsupported platforms; sessions insert works with devices.
    let device_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO devices (id, user_id, platform, name)
         VALUES ($1, $2, 'android', 'Pixel')",
    )
    .bind(device_id)
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap();

    let bad_platform_err = sqlx::query(
        "INSERT INTO devices (id, user_id, platform)
         VALUES ($1, $2, 'blackberry')",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        bad_platform_err
            .as_database_error()
            .unwrap()
            .code()
            .as_deref(),
        Some("23514")
    );

    sqlx::query(
        "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
         VALUES ($1, $2, $3, $4, now() + interval '30 days')",
    )
    .bind(Uuid::now_v7())
    .bind(device_id)
    .bind(Uuid::now_v7())
    .bind(vec![1_u8; 32])
    .execute(&pool)
    .await
    .unwrap();

    pool.close().await;
}

async fn start_postgres() -> (database::Guard, sqlx::PgPool) {
    let (container, db_url) = database::start().await;
    let db_config = DatabaseConfig::from_env(|key| match key {
        "RELAY_DATABASE_URL" => Some(db_url.clone()),
        _ => None,
    })
    .unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    (container, pool)
}

fn migrator_through(version: i64) -> sqlx::migrate::Migrator {
    sqlx::migrate::Migrator {
        migrations: postgres::MIGRATOR
            .migrations
            .iter()
            .filter(|migration| migration.version <= version)
            .cloned()
            .collect(),
        ..sqlx::migrate::Migrator::DEFAULT
    }
}

#[tokio::test]
async fn email_codes_migration_applies_fresh_and_from_a_chat_database() {
    // Fresh database: 0003 creates email_codes with the ADR-031 shape.
    let (_fresh, pool) = start_postgres().await;
    postgres::MIGRATOR.run(&pool).await.unwrap();

    let columns: Vec<(String, String, String, Option<String>)> = sqlx::query(
        "SELECT column_name, data_type, is_nullable, column_default
           FROM information_schema.columns
          WHERE table_schema = 'public' AND table_name = 'email_codes'",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .into_iter()
    .map(|row| {
        (
            row.get("column_name"),
            row.get("data_type"),
            row.get("is_nullable"),
            row.get("column_default"),
        )
    })
    .collect();
    let expected: &[(&str, &str, &str)] = &[
        ("id", "uuid", "NO"),
        ("user_id", "uuid", "NO"),
        ("purpose", "text", "NO"),
        ("code_hash", "text", "NO"),
        ("attempts", "integer", "NO"),
        ("expires_at", "timestamp with time zone", "NO"),
        ("used_at", "timestamp with time zone", "YES"),
        ("created_at", "timestamp with time zone", "NO"),
    ];
    assert_eq!(columns.len(), expected.len(), "{columns:?}");
    for (name, data_type, nullable) in expected {
        let column = columns
            .iter()
            .find(|(column, ..)| column == name)
            .expect("every expected email_codes column exists");
        assert_eq!(
            (column.1.as_str(), column.2.as_str()),
            (*data_type, *nullable)
        );
    }
    let attempts = columns
        .iter()
        .find(|(name, ..)| name == "attempts")
        .unwrap();
    assert!(
        attempts.3.as_deref().is_some_and(|d| d.contains("0")),
        "attempts must default to 0: {attempts:?}"
    );

    let user_id = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'alice_01', 'alice@example.com', '$argon2id$v=19$m=19456,t=2,p=1$salt$hash')")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();

    // The purpose check accepts the two ADR-031 purposes and rejects others.
    for purpose in ["verify_email", "reset_password"] {
        sqlx::query(
            "INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at)
             VALUES ($1, $2, $3, '$argon2id$hash', now() + interval '30 minutes')",
        )
        .bind(Uuid::now_v7())
        .bind(user_id)
        .bind(purpose)
        .execute(&pool)
        .await
        .unwrap();
    }
    let bad_purpose = sqlx::query(
        "INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at)
         VALUES ($1, $2, 'magic_link', '$argon2id$hash', now() + interval '30 minutes')",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        bad_purpose.as_database_error().unwrap().code().as_deref(),
        Some("23514"),
        "expected check_violation for email_codes.purpose: {bad_purpose:?}"
    );

    // A code needs its user (ADR-031 stores the foreign key).
    let unknown_user = sqlx::query(
        "INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at)
         VALUES ($1, $2, 'verify_email', '$argon2id$hash', now() + interval '30 minutes')",
    )
    .bind(Uuid::now_v7())
    .bind(Uuid::now_v7())
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        unknown_user.as_database_error().unwrap().code().as_deref(),
        Some("23503"),
        "expected foreign_key_violation for email_codes.user_id: {unknown_user:?}"
    );

    // The (user_id, purpose, created_at DESC) index exists for the newest lookup.
    let indexes: Vec<String> = sqlx::query(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'email_codes'",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .into_iter()
    .map(|row| row.get::<String, _>("indexdef"))
    .collect();
    assert!(
        indexes
            .iter()
            .any(|def| def.contains("(user_id, purpose, created_at DESC)")),
        "missing email_codes newest-code index: {indexes:?}"
    );

    let empty: i64 = sqlx::query_scalar("SELECT count(*) FROM email_codes")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        empty, 2,
        "the fresh database holds only the codes it inserted"
    );
    pool.close().await;

    // N-1: a database at 0002 receives 0003 forward-only, keeping every row.
    let (_chat, pool) = start_postgres().await;
    migrator_through(2).run(&pool).await.unwrap();
    let existing = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'bob_01', 'bob@example.com', '$argon2id$v=19$m=19456,t=2,p=1$salt$hash')")
        .bind(existing)
        .execute(&pool)
        .await
        .unwrap();
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(before, after, "an upgrade must keep every user row");
    let applied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM _sqlx_migrations WHERE version = 3 AND success = true",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(applied, 1, "0003 must be recorded once");
    pool.close().await;
}

#[tokio::test]
async fn email_codes_retention_migration_applies_fresh_and_from_0003() {
    let (_fresh, pool) = start_postgres().await;
    postgres::MIGRATOR.run(&pool).await.unwrap();

    let indexes: Vec<String> = sqlx::query(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'email_codes'",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .into_iter()
    .map(|row| row.get::<String, _>("indexdef"))
    .collect();
    assert!(
        indexes
            .iter()
            .any(|def| def.contains("email_codes_created_idx") && def.contains("(created_at)")),
        "missing email_codes_created_idx retention index: {indexes:?}"
    );
    pool.close().await;

    // N-1: a database at 0003 receives 0004 forward-only, preserving existing email_codes rows.
    let (_n_minus_1, pool) = start_postgres().await;
    migrator_through(3).run(&pool).await.unwrap();
    let user_id = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'carol_01', 'carol@example.com', '$argon2id$v=19$m=19456,t=2,p=1$salt$hash')")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at)
         VALUES ($1, $2, 'verify_email', '$argon2id$hash', now() + interval '30 minutes')",
    )
    .bind(Uuid::now_v7())
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap();

    postgres::MIGRATOR.run(&pool).await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM email_codes")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1, "0004 must preserve existing email_codes rows");
    let applied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM _sqlx_migrations WHERE version = 4 AND success = true",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(applied, 1, "0004 must be recorded once");
    let indexes: Vec<String> = sqlx::query(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'email_codes'",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .into_iter()
    .map(|row| row.get::<String, _>("indexdef"))
    .collect();
    assert!(
        indexes
            .iter()
            .any(|def| def.contains("email_codes_created_idx") && def.contains("(created_at)")),
        "missing email_codes_created_idx after 0004 upgrade: {indexes:?}"
    );
    pool.close().await;
}

#[tokio::test]
async fn outbox_dead_index_migration_applies_fresh_and_from_0004() {
    let (_fresh, pool) = start_postgres().await;
    postgres::MIGRATOR.run(&pool).await.unwrap();

    let indexes: Vec<String> = sqlx::query(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'outbox_events'",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .into_iter()
    .map(|row| row.get::<String, _>("indexdef"))
    .collect();
    assert!(
        indexes.iter().any(|def| def.contains("outbox_dead_idx")
            && def.contains("(id)")
            && def.contains("WHERE dead")),
        "missing outbox_dead_idx partial index: {indexes:?}"
    );

    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET LOCAL enable_seqscan = off")
        .execute(&mut *tx)
        .await
        .unwrap();
    let plan: Vec<String> =
        sqlx::query_scalar("EXPLAIN SELECT count(*)::bigint FROM outbox_events WHERE dead")
            .fetch_all(&mut *tx)
            .await
            .unwrap();
    tx.rollback().await.unwrap();
    assert!(
        plan.iter().any(|line| line.contains("outbox_dead_idx")),
        "expected planner to use outbox_dead_idx with enable_seqscan=off, got: {plan:?}"
    );
    pool.close().await;

    // N-1: a database at 0004 receives 0005 forward-only, preserving existing outbox rows.
    let (_n_minus_1, pool) = start_postgres().await;
    migrator_through(4).run(&pool).await.unwrap();
    let user_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO outbox_events (topic, user_id, payload, dead)
         VALUES ('wake', $1, '{\"event_head\": 1}'::jsonb, false),
                ('push', $1, '{\"event_head\": 2}'::jsonb, true)",
    )
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap();

    postgres::MIGRATOR.run(&pool).await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox_events")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 2, "0005 must preserve existing outbox_events rows");
    let applied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM _sqlx_migrations WHERE version = 5 AND success = true",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(applied, 1, "0005 must be recorded once");
    let indexes: Vec<String> = sqlx::query(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'outbox_events'",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .into_iter()
    .map(|row| row.get::<String, _>("indexdef"))
    .collect();
    assert!(
        indexes.iter().any(|def| def.contains("outbox_dead_idx")
            && def.contains("(id)")
            && def.contains("WHERE dead")),
        "missing outbox_dead_idx after 0005 upgrade: {indexes:?}"
    );
    pool.close().await;
}

/// Catches: a push claim, made at every poll, that reads all published rows of the last seven days
/// (ADR-059); the pending rows only have to be in the statistics, not in the table.
#[tokio::test]
async fn outbox_push_index_migration_keeps_rows_and_serves_the_push_claim() {
    let (_n_minus_1, pool) = start_postgres().await;
    migrator_through(16).run(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO outbox_events (topic, user_id, payload, published_at)
         SELECT CASE WHEN n % 2 = 0 THEN 'push' ELSE 'wake' END, gen_random_uuid(),
                jsonb_build_object('event_head', n), CASE WHEN n <= 5000 THEN now() END
         FROM generate_series(1, 5500) n",
    )
    .execute(&pool)
    .await
    .unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    let applied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM _sqlx_migrations WHERE version = 17 AND success = true",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(applied, 1, "0017 must be recorded once");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox_events")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        count, 5500,
        "0017 must preserve existing outbox_events rows"
    );

    sqlx::query("ANALYZE outbox_events")
        .execute(&pool)
        .await
        .unwrap();
    let plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN SELECT id, payload::text, attempts FROM outbox_events
         WHERE topic = 'push' AND published_at IS NULL AND NOT dead AND next_attempt <= now()
         ORDER BY id LIMIT 1 FOR UPDATE SKIP LOCKED",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        plan.iter()
            .any(|line| line.contains("outbox_push_pending_idx")),
        "the push claim must not walk published rows: {plan:?}"
    );
    pool.close().await;
}

#[tokio::test]
async fn migrate_subcommand_applies_schema_and_rejects_unknown_subcommand() {
    let (_container, db_url) = database::start().await;

    let bin = env!("CARGO_BIN_EXE_relay-server");
    let output = std::process::Command::new(bin)
        .arg("migrate")
        .env("RELAY_DATABASE_URL", &db_url)
        .env_remove("RELAY_BIND_ADDR")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "relay-server migrate failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let db_config = DatabaseConfig::from_env(|key| match key {
        "RELAY_DATABASE_URL" => Some(db_url.clone()),
        _ => None,
    })
    .unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success = true")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(postgres::MIGRATOR.migrations.len() >= 2);
    assert_eq!(count, postgres::MIGRATOR.migrations.len() as i64);
    pool.close().await;

    let bad_cmd = std::process::Command::new(bin)
        .arg("unknown-subcommand")
        .env("RELAY_DATABASE_URL", &db_url)
        .output()
        .unwrap();
    assert!(!bad_cmd.status.success());
}

#[tokio::test]
async fn migration_preserves_identity_and_codes() {
    // 1. Fresh database: 0006 creates the partial unique index and drops users_handle_key.
    let (_fresh, fresh_pool) = start_postgres().await;
    postgres::MIGRATOR.run(&fresh_pool).await.unwrap();

    let applied_0006: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM _sqlx_migrations WHERE version = 6 AND success = true",
    )
    .fetch_one(&fresh_pool)
    .await
    .unwrap();
    assert_eq!(applied_0006, 1, "migration 0006 must be applied");

    let handle_constraints: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint
          WHERE conrelid = 'users'::regclass AND conname = 'users_handle_key'",
    )
    .fetch_one(&fresh_pool)
    .await
    .unwrap();
    assert_eq!(handle_constraints, 0, "users_handle_key must be dropped");

    let partial_indexes: Vec<String> = sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'users'
            AND indexname = 'users_handle_verified_uidx'",
    )
    .fetch_all(&fresh_pool)
    .await
    .unwrap();
    assert_eq!(
        partial_indexes.len(),
        1,
        "users_handle_verified_uidx must exist"
    );
    let idx_def = &partial_indexes[0];
    assert!(
        idx_def.contains("UNIQUE")
            && idx_def.contains("(handle)")
            && idx_def.contains("email_verified_at IS NOT NULL")
            && idx_def.contains("deleted_at IS NULL"),
        "unexpected partial index definition: {idx_def}"
    );
    fresh_pool.close().await;

    // 2. N-1 upgrade (0005 -> 0006): preserves verified, pending, deleted rows,
    // conversations/messages, and every email_codes row's attempts/expires_at/used_at.
    let (_n_minus_1, pool) = start_postgres().await;
    migrator_through(5).run(&pool).await.unwrap();

    let verified_id = Uuid::now_v7();
    let pending_id = Uuid::now_v7();
    let deleted_id = Uuid::now_v7();
    let v_hash = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdDE$aGFzaDE";
    let p_hash = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdDI$aGFzaDI";
    let d_hash = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdDM$aGFzaDM";

    sqlx::query(
        "INSERT INTO users (id, handle, email, email_verified_at, password_hash)
         VALUES ($1, 'verified_bob', 'vbob@example.com', now(), $2)",
    )
    .bind(verified_id)
    .bind(v_hash)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash)
         VALUES ($1, 'pending_alice', 'palice@example.com', $2)",
    )
    .bind(pending_id)
    .bind(p_hash)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO users (id, handle, email, email_verified_at, deleted_at, password_hash)
         VALUES ($1, 'reusable_h', 'deleted@example.com', now() - interval '2 days', now() - interval '1 day', $2)",
    )
    .bind(deleted_id)
    .bind(d_hash)
    .execute(&pool)
    .await
    .unwrap();

    let active_code_id = Uuid::now_v7();
    let burned_code_id = Uuid::now_v7();
    let used_code_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO email_codes (id, user_id, purpose, code_hash, attempts, expires_at, used_at)
         VALUES
           ($1, $4, 'verify_email', '$argon2id$active', 2, now() + interval '20 minutes', NULL),
           ($2, $4, 'reset_password', '$argon2id$burned', 5, now() + interval '10 minutes', now() - interval '1 minute'),
           ($3, $5, 'verify_email', '$argon2id$used', 1, now() + interval '25 minutes', now() - interval '2 minutes')",
    )
    .bind(active_code_id)
    .bind(burned_code_id)
    .bind(used_code_id)
    .bind(pending_id)
    .bind(verified_id)
    .execute(&pool)
    .await
    .unwrap();

    let conv_id = Uuid::now_v7();
    let msg_id = Uuid::now_v7();
    let dev_id = Uuid::now_v7();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(dev_id)
        .bind(deleted_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', 'k1')")
        .bind(conv_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO conversation_counters (conversation_id, last_sequence) VALUES ($1, 1)",
    )
    .bind(conv_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2), ($1, $3)",
    )
    .bind(conv_id)
    .bind(verified_id)
    .bind(deleted_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO messages (id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, body)
         VALUES ($1, $2, 1, $3, $4, $5, 'text/plain', '\\x6869')",
    )
    .bind(msg_id)
    .bind(conv_id)
    .bind(deleted_id)
    .bind(dev_id)
    .bind(Uuid::now_v7())
    .execute(&pool)
    .await
    .unwrap();

    let before_users: Vec<String> =
        sqlx::query_scalar("SELECT row_to_json(t)::text FROM users t ORDER BY t.id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let before_codes: Vec<String> =
        sqlx::query_scalar("SELECT row_to_json(t)::text FROM email_codes t ORDER BY t.id")
            .fetch_all(&pool)
            .await
            .unwrap();

    // Run 0006 forward.
    migrator_through(6).run(&pool).await.unwrap();

    let after_users: Vec<String> =
        sqlx::query_scalar("SELECT row_to_json(t)::text FROM users t ORDER BY t.id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let after_codes: Vec<String> =
        sqlx::query_scalar("SELECT row_to_json(t)::text FROM email_codes t ORDER BY t.id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(after_users, before_users, "users rows must stay untouched");
    assert_eq!(
        after_codes, before_codes,
        "email_codes state must stay untouched"
    );

    // Historical deleted row does not occupy 'reusable_h'; new verified claim succeeds,
    // while duplicate verified nondeleted claim fails on users_handle_verified_uidx,
    // and multiple pending rows sharing 'reusable_h' are allowed.
    let new_owner_id = Uuid::now_v7();
    let pending_dup_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO users (id, handle, email, email_verified_at, password_hash)
         VALUES ($1, 'reusable_h', 'newowner@example.com', now(), $2)",
    )
    .bind(new_owner_id)
    .bind(p_hash)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash)
         VALUES ($1, 'reusable_h', 'pendingdup@example.com', $2)",
    )
    .bind(pending_dup_id)
    .bind(p_hash)
    .execute(&pool)
    .await
    .unwrap();
    let dup_verified_err = sqlx::query(
        "INSERT INTO users (id, handle, email, email_verified_at, password_hash)
         VALUES ($1, 'reusable_h', 'secondverified@example.com', now(), $2)",
    )
    .bind(Uuid::now_v7())
    .bind(p_hash)
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        dup_verified_err.as_database_error().unwrap().constraint(),
        Some("users_handle_verified_uidx")
    );
    let sender_id: Uuid = sqlx::query_scalar("SELECT sender_id FROM messages WHERE id = $1")
        .bind(msg_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        sender_id, deleted_id,
        "message sender_id must remain deleted_id"
    );
    pool.close().await;

    // 3. Incompatible data audit: duplicate verified nondeleted handles abort migration 0006.
    let (_dup_pg, dup_pool) = start_postgres().await;
    migrator_through(5).run(&dup_pool).await.unwrap();
    sqlx::query("ALTER TABLE users DROP CONSTRAINT users_handle_key")
        .execute(&dup_pool)
        .await
        .unwrap();
    for idx in 0..2 {
        sqlx::query(
            "INSERT INTO users (id, handle, email, email_verified_at, password_hash)
             VALUES ($1, 'dup_verified', $2, now(), $3)",
        )
        .bind(Uuid::now_v7())
        .bind(format!("dup{idx}@example.com"))
        .bind(v_hash)
        .execute(&dup_pool)
        .await
        .unwrap();
    }
    assert!(
        postgres::MIGRATOR.run(&dup_pool).await.is_err(),
        "0006 must abort when duplicate verified nondeleted handles exist"
    );
    dup_pool.close().await;

    // 4. Incompatible schema audit: foreign key referencing users(handle) aborts migration 0006.
    let (_fk_pg, fk_pool) = start_postgres().await;
    migrator_through(5).run(&fk_pool).await.unwrap();
    sqlx::query("CREATE TABLE handle_fk_ref (h text NOT NULL REFERENCES users(handle))")
        .execute(&fk_pool)
        .await
        .unwrap();
    assert!(
        postgres::MIGRATOR.run(&fk_pool).await.is_err(),
        "0006 must abort when a foreign key references non-id column on users"
    );
    fk_pool.close().await;
}

async fn column_meta(
    pool: &sqlx::PgPool,
    table: &str,
    col: &str,
) -> (String, String, Option<String>) {
    sqlx::query_as::<_, (String, String, Option<String>)>(
        "SELECT data_type, is_nullable, column_default
           FROM information_schema.columns
          WHERE table_schema = 'public' AND table_name = $1 AND column_name = $2",
    )
    .bind(table)
    .bind(col)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn seed_n_minus_1_chat_rows(
    pool: &sqlx::PgPool,
    handle: &str,
    read_seq: Option<i64>,
) -> (Uuid, Uuid) {
    let user = Uuid::now_v7();
    let conv = Uuid::now_v7();
    let direct_key = format!("{user}:{}", Uuid::now_v7());
    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash)
         VALUES ($1, $2, $3, '$argon2id$v=19$m=19456,t=2,p=1$salt$hash')",
    )
    .bind(user)
    .bind(handle)
    .bind(format!("{handle}@example.com"))
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', $2)")
        .bind(conv)
        .bind(&direct_key)
        .execute(pool)
        .await
        .unwrap();
    if let Some(seq) = read_seq {
        sqlx::query(
            "INSERT INTO conversation_members (conversation_id, user_id, last_read_sequence)
             VALUES ($1, $2, $3)",
        )
        .bind(conv)
        .bind(user)
        .bind(seq)
        .execute(pool)
        .await
        .unwrap();
    } else {
        sqlx::query("INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2)")
            .bind(conv)
            .bind(user)
            .execute(pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO user_event_counters (user_id, last_event_seq) VALUES ($1, 1)")
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
    (user, conv)
}

#[tokio::test]
async fn receipts_migration_applies_fresh_with_expected_schema_and_no_actor_fk() {
    let (_fresh, pool) = start_postgres().await;
    postgres::MIGRATOR.run(&pool).await.unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();

    let (dt, nullable, default) =
        column_meta(&pool, "conversation_members", "last_delivered_sequence").await;
    assert_eq!(dt, "bigint");
    assert_eq!(nullable, "NO");
    assert!(
        default.as_deref().is_some_and(|d| d.contains('0')),
        "{default:?}"
    );

    let (dt, nullable, default) = column_meta(&pool, "user_events", "actor_id").await;
    assert_eq!(dt, "uuid");
    assert_eq!(nullable, "YES");
    assert_eq!(default, None);

    let (dt, nullable, default) =
        column_meta(&pool, "user_event_counters", "pruned_before_seq").await;
    assert_eq!(dt, "bigint");
    assert_eq!(nullable, "NO");
    assert!(
        default.as_deref().is_some_and(|d| d.contains('0')),
        "{default:?}"
    );

    let actor_fk_count: i64 = sqlx::query_scalar(
        "SELECT count(*)
           FROM information_schema.table_constraints tc
           JOIN information_schema.key_column_usage kcu
             ON tc.constraint_name = kcu.constraint_name
            AND tc.table_schema = kcu.table_schema
          WHERE tc.table_schema = 'public'
            AND tc.table_name = 'user_events'
            AND tc.constraint_type = 'FOREIGN KEY'
            AND kcu.column_name = 'actor_id'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        actor_fk_count, 0,
        "user_events.actor_id must not have a foreign key"
    );

    let (alice, conv) = seed_n_minus_1_chat_rows(&pool, "alice_rcpt_fresh", None).await;
    let phantom_actor = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO user_events (user_id, event_seq, event_type, conversation_id, sequence_number, actor_id)
         VALUES ($1, 1, 'message.read', $2, 1, $3)",
    )
    .bind(alice)
    .bind(conv)
    .bind(phantom_actor)
    .execute(&pool)
    .await
    .unwrap();

    pool.close().await;
}

async fn assert_n_minus_1_inserts_and_defaults(pool: &sqlx::PgPool, handle: &str) {
    let (user, conv) = seed_n_minus_1_chat_rows(pool, handle, None).await;

    let delivered_seq: i64 = sqlx::query_scalar(
        "SELECT last_delivered_sequence FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv)
    .bind(user)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(delivered_seq, 0);

    let pruned_before: i64 =
        sqlx::query_scalar("SELECT pruned_before_seq FROM user_event_counters WHERE user_id = $1")
            .bind(user)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(pruned_before, 0);

    sqlx::query(
        "INSERT INTO user_events (user_id, event_seq, event_type, conversation_id)
         VALUES ($1, 1, 'conversation.created', $2)",
    )
    .bind(user)
    .bind(conv)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO user_events (user_id, event_seq, event_type, conversation_id, sequence_number)
         VALUES ($1, 2, 'message.new', $2, 1)",
    )
    .bind(user)
    .bind(conv)
    .execute(pool)
    .await
    .unwrap();

    let actors: Vec<Option<Uuid>> = sqlx::query_scalar(
        "SELECT actor_id FROM user_events WHERE user_id = $1 ORDER BY event_seq ASC",
    )
    .bind(user)
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(actors, vec![None, None]);
}

#[tokio::test]
async fn receipts_migration_upgrades_from_previous_with_existing_rows() {
    let (_upgrade, pool) = start_postgres().await;
    migrator_through(6).run(&pool).await.unwrap();

    let versions: Vec<i64> = sqlx::query_scalar(
        "SELECT version FROM _sqlx_migrations WHERE success = true ORDER BY version",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        versions,
        vec![1, 2, 3, 4, 5, 6],
        "the previous release must include 0006 and not 0007"
    );

    let (bob, bob_conv) = seed_n_minus_1_chat_rows(&pool, "bob_rcpt_upg", Some(7)).await;
    sqlx::query("UPDATE user_event_counters SET last_event_seq = 3 WHERE user_id = $1")
        .bind(bob)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO user_events (user_id, event_seq, event_type, conversation_id, sequence_number)
         VALUES ($1, 3, 'message.new', $2, 7)",
    )
    .bind(bob)
    .bind(bob_conv)
    .execute(&pool)
    .await
    .unwrap();

    postgres::MIGRATOR.run(&pool).await.unwrap();

    let applied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM _sqlx_migrations WHERE version = 7 AND success = true",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(applied, 1, "0007_receipts.sql must be recorded once");

    let (read_seq, delivered_seq): (i64, i64) = sqlx::query_as(
        "SELECT last_read_sequence, last_delivered_sequence FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(bob_conv)
    .bind(bob)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(read_seq, 7);
    assert_eq!(delivered_seq, 0);

    let (last_seq, pruned_seq): (i64, i64) = sqlx::query_as(
        "SELECT last_event_seq, pruned_before_seq FROM user_event_counters WHERE user_id = $1",
    )
    .bind(bob)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(last_seq, 3);
    assert_eq!(pruned_seq, 0);

    let existing_actor: Option<Uuid> =
        sqlx::query_scalar("SELECT actor_id FROM user_events WHERE user_id = $1 AND event_seq = 3")
            .bind(bob)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(existing_actor, None);

    // N-1 inserts without new columns continue working after upgrade (existing and new rows).
    sqlx::query(
        "INSERT INTO user_events (user_id, event_seq, event_type, conversation_id, sequence_number)
         VALUES ($1, 4, 'message.new', $2, 8)",
    )
    .bind(bob)
    .bind(bob_conv)
    .execute(&pool)
    .await
    .unwrap();
    let post_upgrade_actor: Option<Uuid> =
        sqlx::query_scalar("SELECT actor_id FROM user_events WHERE user_id = $1 AND event_seq = 4")
            .bind(bob)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(post_upgrade_actor, None);

    assert_n_minus_1_inserts_and_defaults(&pool, "carol_rcpt_upg_n1").await;

    pool.close().await;
}

#[tokio::test]
async fn receipts_migration_preserves_n_minus_1_inserts_without_new_columns() {
    let (_compat, pool) = start_postgres().await;
    postgres::MIGRATOR.run(&pool).await.unwrap();

    assert_n_minus_1_inserts_and_defaults(&pool, "alice_rcpt_n1").await;

    pool.close().await;
}

#[tokio::test]
async fn receipt_lookup_indexes_migration_applies_fresh_and_from_0007() {
    let (_fresh, pool) = start_postgres().await;
    postgres::MIGRATOR.run(&pool).await.unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();

    let dev_indexes: Vec<String> = sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'devices'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        dev_indexes
            .iter()
            .any(|def| def.contains("devices_user_id_id_idx") && def.contains("(user_id, id)")),
        "missing devices_user_id_id_idx: {dev_indexes:?}"
    );

    let member_indexes: Vec<String> = sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'conversation_members'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        member_indexes.iter().any(|def| {
            def.contains("conversation_members_user_conv_idx")
                && def.contains("(user_id, conversation_id)")
        }),
        "missing conversation_members_user_conv_idx: {member_indexes:?}"
    );

    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET LOCAL enable_seqscan = off")
        .execute(&mut *tx)
        .await
        .unwrap();
    let dev_plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN SELECT id FROM devices WHERE user_id = '00000000-0000-0000-0000-000000000001'::uuid ORDER BY id ASC",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert!(
        dev_plan
            .iter()
            .any(|line| line.contains("devices_user_id_id_idx")),
        "expected devices_user_id_id_idx plan, got: {dev_plan:?}"
    );
    let member_plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN SELECT conversation_id FROM conversation_members WHERE user_id = '00000000-0000-0000-0000-000000000001'::uuid",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert!(
        member_plan
            .iter()
            .any(|line| line.contains("conversation_members_user_conv_idx")),
        "expected conversation_members_user_conv_idx plan, got: {member_plan:?}"
    );
    tx.rollback().await.unwrap();
    pool.close().await;

    // N-1: a database at 0007 receives 0008 forward-only, preserving existing devices and members.
    let (_n_minus_1, pool) = start_postgres().await;
    migrator_through(7).run(&pool).await.unwrap();
    let versions: Vec<i64> = sqlx::query_scalar(
        "SELECT version FROM _sqlx_migrations WHERE success = true ORDER BY version",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        versions,
        vec![1, 2, 3, 4, 5, 6, 7],
        "the previous release must include 0007 and not 0008"
    );

    let (user_id, conv_id) = seed_n_minus_1_chat_rows(&pool, "alice_idx_upg", Some(3)).await;
    let device_id = Uuid::now_v7();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(device_id)
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();

    postgres::MIGRATOR.run(&pool).await.unwrap();

    let applied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM _sqlx_migrations WHERE version = 8 AND success = true",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(applied, 1, "0008 must be recorded once");

    let dev_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM devices WHERE id = $1 AND user_id = $2")
            .bind(device_id)
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(dev_count, 1);

    let member_seq: i64 = sqlx::query_scalar(
        "SELECT last_read_sequence FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv_id)
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(member_seq, 3);

    let dev_indexes: Vec<String> = sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'devices'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        dev_indexes
            .iter()
            .any(|def| def.contains("devices_user_id_id_idx") && def.contains("(user_id, id)")),
        "missing devices_user_id_id_idx after 0008 upgrade: {dev_indexes:?}"
    );

    let member_indexes: Vec<String> = sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'conversation_members'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        member_indexes.iter().any(|def| {
            def.contains("conversation_members_user_conv_idx")
                && def.contains("(user_id, conversation_id)")
        }),
        "missing conversation_members_user_conv_idx after 0008 upgrade: {member_indexes:?}"
    );
    pool.close().await;
}

async fn assert_push_attempts_migration_applied(pool: &sqlx::PgPool) {
    let applied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM _sqlx_migrations WHERE version = 9 AND success = true",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(applied, 1, "0009_push_attempts.sql must be recorded once");
}

/// Inserts a complete `waiting` attempt with `changes` on top. Every id is random: the table has
/// no foreign keys. Returns the violated constraint, or the column for NOT NULL.
async fn insert_push_attempt(pool: &sqlx::PgPool, changes: Value) -> Option<String> {
    let at = "2026-01-01T00:00:00Z";
    let id = || Uuid::now_v7().to_string();
    let mut row = json!({
        "id": id(), "user_id": id(), "device_id": id(), "conversation_id": id(),
        "push_generation": 0, "kind": "message", "event_seq": 1, "message_seq": 1,
        "state": "waiting", "attempts": 0, "claim_number": 0,
        "next_attempt": at, "expires_at": at, "created_at": at,
    });
    row.as_object_mut()
        .unwrap()
        .extend(changes.as_object().unwrap().clone());
    let error = sqlx::query(
        "INSERT INTO push_attempts
         SELECT * FROM jsonb_populate_record(NULL::push_attempts, $1)",
    )
    .bind(row)
    .execute(pool)
    .await
    .err()?;
    let error = error
        .as_database_error()
        .unwrap()
        .downcast_ref::<sqlx::postgres::PgDatabaseError>();
    let violated = error.constraint().or(error.column());
    Some(violated.unwrap_or(error.message()).to_owned())
}

#[tokio::test]
async fn push_attempts_migration_applies_fresh_and_enforces_each_constraint() {
    let (_fresh, pool) = start_postgres().await;
    postgres::MIGRATOR.run(&pool).await.unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    assert_push_attempts_migration_applied(&pool).await;

    // The columns that a handover leaves out get their defaults.
    let defaults: (String, i32, i64, bool, bool) = sqlx::query_as(
        "INSERT INTO push_attempts
             (id, user_id, device_id, push_generation, kind, conversation_id,
              event_seq, message_seq, expires_at)
         VALUES ($1, $1, $1, 0, 'message', $1, 1, 1, now())
         RETURNING state, attempts, claim_number, next_attempt = now() AND created_at = now(),
                   reason IS NULL AND claim_until IS NULL AND finalized_at IS NULL",
    )
    .bind(Uuid::now_v7())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(defaults, ("waiting".into(), 0, 0, true, true));

    let at = "2026-01-01T00:00:00Z";
    let mut accepted = vec![
        json!({}),
        json!({"state": "sending", "claim_until": at}),
        json!({"state": "accepted", "finalized_at": at}),
    ];
    for state in ["skipped", "failed", "replaced"] {
        for reason in "device_inactive address_changed already_read expired replaced rejected \
                       address_gone wrong_project"
            .split_whitespace()
        {
            accepted.push(json!({"state": state, "reason": reason, "finalized_at": at}));
        }
    }
    for changes in accepted {
        let violated = insert_push_attempt(&pool, changes.clone()).await;
        assert_eq!(violated, None, "must be accepted: {changes}");
    }

    let taken = Uuid::now_v7().to_string();
    assert_eq!(insert_push_attempt(&pool, json!({"id": taken})).await, None);
    let mut rejected = vec![
        ("pkey", json!({"id": taken})),
        ("push_generation_check", json!({"push_generation": -1})),
        ("kind_check", json!({"kind": "sync"})),
        ("event_seq_check", json!({"event_seq": 0})),
        ("message_seq_check", json!({"message_seq": 0})),
        ("attempts_check", json!({"attempts": -1})),
        ("claim_number_check", json!({"claim_number": -1})),
        ("state_check", json!({"state": "cancelled"})),
        (
            "reason_check",
            json!({"state": "skipped", "reason": "unknown", "finalized_at": at}),
        ),
        // `waiting`, `sending` and `accepted` have no reason.
        ("reason_by_state", json!({"reason": "expired"})),
        (
            "reason_by_state",
            json!({"state": "sending", "claim_until": at, "reason": "expired"}),
        ),
        (
            "reason_by_state",
            json!({"state": "accepted", "finalized_at": at, "reason": "expired"}),
        ),
        // Only `sending` has a claim, and always.
        ("claim_by_state", json!({"state": "sending"})),
        ("claim_by_state", json!({"claim_until": at})),
        (
            "claim_by_state",
            json!({"state": "accepted", "finalized_at": at, "claim_until": at}),
        ),
        // Only final states have a final time, and always.
        ("final_by_state", json!({"finalized_at": at})),
        (
            "final_by_state",
            json!({"state": "sending", "claim_until": at, "finalized_at": at}),
        ),
        ("final_by_state", json!({"state": "accepted"})),
    ];
    for state in ["skipped", "failed", "replaced"] {
        rejected.push((
            "reason_by_state",
            json!({"state": state, "finalized_at": at}),
        ));
        rejected.push((
            "final_by_state",
            json!({"state": state, "reason": "expired"}),
        ));
    }
    for column in "id user_id device_id push_generation kind conversation_id event_seq message_seq \
                   state attempts next_attempt claim_number expires_at created_at"
        .split_whitespace()
    {
        rejected.push((column, json!({column: null})));
    }
    for (expected, changes) in rejected {
        let violated = insert_push_attempt(&pool, changes.clone()).await;
        let violated = violated.expect("a constraint must reject the row");
        let name = violated.strip_prefix("push_attempts_").unwrap_or(&violated);
        assert_eq!(name, expected, "{changes}");
    }

    // One waiting row per device, kind and conversation, next to any number of other rows.
    let device = Uuid::now_v7().to_string();
    let chat = Uuid::now_v7().to_string();
    let mut rows = vec![
        (None, json!({})),
        (Some("push_attempts_waiting_key"), json!({"message_seq": 2})),
        (None, json!({"device_id": Uuid::now_v7().to_string()})),
        (None, json!({"conversation_id": Uuid::now_v7().to_string()})),
    ];
    for _ in 0..2 {
        rows.push((None, json!({"state": "sending", "claim_until": at})));
        rows.push((None, json!({"state": "accepted", "finalized_at": at})));
        for state in ["skipped", "failed", "replaced"] {
            let row = json!({"state": state, "reason": "expired", "finalized_at": at});
            rows.push((None, row));
        }
    }
    for (expected, changes) in rows {
        let mut row = json!({"device_id": device, "conversation_id": chat});
        row.as_object_mut()
            .unwrap()
            .extend(changes.as_object().unwrap().clone());
        let violated = insert_push_attempt(&pool, row).await;
        assert_eq!(violated.as_deref(), expected, "{changes}");
    }

    let indexes: Vec<String> = sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = 'public' AND tablename = 'push_attempts'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    for (name, columns, predicate) in [
        ("push_attempts_due", "(next_attempt, id)", "'waiting'"),
        (
            "push_attempts_expired_claim",
            "(claim_until, id)",
            "'sending'",
        ),
        (
            "push_attempts_retention",
            "(finalized_at, id)",
            "IS NOT NULL",
        ),
    ] {
        assert!(
            indexes
                .iter()
                .any(|def| def.contains(name) && def.contains(columns) && def.contains(predicate)),
            "missing {name}: {indexes:?}"
        );
    }

    // Sending starts switched off; the control table keeps its single row.
    assert_push_delivery_is_off(&pool).await;
    for (statement, code) in [
        ("INSERT INTO push_delivery_control DEFAULT VALUES", "23505"),
        (
            "INSERT INTO push_delivery_control (singleton) VALUES (false)",
            "23514",
        ),
        (
            "UPDATE push_delivery_control SET singleton = false",
            "23514",
        ),
        ("UPDATE push_delivery_control SET enabled = NULL", "23502"),
        // Switched on without a start time, no event would ever count as eligible.
        ("UPDATE push_delivery_control SET enabled = true", "23514"),
    ] {
        let error = sqlx::query(statement).execute(&pool).await.unwrap_err();
        let actual = error.as_database_error().unwrap().code();
        assert_eq!(actual.as_deref(), Some(code), "{statement}: {error:?}");
    }
    for statement in [
        "UPDATE push_delivery_control SET started_at = now(), enabled = true",
        "UPDATE push_delivery_control SET enabled = false",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }
    pool.close().await;
}

async fn assert_push_delivery_is_off(pool: &sqlx::PgPool) {
    let control: Vec<(bool, bool, bool)> =
        sqlx::query_as("SELECT singleton, started_at IS NULL, enabled FROM push_delivery_control")
            .fetch_all(pool)
            .await
            .unwrap();
    assert_eq!(control, [(true, true, false)]);
}

/// Writes one row or more into every table that v0.2.0 writes, with only the columns it knows.
async fn seed_v0_2_0_rows(pool: &sqlx::PgPool, handle: &str) {
    let (user, conv) = seed_n_minus_1_chat_rows(pool, handle, Some(1)).await;
    sqlx::query(
        "WITH new_devices AS (
             INSERT INTO devices (id, user_id, platform, name, push_provider, push_token,
                                  acked_event_seq, revoked_at)
             VALUES ($1, $2, 'android', 'Pixel', 'fcm', 'example-address', 1, NULL),
                    ($3, $2, 'ios', NULL, NULL, NULL, 0, now())
         ), new_session AS (
             INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
             VALUES ($1, $1, $1, uuid_send($1), now() + interval '30 days')
         ), new_code AS (
             INSERT INTO email_codes (id, user_id, purpose, code_hash, attempts, expires_at)
             VALUES ($1, $2, 'verify_email', '$argon2id$hash', 2, now() + interval '30 minutes')
         ), new_counter AS (
             INSERT INTO conversation_counters (conversation_id, last_sequence) VALUES ($4, 1)
         ), new_message AS (
             INSERT INTO messages (id, conversation_id, sequence_number, sender_id,
                                   sender_device_id, client_message_id, content_type, body)
             VALUES ($1, $4, 1, $2, $1, $1, 'text/plain', '\\x6869')
         ), new_event AS (
             INSERT INTO user_events (user_id, event_seq, event_type, conversation_id,
                                      message_id, sequence_number, actor_id)
             VALUES ($2, 1, 'message.new', $4, $1, 1, $2)
         )
         INSERT INTO outbox_events (topic, user_id, payload, attempts, published_at, dead)
         VALUES ('wake', $2, '{\"event_head\": 1}', 0, now(), false),
                ('push', $2, '{\"event_head\": 1}', 1, NULL, false),
                ('push', $2, '{\"event_head\": 1}', 10, NULL, true)",
    )
    .bind(Uuid::now_v7())
    .bind(user)
    .bind(Uuid::now_v7())
    .bind(conv)
    .execute(pool)
    .await
    .unwrap();
}

/// Every row of the v0.2.0 tables, without columns added by later migrations.
async fn v0_2_0_rows(pool: &sqlx::PgPool) -> Vec<(String, Value)> {
    sqlx::query_as(
        "SELECT 'users', to_jsonb(t) FROM users t
         UNION ALL SELECT 'devices', to_jsonb(t) - 'push_generation' - 'push_address_type' - 'push_registered_at' - 'push_address_digest' FROM devices t
         UNION ALL SELECT 'sessions', to_jsonb(t) - 'successor_id' - 'used_at' - 'replaced_at' FROM sessions t
         UNION ALL SELECT 'email_codes', to_jsonb(t) FROM email_codes t
         UNION ALL SELECT 'conversations', to_jsonb(t) FROM conversations t
         UNION ALL SELECT 'conversation_counters', to_jsonb(t) FROM conversation_counters t
         UNION ALL SELECT 'conversation_members', to_jsonb(t) FROM conversation_members t
         UNION ALL SELECT 'messages', to_jsonb(t) FROM messages t
         UNION ALL SELECT 'user_event_counters', to_jsonb(t) FROM user_event_counters t
         UNION ALL SELECT 'user_events', to_jsonb(t) FROM user_events t
         UNION ALL SELECT 'outbox_events', to_jsonb(t) FROM outbox_events t
         ORDER BY 1, 2",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn assert_legacy_devices_have_no_registration_metadata(pool: &sqlx::PgPool) {
    let unexpected: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM devices WHERE push_address_type IS NOT NULL OR push_registered_at IS NOT NULL OR push_address_digest IS NOT NULL",
    ).fetch_one(pool).await.unwrap();
    assert_eq!(
        unexpected, 0,
        "legacy devices must have no new registration metadata"
    );
}

#[tokio::test]
async fn push_attempts_migration_upgrades_v0_2_0_and_keeps_its_rows_and_inserts() {
    let (_v0_2_0, pool) = start_postgres().await;
    migrator_through(8).run(&pool).await.unwrap();
    let versions: Vec<i64> = sqlx::query_scalar(
        "SELECT version FROM _sqlx_migrations WHERE success = true ORDER BY version",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(versions, [1, 2, 3, 4, 5, 6, 7, 8], "v0.2.0 ends at 0008");
    seed_v0_2_0_rows(&pool, "alice_push_upg").await;
    let before = v0_2_0_rows(&pool).await;
    let tables: BTreeSet<&str> = before.iter().map(|(table, _)| table.as_str()).collect();
    assert_eq!(
        tables.len(),
        11,
        "every v0.2.0 table needs a row: {tables:?}"
    );

    postgres::MIGRATOR.run(&pool).await.unwrap();
    assert_push_attempts_migration_applied(&pool).await;
    assert_eq!(v0_2_0_rows(&pool).await, before, "rows must stay unchanged");
    assert_legacy_devices_have_no_registration_metadata(&pool).await;
    assert_push_delivery_is_off(&pool).await;
    let attempts: i64 = sqlx::query_scalar("SELECT count(*) FROM push_attempts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        attempts, 0,
        "old push jobs get no attempts from the upgrade"
    );

    // The previous version keeps inserting without the new column.
    seed_v0_2_0_rows(&pool, "bob_push_n1").await;
    assert_legacy_devices_have_no_registration_metadata(&pool).await;
    assert_eq!(v0_2_0_rows(&pool).await.len(), 2 * before.len());
    let generations: Vec<i64> = sqlx::query_scalar("SELECT push_generation FROM devices")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(generations, [0; 4], "old and new devices start at 0");
    let (_, nullable, _) = column_meta(&pool, "devices", "push_generation").await;
    assert_eq!(nullable, "NO");
    let negative = sqlx::query("UPDATE devices SET push_generation = -1")
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(
        negative.as_database_error().unwrap().constraint(),
        Some("devices_push_generation_check")
    );
    sqlx::query("UPDATE devices SET push_generation = push_generation + 1")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
}

async fn insert_contact_stop(pool: &sqlx::PgPool, mut row: Value) -> Result<(), String> {
    // `jsonb_populate_record` fills omitted columns with NULL, so `created_at` needs a value.
    row.as_object_mut()
        .unwrap()
        .entry("created_at")
        .or_insert_with(|| json!("2026-01-01T00:00:00Z"));
    let sql =
        "INSERT INTO contact_stops SELECT * FROM jsonb_populate_record(NULL::contact_stops, $1)";
    if let Some(e) = sqlx::query(sql).bind(row).execute(pool).await.err() {
        let pg = e
            .as_database_error()
            .unwrap()
            .downcast_ref::<sqlx::postgres::PgDatabaseError>();
        return Err(pg
            .constraint()
            .or(pg.column())
            .unwrap_or(pg.message())
            .to_owned());
    }
    Ok(())
}

#[tokio::test]
async fn contact_stops_migration_enforces_constraints_and_upgrades_from_0009() {
    let (_fresh, pool) = start_postgres().await;
    postgres::MIGRATOR.run(&pool).await.unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    let applied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM _sqlx_migrations WHERE version = 10 AND success = true",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(applied, 1);

    for (col, ty, nullable) in [
        ("from_user", "uuid", "NO"),
        ("to_user", "uuid", "NO"),
        ("reason", "text", "NO"),
        ("frozen_delivered_sequence", "bigint", "YES"),
        ("frozen_read_sequence", "bigint", "YES"),
        ("created_at", "timestamp with time zone", "NO"),
    ] {
        let (t, n, d) = column_meta(&pool, "contact_stops", col).await;
        assert_eq!(
            (t.as_str(), n.as_str(), d.as_deref()),
            (ty, nullable, (col == "created_at").then_some("now()")),
            "{col}"
        );
    }
    let sql = "SELECT indexdef FROM pg_indexes WHERE schemaname = 'public' AND tablename = 'contact_stops'";
    let indexes: Vec<String> = sqlx::query_scalar(sql).fetch_all(&pool).await.unwrap();
    assert!(
        indexes
            .iter()
            .any(|d| d.contains("contact_stops_to_user_idx")
                && d.contains("(to_user, from_user, reason)")),
        "{indexes:?}"
    );

    let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
    let sql = "INSERT INTO users (id, handle, email, password_hash) VALUES ($1, $2, $3, 'hash')";
    for (id, handle, email) in [
        (a, "alice_stops", "alice@example.com"),
        (b, "bob_stops", "bob@example.com"),
    ] {
        sqlx::query(sql)
            .bind(id)
            .bind(handle)
            .bind(email)
            .execute(&pool)
            .await
            .unwrap();
    }
    let base = json!({"from_user": a, "to_user": b, "reason": "block"});
    let row = |changes: Value| {
        let mut r = base.clone();
        r.as_object_mut()
            .unwrap()
            .extend(changes.as_object().unwrap().clone());
        r
    };
    for changes in [
        json!({}),
        json!({"reason": "ended", "frozen_delivered_sequence": 0, "frozen_read_sequence": 0}),
        json!({"from_user": b, "to_user": a, "frozen_delivered_sequence": 7, "frozen_read_sequence": 3}),
    ] {
        assert_eq!(
            insert_contact_stop(&pool, row(changes.clone())).await,
            Ok(()),
            "{changes}"
        );
    }
    let missing = Uuid::now_v7();
    let mut rejected = vec![
        ("pkey", json!({})),
        ("distinct_users", json!({"to_user": a})),
        ("reason_check", json!({"reason": "muted"})),
        (
            "frozen_delivered_sequence_check",
            json!({"reason": "ended", "frozen_delivered_sequence": -1, "frozen_read_sequence": 0}),
        ),
        (
            "frozen_read_sequence_check",
            json!({"reason": "ended", "frozen_delivered_sequence": 0, "frozen_read_sequence": -1}),
        ),
        (
            "frozen_together",
            json!({"reason": "ended", "frozen_delivered_sequence": 1}),
        ),
        (
            "frozen_together",
            json!({"reason": "ended", "frozen_read_sequence": 1}),
        ),
        ("from_user_fkey", json!({"from_user": missing})),
        ("to_user_fkey", json!({"to_user": missing})),
    ];
    for col in ["from_user", "to_user", "reason"] {
        rejected.push((col, json!({col: null})));
    }
    for (expected, changes) in rejected {
        let r = row(changes);
        let err = insert_contact_stop(&pool, r.clone()).await.unwrap_err();
        assert_eq!(
            err.strip_prefix("contact_stops_").unwrap_or(&err),
            expected,
            "{r}"
        );
    }
    pool.close().await;

    // N-1: a database at 0009 keeps its rows and inserts when upgraded to 0010.
    let (_n_minus_1, pool) = start_postgres().await;
    migrator_through(9).run(&pool).await.unwrap();
    seed_v0_2_0_rows(&pool, "alice_stops_upg").await;
    let before = v0_2_0_rows(&pool).await;
    postgres::MIGRATOR.run(&pool).await.unwrap();
    assert_eq!(v0_2_0_rows(&pool).await, before);
    assert_legacy_devices_have_no_registration_metadata(&pool).await;
    seed_v0_2_0_rows(&pool, "bob_stops_n1").await;
    assert_legacy_devices_have_no_registration_metadata(&pool).await;
    assert_eq!(v0_2_0_rows(&pool).await.len(), 2 * before.len());
    pool.close().await;
}

#[tokio::test]
async fn upgrade_0010_deleted_user() {
    let (_container, pool) = start_postgres().await;
    migrator_through(10).run(&pool).await.unwrap();
    let deleted = Uuid::now_v7();
    let live = Uuid::now_v7();
    let device = Uuid::now_v7();
    let conversation = Uuid::now_v7();
    let message = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, handle, email, password_hash, email_verified_at, deleted_at) VALUES ($1, 'old_deleted', 'deleted@example.com', 'hash', now(), now()), ($2, 'live_user', 'live@example.com', 'live_hash', now(), NULL)")
        .bind(deleted).bind(live).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(device)
        .bind(deleted)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', 'upgrade')",
    )
    .bind(conversation)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2), ($1, $3)",
    )
    .bind(conversation)
    .bind(deleted)
    .bind(live)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO messages (id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, body) VALUES ($1, $2, 1, $3, $4, $5, 'text/plain', '\\x6869')")
        .bind(message).bind(conversation).bind(deleted).bind(device).bind(Uuid::now_v7()).execute(&pool).await.unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    let row: (
        String,
        Option<String>,
        Option<String>,
        Option<time::OffsetDateTime>,
    ) = sqlx::query_as(
        "SELECT handle, email, password_hash, email_verified_at FROM users WHERE id = $1",
    )
    .bind(deleted)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row, (deleted.simple().to_string(), None, None, None));
    let live_row: (String, String, String) =
        sqlx::query_as("SELECT handle, email, password_hash FROM users WHERE id = $1")
            .bind(live)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        live_row,
        (
            "live_user".into(),
            "live@example.com".into(),
            "live_hash".into()
        )
    );
    let history: (Uuid, Uuid, Uuid) =
        sqlx::query_as("SELECT id, sender_id, sender_device_id FROM messages WHERE id = $1")
            .bind(message)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(history, (message, deleted, device));
    let members: i64 =
        sqlx::query_scalar("SELECT count(*) FROM conversation_members WHERE conversation_id = $1")
            .bind(conversation)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(members, 2);
}

#[tokio::test]
async fn credential_and_device_constraints() {
    let (_container, pool) = start_postgres().await;
    postgres::MIGRATOR.run(&pool).await.unwrap();
    for (table, column) in [
        ("users", "email"),
        ("users", "password_hash"),
        ("messages", "sender_device_id"),
    ] {
        assert_eq!(column_meta(&pool, table, column).await.1, "YES");
    }
    for deleted in [false, true] {
        for has_email in [false, true] {
            for has_hash in [false, true] {
                let id = Uuid::now_v7();
                let result = sqlx::query("INSERT INTO users (id, handle, email, password_hash, deleted_at) VALUES ($1, $2, $3, $4, CASE WHEN $5 THEN now() ELSE NULL END)")
                    .bind(id).bind(id.simple().to_string())
                    .bind(has_email.then(|| format!("{id}@example.com")))
                    .bind(has_hash.then_some("hash")).bind(deleted).execute(&pool).await;
                if (deleted && !has_email && !has_hash) || (!deleted && has_email && has_hash) {
                    result.unwrap();
                } else {
                    let err = result.unwrap_err();
                    assert_eq!(
                        err.as_database_error().unwrap().constraint(),
                        Some("users_deleted_credentials_check")
                    );
                }
            }
        }
    }
    let user = Uuid::now_v7();
    let device = Uuid::now_v7();
    let conversation = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'device_user', 'device@example.com', 'hash')").bind(user).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(device)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', 'constraint')",
    )
    .bind(conversation)
    .execute(&pool)
    .await
    .unwrap();
    for (sender_device, parked, expected) in [
        (Some(device), false, None),
        (Some(device), true, None),
        (None, true, None),
        (None, false, Some("messages_parked_device_check")),
        (
            Some(Uuid::now_v7()),
            true,
            Some("messages_sender_device_id_fkey"),
        ),
    ] {
        let result = sqlx::query("INSERT INTO messages (id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, parked_at) VALUES ($1, $2, $3, $4, $5, $6, 'text/plain', CASE WHEN $7 THEN now() ELSE NULL END)")
            .bind(Uuid::now_v7()).bind(conversation).bind(i64::from(parked) + if sender_device.is_none() { 10 } else { 20 } + if sender_device == Some(device) { 0 } else { 100 })
            .bind(user).bind(sender_device).bind(Uuid::now_v7()).bind(parked).execute(&pool).await;
        match expected {
            Some(name) => assert_eq!(
                result
                    .unwrap_err()
                    .as_database_error()
                    .unwrap()
                    .constraint(),
                Some(name)
            ),
            None => {
                result.unwrap();
            }
        }
    }
}

#[tokio::test]
async fn deletion_jobs_migration_is_idempotent_and_enforces_identity() {
    let (_container, pool) = start_postgres().await;
    postgres::MIGRATOR.run(&pool).await.unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    let user = Uuid::now_v7();
    assert!(
        sqlx::query(
            "INSERT INTO deletion_jobs (user_id,created_at,next_attempt_at) VALUES ($1,now(),now())"
        )
        .bind(user)
        .execute(&pool)
        .await
        .is_err()
    );
    sqlx::query("INSERT INTO users (id,handle,email,password_hash) VALUES ($1,$2,$3,'hash')")
        .bind(user)
        .bind(user.simple().to_string())
        .bind(format!("{user}@example.com"))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO deletion_jobs (user_id,created_at,next_attempt_at) VALUES ($1,now(),now())",
    )
    .bind(user)
    .execute(&pool)
    .await
    .unwrap();
    let defaults: (
        i64,
        i32,
        Option<time::OffsetDateTime>,
        Option<time::OffsetDateTime>,
    ) = sqlx::query_as(
        "SELECT lease_token,failures,leased_until,finished_at FROM deletion_jobs WHERE user_id=$1",
    )
    .bind(user)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(defaults, (0, 0, None, None));
    assert!(
        sqlx::query(
            "INSERT INTO deletion_jobs (user_id,created_at,next_attempt_at) VALUES ($1,now(),now())"
        )
        .bind(user)
        .execute(&pool)
        .await
        .is_err()
    );
    let index: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE indexname='deletion_jobs_open_idx' AND indexdef ILIKE '%WHERE%finished_at IS NULL%')").fetch_one(&pool).await.unwrap();
    assert!(index);
}

#[tokio::test]
async fn deletion_jobs_migration_upgrades_previous_schema_without_losing_users() {
    let (_container, pool) = start_postgres().await;
    migrator_through(14).run(&pool).await.unwrap();
    let user = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id,handle,email,password_hash) VALUES ($1,$2,$3,'hash')")
        .bind(user)
        .bind(user.simple().to_string())
        .bind(format!("{user}@example.com"))
        .execute(&pool)
        .await
        .unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id=$1)")
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(exists);
    sqlx::query(
        "INSERT INTO deletion_jobs (user_id,created_at,next_attempt_at) VALUES ($1,now(),now())",
    )
    .bind(user)
    .execute(&pool)
    .await
    .unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM deletion_jobs WHERE user_id=$1")
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn chat_reports_upgrade_and_constraints() {
    let (_container, pool) = start_postgres().await;
    migrator_through(15).run(&pool).await.unwrap();
    let a = Uuid::now_v7();
    let b = Uuid::now_v7();
    let chat = Uuid::now_v7();
    for id in [a, b] {
        sqlx::query("INSERT INTO users (id,handle,email,password_hash) VALUES ($1,$2,$3,'hash')")
            .bind(id)
            .bind(id.simple().to_string())
            .bind(format!("{id}@example.test"))
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO conversations (id,kind,direct_key) VALUES ($1,'direct',$2)")
        .bind(chat)
        .bind(chat.to_string())
        .execute(&pool)
        .await
        .unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    postgres::MIGRATOR.run(&pool).await.unwrap();
    let insert = "INSERT INTO chat_reports (id,reporter,reported,conversation_id,reason) VALUES ($1,$2,$3,$4,$5)";
    let id = Uuid::now_v7();
    sqlx::query(insert)
        .bind(id)
        .bind(a)
        .bind(b)
        .bind(chat)
        .bind("spam")
        .execute(&pool)
        .await
        .unwrap();
    for (reporter, reported, conversation, reason, constraint) in [
        (a, b, chat, "spam", "chat_reports_unhandled_pair_idx"),
        (b, b, chat, "spam", "chat_reports_distinct_users"),
        (b, a, chat, "invalid", "chat_reports_reason_check"),
        (
            b,
            a,
            Uuid::now_v7(),
            "spam",
            "chat_reports_conversation_id_fkey",
        ),
        (
            Uuid::now_v7(),
            a,
            chat,
            "spam",
            "chat_reports_reporter_fkey",
        ),
    ] {
        let error = sqlx::query(insert)
            .bind(Uuid::now_v7())
            .bind(reporter)
            .bind(reported)
            .bind(conversation)
            .bind(reason)
            .execute(&pool)
            .await
            .unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.constraint()),
            Some(constraint)
        );
    }
    sqlx::query("UPDATE chat_reports SET handled_at = now() WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(insert)
        .bind(Uuid::now_v7())
        .bind(a)
        .bind(b)
        .bind(chat)
        .bind("threat")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(insert)
        .bind(Uuid::now_v7())
        .bind(b)
        .bind(a)
        .bind(chat)
        .bind("underage")
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn migration_fresh_n_minus_one() {
    for version in [0, 18] {
        let (_container, pool) = start_postgres().await;
        if version == 18 {
            migrator_through(18).run(&pool).await.unwrap();
            seed_v0_2_0_rows(&pool, "session_upgrade").await;
            sqlx::query("UPDATE sessions SET rotated_at = now(), refresh_token_hash = $1")
                .bind(vec![42_u8; 32])
                .execute(&pool)
                .await
                .unwrap();
        }
        postgres::MIGRATOR.run(&pool).await.unwrap();
        for column in ["successor_id", "used_at", "replaced_at"] {
            assert_eq!(column_meta(&pool, "sessions", column).await.1, "YES");
        }
        let links: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE successor_id IS NOT NULL OR used_at IS NOT NULL OR replaced_at IS NOT NULL")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(links, 0);
        let index: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE indexname = 'sessions_successor_id_idx' AND indexdef LIKE '%UNIQUE%' AND indexdef LIKE '%WHERE%')")
            .fetch_one(&pool).await.unwrap();
        assert!(index);
        if version == 18 {
            use relay_domain::SessionId;
            use relay_server::infrastructure::postgres::auth::PgSessionRepository;
            use relay_server::modules::auth::ports::{
                RotateOutcome, RotatedSession, SessionRepository,
            };
            let now = time::OffsetDateTime::now_utc();
            let mut tx = pool.begin().await.unwrap();
            let result = PgSessionRepository::new(pool.clone())
                .rotate(
                    &mut tx,
                    &[42; 32],
                    RotatedSession {
                        id: SessionId(Uuid::now_v7()),
                        refresh_token_hash: [43; 32],
                        created_at: now,
                        expires_at: now + time::Duration::days(30),
                    },
                    now,
                )
                .await
                .unwrap();
            assert!(matches!(result, RotateOutcome::TokenReused { .. }));
            tx.commit().await.unwrap();
        }
    }
}

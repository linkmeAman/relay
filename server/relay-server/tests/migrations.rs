#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};

use relay_server::{config::DatabaseConfig, infrastructure::postgres};
use sqlx::Row;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

#[tokio::test]
async fn identity_migration_schema_constraints_and_idempotency() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let db_url = format!("postgres://postgres:postgres@{host}:{port}/postgres");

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

async fn start_postgres() -> (
    testcontainers_modules::testcontainers::ContainerAsync<Postgres>,
    sqlx::PgPool,
) {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let db_url = format!("postgres://postgres:postgres@{host}:{port}/postgres");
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

#[tokio::test]
async fn migrate_subcommand_applies_schema_and_rejects_unknown_subcommand() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let db_url = format!("postgres://postgres:postgres@{host}:{port}/postgres");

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

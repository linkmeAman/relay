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

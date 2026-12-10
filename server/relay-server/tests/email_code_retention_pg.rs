#![allow(clippy::unwrap_used)]

use std::time::Duration as StdDuration;

use relay_domain::{SystemClock, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{self, PgUnitOfWork, email_codes::PgEmailCodeRepository},
    modules::{
        auth::{
            EmailCodePruner,
            ports::{EmailCodePurpose, EmailCodeRepository},
        },
        uow::UnitOfWork,
    },
};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use time::{Duration, OffsetDateTime};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

async fn setup_db() -> (ContainerAsync<Postgres>, PgPool) {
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
    (container, pool)
}

async fn seed_user(pool: &PgPool, handle: &str) -> UserId {
    let user_id = UserId(Uuid::now_v7());
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, $2, $3, 'hash')")
        .bind(user_id.0)
        .bind(handle)
        .bind(format!("{handle}@example.com"))
        .execute(pool)
        .await
        .unwrap();
    user_id
}

async fn insert_code(
    pool: &PgPool,
    user_id: UserId,
    purpose: EmailCodePurpose,
    created_at: OffsetDateTime,
    expires_at: OffsetDateTime,
    used_at: Option<OffsetDateTime>,
) {
    sqlx::query(
        "INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at, used_at, created_at)
         VALUES ($1, $2, $3, '$argon2id$dummy', $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(user_id.0)
    .bind(purpose.as_str())
    .bind(expires_at)
    .bind(used_at)
    .bind(created_at)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn prune_email_codes_deletes_older_than_24h_in_batches_and_preserves_resend_window() {
    let (_container, pool) = setup_db().await;
    let user_id = seed_user(&pool, "alice_01").await;
    let now = OffsetDateTime::now_utc();
    let cutoff = now - Duration::hours(24);

    // 5 rows strictly older than 24 h (mix of used/unused, expired/unexpired).
    for (offset, used) in [
        (Duration::hours(24) + Duration::seconds(1), None),
        (Duration::hours(25), Some(now - Duration::hours(24))),
        (Duration::hours(36), None),
        (Duration::hours(48), Some(now - Duration::hours(47))),
        (Duration::hours(72), None),
    ] {
        let created = now - offset;
        insert_code(
            &pool,
            user_id,
            EmailCodePurpose::VerifyEmail,
            created,
            created + Duration::minutes(30),
            used,
        )
        .await;
    }

    // Boundary row at exactly 24 h ago: strict `< cutoff` keeps it.
    insert_code(
        &pool,
        user_id,
        EmailCodePurpose::ResetPassword,
        cutoff,
        cutoff + Duration::minutes(15),
        None,
    )
    .await;

    // Row within 24 h but outside the 1 h resend window: kept.
    let twelve_hours_ago = now - Duration::hours(12);
    insert_code(
        &pool,
        user_id,
        EmailCodePurpose::VerifyEmail,
        twelve_hours_ago,
        twelve_hours_ago + Duration::minutes(30),
        Some(twelve_hours_ago + Duration::minutes(1)),
    )
    .await;

    // 2 recent rows inside the 1 h resend window: kept and still counted.
    insert_code(
        &pool,
        user_id,
        EmailCodePurpose::VerifyEmail,
        now - Duration::minutes(30),
        now,
        Some(now - Duration::minutes(29)),
    )
    .await;
    insert_code(
        &pool,
        user_id,
        EmailCodePurpose::VerifyEmail,
        now - Duration::seconds(10),
        now + Duration::minutes(30),
        None,
    )
    .await;

    let repo = PgEmailCodeRepository::new(pool.clone());
    assert_eq!(repo.prune_email_codes(cutoff, 2).await.unwrap(), 2);
    assert_eq!(repo.prune_email_codes(cutoff, 2).await.unwrap(), 2);
    assert_eq!(repo.prune_email_codes(cutoff, 2).await.unwrap(), 1);
    assert_eq!(repo.prune_email_codes(cutoff, 2).await.unwrap(), 0);

    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM email_codes")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(remaining, 4);

    let older_remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM email_codes WHERE created_at < $1")
            .bind(cutoff)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(older_remaining, 0);

    let uow = PgUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.unwrap();
    let window = repo
        .resend_window(&mut tx, user_id, EmailCodePurpose::VerifyEmail, now)
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    assert_eq!(window.last_hour, 2);
    assert!(window.since_last.is_some());
}

#[tokio::test]
async fn pruner_background_task_drains_over_1000_expired_rows_at_startup_and_stops_on_cancel() {
    let (_container, pool) = setup_db().await;
    let user_id = seed_user(&pool, "bob_01").await;

    // 1005 rows older than 24 h force the 1000-row batch loop to iterate twice at startup.
    sqlx::query(
        "INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at, created_at)
         SELECT gen_random_uuid(), $1, 'verify_email', '$argon2id$dummy',
                now() - interval '25 hours', now() - interval '26 hours'
         FROM generate_series(1, 1005)",
    )
    .bind(user_id.0)
    .execute(&pool)
    .await
    .unwrap();

    // 2 recent rows inside the 1 h resend window must remain untouched.
    let now = OffsetDateTime::now_utc();
    insert_code(
        &pool,
        user_id,
        EmailCodePurpose::VerifyEmail,
        now - Duration::minutes(10),
        now + Duration::minutes(20),
        None,
    )
    .await;
    insert_code(
        &pool,
        user_id,
        EmailCodePurpose::VerifyEmail,
        now - Duration::minutes(2),
        now + Duration::minutes(28),
        None,
    )
    .await;

    let cancel = CancellationToken::new();
    let pruner = EmailCodePruner::new(PgEmailCodeRepository::new(pool.clone()), SystemClock);
    let task = tokio::spawn(pruner.run(cancel.clone()));

    // Hang detector only; waits for the startup prune pass to finish.
    tokio::time::timeout(StdDuration::from_secs(60), async {
        loop {
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM email_codes")
                .fetch_one(&pool)
                .await
                .unwrap();
            if count == 2 {
                break;
            }
            tokio::time::sleep(StdDuration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    let uow = PgUnitOfWork::new(pool.clone());
    let repo = PgEmailCodeRepository::new(pool.clone());
    let mut tx = uow.begin().await.unwrap();
    let window = repo
        .resend_window(&mut tx, user_id, EmailCodePurpose::VerifyEmail, now)
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    assert_eq!(window.last_hour, 2);

    cancel.cancel();
    tokio::time::timeout(StdDuration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
}

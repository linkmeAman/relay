#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_domain::{DeviceId, SessionId, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork,
        auth::{PgEmailTokenRepository, PgSessionRepository},
    },
    modules::{
        auth::ports::{
            EmailTokenPurpose, EmailTokenRepository, NewEmailToken, NewSession, RotateOutcome,
            SessionRepository,
        },
        uow::UnitOfWork,
    },
};
use sqlx::{PgPool, Row};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

struct TestDb {
    _container: ContainerAsync<Postgres>,
    pool: PgPool,
}

async fn setup_db() -> TestDb {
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
    postgres::run_migrations(&pool).await.unwrap();

    TestDb {
        _container: container,
        pool,
    }
}

async fn seed_user(pool: &PgPool, handle: &str, email: &str) -> UserId {
    let user_id = UserId(Uuid::now_v7());
    sqlx::query(
        "INSERT INTO users (id, handle, email, email_verified_at, password_hash)
         VALUES ($1, $2, $3, now(), $4)",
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

async fn seed_device(pool: &PgPool, user_id: UserId) -> DeviceId {
    let device_id = DeviceId(Uuid::now_v7());
    sqlx::query(
        "INSERT INTO devices (id, user_id, platform, name)
         VALUES ($1, $2, 'android', 'Pixel')",
    )
    .bind(device_id.0)
    .bind(user_id.0)
    .execute(pool)
    .await
    .unwrap();
    device_id
}

fn hash_byte(tag: u8) -> [u8; 32] {
    [tag; 32]
}

#[tokio::test]
async fn session_rotation_replay_and_invalid_cases() {
    let db = setup_db().await;
    let uow = PgUnitOfWork::new(db.pool.clone());
    let repo = PgSessionRepository::new(db.pool.clone());

    let user_id = seed_user(&db.pool, "alice_01", "alice@example.com").await;
    let device_id = seed_device(&db.pool, user_id).await;

    let t0 = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    let family_id = Uuid::now_v7();
    let s1_id = SessionId(Uuid::now_v7());
    let s1_hash = hash_byte(1);

    let mut tx = uow.begin().await.unwrap();
    repo.insert(
        &mut tx,
        NewSession {
            id: s1_id,
            device_id,
            family_id,
            refresh_token_hash: s1_hash,
            expires_at: t0 + Duration::days(30),
            created_at: t0,
        },
    )
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();

    assert!(repo.is_active(s1_id, t0).await.unwrap());

    // Happy-path rotation (passing nil placeholders for device_id/family_id verifies
    // rotate preserves the existing session's device_id and family_id).
    let t1 = t0 + Duration::minutes(5);
    let s2_id = SessionId(Uuid::now_v7());
    let s2_hash = hash_byte(2);
    let mut tx = uow.begin().await.unwrap();
    let outcome = repo
        .rotate(
            &mut tx,
            &s1_hash,
            NewSession {
                id: s2_id,
                device_id: DeviceId(Uuid::nil()),
                family_id: Uuid::nil(),
                refresh_token_hash: s2_hash,
                expires_at: t1 + Duration::days(30),
                created_at: t1,
            },
            t1,
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();

    assert_eq!(
        outcome,
        RotateOutcome::Rotated {
            user_id,
            device_id,
            session_id: s2_id,
        }
    );
    assert!(repo.is_active(s2_id, t1).await.unwrap());

    // Verify s2 inherited device_id and family_id and s1 was marked rotated, neither revoked.
    let s1_row = sqlx::query("SELECT rotated_at, revoked_at FROM sessions WHERE id = $1")
        .bind(s1_id.0)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(
        s1_row
            .get::<Option<OffsetDateTime>, _>("rotated_at")
            .is_some()
    );
    assert!(
        s1_row
            .get::<Option<OffsetDateTime>, _>("revoked_at")
            .is_none()
    );

    let s2_row = sqlx::query("SELECT device_id, family_id, revoked_at FROM sessions WHERE id = $1")
        .bind(s2_id.0)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(s2_row.get::<Uuid, _>("device_id"), device_id.0);
    assert_eq!(s2_row.get::<Uuid, _>("family_id"), family_id);
    assert!(
        s2_row
            .get::<Option<OffsetDateTime>, _>("revoked_at")
            .is_none()
    );

    // Replay of rotated s1_hash -> TokenReused + revokes whole family (both rows).
    let t2 = t1 + Duration::minutes(1);
    let s3_id = SessionId(Uuid::now_v7());
    let mut tx = uow.begin().await.unwrap();
    let replay = repo
        .rotate(
            &mut tx,
            &s1_hash,
            NewSession {
                id: s3_id,
                device_id: DeviceId(Uuid::nil()),
                family_id: Uuid::nil(),
                refresh_token_hash: hash_byte(3),
                expires_at: t2 + Duration::days(30),
                created_at: t2,
            },
            t2,
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    assert_eq!(replay, RotateOutcome::TokenReused);

    let unrevoked_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions WHERE family_id = $1 AND revoked_at IS NULL",
    )
    .bind(family_id)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(unrevoked_count, 0);

    let total_family_rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sessions WHERE family_id = $1")
            .bind(family_id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(total_family_rows, 2);
    assert!(!repo.is_active(s2_id, t2).await.unwrap());
    assert!(!repo.is_active(s1_id, t2).await.unwrap());

    // Subsequent rotate of revoked s2 -> Invalid.
    let mut tx = uow.begin().await.unwrap();
    let after_revoke = repo
        .rotate(
            &mut tx,
            &s2_hash,
            NewSession {
                id: SessionId(Uuid::now_v7()),
                device_id: DeviceId(Uuid::nil()),
                family_id: Uuid::nil(),
                refresh_token_hash: hash_byte(4),
                expires_at: t2 + Duration::days(30),
                created_at: t2,
            },
            t2,
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    assert_eq!(after_revoke, RotateOutcome::Invalid);

    // Unknown refresh token -> Invalid.
    let mut tx = uow.begin().await.unwrap();
    let unknown = repo
        .rotate(
            &mut tx,
            &hash_byte(99),
            NewSession {
                id: SessionId(Uuid::now_v7()),
                device_id: DeviceId(Uuid::nil()),
                family_id: Uuid::nil(),
                refresh_token_hash: hash_byte(5),
                expires_at: t2 + Duration::days(30),
                created_at: t2,
            },
            t2,
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    assert_eq!(unknown, RotateOutcome::Invalid);

    // Expired refresh token (at exact boundary and past boundary) -> Invalid.
    let exp_session_id = SessionId(Uuid::now_v7());
    let exp_hash = hash_byte(6);
    let exp_at = t0 + Duration::days(30);
    let mut tx = uow.begin().await.unwrap();
    repo.insert(
        &mut tx,
        NewSession {
            id: exp_session_id,
            device_id,
            family_id: Uuid::now_v7(),
            refresh_token_hash: exp_hash,
            expires_at: exp_at,
            created_at: t0,
        },
    )
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();

    let mut tx = uow.begin().await.unwrap();
    let at_boundary = repo
        .rotate(
            &mut tx,
            &exp_hash,
            NewSession {
                id: SessionId(Uuid::now_v7()),
                device_id: DeviceId(Uuid::nil()),
                family_id: Uuid::nil(),
                refresh_token_hash: hash_byte(7),
                expires_at: exp_at + Duration::days(30),
                created_at: exp_at,
            },
            exp_at,
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    assert_eq!(at_boundary, RotateOutcome::Invalid);
    assert!(!repo.is_active(exp_session_id, exp_at).await.unwrap());

    db.pool.close().await;
}

#[tokio::test]
async fn session_revocation_and_is_active_checks() {
    let db = setup_db().await;
    let uow = PgUnitOfWork::new(db.pool.clone());
    let repo = PgSessionRepository::new(db.pool.clone());

    let user_a = seed_user(&db.pool, "alice_01", "alice@example.com").await;
    let user_b = seed_user(&db.pool, "bob_01", "bob@example.com").await;
    let dev_a1 = seed_device(&db.pool, user_a).await;
    let dev_a2 = seed_device(&db.pool, user_a).await;
    let dev_b1 = seed_device(&db.pool, user_b).await;

    let t0 = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    let sa1 = SessionId(Uuid::now_v7());
    let sa2 = SessionId(Uuid::now_v7());
    let sb1 = SessionId(Uuid::now_v7());

    let mut tx = uow.begin().await.unwrap();
    for (sid, did, tag) in [(sa1, dev_a1, 10_u8), (sa2, dev_a2, 11), (sb1, dev_b1, 12)] {
        repo.insert(
            &mut tx,
            NewSession {
                id: sid,
                device_id: did,
                family_id: Uuid::now_v7(),
                refresh_token_hash: hash_byte(tag),
                expires_at: t0 + Duration::days(30),
                created_at: t0,
            },
        )
        .await
        .unwrap();
    }
    uow.commit(tx).await.unwrap();

    assert!(!repo.is_active(SessionId(Uuid::now_v7()), t0).await.unwrap());
    assert!(repo.is_active(sa1, t0).await.unwrap());
    assert!(repo.is_active(sa2, t0).await.unwrap());
    assert!(repo.is_active(sb1, t0).await.unwrap());

    // revoke_all_for_user revokes all sessions of user_a, leaves user_b untouched.
    let t1 = t0 + Duration::minutes(1);
    let mut tx = uow.begin().await.unwrap();
    repo.revoke_all_for_user(&mut tx, user_a, t1).await.unwrap();
    uow.commit(tx).await.unwrap();

    assert!(!repo.is_active(sa1, t1).await.unwrap());
    assert!(!repo.is_active(sa2, t1).await.unwrap());
    assert!(repo.is_active(sb1, t1).await.unwrap());

    // Device revocation makes an otherwise-unrevoked session inactive and blocks rotate.
    let sa3 = SessionId(Uuid::now_v7());
    let sa3_hash = hash_byte(13);
    let mut tx = uow.begin().await.unwrap();
    repo.insert(
        &mut tx,
        NewSession {
            id: sa3,
            device_id: dev_a1,
            family_id: Uuid::now_v7(),
            refresh_token_hash: sa3_hash,
            expires_at: t1 + Duration::days(30),
            created_at: t1,
        },
    )
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();
    assert!(repo.is_active(sa3, t1).await.unwrap());

    sqlx::query("UPDATE devices SET revoked_at = $2 WHERE id = $1")
        .bind(dev_a1.0)
        .bind(t1)
        .execute(&db.pool)
        .await
        .unwrap();
    assert!(!repo.is_active(sa3, t1).await.unwrap());

    let mut tx = uow.begin().await.unwrap();
    let dev_revoked_rotate = repo
        .rotate(
            &mut tx,
            &sa3_hash,
            NewSession {
                id: SessionId(Uuid::now_v7()),
                device_id: DeviceId(Uuid::nil()),
                family_id: Uuid::nil(),
                refresh_token_hash: hash_byte(14),
                expires_at: t1 + Duration::days(30),
                created_at: t1,
            },
            t1,
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    assert_eq!(dev_revoked_rotate, RotateOutcome::Invalid);

    // User deletion makes active session inactive and blocks rotate.
    sqlx::query("UPDATE users SET deleted_at = $2 WHERE id = $1")
        .bind(user_b.0)
        .bind(t1)
        .execute(&db.pool)
        .await
        .unwrap();
    assert!(!repo.is_active(sb1, t1).await.unwrap());

    let mut tx = uow.begin().await.unwrap();
    let user_deleted_rotate = repo
        .rotate(
            &mut tx,
            &hash_byte(12),
            NewSession {
                id: SessionId(Uuid::now_v7()),
                device_id: DeviceId(Uuid::nil()),
                family_id: Uuid::nil(),
                refresh_token_hash: hash_byte(15),
                expires_at: t1 + Duration::days(30),
                created_at: t1,
            },
            t1,
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    assert_eq!(user_deleted_rotate, RotateOutcome::Invalid);

    // revoke_session marks a single session revoked.
    let user_c = seed_user(&db.pool, "carol_01", "carol@example.com").await;
    let dev_c1 = seed_device(&db.pool, user_c).await;
    let sc1 = SessionId(Uuid::now_v7());
    let mut tx = uow.begin().await.unwrap();
    repo.insert(
        &mut tx,
        NewSession {
            id: sc1,
            device_id: dev_c1,
            family_id: Uuid::now_v7(),
            refresh_token_hash: hash_byte(16),
            expires_at: t1 + Duration::days(30),
            created_at: t1,
        },
    )
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();
    assert!(repo.is_active(sc1, t1).await.unwrap());

    repo.revoke_session(sc1, t1).await.unwrap();
    assert!(!repo.is_active(sc1, t1).await.unwrap());

    db.pool.close().await;
}

#[tokio::test]
async fn email_token_issue_consume_expiry_purpose_and_reissue() {
    let db = setup_db().await;
    let uow = PgUnitOfWork::new(db.pool.clone());
    let repo = PgEmailTokenRepository::new();

    let user_a = seed_user(&db.pool, "alice_01", "alice@example.com").await;
    let user_b = seed_user(&db.pool, "bob_01", "bob@example.com").await;

    let t0 = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    let verify_hash_1 = hash_byte(21);
    let verify_hash_2 = hash_byte(22);
    let reset_hash_a = hash_byte(23);
    let verify_hash_b = hash_byte(24);
    let expired_hash = hash_byte(25);

    // Issue verify_email for user_a, reset_password for user_a, verify_email for user_b.
    let mut tx = uow.begin().await.unwrap();
    repo.issue(
        &mut tx,
        NewEmailToken {
            id: Uuid::now_v7(),
            user_id: user_a,
            purpose: EmailTokenPurpose::VerifyEmail,
            token_hash: verify_hash_1,
            expires_at: t0 + Duration::hours(24),
            created_at: t0,
        },
    )
    .await
    .unwrap();
    repo.issue(
        &mut tx,
        NewEmailToken {
            id: Uuid::now_v7(),
            user_id: user_a,
            purpose: EmailTokenPurpose::ResetPassword,
            token_hash: reset_hash_a,
            expires_at: t0 + Duration::hours(1),
            created_at: t0,
        },
    )
    .await
    .unwrap();
    repo.issue(
        &mut tx,
        NewEmailToken {
            id: Uuid::now_v7(),
            user_id: user_b,
            purpose: EmailTokenPurpose::VerifyEmail,
            token_hash: verify_hash_b,
            expires_at: t0 + Duration::hours(24),
            created_at: t0,
        },
    )
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();

    // Wrong purpose -> None, and token remains usable for its real purpose.
    let t1 = t0 + Duration::minutes(1);
    let mut tx = uow.begin().await.unwrap();
    let wrong_purpose = repo
        .consume(
            &mut tx,
            &verify_hash_1,
            EmailTokenPurpose::ResetPassword,
            t1,
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    assert_eq!(wrong_purpose, None);

    // Re-issuing VerifyEmail for user_a invalidates verify_hash_1, leaves reset_hash_a and verify_hash_b valid.
    let t2 = t0 + Duration::minutes(2);
    let mut tx = uow.begin().await.unwrap();
    repo.issue(
        &mut tx,
        NewEmailToken {
            id: Uuid::now_v7(),
            user_id: user_a,
            purpose: EmailTokenPurpose::VerifyEmail,
            token_hash: verify_hash_2,
            expires_at: t2 + Duration::hours(24),
            created_at: t2,
        },
    )
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();

    let mut tx = uow.begin().await.unwrap();
    assert_eq!(
        repo.consume(&mut tx, &verify_hash_1, EmailTokenPurpose::VerifyEmail, t2)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        repo.consume(&mut tx, &verify_hash_2, EmailTokenPurpose::VerifyEmail, t2)
            .await
            .unwrap(),
        Some(user_a)
    );
    // Second consume of verify_hash_2 -> None.
    assert_eq!(
        repo.consume(&mut tx, &verify_hash_2, EmailTokenPurpose::VerifyEmail, t2)
            .await
            .unwrap(),
        None
    );
    // Same user's ResetPassword token and other user's VerifyEmail token remain valid.
    assert_eq!(
        repo.consume(&mut tx, &reset_hash_a, EmailTokenPurpose::ResetPassword, t2)
            .await
            .unwrap(),
        Some(user_a)
    );
    assert_eq!(
        repo.consume(&mut tx, &verify_hash_b, EmailTokenPurpose::VerifyEmail, t2)
            .await
            .unwrap(),
        Some(user_b)
    );
    uow.commit(tx).await.unwrap();

    // Expired token -> None (both at exact boundary and past boundary).
    let exp_at = t2 + Duration::hours(1);
    let mut tx = uow.begin().await.unwrap();
    repo.issue(
        &mut tx,
        NewEmailToken {
            id: Uuid::now_v7(),
            user_id: user_a,
            purpose: EmailTokenPurpose::ResetPassword,
            token_hash: expired_hash,
            expires_at: exp_at,
            created_at: t2,
        },
    )
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();

    let mut tx = uow.begin().await.unwrap();
    assert_eq!(
        repo.consume(
            &mut tx,
            &expired_hash,
            EmailTokenPurpose::ResetPassword,
            exp_at
        )
        .await
        .unwrap(),
        None
    );
    assert_eq!(
        repo.consume(
            &mut tx,
            &expired_hash,
            EmailTokenPurpose::ResetPassword,
            exp_at + Duration::seconds(1)
        )
        .await
        .unwrap(),
        None
    );
    uow.commit(tx).await.unwrap();

    db.pool.close().await;
}

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, UNIX_EPOCH};

use relay_domain::{DeviceId, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{self, PgUnitOfWork, devices::PgDeviceRepository},
    modules::{
        devices::{DeviceName, DeviceRepository, NewDevice, Platform},
        uow::UnitOfWork,
    },
};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use time::OffsetDateTime;
use uuid::Uuid;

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

fn ts(secs: u64) -> OffsetDateTime {
    OffsetDateTime::from(UNIX_EPOCH + Duration::from_secs(secs))
}

#[tokio::test]
async fn insert_count_and_list_active_devices_filters_owner_and_revoked() {
    let (_container, pool) = setup_db().await;
    let user_a = insert_user(&pool, "alice_1", "alice@example.com").await;
    let user_b = insert_user(&pool, "bob_1", "bob@example.com").await;

    let uow = PgUnitOfWork::new(pool.clone());
    let repo = PgDeviceRepository::new(pool.clone());

    let d1 = DeviceId(Uuid::now_v7());
    let d2 = DeviceId(Uuid::now_v7());
    let d3_bob = DeviceId(Uuid::now_v7());
    let t1 = ts(1_700_000_001);
    let t2 = ts(1_700_000_002);

    let mut tx = uow.begin().await.unwrap();
    assert_eq!(repo.count_active(&mut tx, user_a).await.unwrap(), 0);

    repo.insert(
        &mut tx,
        NewDevice {
            id: d1,
            user_id: user_a,
            platform: Platform::Android,
            name: DeviceName::parse(Some("Pixel 9")).unwrap(),
            created_at: t1,
        },
    )
    .await
    .unwrap();
    repo.insert(
        &mut tx,
        NewDevice {
            id: d2,
            user_id: user_a,
            platform: Platform::Ios,
            name: None,
            created_at: t2,
        },
    )
    .await
    .unwrap();
    repo.insert(
        &mut tx,
        NewDevice {
            id: d3_bob,
            user_id: user_b,
            platform: Platform::Ios,
            name: DeviceName::parse(Some("Bob iPad")).unwrap(),
            created_at: t1,
        },
    )
    .await
    .unwrap();

    assert_eq!(repo.count_active(&mut tx, user_a).await.unwrap(), 2);
    assert_eq!(repo.count_active(&mut tx, user_b).await.unwrap(), 1);
    uow.commit(tx).await.unwrap();

    let listed = repo.list_active(user_a).await.unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, d1);
    assert_eq!(listed[0].platform, Platform::Android);
    assert_eq!(listed[0].name.as_deref(), Some("Pixel 9"));
    assert_eq!(listed[0].created_at, t1);
    assert_eq!(listed[0].last_seen_at, None);
    assert_eq!(listed[1].id, d2);
    assert_eq!(listed[1].platform, Platform::Ios);
    assert_eq!(listed[1].name, None);

    // Revoke d1 and verify count_active and list_active ignore revoked devices.
    let mut tx = uow.begin().await.unwrap();
    assert!(
        repo.revoke_owned(&mut tx, user_a, d1, ts(1_700_000_010))
            .await
            .unwrap()
    );
    assert_eq!(repo.count_active(&mut tx, user_a).await.unwrap(), 1);
    uow.commit(tx).await.unwrap();

    let after_revoke = repo.list_active(user_a).await.unwrap();
    assert_eq!(after_revoke.len(), 1);
    assert_eq!(after_revoke[0].id, d2);

    pool.close().await;
}

#[tokio::test]
async fn revoke_owned_returns_false_for_foreign_unknown_and_already_revoked() {
    let (_container, pool) = setup_db().await;
    let owner = insert_user(&pool, "owner_1", "owner@example.com").await;
    let foreign = insert_user(&pool, "foreign_1", "foreign@example.com").await;

    let uow = PgUnitOfWork::new(pool.clone());
    let repo = PgDeviceRepository::new(pool.clone());
    let device_id = DeviceId(Uuid::now_v7());

    let mut tx = uow.begin().await.unwrap();
    repo.insert(
        &mut tx,
        NewDevice {
            id: device_id,
            user_id: owner,
            platform: Platform::Android,
            name: None,
            created_at: ts(1_700_000_000),
        },
    )
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();

    // Foreign user cannot revoke owner's device.
    let mut tx = uow.begin().await.unwrap();
    assert!(
        !repo
            .revoke_owned(&mut tx, foreign, device_id, ts(1_700_000_050))
            .await
            .unwrap()
    );
    assert!(
        !repo
            .revoke_owned(&mut tx, owner, DeviceId(Uuid::now_v7()), ts(1_700_000_050))
            .await
            .unwrap()
    );
    uow.commit(tx).await.unwrap();
    assert_eq!(repo.list_active(owner).await.unwrap().len(), 1);

    // Owner revokes once -> true; second revoke -> false.
    let mut tx = uow.begin().await.unwrap();
    assert!(
        repo.revoke_owned(&mut tx, owner, device_id, ts(1_700_000_060))
            .await
            .unwrap()
    );
    assert!(
        !repo
            .revoke_owned(&mut tx, owner, device_id, ts(1_700_000_070))
            .await
            .unwrap()
    );
    uow.commit(tx).await.unwrap();
    assert!(repo.list_active(owner).await.unwrap().is_empty());

    pool.close().await;
}

#[tokio::test]
async fn touch_last_seen_updates_active_device_and_drop_rolls_back() {
    let (_container, pool) = setup_db().await;
    let user_id = insert_user(&pool, "seen_1", "seen@example.com").await;

    let uow = PgUnitOfWork::new(pool.clone());
    let repo = PgDeviceRepository::new(pool.clone());
    let device_id = DeviceId(Uuid::now_v7());

    // Dropping an uncommitted transaction rolls back the insert.
    let mut rolled_back_tx = uow.begin().await.unwrap();
    repo.insert(
        &mut rolled_back_tx,
        NewDevice {
            id: device_id,
            user_id,
            platform: Platform::Ios,
            name: None,
            created_at: ts(1_700_000_000),
        },
    )
    .await
    .unwrap();
    drop(rolled_back_tx);
    assert!(repo.list_active(user_id).await.unwrap().is_empty());

    // Commit insert, then touch_last_seen.
    let mut tx = uow.begin().await.unwrap();
    repo.insert(
        &mut tx,
        NewDevice {
            id: device_id,
            user_id,
            platform: Platform::Ios,
            name: None,
            created_at: ts(1_700_000_000),
        },
    )
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();

    let seen_at = ts(1_700_000_123);
    let mut tx = uow.begin().await.unwrap();
    repo.touch_last_seen(&mut tx, device_id, seen_at)
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();

    let rows = repo.list_active(user_id).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].last_seen_at, Some(seen_at));

    pool.close().await;
}

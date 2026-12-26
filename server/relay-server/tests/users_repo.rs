#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use relay_domain::UserId;
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{self, PgUnitOfWork, users::PgUserRepository},
    modules::{
        uow::UnitOfWork,
        users::{
            ClaimHandleOutcome, CreateUserOutcome, Email, Handle, NewUser, UserLookup, UserService,
        },
    },
};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use time::{OffsetDateTime, macros::datetime};
use tokio::sync::oneshot;
use uuid::Uuid;

async fn setup_postgres() -> (ContainerAsync<Postgres>, PgPool) {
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
    (container, pool)
}

#[tokio::test]
async fn create_find_and_unique_constraint_outcomes() {
    let (_container, pool) = setup_postgres().await;
    let uow = PgUnitOfWork::new(pool.clone());
    let service = UserService::new(PgUserRepository::new(pool.clone()));

    let user_id = UserId(Uuid::now_v7());
    let handle = Handle::parse("Alice_01").unwrap();
    let email = Email::parse("Alice.User@Example.COM").unwrap();
    let phc = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA".to_owned();

    let mut tx = uow.begin().await.unwrap();
    let outcome = service
        .create_user(
            &mut tx,
            NewUser {
                id: user_id,
                handle: handle.clone(),
                email: email.clone(),
                password_hash: phc.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(outcome, CreateUserOutcome::Created);
    uow.commit(tx).await.unwrap();

    // Pending user is NOT returned by VerifiedHandle lookup (ADR-050).
    assert!(
        service
            .find(UserLookup::VerifiedHandle(&handle))
            .await
            .unwrap()
            .is_none()
    );

    // Find by normalized email matches case-insensitively.
    let by_email = service
        .find(UserLookup::NormalizedEmail(&email.normalized()))
        .await
        .unwrap()
        .expect("user should be found by normalized email");
    assert_eq!(by_email.id, user_id);
    assert_eq!(by_email.email.as_str(), "Alice.User@Example.COM");
    assert_eq!(by_email.password_hash, phc);
    assert_eq!(by_email.email_verified_at, None);
    assert_eq!(by_email.deleted_at, None);

    // Unknown handle / email returns None.
    let missing_handle = Handle::parse("nobody_99").unwrap();
    assert!(
        service
            .find(UserLookup::VerifiedHandle(&missing_handle))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        service
            .find(UserLookup::NormalizedEmail("nobody@example.com"))
            .await
            .unwrap()
            .is_none()
    );

    // ADR-050: duplicate handle on a second pending user is allowed on create_user.
    let pending_dup_id = UserId(Uuid::now_v7());
    let mut tx = uow.begin().await.unwrap();
    let dup_handle = service
        .create_user(
            &mut tx,
            NewUser {
                id: pending_dup_id,
                handle: handle.clone(),
                email: Email::parse("other@example.com").unwrap(),
                password_hash: phc.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(dup_handle, CreateUserOutcome::Created);
    uow.commit(tx).await.unwrap();

    // Case-variant duplicate email returns CreateUserOutcome::EmailTaken.
    let mut tx = uow.begin().await.unwrap();
    let dup_email = service
        .create_user(
            &mut tx,
            NewUser {
                id: UserId(Uuid::now_v7()),
                handle: Handle::parse("alice_02").unwrap(),
                email: Email::parse("alice.user@example.com").unwrap(),
                password_hash: phc,
            },
        )
        .await
        .unwrap();
    assert_eq!(dup_email, CreateUserOutcome::EmailTaken);
    drop(tx);

    pool.close().await;
}

#[tokio::test]
async fn verify_password_update_public_lookup_and_lock_active() {
    let (_container, pool) = setup_postgres().await;
    let uow = PgUnitOfWork::new(pool.clone());
    let service = UserService::new(PgUserRepository::new(pool.clone()));

    let active_id = UserId(Uuid::now_v7());
    let active_handle = Handle::parse("bob_active").unwrap();
    let initial_hash = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdDE$aGFzaDE".to_owned();

    let deleted_id = UserId(Uuid::now_v7());
    let deleted_handle = Handle::parse("carol_deleted").unwrap();

    let competitor_id = UserId(Uuid::now_v7());

    let mut tx = uow.begin().await.unwrap();
    assert_eq!(
        service
            .create_user(
                &mut tx,
                NewUser {
                    id: active_id,
                    handle: active_handle.clone(),
                    email: Email::parse("bob@example.com").unwrap(),
                    password_hash: initial_hash.clone(),
                },
            )
            .await
            .unwrap(),
        CreateUserOutcome::Created
    );
    assert_eq!(
        service
            .create_user(
                &mut tx,
                NewUser {
                    id: competitor_id,
                    handle: active_handle.clone(),
                    email: Email::parse("competitor@example.com").unwrap(),
                    password_hash: initial_hash.clone(),
                },
            )
            .await
            .unwrap(),
        CreateUserOutcome::Created
    );
    assert_eq!(
        service
            .create_user(
                &mut tx,
                NewUser {
                    id: deleted_id,
                    handle: deleted_handle.clone(),
                    email: Email::parse("carol@example.com").unwrap(),
                    password_hash: initial_hash.clone(),
                },
            )
            .await
            .unwrap(),
        CreateUserOutcome::Created
    );
    uow.commit(tx).await.unwrap();

    // Unverified user is hidden from find_public_by_handle and VerifiedHandle.
    assert_eq!(
        service.find_public_by_handle(&active_handle).await.unwrap(),
        None
    );

    // Atomically claim handle, set password hash, and mark email verified (ADR-050/051).
    let verified_at: OffsetDateTime = datetime!(2026-12-08 10:00:00 UTC);
    let claimed_hash = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdDI$aGFzaDI".to_owned();
    let mut tx = uow.begin().await.unwrap();
    assert_eq!(
        service
            .claim_and_verify(
                &mut tx,
                active_id,
                &active_handle,
                claimed_hash.clone(),
                verified_at
            )
            .await
            .unwrap(),
        ClaimHandleOutcome::Claimed
    );
    uow.commit(tx).await.unwrap();

    let loaded = service
        .find(UserLookup::VerifiedHandle(&active_handle))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded.email_verified_at, Some(verified_at));
    assert_eq!(loaded.password_hash, claimed_hash);

    // Competitor trying to claim the same handle gets ClaimHandleOutcome::HandleTaken.
    let mut tx = uow.begin().await.unwrap();
    assert_eq!(
        service
            .claim_and_verify(
                &mut tx,
                competitor_id,
                &active_handle,
                "$argon2id$other".to_owned(),
                verified_at
            )
            .await
            .unwrap(),
        ClaimHandleOutcome::HandleTaken
    );
    uow.commit(tx).await.unwrap();

    // update_password_hash updates the verified user's hash.
    let reset_hash = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdDM$aGFzaDM".to_owned();
    let mut tx = uow.begin().await.unwrap();
    assert!(
        service
            .update_password_hash(&mut tx, active_id, reset_hash.clone())
            .await
            .unwrap()
    );
    uow.commit(tx).await.unwrap();
    assert_eq!(
        service
            .find(UserLookup::VerifiedHandle(&active_handle))
            .await
            .unwrap()
            .unwrap()
            .password_hash,
        reset_hash
    );

    // Verified, non-deleted user is visible via find_public_by_handle.
    assert_eq!(
        service.find_public_by_handle(&active_handle).await.unwrap(),
        Some((active_id, active_handle.clone()))
    );

    // Verify carol then tombstone her; verify she disappears from find_public_by_handle
    // and lock_active returns None; update_password_hash returns false.
    let mut tx = uow.begin().await.unwrap();
    assert_eq!(
        service
            .claim_and_verify(
                &mut tx,
                deleted_id,
                &deleted_handle,
                initial_hash,
                verified_at
            )
            .await
            .unwrap(),
        ClaimHandleOutcome::Claimed
    );
    uow.commit(tx).await.unwrap();
    assert_eq!(
        service
            .find_public_by_handle(&deleted_handle)
            .await
            .unwrap(),
        Some((deleted_id, deleted_handle.clone()))
    );

    common::delete_user_at(&pool, deleted_id, verified_at)
        .await
        .unwrap();

    assert_eq!(
        service
            .find_public_by_handle(&deleted_handle)
            .await
            .unwrap(),
        None
    );

    let mut tx = uow.begin().await.unwrap();
    assert!(
        service
            .lock_active(&mut tx, deleted_id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        !service
            .update_password_hash(&mut tx, deleted_id, "unused".to_owned())
            .await
            .unwrap()
    );
    assert!(
        service
            .lock_active(&mut tx, UserId(Uuid::now_v7()))
            .await
            .unwrap()
            .is_none()
    );
    drop(tx);

    // A deleted pending account cannot be promoted, and stays as it was.
    let pending_id = UserId(Uuid::now_v7());
    let pending_handle = Handle::parse("gina_01").unwrap();
    let mut tx = uow.begin().await.unwrap();
    assert_eq!(
        service
            .create_user(
                &mut tx,
                NewUser {
                    id: pending_id,
                    handle: pending_handle.clone(),
                    email: Email::parse("gina@example.com").unwrap(),
                    password_hash: "$argon2id$pending".to_owned(),
                },
            )
            .await
            .unwrap(),
        CreateUserOutcome::Created
    );
    uow.commit(tx).await.unwrap();
    common::delete_user_at(&pool, pending_id, verified_at)
        .await
        .unwrap();
    let mut tx = uow.begin().await.unwrap();
    assert!(
        service
            .claim_and_verify(
                &mut tx,
                pending_id,
                &Handle::parse("gina_02").unwrap(),
                "$argon2id$chosen".to_owned(),
                verified_at,
            )
            .await
            .is_err()
    );
    // Commit, so that a claim that wrongly wrote would show below.
    uow.commit(tx).await.unwrap();
    let row: (String, Option<String>, Option<OffsetDateTime>) =
        sqlx::query_as("SELECT handle, password_hash, email_verified_at FROM users WHERE id = $1")
            .bind(pending_id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(row, (pending_id.0.simple().to_string(), None, None));

    // Verify lock_active acquires a FOR NO KEY UPDATE row lock blocking concurrent lock_active
    // until commit while allowing foreign-key KEY SHARE inserts without waiting.
    let mut tx1 = uow.begin().await.unwrap();
    assert!(
        service
            .lock_active(&mut tx1, active_id)
            .await
            .unwrap()
            .is_some()
    );

    tokio::time::timeout(Duration::from_secs(5), async {
        let mut fk_tx = uow.begin().await.unwrap();
        sqlx::query(
            "INSERT INTO user_events (user_id, event_seq, event_type)
             VALUES ($1, 1, 'conversation.created')",
        )
        .bind(active_id.0)
        .execute(&mut *fk_tx)
        .await
        .unwrap();
        uow.commit(fk_tx).await.unwrap();
    })
    .await
    .expect("FK KEY SHARE insert must not wait on FOR NO KEY UPDATE");

    let (locked_tx, locked_rx) = oneshot::channel();
    let uow2 = uow.clone();
    let svc2 = service.clone();
    let waiter = tokio::spawn(async move {
        let mut tx2 = uow2.begin().await.unwrap();
        let ok = svc2.lock_active(&mut tx2, active_id).await.unwrap();
        let _ = locked_tx.send(ok);
        uow2.commit(tx2).await.unwrap();
    });

    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT 1 FROM pg_stat_activity
                    WHERE pid <> pg_backend_pid()
                      AND state = 'active'
                      AND wait_event IN ('transactionid', 'tuple')
                      AND datname = current_database()
                )",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("second transaction must block on FOR NO KEY UPDATE row lock");
    let mut locked_rx = locked_rx;
    assert!(
        locked_rx.try_recv().is_err(),
        "second transaction must block on FOR NO KEY UPDATE row lock"
    );

    uow.commit(tx1).await.unwrap();
    assert!(locked_rx.await.unwrap().is_some());
    waiter.await.unwrap();

    pool.close().await;
}

#[tokio::test]
async fn email_lookup_skips_deleted_user_while_live_lookups_stay_unchanged() {
    let (_container, pool) = setup_postgres().await;
    let uow = PgUnitOfWork::new(pool.clone());
    let service = UserService::new(PgUserRepository::new(pool.clone()));

    let verified_at = datetime!(2026-12-08 10:00:00 UTC);
    let live_pending_id = UserId(Uuid::now_v7());
    let live_pending_handle = Handle::parse("live_pend").unwrap();
    let live_pending_email = Email::parse("Live.Pending@Example.COM").unwrap();
    let pending_hash = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdDE$aGFzaDE".to_owned();

    let live_verified_id = UserId(Uuid::now_v7());
    let live_verified_handle = Handle::parse("live_ver").unwrap();
    let live_verified_email = Email::parse("Live.Verified@Example.COM").unwrap();
    let verified_hash = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdDI$aGFzaDI".to_owned();

    let del_pending_id = UserId(Uuid::now_v7());
    let del_pending_handle = Handle::parse("del_pend").unwrap();
    let del_pending_email = Email::parse("Del.Pending@Example.COM").unwrap();

    let del_verified_id = UserId(Uuid::now_v7());
    let del_verified_handle = Handle::parse("del_ver").unwrap();
    let del_verified_email = Email::parse("Del.Verified@Example.COM").unwrap();

    let mut tx = uow.begin().await.unwrap();
    for (id, handle, email) in [
        (live_pending_id, &live_pending_handle, &live_pending_email),
        (
            live_verified_id,
            &live_verified_handle,
            &live_verified_email,
        ),
        (del_pending_id, &del_pending_handle, &del_pending_email),
        (del_verified_id, &del_verified_handle, &del_verified_email),
    ] {
        assert_eq!(
            service
                .create_user(
                    &mut tx,
                    NewUser {
                        id,
                        handle: handle.clone(),
                        email: email.clone(),
                        password_hash: pending_hash.clone(),
                    },
                )
                .await
                .unwrap(),
            CreateUserOutcome::Created
        );
    }
    for (id, handle) in [
        (live_verified_id, &live_verified_handle),
        (del_verified_id, &del_verified_handle),
    ] {
        assert_eq!(
            service
                .claim_and_verify(&mut tx, id, handle, verified_hash.clone(), verified_at)
                .await
                .unwrap(),
            ClaimHandleOutcome::Claimed
        );
    }
    uow.commit(tx).await.unwrap();

    for id in [del_pending_id, del_verified_id] {
        common::delete_user_at(&pool, id, verified_at)
            .await
            .unwrap();
    }

    // Give one deleted account a verified handle again: the lookups must refuse it for being deleted.
    sqlx::query("UPDATE users SET handle = $2, email_verified_at = $3 WHERE id = $1")
        .bind(del_verified_id.0)
        .bind(del_verified_handle.as_str())
        .bind(verified_at)
        .execute(&pool)
        .await
        .unwrap();

    // Deleted accounts are skipped by email, handle, public handle, and profile lookups.
    for email in [
        "del.pending@example.com",
        "Del.Pending@Example.COM",
        "del.verified@example.com",
        "Del.Verified@Example.COM",
    ] {
        assert!(
            service
                .find(UserLookup::NormalizedEmail(email))
                .await
                .unwrap()
                .is_none()
        );
    }
    assert!(
        service
            .find(UserLookup::VerifiedHandle(&del_verified_handle))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        service
            .find_public_by_handle(&del_verified_handle)
            .await
            .unwrap(),
        None
    );
    assert!(service.profile(del_pending_id).await.unwrap().is_none());
    assert!(service.profile(del_verified_id).await.unwrap().is_none());

    // Live users retain identical lookup behavior for pending and verified accounts.
    let found_live_pending = service
        .find(UserLookup::NormalizedEmail("live.pending@example.com"))
        .await
        .unwrap()
        .expect("live pending user returned by normalized email");
    assert_eq!(found_live_pending.id, live_pending_id);
    assert_eq!(found_live_pending.email, live_pending_email);
    assert_eq!(found_live_pending.password_hash, pending_hash);
    assert_eq!(found_live_pending.email_verified_at, None);
    assert_eq!(found_live_pending.deleted_at, None);
    assert!(
        service
            .find(UserLookup::VerifiedHandle(&live_pending_handle))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        service
            .find_public_by_handle(&live_pending_handle)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        service
            .profile(live_pending_id)
            .await
            .unwrap()
            .unwrap()
            .email,
        live_pending_email
    );

    let found_live_verified = service
        .find(UserLookup::NormalizedEmail("live.verified@example.com"))
        .await
        .unwrap()
        .expect("live verified user returned by normalized email");
    assert_eq!(found_live_verified.id, live_verified_id);
    assert_eq!(found_live_verified.email, live_verified_email);
    assert_eq!(found_live_verified.password_hash, verified_hash);
    assert_eq!(found_live_verified.email_verified_at, Some(verified_at));
    assert_eq!(found_live_verified.deleted_at, None);
    assert_eq!(
        service
            .find(UserLookup::VerifiedHandle(&live_verified_handle))
            .await
            .unwrap()
            .as_ref()
            .map(|u| u.id),
        Some(live_verified_id)
    );
    assert_eq!(
        service
            .find_public_by_handle(&live_verified_handle)
            .await
            .unwrap(),
        Some((live_verified_id, live_verified_handle))
    );
    assert_eq!(
        service
            .profile(live_verified_id)
            .await
            .unwrap()
            .unwrap()
            .email,
        live_verified_email
    );
    let mut tx = uow.begin().await.unwrap();
    let locked = service
        .lock_active(&mut tx, live_verified_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(locked.password_hash, verified_hash);
    drop(tx);

    pool.close().await;
}

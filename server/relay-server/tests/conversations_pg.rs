#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_domain::{SequenceNumber, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository, users::PgUserRepository,
    },
    modules::{
        conversations::{
            ContactStop,
            ContactStopReason::{self, Block, Ended},
            ContactStopRepository, ConversationRepository, ConversationsService, CreateDirectError,
            DirectKey,
        },
        uow::UnitOfWork,
        users::UserService,
    },
};
use sqlx::PgPool;
use std::time::Duration;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

type StopFixture = (
    ContainerAsync<Postgres>,
    PgPool,
    PgUnitOfWork,
    PgConversationRepository,
    UserId,
    UserId,
);

async fn stop_fixture() -> StopFixture {
    let c = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        c.get_host().await.unwrap(),
        c.get_host_port_ipv4(5432).await.unwrap()
    );
    let cfg =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&cfg).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let (a, b) = (UserId(Uuid::now_v7()), UserId(Uuid::now_v7()));
    let q = "INSERT INTO users (id, handle, email, password_hash) VALUES ($1, $2, $3, 'hash')";
    for (id, handle, email) in [
        (a, "alice_stops", "alice@example.com"),
        (b, "bobby_stops", "bob@example.com"),
    ] {
        sqlx::query(q)
            .bind(id.0)
            .bind(handle)
            .bind(email)
            .execute(&pool)
            .await
            .unwrap();
    }
    (
        c,
        pool.clone(),
        PgUnitOfWork::new(pool),
        PgConversationRepository,
        a,
        b,
    )
}

fn st(
    from: UserId,
    to: UserId,
    reason: ContactStopReason,
    d: Option<u64>,
    r: Option<u64>,
) -> ContactStop {
    ContactStop {
        from_user: from,
        to_user: to,
        reason,
        frozen_delivered_sequence: d.map(SequenceNumber),
        frozen_read_sequence: r.map(SequenceNumber),
    }
}

fn sorted(mut rows: Vec<ContactStop>) -> Vec<ContactStop> {
    rows.sort_by_key(|s| (s.from_user.0, s.to_user.0, s.reason.as_str()));
    rows
}

async fn wait_for_advisory_lock(pool: &PgPool, pid: i32) {
    tokio::time::timeout(Duration::from_secs(60), async {
        while !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE pid = $1 AND locktype = 'advisory' AND NOT granted)",
        )
        .bind(pid)
        .fetch_one(pool)
        .await
        .unwrap()
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("transaction must wait for the advisory lock");
}

#[tokio::test]
async fn direct_conversation_is_unique_and_lists_members() {
    let (_c, pool, uow, repo, a, b) = stop_fixture().await;
    let service = ConversationsService::new(uow.clone(), repo, UuidV7Generator);
    sqlx::query("UPDATE users SET email_verified_at = now() WHERE id = $1 OR id = $2")
        .bind(a.0)
        .bind(b.0)
        .execute(&pool)
        .await
        .unwrap();
    let users = UserService::new(PgUserRepository::new(pool.clone()));
    let (first, created) = service.open_direct(a, b, &users).await.unwrap();
    assert!(created);
    let (second, created) = service.open_direct(b, a, &users).await.unwrap();
    assert!(!created);
    assert_eq!(first.id, second.id);
    let mut tx = uow.begin().await.unwrap();
    let mut expected = vec![a, b];
    expected.sort_by_key(|id| id.0);
    assert_eq!(repo.members(&mut tx, first.id).await.unwrap(), expected);
    assert!(repo.is_member(&mut tx, first.id, a).await.unwrap());
    let key = DirectKey::new(b, a).unwrap();
    assert_eq!(
        repo.create_direct(
            &mut tx,
            relay_domain::ConversationId(Uuid::now_v7()),
            &key,
            b,
            a
        )
        .await,
        Err(CreateDirectError::AlreadyExists)
    );
    assert_eq!(
        repo.find_direct(&mut tx, &key).await.unwrap().unwrap().id,
        first.id
    );
    let rows = repo.list_for_user(&mut tx, a, 10).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, first.id);
    assert_eq!(rows[0].peer_user_id, b);
    assert_eq!(rows[0].last_sequence, 0);
    assert_eq!(rows[0].last_read_sequence, Some(0));
    assert_eq!(rows[0].peer_delivered_sequence, Some(0));
    assert_eq!(rows[0].peer_read_sequence, Some(0));
    for n in 1..=3 {
        assert_eq!(
            repo.next_sequence(&mut tx, first.id).await.unwrap(),
            SequenceNumber(n)
        );
    }
    uow.commit(tx).await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn contact_stops_storage_rules() {
    let (_c, pool, uow, repo, a, b) = stop_fixture().await;
    let c_user = UserId(Uuid::now_v7());
    let q = "INSERT INTO users (id, handle, email, password_hash) VALUES ($1, $2, $3, 'hash')";
    sqlx::query(q)
        .bind(c_user.0)
        .bind("carol_stops")
        .bind("carol@example.com")
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = uow.begin().await.unwrap();
    assert_eq!(repo.stops_between(&mut tx, a, b).await.unwrap(), []);

    let block = st(a, b, Block, Some(5), Some(3));
    assert!(repo.insert_stop(&mut tx, block).await.unwrap());
    assert!(!repo.insert_stop(&mut tx, block).await.unwrap());
    assert_eq!(repo.stops_between(&mut tx, a, b).await.unwrap(), [block]);
    assert_eq!(repo.stops_between(&mut tx, b, a).await.unwrap(), [block]);
    assert!(!repo.remove_stop(&mut tx, b, a, Block).await.unwrap());
    assert!(repo.remove_stop(&mut tx, a, b, Block).await.unwrap());
    assert!(!repo.remove_stop(&mut tx, a, b, Block).await.unwrap());
    assert_eq!(repo.stops_between(&mut tx, a, b).await.unwrap(), []);

    // Each creator's first stop snapshots frozen marks; further stops copy them.
    for row in [
        st(a, b, Block, Some(7), Some(5)),
        st(a, b, Ended, None, None),
        st(b, a, Ended, Some(0), Some(0)),
        st(b, a, Block, None, None),
        st(a, c_user, Block, None, None),
        st(a, c_user, Ended, Some(9), Some(9)),
    ] {
        assert!(repo.insert_stop(&mut tx, row).await.unwrap());
    }
    let expected = sorted(vec![
        st(a, b, Block, Some(7), Some(5)),
        st(a, b, Ended, Some(7), Some(5)),
        st(b, a, Block, Some(0), Some(0)),
        st(b, a, Ended, Some(0), Some(0)),
    ]);
    assert_eq!(
        sorted(repo.stops_between(&mut tx, a, b).await.unwrap()),
        expected
    );
    assert_eq!(
        sorted(repo.stops_between(&mut tx, b, a).await.unwrap()),
        expected
    );
    assert_eq!(
        sorted(repo.stops_between(&mut tx, a, c_user).await.unwrap()),
        [
            st(a, c_user, Block, None, None),
            st(a, c_user, Ended, None, None)
        ]
    );
    assert!(repo.remove_stop(&mut tx, a, b, Block).await.unwrap());
    assert_eq!(
        sorted(repo.stops_between(&mut tx, a, b).await.unwrap()),
        sorted(vec![
            st(a, b, Ended, Some(7), Some(5)),
            st(b, a, Block, Some(0), Some(0)),
            st(b, a, Ended, Some(0), Some(0)),
        ])
    );
    assert!(
        repo.insert_stop(&mut tx, st(a, b, Block, Some(9), Some(9)))
            .await
            .unwrap()
    );
    assert_eq!(
        sorted(repo.stops_between(&mut tx, a, b).await.unwrap()),
        expected
    );
    uow.commit(tx).await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn pair_lock_is_sorted_and_blocks_the_reversed_order() {
    let (_c, pool, uow, repo, a, b) = stop_fixture().await;
    let mut first = uow.begin().await.unwrap();
    repo.lock_pair(&mut first, a, b).await.unwrap();
    let mut reversed = uow.begin().await.unwrap();
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *reversed)
        .await
        .unwrap();
    let waiting = tokio::spawn(async move {
        repo.lock_pair(&mut reversed, b, a).await.unwrap();
        reversed
    });
    wait_for_advisory_lock(&pool, pid).await;
    let mut other = uow.begin().await.unwrap();
    sqlx::query("SET LOCAL lock_timeout = '60s'")
        .execute(&mut *other)
        .await
        .unwrap();
    repo.lock_pair(&mut other, a, UserId(Uuid::now_v7()))
        .await
        .unwrap();
    uow.commit(other).await.unwrap();
    uow.commit(first).await.unwrap();
    let reversed = tokio::time::timeout(Duration::from_secs(60), waiting)
        .await
        .expect("reversed pair must proceed after release")
        .unwrap();
    uow.commit(reversed).await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn colliding_pairs_serialize_and_pair_lock_is_reentrant() {
    let (_c, pool, uow, repo, _, _) = stop_fixture().await;
    let a = UserId(Uuid::from_u128(1));
    let b1 = UserId(Uuid::from_u128(0x01000000_0000_0000_0000_000000ee447b));
    let b2 = UserId(Uuid::from_u128(0x01000000_0000_0000_0000_000001bf75e6));
    let mut first = uow.begin().await.unwrap();
    repo.lock_pair(&mut first, a, b1).await.unwrap();
    repo.lock_pair(&mut first, a, b1).await.unwrap();

    let mut second = uow.begin().await.unwrap();
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *second)
        .await
        .unwrap();
    let waiting = tokio::spawn(async move {
        repo.lock_pair(&mut second, a, b2).await.unwrap();
        second
    });
    wait_for_advisory_lock(&pool, pid).await;
    uow.commit(first).await.unwrap();
    let second = tokio::time::timeout(Duration::from_secs(60), waiting)
        .await
        .expect("colliding pair must proceed after release")
        .unwrap();
    uow.commit(second).await.unwrap();
    pool.close().await;
}

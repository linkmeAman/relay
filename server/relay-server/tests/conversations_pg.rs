#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_domain::{SequenceNumber, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{self, PgUnitOfWork, conversations::PgConversationRepository},
    modules::{
        conversations::{
            ConversationRepository, ConversationsService, CreateDirectError, DirectKey,
        },
        uow::UnitOfWork,
    },
};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

#[tokio::test]
async fn direct_conversation_is_unique_and_lists_members() {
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
    let a = UserId(Uuid::now_v7());
    let b = UserId(Uuid::now_v7());
    for (id, handle, email) in [
        (a, "alice_1", "alice@example.com"),
        (b, "bobby_1", "bob@example.com"),
    ] {
        sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, $2, $3, $4)")
            .bind(id.0)
            .bind(handle)
            .bind(email)
            .bind("hash")
            .execute(&pool)
            .await
            .unwrap();
    }
    let uow = PgUnitOfWork::new(pool.clone());
    let repo = PgConversationRepository;
    let service = ConversationsService::new(uow.clone(), repo, UuidV7Generator);
    let (first, created) = service.open_direct(a, b).await.unwrap();
    assert!(created);
    let (second, created) = service.open_direct(b, a).await.unwrap();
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

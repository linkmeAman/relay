#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_domain::{ClientMessageId, ConversationId, DeviceId, MessageId, SequenceNumber, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository,
        messaging::PgMessageRepository, ports::PgMessagingPorts,
    },
    modules::{
        conversations::ConversationRepository,
        messaging::{
            ContentType, InsertMessageError, MessageBody, MessageRepository, MessagingService,
            NewMessage, SendCommand,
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
async fn messaging_idempotency_sequences_and_history() {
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
    let user = UserId(Uuid::now_v7());
    let device = DeviceId(Uuid::now_v7());
    let conversation = ConversationId(Uuid::now_v7());
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'alice_1', 'a@example.com', 'hash')").bind(user.0).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(device.0)
        .bind(user.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', 'test')")
        .bind(conversation.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversation_counters (conversation_id) VALUES ($1)")
        .bind(conversation.0)
        .execute(&pool)
        .await
        .unwrap();
    let uow = PgUnitOfWork::new(pool.clone());
    let repo = PgMessageRepository;
    let mut tx = uow.begin().await.unwrap();
    let mut first = None;
    for n in 1..=5 {
        let sequence = PgConversationRepository
            .next_sequence(&mut tx, conversation)
            .await
            .unwrap();
        assert_eq!(sequence, SequenceNumber(n));
        let message = NewMessage {
            id: MessageId(Uuid::now_v7()),
            conversation_id: conversation,
            sender_id: user,
            sender_device_id: device,
            client_message_id: ClientMessageId(Uuid::now_v7()),
            content_type: ContentType::TextPlain,
            body: MessageBody::new(format!("message {n}")).unwrap(),
        };
        let stored = repo
            .insert_message(&mut tx, &message, sequence)
            .await
            .unwrap();
        assert_eq!(
            repo.find_by_idempotency_key(&mut tx, user, message.client_message_id)
                .await
                .unwrap(),
            Some(stored)
        );
        if n == 1 {
            first = Some(message);
        }
    }
    let first = first.unwrap();
    assert_eq!(
        repo.insert_message(&mut tx, &first, SequenceNumber(6))
            .await,
        Err(InsertMessageError::DuplicateKey)
    );
    assert!(
        repo.find_by_idempotency_key(&mut tx, user, first.client_message_id)
            .await
            .unwrap()
            .is_some()
    );
    sqlx::query("UPDATE messages SET parked_at = now() WHERE id = $1")
        .bind(first.id.0)
        .execute(&mut *tx)
        .await
        .unwrap();
    let page1 = repo.history(&mut tx, conversation, None, 2).await.unwrap();
    assert_eq!(
        page1
            .messages
            .iter()
            .map(|m| m.sequence_number.0)
            .collect::<Vec<_>>(),
        vec![5, 4]
    );
    assert_eq!(page1.next_before, Some(SequenceNumber(4)));
    let page2 = repo
        .history(&mut tx, conversation, page1.next_before, 2)
        .await
        .unwrap();
    assert_eq!(
        page2
            .messages
            .iter()
            .map(|m| m.sequence_number.0)
            .collect::<Vec<_>>(),
        vec![3, 2]
    );
    assert_eq!(page2.next_before, Some(SequenceNumber(2)));
    let page3 = repo
        .history(&mut tx, conversation, page2.next_before, 2)
        .await
        .unwrap();
    assert_eq!(
        page3
            .messages
            .iter()
            .map(|m| m.sequence_number.0)
            .collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(page3.next_before, None);
    assert!(page3.messages[0].parked_at.is_some());
    uow.commit(tx).await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn history_and_retry_survive_a_missing_sender_device() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.unwrap(),
        container.get_host_port_ipv4(5432).await.unwrap()
    );
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let user = UserId(Uuid::now_v7());
    let device = DeviceId(Uuid::now_v7());
    let conversation = ConversationId(Uuid::now_v7());
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'alice_1', 'a@example.com', 'hash')")
        .bind(user.0).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(device.0)
        .bind(user.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', 'test')")
        .bind(conversation.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversation_counters (conversation_id) VALUES ($1)")
        .bind(conversation.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2)")
        .bind(conversation.0)
        .bind(user.0)
        .execute(&pool)
        .await
        .unwrap();

    let peer = UserId(Uuid::now_v7());
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'bob_1', 'b@example.com', 'hash')")
        .bind(peer.0).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2)")
        .bind(conversation.0)
        .bind(peer.0)
        .execute(&pool)
        .await
        .unwrap();

    let service = MessagingService::new(PgMessagingPorts::new(pool.clone()));
    let first = SendCommand {
        conversation_id: conversation,
        client_message_id: ClientMessageId(Uuid::now_v7()),
        content_type: ContentType::TextPlain,
        body: MessageBody::new("first".into()).unwrap(),
    };
    let accepted = service.send(user, device, first.clone()).await.unwrap();
    let second = SendCommand {
        client_message_id: ClientMessageId(Uuid::now_v7()),
        body: MessageBody::new("second".into()).unwrap(),
        ..first.clone()
    };
    let accepted_second = service.send(user, device, second).await.unwrap();
    sqlx::query("ALTER TABLE messages ALTER COLUMN sender_device_id DROP NOT NULL")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE messages SET parked_at = now(), sender_device_id = NULL WHERE id = $1")
        .bind(accepted.message_id.0)
        .execute(&pool)
        .await
        .unwrap();

    let uow = PgUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.unwrap();
    let page = PgMessageRepository
        .history(&mut tx, conversation, None, 10)
        .await
        .unwrap();
    assert_eq!(page.messages.len(), 2);
    assert_eq!(page.messages[0].id, accepted_second.message_id);
    assert_eq!(page.messages[0].sender_device_id, Some(device));
    assert_eq!(page.messages[1].id, accepted.message_id);
    assert_eq!(page.messages[1].sender_device_id, None);
    assert!(page.messages[1].parked_at.is_some());
    uow.commit(tx).await.unwrap();

    let retry = service.send(user, device, first.clone()).await.unwrap();
    assert!(retry.duplicate);
    assert_eq!(retry.message_id, accepted.message_id);
    assert_eq!(retry.sequence_number, accepted.sequence_number);
    assert_eq!(retry.created_at, accepted.created_at);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
    let third = SendCommand {
        client_message_id: ClientMessageId(Uuid::now_v7()),
        body: MessageBody::new("third".into()).unwrap(),
        ..first
    };
    let accepted_third = service.send(user, device, third).await.unwrap();
    let stored_device: Uuid =
        sqlx::query_scalar("SELECT sender_device_id FROM messages WHERE id = $1")
            .bind(accepted_third.message_id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored_device, device.0);
    pool.close().await;
}

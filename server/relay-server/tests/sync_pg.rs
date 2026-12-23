#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_domain::{ConversationId, EventSeq, MessageId, SequenceNumber, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{self, PgUnitOfWork, sync::PgSyncRepository},
    modules::{
        sync::{EventType, NewUserEvent, SyncError, SyncRepository, SyncService},
        uow::UnitOfWork,
    },
};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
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

fn message_event(conv: ConversationId, msg: MessageId, seq: u64) -> NewUserEvent {
    NewUserEvent {
        event_type: EventType::MessageNew,
        conversation_id: Some(conv),
        message_id: Some(msg),
        sequence_number: Some(SequenceNumber(seq)),
        actor_id: None,
    }
}

#[tokio::test]
async fn lazy_counter_starts_at_one_two_users_independent_and_rollback_undoes_append() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_sync", "alice.sync@example.com").await;
    let bob = insert_user(&pool, "bob_sync", "bob.sync@example.com").await;

    let uow = PgUnitOfWork::new(pool.clone());
    let repo = PgSyncRepository;
    let service = SyncService::new(uow.clone(), repo);

    // No counter row yet -> head is 0.
    let mut tx = uow.begin().await.unwrap();
    assert_eq!(repo.head(&mut tx, alice).await.unwrap(), EventSeq(0));
    assert_eq!(repo.head(&mut tx, bob).await.unwrap(), EventSeq(0));
    uow.commit(tx).await.unwrap();

    // Uncommitted append rolls back cleanly.
    let conv_id = ConversationId(Uuid::now_v7());
    let msg_1 = MessageId(Uuid::now_v7());
    let mut dropped_tx = uow.begin().await.unwrap();
    let seq = service
        .append(&mut dropped_tx, alice, message_event(conv_id, msg_1, 1))
        .await
        .unwrap();
    assert_eq!(seq, EventSeq(1));
    drop(dropped_tx);

    let mut tx = uow.begin().await.unwrap();
    assert_eq!(repo.head(&mut tx, alice).await.unwrap(), EventSeq(0));
    uow.commit(tx).await.unwrap();

    // Committed appends start at 1 for each user independently.
    let msg_2 = MessageId(Uuid::now_v7());
    let msg_bob = MessageId(Uuid::now_v7());
    let mut tx = uow.begin().await.unwrap();
    assert_eq!(
        service
            .append(
                &mut tx,
                alice,
                NewUserEvent {
                    event_type: EventType::ConversationCreated,
                    conversation_id: Some(conv_id),
                    message_id: None,
                    sequence_number: None,
                    actor_id: None,
                },
            )
            .await
            .unwrap(),
        EventSeq(1)
    );
    assert_eq!(
        service
            .append(&mut tx, alice, message_event(conv_id, msg_2, 1))
            .await
            .unwrap(),
        EventSeq(2)
    );
    assert_eq!(
        service
            .append(&mut tx, bob, message_event(conv_id, msg_bob, 2))
            .await
            .unwrap(),
        EventSeq(1)
    );
    assert_eq!(repo.head(&mut tx, alice).await.unwrap(), EventSeq(2));
    assert_eq!(repo.head(&mut tx, bob).await.unwrap(), EventSeq(1));
    uow.commit(tx).await.unwrap();

    let alice_page = service.page(alice, EventSeq(0), 10).await.unwrap();
    assert_eq!(alice_page.head, EventSeq(2));
    assert!(alice_page.caught_up);
    assert_eq!(alice_page.events.len(), 2);
    assert_eq!(alice_page.events[0].user_id, alice);
    assert_eq!(alice_page.events[0].event_seq, EventSeq(1));
    assert_eq!(
        alice_page.events[0].event_type,
        EventType::ConversationCreated
    );
    assert_eq!(alice_page.events[0].conversation_id, Some(conv_id));
    assert_eq!(alice_page.events[0].message_id, None);
    assert_eq!(alice_page.events[0].sequence_number, None);

    assert_eq!(alice_page.events[1].event_seq, EventSeq(2));
    assert_eq!(alice_page.events[1].event_type, EventType::MessageNew);
    assert_eq!(alice_page.events[1].message_id, Some(msg_2));
    assert_eq!(
        alice_page.events[1].sequence_number,
        Some(SequenceNumber(1))
    );

    let bob_page = service.page(bob, EventSeq(0), 10).await.unwrap();
    assert_eq!(bob_page.head, EventSeq(1));
    assert!(bob_page.caught_up);
    assert_eq!(bob_page.events.len(), 1);
    assert_eq!(bob_page.events[0].user_id, bob);
    assert_eq!(bob_page.events[0].message_id, Some(msg_bob));

    pool.close().await;
}

#[tokio::test]
async fn page_after_n_and_head_and_reset_threshold() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_page", "alice.page@example.com").await;
    let bob = insert_user(&pool, "bob_page", "bob.page@example.com").await;

    let uow = PgUnitOfWork::new(pool.clone());
    let service = SyncService::new(uow.clone(), PgSyncRepository);
    let conv_id = ConversationId(Uuid::now_v7());

    let mut tx = uow.begin().await.unwrap();
    for i in 1..=5_u64 {
        let seq = service
            .append(
                &mut tx,
                alice,
                message_event(conv_id, MessageId(Uuid::now_v7()), i),
            )
            .await
            .unwrap();
        assert_eq!(seq, EventSeq(i));
    }
    service
        .append(
            &mut tx,
            bob,
            message_event(conv_id, MessageId(Uuid::now_v7()), 1),
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();

    // Page after 2 with limit 2 -> events 3, 4; not caught up.
    let page1 = service.page(alice, EventSeq(2), 2).await.unwrap();
    assert_eq!(page1.head, EventSeq(5));
    assert!(!page1.caught_up);
    assert_eq!(
        page1.events.iter().map(|e| e.event_seq).collect::<Vec<_>>(),
        vec![EventSeq(3), EventSeq(4)]
    );

    // Page after 4 with limit 10 -> event 5; caught up.
    let page2 = service.page(alice, EventSeq(4), 10).await.unwrap();
    assert_eq!(page2.head, EventSeq(5));
    assert!(page2.caught_up);
    assert_eq!(
        page2.events.iter().map(|e| e.event_seq).collect::<Vec<_>>(),
        vec![EventSeq(5)]
    );

    // Page after 5 -> empty; caught up.
    let page3 = service.page(alice, EventSeq(5), 10).await.unwrap();
    assert!(page3.events.is_empty());
    assert_eq!(page3.head, EventSeq(5));
    assert!(page3.caught_up);

    // Advance counter past RESET_THRESHOLD to verify ResetRequired on Postgres head.
    sqlx::query("UPDATE user_event_counters SET last_event_seq = 1005 WHERE user_id = $1")
        .bind(alice.0)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        service.page(alice, EventSeq(4), 10).await,
        Err(SyncError::ResetRequired {
            head: EventSeq(1005)
        })
    );
    let at_head = service.page(alice, EventSeq(1005), 10).await.unwrap();
    assert!(at_head.events.is_empty());
    assert_eq!(at_head.head, EventSeq(1005));
    assert!(at_head.caught_up);

    pool.close().await;
}

#[tokio::test]
async fn page_reads_receipt_events_with_and_without_actor_id_and_rejects_unknown_type() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_rcpt_pg", "alice.rcpt.pg@example.com").await;
    let bob = insert_user(&pool, "bob_rcpt_pg", "bob.rcpt.pg@example.com").await;

    let uow = PgUnitOfWork::new(pool.clone());
    let service = SyncService::new(uow, PgSyncRepository);
    let conv_id = ConversationId(Uuid::now_v7());
    let msg_id = MessageId(Uuid::now_v7());

    sqlx::query("INSERT INTO user_event_counters (user_id, last_event_seq) VALUES ($1, 4)")
        .bind(alice.0)
        .execute(&pool)
        .await
        .unwrap();

    // Insert receipt rows directly (PR2a is readers-only; no production writer emits them yet).
    sqlx::query(
        "INSERT INTO user_events (user_id, event_seq, event_type, conversation_id, message_id, sequence_number, actor_id)
         VALUES ($1, 1, 'message.delivered', $2, $3, 10, $4),
                ($1, 2, 'message.delivered', $2, $3, 11, NULL),
                ($1, 3, 'message.read', $2, NULL, 10, $4),
                ($1, 4, 'message.read', $2, NULL, 11, NULL)",
    )
    .bind(alice.0)
    .bind(conv_id.0)
    .bind(msg_id.0)
    .bind(bob.0)
    .execute(&pool)
    .await
    .unwrap();

    let page = service.page(alice, EventSeq(0), 10).await.unwrap();
    assert_eq!(page.head, EventSeq(4));
    assert!(page.caught_up);
    assert_eq!(page.events.len(), 4);

    assert_eq!(page.events[0].event_type, EventType::MessageDelivered);
    assert_eq!(page.events[0].message_id, Some(msg_id));
    assert_eq!(page.events[0].sequence_number, Some(SequenceNumber(10)));
    assert_eq!(page.events[0].actor_id, Some(bob));

    assert_eq!(page.events[1].event_type, EventType::MessageDelivered);
    assert_eq!(page.events[1].message_id, Some(msg_id));
    assert_eq!(page.events[1].sequence_number, Some(SequenceNumber(11)));
    assert_eq!(page.events[1].actor_id, None);

    assert_eq!(page.events[2].event_type, EventType::MessageRead);
    assert_eq!(page.events[2].message_id, None);
    assert_eq!(page.events[2].sequence_number, Some(SequenceNumber(10)));
    assert_eq!(page.events[2].actor_id, Some(bob));

    assert_eq!(page.events[3].event_type, EventType::MessageRead);
    assert_eq!(page.events[3].message_id, None);
    assert_eq!(page.events[3].sequence_number, Some(SequenceNumber(11)));
    assert_eq!(page.events[3].actor_id, None);

    // An unknown event type still fails with UnknownEventType as today.
    sqlx::query("UPDATE user_event_counters SET last_event_seq = 5 WHERE user_id = $1")
        .bind(alice.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO user_events (user_id, event_seq, event_type, conversation_id)
         VALUES ($1, 5, 'future.unknown.event', $2)",
    )
    .bind(alice.0)
    .bind(conv_id.0)
    .execute(&pool)
    .await
    .unwrap();

    assert_eq!(
        service.page(alice, EventSeq(4), 10).await,
        Err(SyncError::UnknownEventType)
    );

    pool.close().await;
}

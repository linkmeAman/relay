#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_domain::{ConversationId, EventSeq, MessageId, SequenceNumber, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{self, PgTx, PgUnitOfWork, sync::PgSyncRepository},
    modules::{
        sync::{
            EventPage, EventType, NewUserEvent, SyncError, SyncRepository, SyncService, UserEvent,
        },
        uow::UnitOfWork,
    },
};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{future::Future, sync::Mutex, time::Duration};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use tokio::sync::oneshot;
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
async fn parked_event_round_trip_and_page() {
    let (_container, pool) = setup_db().await;
    let recipient = insert_user(&pool, "parked_recipient", "parked.recipient@example.com").await;
    let actor = insert_user(&pool, "parked_actor", "parked.actor@example.com").await;
    let conversation = ConversationId(Uuid::now_v7());
    let uow = PgUnitOfWork::new(pool.clone());
    let service = SyncService::new(uow.clone(), PgSyncRepository);
    let mut tx = uow.begin().await.unwrap();
    let events = [
        message_event(conversation, MessageId(Uuid::now_v7()), 1),
        NewUserEvent {
            event_type: EventType::MessageParked,
            conversation_id: Some(conversation),
            message_id: None,
            sequence_number: Some(SequenceNumber(42)),
            actor_id: Some(actor),
        },
        message_event(conversation, MessageId(Uuid::now_v7()), 2),
    ];
    for (index, event) in events.into_iter().enumerate() {
        assert_eq!(
            service.append(&mut tx, recipient, event).await.unwrap(),
            EventSeq(index as u64 + 1)
        );
    }
    uow.commit(tx).await.unwrap();

    let first = service.page(recipient, EventSeq(0), 2).await.unwrap();
    assert_eq!(first.head, EventSeq(3));
    assert!(!first.caught_up);
    assert_eq!(first.events.len(), 2);
    assert_eq!(first.events[0].event_seq, EventSeq(1));
    assert_eq!(first.events[0].event_type, EventType::MessageNew);
    let parked = &first.events[1];
    assert_eq!(parked.event_seq, EventSeq(2));
    assert_eq!(parked.event_type, EventType::MessageParked);
    assert_eq!(parked.conversation_id, conversation);
    assert_eq!(parked.actor_id, Some(actor));
    assert_eq!(parked.message_id, None);
    assert_eq!(parked.sequence_number, Some(SequenceNumber(42)));
    let next = service.page(recipient, parked.event_seq, 2).await.unwrap();
    assert_eq!(next.head, EventSeq(3));
    assert!(next.caught_up);
    assert_eq!(next.events.len(), 1);
    assert_eq!(next.events[0].event_seq, EventSeq(3));
    assert_eq!(next.events[0].event_type, EventType::MessageNew);
    pool.close().await;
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
    assert_eq!(alice_page.events[0].conversation_id, conv_id);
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
async fn page_reads_receipt_events_with_and_without_actor_id_and_resets_past_unknown_type() {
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

    // An unknown event type needs a reset to the user's head (`ADR-056`).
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
        Err(SyncError::ResetRequired { head: EventSeq(5) })
    );

    pool.close().await;
}

const UNKNOWN_TYPE: &str = "future.secret.event";

/// Commits a good event through the real append path.
async fn commit_good(pool: &PgPool, user: UserId) -> EventSeq {
    commit_event(pool, user, Some(ConversationId(Uuid::now_v7()))).await
}

async fn commit_event(
    pool: &PgPool,
    user: UserId,
    conversation_id: Option<ConversationId>,
) -> EventSeq {
    let uow = PgUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.unwrap();
    let seq = SyncService::new(uow.clone(), PgSyncRepository)
        .append(
            &mut tx,
            user,
            NewUserEvent {
                event_type: EventType::MessageNew,
                conversation_id,
                message_id: Some(MessageId(Uuid::now_v7())),
                sequence_number: Some(SequenceNumber(1)),
                actor_id: None,
            },
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    seq
}

/// Commits an event of a type that this server does not know, as a newer writer would.
async fn commit_unknown_type(pool: &PgPool, user: UserId) -> EventSeq {
    let uow = PgUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.unwrap();
    let seq = PgSyncRepository
        .next_event_seq(&mut tx, user)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO user_events (user_id, event_seq, event_type, conversation_id)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(user.0)
    .bind(i64::try_from(seq.0).unwrap())
    .bind(UNKNOWN_TYPE)
    .bind(Uuid::now_v7())
    .execute(&mut *tx)
    .await
    .unwrap();
    uow.commit(tx).await.unwrap();
    seq
}

async fn execute_for(pool: &PgPool, user: UserId, sql: &'static str) {
    let done = sqlx::query(sql).bind(user.0).execute(pool).await.unwrap();
    assert!(done.rows_affected() > 0);
}

#[derive(Clone, Copy, PartialEq)]
enum HoldAfter {
    HeadRead,
    PageRead,
}

/// The real repository, held once after one of its reads until the test releases it.
struct HeldRepository {
    after: HoldAfter,
    hold: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
}

impl HeldRepository {
    async fn hold(&self, read: HoldAfter) {
        if read != self.after {
            return;
        }
        let hold = self.hold.lock().unwrap().take();
        if let Some((reached, release)) = hold {
            reached.send(()).unwrap();
            release.await.unwrap();
        }
    }
}

impl SyncRepository<PgTx> for HeldRepository {
    async fn next_event_seq(&self, tx: &mut PgTx, user: UserId) -> Result<EventSeq, SyncError> {
        PgSyncRepository.next_event_seq(tx, user).await
    }

    async fn insert_event(
        &self,
        tx: &mut PgTx,
        user: UserId,
        seq: EventSeq,
        event: &NewUserEvent,
    ) -> Result<(), SyncError> {
        PgSyncRepository.insert_event(tx, user, seq, event).await
    }

    async fn page_events(
        &self,
        tx: &mut PgTx,
        user: UserId,
        after: EventSeq,
        limit: usize,
    ) -> Result<Vec<UserEvent>, SyncError> {
        let events = PgSyncRepository.page_events(tx, user, after, limit).await;
        self.hold(HoldAfter::PageRead).await;
        events
    }

    async fn head(&self, tx: &mut PgTx, user: UserId) -> Result<EventSeq, SyncError> {
        let head = PgSyncRepository.head(tx, user).await;
        self.hold(HoldAfter::HeadRead).await;
        head
    }
}

/// Pages from cursor 0 and runs `meanwhile` while that page is held after the given read.
async fn page_held(
    pool: &PgPool,
    user: UserId,
    after: HoldAfter,
    meanwhile: impl Future<Output = ()>,
) -> Result<EventPage, SyncError> {
    let (reached_tx, reached) = oneshot::channel();
    let (release, release_rx) = oneshot::channel();
    let service = SyncService::new(
        PgUnitOfWork::new(pool.clone()),
        HeldRepository {
            after,
            hold: Mutex::new(Some((reached_tx, release_rx))),
        },
    );
    let (page, ()) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(service.page(user, EventSeq(0), 100), async {
            reached.await.unwrap();
            meanwhile.await;
            release.send(()).unwrap();
        })
    })
    .await
    .expect("the page must be held and must then finish without waiting for a lock");
    page
}

#[tokio::test]
async fn page_resets_past_an_unknown_type_and_a_missing_conversation() {
    let (_container, pool) = setup_db().await;
    let service = SyncService::new(PgUnitOfWork::new(pool.clone()), PgSyncRepository);

    let alice = insert_user(&pool, "alice_unknown", "alice.unknown@example.com").await;
    commit_good(&pool, alice).await;
    assert_eq!(commit_unknown_type(&pool, alice).await, EventSeq(2));
    commit_good(&pool, alice).await;
    let bob = insert_user(&pool, "bob_missing", "bob.missing@example.com").await;
    commit_good(&pool, bob).await;
    assert_eq!(commit_event(&pool, bob, None).await, EventSeq(2));
    commit_good(&pool, bob).await;

    for user in [alice, bob] {
        assert_eq!(
            service.page(user, EventSeq(0), 100).await,
            Err(SyncError::ResetRequired { head: EventSeq(3) })
        );
        // A page that ends before the bad event is not affected, and neither is one after it.
        let before = service.page(user, EventSeq(0), 1).await.unwrap();
        assert_eq!(before.events.len(), 1);
        assert!(!before.caught_up);
        let after = service.page(user, EventSeq(2), 100).await.unwrap();
        assert_eq!(after.events.len(), 1);
        assert!(after.caught_up);
    }

    pool.close().await;
}

#[tokio::test]
async fn page_resets_to_the_reread_head_when_the_bad_event_commits_after_the_first_head_read() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_race", "alice.race@example.com").await;
    // The head must be above the cursor, or no page is read.
    assert_eq!(commit_good(&pool, alice).await, EventSeq(1));

    let page = page_held(&pool, alice, HoldAfter::HeadRead, async {
        assert_eq!(commit_unknown_type(&pool, alice).await, EventSeq(2));
    })
    .await;
    assert_eq!(page, Err(SyncError::ResetRequired { head: EventSeq(2) }));

    pool.close().await;
}

async fn isolation(tx: &mut PgTx) -> String {
    sqlx::query_scalar("SHOW transaction_isolation")
        .fetch_one(&mut **tx)
        .await
        .unwrap()
}

/// The reread must see commits made after the page read, also when the database defaults to a
/// stricter isolation level (`ADR-056`).
#[tokio::test]
async fn page_resets_to_a_head_committed_after_detection_under_any_default_isolation() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_iso", "alice.iso@example.com").await;
    commit_unknown_type(&pool, alice).await;

    // Deliberately not the production pool (`TST-006`): its connections default to a stricter
    // level. The first round below uses the production pool.
    let strict_pool = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET default_transaction_isolation = 'repeatable read'")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();

    // Control: a plain BEGIN on this pool keeps showing the old head, so it would fail below.
    let mut plain = strict_pool.begin().await.unwrap();
    assert_eq!(isolation(&mut plain).await, "repeatable read");
    assert_eq!(
        PgSyncRepository.head(&mut plain, alice).await.unwrap(),
        EventSeq(1)
    );
    assert_eq!(commit_good(&pool, alice).await, EventSeq(2));
    assert_eq!(
        PgSyncRepository.head(&mut plain, alice).await.unwrap(),
        EventSeq(1)
    );
    plain.rollback().await.unwrap();

    let uow = PgUnitOfWork::new(strict_pool.clone());
    let mut tx = uow.begin().await.unwrap();
    assert_eq!(isolation(&mut tx).await, "read committed");
    uow.commit(tx).await.unwrap();

    for (paging_pool, default, head) in [
        (&pool, "read committed", 3),
        (&strict_pool, "repeatable read", 4),
    ] {
        let effective: String = sqlx::query_scalar("SHOW default_transaction_isolation")
            .fetch_one(paging_pool)
            .await
            .unwrap();
        assert_eq!(effective, default);
        let page = page_held(paging_pool, alice, HoldAfter::PageRead, async {
            assert_eq!(commit_good(&pool, alice).await, EventSeq(head));
        })
        .await;
        assert_eq!(
            page,
            Err(SyncError::ResetRequired {
                head: EventSeq(head)
            }),
            "default isolation {default}"
        );
    }

    strict_pool.close().await;
    pool.close().await;
}

#[tokio::test]
async fn page_reset_does_not_wait_for_an_uncommitted_append() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_lock", "alice.lock@example.com").await;
    commit_unknown_type(&pool, alice).await;

    let uow = PgUnitOfWork::new(pool.clone());
    let mut append = uow.begin().await.unwrap();
    let page = page_held(&pool, alice, HoldAfter::PageRead, async {
        let service = SyncService::new(uow.clone(), PgSyncRepository);
        let event = message_event(ConversationId(Uuid::now_v7()), MessageId(Uuid::now_v7()), 1);
        assert_eq!(
            service.append(&mut append, alice, event).await.unwrap(),
            EventSeq(2)
        );
        let blocked =
            sqlx::query("SELECT 1 FROM user_event_counters WHERE user_id = $1 FOR SHARE NOWAIT")
                .bind(alice.0)
                .execute(&pool)
                .await
                .unwrap_err();
        let code = blocked.as_database_error().unwrap().code().unwrap();
        assert_eq!(code, "55P03", "the append must hold the counter lock");
    })
    .await;
    assert_eq!(page, Err(SyncError::ResetRequired { head: EventSeq(1) }));
    uow.commit(append).await.unwrap();

    pool.close().await;
}

#[tokio::test]
async fn page_reports_a_counter_that_is_behind_an_unrepresentable_event() {
    let (_container, pool) = setup_db().await;

    // Lower than the bad event from the start.
    let alice = insert_user(&pool, "alice_low", "alice.low@example.com").await;
    commit_good(&pool, alice).await;
    commit_good(&pool, alice).await;
    commit_unknown_type(&pool, alice).await;
    execute_for(
        &pool,
        alice,
        "UPDATE user_event_counters SET last_event_seq = 2 WHERE user_id = $1",
    )
    .await;
    let service = SyncService::new(PgUnitOfWork::new(pool.clone()), PgSyncRepository);
    assert_eq!(
        service.page(alice, EventSeq(0), 100).await,
        Err(SyncError::CounterBehindEvent)
    );

    // Gone when it is read again. A counter that is missing from the start reads as head 0, and
    // then no page is read at all.
    let bob = insert_user(&pool, "bob_gone", "bob.gone@example.com").await;
    commit_unknown_type(&pool, bob).await;
    let page = page_held(
        &pool,
        bob,
        HoldAfter::PageRead,
        execute_for(
            &pool,
            bob,
            "DELETE FROM user_event_counters WHERE user_id = $1",
        ),
    )
    .await;
    assert_eq!(page, Err(SyncError::CounterBehindEvent));

    pool.close().await;
}

#[tokio::test]
async fn page_reset_head_does_not_depend_on_events_pruned_after_detection() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_prune", "alice.prune@example.com").await;
    commit_good(&pool, alice).await;
    commit_unknown_type(&pool, alice).await;
    assert_eq!(commit_good(&pool, alice).await, EventSeq(3));

    let page = page_held(&pool, alice, HoldAfter::PageRead, async {
        execute_for(
            &pool,
            alice,
            "DELETE FROM user_events WHERE user_id = $1 AND event_seq <= 3",
        )
        .await;
        execute_for(
            &pool,
            alice,
            "UPDATE user_event_counters SET pruned_before_seq = 3 WHERE user_id = $1",
        )
        .await;
    })
    .await;
    assert_eq!(page, Err(SyncError::ResetRequired { head: EventSeq(3) }));

    pool.close().await;
}

#[tokio::test]
async fn contact_changed_is_stored_in_owner_stream_between_events() {
    let (_container, pool) = setup_db().await;
    let owner = insert_user(&pool, "event_owner", "event_owner@example.com").await;
    let other = insert_user(&pool, "event_other", "event_other@example.com").await;
    let uow = PgUnitOfWork::new(pool.clone());
    let sync = SyncService::new(uow.clone(), PgSyncRepository);
    let conversation = ConversationId(Uuid::now_v7());
    let mut tx = uow.begin().await.unwrap();
    for event_type in [
        EventType::ConversationCreated,
        EventType::ContactChanged,
        EventType::ConversationCreated,
    ] {
        sync.append(
            &mut tx,
            owner,
            NewUserEvent {
                event_type,
                conversation_id: Some(conversation),
                message_id: None,
                sequence_number: None,
                actor_id: None,
            },
        )
        .await
        .unwrap();
    }
    uow.commit(tx).await.unwrap();
    let page = sync.page(owner, EventSeq(0), 10).await.unwrap();
    assert_eq!(
        page.events
            .iter()
            .map(|event| event.event_type)
            .collect::<Vec<_>>(),
        vec![
            EventType::ConversationCreated,
            EventType::ContactChanged,
            EventType::ConversationCreated
        ]
    );
    let changed = &page.events[1];
    assert_eq!(changed.event_seq, EventSeq(2));
    assert_eq!(changed.conversation_id, conversation);
    assert_eq!(
        (
            changed.message_id,
            changed.sequence_number,
            changed.actor_id
        ),
        (None, None, None)
    );
    assert!(
        sync.page(other, EventSeq(0), 10)
            .await
            .unwrap()
            .events
            .is_empty()
    );
    pool.close().await;
}

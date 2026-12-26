#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{ClientMessageId, ConversationId, DeviceId, EventSeq, SequenceNumber, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgTx, PgUnitOfWork,
        conversations::PgConversationRepository,
        devices::PgDeviceRepository,
        outbox::PgOutboxWriter,
        ports::{PgAuthPorts, PgMessagingPorts, PgReceiptsPorts},
        sync::PgSyncRepository,
        users::PgUserRepository,
    },
    modules::{
        auth::{
            AuthService, AuthServiceError, PasswordHasherPool, SessionKicker, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        conversations::{AdvancingMember, ContactStopReason, ContactStopsService},
        devices::{InactiveCause, Platform},
        messaging::{ContentType, MessageBody, MessagingService, SendCommand},
        receipts::{
            DeliveryCandidateSnapshot, DeliveryRecomputeSnapshot, DeliverySnapshotRepository,
            ReadOutcome, ReceiptsError, ReceiptsPorts, ReceiptsService,
        },
        sync::{RESET_THRESHOLD, SyncService},
        uow::StorageError,
        users::{Email, Handle, Password, UserService},
    },
};
use sqlx::{PgPool, migrate::Migrator};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use tokio::{
    sync::{Barrier, watch},
    task::JoinHandle,
};
use uuid::Uuid;

async fn setup_db() -> (ContainerAsync<Postgres>, PgPool) {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let pool = connect_container(&container).await;
    postgres::run_migrations(&pool).await.unwrap();
    (container, pool)
}

async fn connect_container(container: &ContainerAsync<Postgres>) -> PgPool {
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let db_url = format!("postgres://postgres:postgres@{host}:{port}/postgres");
    let config = DatabaseConfig::from_env(|key| match key {
        "RELAY_DATABASE_URL" => Some(db_url.clone()),
        _ => None,
    })
    .unwrap();
    postgres::connect_pool(&config).await.unwrap()
}

fn receipts_service(pool: PgPool) -> Arc<ReceiptsService<PgReceiptsPorts>> {
    Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool)))
}

fn messaging_service(pool: PgPool) -> Arc<MessagingService<PgMessagingPorts>> {
    Arc::new(MessagingService::new(PgMessagingPorts::new(pool)))
}

#[derive(Clone, Default)]
struct RecordingEmailSender {
    messages: Arc<Mutex<Vec<OutgoingEmail>>>,
}

impl EmailSender for RecordingEmailSender {
    async fn send(&self, msg: OutgoingEmail) -> Result<(), EmailError> {
        self.messages.lock().unwrap().push(msg);
        Ok(())
    }
}

impl RecordingEmailSender {
    fn last_verify_code(&self) -> String {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m.subject.ends_with("is your Relay code"))
            .unwrap()
            .subject
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    }

    fn last_reset_code(&self) -> String {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m.subject == "Reset your Relay password")
            .unwrap()
            .text_body
            .lines()
            .next()
            .unwrap()
            .to_owned()
    }
}

#[derive(Clone, Default)]
struct NoopKicker;

impl SessionKicker for NoopKicker {
    fn kick_session(&self, _: relay_domain::SessionId) {}
    fn kick_family(&self, _: relay_server::modules::auth::SessionFamily) {}
    fn kick_device(&self, _: DeviceId) {}
    fn kick_user(&self, _: UserId) {}
}

fn auth_service(
    pool: PgPool,
    sender: &RecordingEmailSender,
) -> Arc<AuthService<PgAuthPorts<RecordingEmailSender, NoopKicker>>> {
    let ports = PgAuthPorts::new(pool, sender.clone(), NoopKicker);
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret)]).unwrap();
    Arc::new(AuthService::new(
        ports,
        PasswordHasherPool::new(2),
        keys,
        "https://relay.example".into(),
    ))
}

async fn insert_user_with_id(pool: &PgPool, id: UserId, handle: &str) -> UserId {
    sqlx::query(
        "INSERT INTO users (id, handle, email, email_verified_at, password_hash)
         VALUES ($1, $2, $3, now(), '$argon2id$v=19$m=19456,t=2,p=1$salt$hash')",
    )
    .bind(id.0)
    .bind(handle)
    .bind(format!("{handle}@example.com"))
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn insert_user(pool: &PgPool, handle: &str) -> UserId {
    insert_user_with_id(pool, UserId(Uuid::now_v7()), handle).await
}

async fn insert_device(pool: &PgPool, user_id: UserId) -> DeviceId {
    let id = DeviceId(Uuid::now_v7());
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(id.0)
        .bind(user_id.0)
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn create_direct_chat(pool: &PgPool, a: UserId, b: UserId) -> ConversationId {
    let conv = ConversationId(Uuid::now_v7());
    let mut ids = [a.0.to_string(), b.0.to_string()];
    ids.sort();
    let key = format!("{}:{}", ids[0], ids[1]);
    sqlx::query("INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', $2)")
        .bind(conv.0)
        .bind(key)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversation_counters (conversation_id) VALUES ($1)")
        .bind(conv.0)
        .execute(pool)
        .await
        .unwrap();
    for u in [a, b] {
        sqlx::query("INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2)")
            .bind(conv.0)
            .bind(u.0)
            .execute(pool)
            .await
            .unwrap();
    }
    conv
}

fn send_cmd(conv: ConversationId) -> SendCommand {
    SendCommand {
        conversation_id: conv,
        client_message_id: ClientMessageId(Uuid::now_v7()),
        content_type: ContentType::TextPlain,
        body: MessageBody::new("hello".into()).unwrap(),
    }
}

async fn wait_for_wait_event_count(pool: &PgPool, event: &str, min_count: i64) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM pg_stat_activity
                 WHERE wait_event = $1 AND datname = current_database()",
            )
            .bind(event)
            .fetch_one(pool)
            .await
            .unwrap();
            if count >= min_count {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("transaction must reach lock barrier");
}

async fn deadlock_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT deadlocks FROM pg_stat_database WHERE datname = current_database()")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn device_acked_seq(pool: &PgPool, device: DeviceId) -> i64 {
    sqlx::query_scalar("SELECT acked_event_seq FROM devices WHERE id = $1")
        .bind(device.0)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn member_delivered_seq(pool: &PgPool, conv: ConversationId, user: UserId) -> i64 {
    sqlx::query_scalar(
        "SELECT last_delivered_sequence FROM conversation_members
         WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv.0)
    .bind(user.0)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn delivered_events_for(pool: &PgPool, user: UserId) -> Vec<(Uuid, Uuid, i64, Option<Uuid>)> {
    sqlx::query_as(
        "SELECT conversation_id, message_id, sequence_number, actor_id
         FROM user_events
         WHERE user_id = $1 AND event_type = 'message.delivered'
         ORDER BY event_seq ASC",
    )
    .bind(user.0)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn max_outbox_id(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM outbox_events")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn wake_heads_since(pool: &PgPool, user: UserId, after_id: i64) -> Vec<i64> {
    sqlx::query_scalar(
        "SELECT (payload->>'event_head')::bigint
         FROM outbox_events
         WHERE topic = 'wake' AND user_id = $1 AND id > $2
         ORDER BY id ASC",
    )
    .bind(user.0)
    .bind(after_id)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn latest_delivered_event_seq(pool: &PgPool, user: UserId) -> i64 {
    sqlx::query_scalar(
        "SELECT MAX(event_seq)
         FROM user_events
         WHERE user_id = $1 AND event_type = 'message.delivered'",
    )
    .bind(user.0)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn point1_boundaries_empty_head_threshold_and_pruned_floor() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_p1").await;
    let device = insert_device(&pool, alice).await;
    let svc = receipts_service(pool.clone());

    // Empty log (no user_event_counters row): cursor 0 is valid no-op, cursor 1 is InvalidCursor.
    assert_eq!(
        svc.ack_cursor(alice, device, EventSeq(1)).await,
        Err(ReceiptsError::InvalidCursor)
    );
    let empty_ok = svc.ack_cursor(alice, device, EventSeq(0)).await.unwrap();
    assert_eq!(empty_ok.cursor, EventSeq(0));
    assert_eq!(empty_ok.receipts_emitted, 0);
    let ctr_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM user_event_counters WHERE user_id = $1)")
            .bind(alice.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!ctr_exists, "empty ack 0 must not create a counter row");

    // Populate counter head = RESET_THRESHOLD + 5, pruned = 0 -> retained_floor = 5.
    let head = RESET_THRESHOLD + 5;
    sqlx::query(
        "INSERT INTO user_event_counters (user_id, last_event_seq, pruned_before_seq)
         VALUES ($1, $2, 0)",
    )
    .bind(alice.0)
    .bind(i64::try_from(head).unwrap())
    .execute(&pool)
    .await
    .unwrap();

    assert_eq!(
        svc.ack_cursor(alice, device, EventSeq(head + 1)).await,
        Err(ReceiptsError::InvalidCursor)
    );
    assert_eq!(
        svc.ack_cursor(alice, device, EventSeq(4)).await,
        Err(ReceiptsError::ResetRequired {
            head: EventSeq(head)
        })
    );
    let at_threshold = svc.ack_cursor(alice, device, EventSeq(5)).await.unwrap();
    assert_eq!(at_threshold.cursor, EventSeq(5));
    assert_eq!(device_acked_seq(&pool, device).await, 5);

    // Pruned floor dominates when pruned_before_seq > head - RESET_THRESHOLD.
    sqlx::query("UPDATE user_event_counters SET pruned_before_seq = 200 WHERE user_id = $1")
        .bind(alice.0)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        svc.ack_cursor(alice, device, EventSeq(199)).await,
        Err(ReceiptsError::ResetRequired {
            head: EventSeq(head)
        })
    );
    let at_pruned = svc.ack_cursor(alice, device, EventSeq(200)).await.unwrap();
    assert_eq!(at_pruned.cursor, EventSeq(200));

    // Fully pruned log (pruned_before_seq == head): below head -> ResetRequired, equal head -> valid.
    sqlx::query("UPDATE user_event_counters SET pruned_before_seq = $2 WHERE user_id = $1")
        .bind(alice.0)
        .bind(i64::try_from(head).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        svc.ack_cursor(alice, device, EventSeq(head - 1)).await,
        Err(ReceiptsError::ResetRequired {
            head: EventSeq(head)
        })
    );
    let at_full = svc.ack_cursor(alice, device, EventSeq(head)).await.unwrap();
    assert_eq!(at_full.cursor, EventSeq(head));

    pool.close().await;
}

#[tokio::test]
async fn pruning_races_inside_window_past_cursor_and_with_zero_candidates() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_prune").await;
    let bob = insert_user(&pool, "bob_prune").await;
    let bob_dev = insert_device(&pool, bob).await;
    let alice_dev = insert_device(&pool, alice).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    let msg_svc = messaging_service(pool.clone());
    let rcpt_svc = receipts_service(pool.clone());

    // Bob receives 3 messages (event_seq 1, 2, 3) and acks 1 initially (prev_max = 1).
    let m1 = msg_svc
        .send(alice, alice_dev, send_cmd(conv))
        .await
        .unwrap();
    let m2 = msg_svc
        .send(alice, alice_dev, send_cmd(conv))
        .await
        .unwrap();
    let _m3 = msg_svc
        .send(alice, alice_dev, send_cmd(conv))
        .await
        .unwrap();
    rcpt_svc
        .ack_cursor(bob, bob_dev, EventSeq(1))
        .await
        .unwrap();
    assert_eq!(member_delivered_seq(&pool, conv, bob).await, 1);

    // 1. Pause Bob's ack(3) right after updating devices(bob_dev), prune to 2 (inside (1, 3]).
    sqlx::raw_sql(
        "CREATE FUNCTION pause_bob_device_ack() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.acked_event_seq = 3 THEN
                PERFORM pg_advisory_xact_lock(801);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_bob_device_ack AFTER UPDATE OF acked_event_seq ON devices
        FOR EACH ROW EXECUTE FUNCTION pause_bob_device_ack();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(801)")
        .execute(&mut *blocker)
        .await
        .unwrap();

    let rcpt_clone = Arc::clone(&rcpt_svc);
    let ack_task =
        tokio::spawn(async move { rcpt_clone.ack_cursor(bob, bob_dev, EventSeq(3)).await });
    wait_for_wait_event_count(&pool, "advisory", 1).await;

    // Prune event_seq <= 2 while ack(3) is paused between Step 2 and Step 3.
    let mut prune_tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE user_event_counters SET pruned_before_seq = 2 WHERE user_id = $1")
        .bind(bob.0)
        .execute(&mut *prune_tx)
        .await
        .unwrap();
    sqlx::query("DELETE FROM user_events WHERE user_id = $1 AND event_seq <= 2")
        .bind(bob.0)
        .execute(&mut *prune_tx)
        .await
        .unwrap();
    prune_tx.commit().await.unwrap();
    blocker.commit().await.unwrap();

    // Recovery discovery kicks in because prev_max (1) < pruned_before_seq (2), covering m2 & m3.
    let out = ack_task.await.unwrap().unwrap();
    assert_eq!(out.receipts_emitted, 1);
    assert_eq!(member_delivered_seq(&pool, conv, bob).await, 3);
    assert_eq!(m2.sequence_number.0, 2);
    let alice_receipts = delivered_events_for(&pool, alice).await;
    assert_eq!(alice_receipts.len(), 2);
    assert_eq!(alice_receipts[1].2, 3);

    // 2. Prune past cursor between Step 3 (with candidate) and Step 4 (recompute) -> rollback + ResetRequired.
    sqlx::raw_sql(
        "DROP TRIGGER pause_bob_device_ack ON devices; DROP FUNCTION pause_bob_device_ack();",
    )
    .execute(&pool)
    .await
    .unwrap();
    let m4 = msg_svc
        .send(alice, alice_dev, send_cmd(conv))
        .await
        .unwrap();
    let _m5 = msg_svc
        .send(alice, alice_dev, send_cmd(conv))
        .await
        .unwrap();
    assert_eq!(m4.sequence_number.0, 4);

    // Hold FOR UPDATE on Bob's conversation_members row so ack(4) blocks in Step 4 after Step 3.
    let mut cm_blocker = pool.begin().await.unwrap();
    sqlx::query(
        "SELECT 1 FROM conversation_members WHERE conversation_id = $1 AND user_id = $2 FOR UPDATE",
    )
    .bind(conv.0)
    .bind(bob.0)
    .fetch_one(&mut *cm_blocker)
    .await
    .unwrap();

    let outbox_before_rollback = max_outbox_id(&pool).await;
    let rcpt_clone = Arc::clone(&rcpt_svc);
    let ack_task =
        tokio::spawn(async move { rcpt_clone.ack_cursor(bob, bob_dev, EventSeq(4)).await });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;

    // Concurrent pruner advances pruned_before_seq to 5 (> cursor 4) before cm_blocker commits.
    let mut prune_tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE user_event_counters SET pruned_before_seq = 5 WHERE user_id = $1")
        .bind(bob.0)
        .execute(&mut *prune_tx)
        .await
        .unwrap();
    sqlx::query("DELETE FROM user_events WHERE user_id = $1 AND event_seq <= 5")
        .bind(bob.0)
        .execute(&mut *prune_tx)
        .await
        .unwrap();
    prune_tx.commit().await.unwrap();
    cm_blocker.commit().await.unwrap();

    assert_eq!(
        ack_task.await.unwrap(),
        Err(ReceiptsError::ResetRequired { head: EventSeq(5) })
    );
    assert_eq!(
        device_acked_seq(&pool, bob_dev).await,
        3,
        "device cursor must roll back when pruned past cursor"
    );
    assert_eq!(member_delivered_seq(&pool, conv, bob).await, 3);
    assert_eq!(delivered_events_for(&pool, alice).await.len(), 2);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM outbox_events WHERE id > $1")
            .bind(outbox_before_rollback)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0,
        "rolled-back ack must not insert wake rows"
    );

    // 3. Zero-candidate final pruning check: intercept after discover_candidates returns empty,
    // prune past cursor, then verify recompute_and_check_pruning rolls back the tx.
    struct PruneBetweenZeroCandAndFinalCheck {
        inner: PgReceiptsPorts,
        pool: PgPool,
        bob: UserId,
        fired: AtomicBool,
    }
    impl ReceiptsPorts for PruneBetweenZeroCandAndFinalCheck {
        type Uow = PgUnitOfWork;
        type Devices = PgDeviceRepository;
        type Conversations = PgConversationRepository;
        type Sync = PgSyncRepository;
        type Snapshots = Self;
        type Outbox = PgOutboxWriter;
        fn uow(&self) -> &Self::Uow {
            self.inner.uow()
        }
        fn devices(&self) -> &Self::Devices {
            self.inner.devices()
        }
        fn conversations(&self) -> &Self::Conversations {
            self.inner.conversations()
        }
        fn sync(&self) -> &Self::Sync {
            self.inner.sync()
        }
        fn snapshots(&self) -> &Self::Snapshots {
            self
        }
        fn outbox(&self) -> &Self::Outbox {
            self.inner.outbox()
        }
    }
    impl DeliverySnapshotRepository<PgTx> for PruneBetweenZeroCandAndFinalCheck {
        async fn discover_candidates(
            &self,
            tx: &mut PgTx,
            user_id: UserId,
            prev_max: EventSeq,
            cursor: EventSeq,
        ) -> Result<DeliveryCandidateSnapshot, StorageError> {
            self.inner
                .snapshots()
                .discover_candidates(tx, user_id, prev_max, cursor)
                .await
        }
        async fn recompute_and_check_pruning(
            &self,
            tx: &mut PgTx,
            user_id: UserId,
            cursor: EventSeq,
            locked: &[AdvancingMember],
        ) -> Result<DeliveryRecomputeSnapshot, StorageError> {
            if !self.fired.swap(true, Ordering::SeqCst) {
                sqlx::query(
                    "UPDATE user_event_counters SET pruned_before_seq = 8 WHERE user_id = $1",
                )
                .bind(self.bob.0)
                .execute(&self.pool)
                .await
                .unwrap();
            }
            self.inner
                .snapshots()
                .recompute_and_check_pruning(tx, user_id, cursor, locked)
                .await
        }
    }

    let carol = insert_user(&pool, "carol_zero_cand").await;
    let carol_dev = insert_device(&pool, carol).await;
    let sync = SyncService::new(PgUnitOfWork::new(pool.clone()), PgSyncRepository);
    let mut tx = pool.begin().await.unwrap();
    for _ in 0..8 {
        sync.append(
            &mut tx,
            carol,
            relay_server::modules::sync::NewUserEvent {
                event_type: relay_server::modules::sync::EventType::ConversationCreated,
                conversation_id: Some(conv),
                message_id: None,
                sequence_number: None,
                actor_id: None,
            },
        )
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    let wrapped = ReceiptsService::new(PruneBetweenZeroCandAndFinalCheck {
        inner: PgReceiptsPorts::new(pool.clone()),
        pool: pool.clone(),
        bob: carol,
        fired: AtomicBool::new(false),
    });
    assert_eq!(
        wrapped.ack_cursor(carol, carol_dev, EventSeq(6)).await,
        Err(ReceiptsError::ResetRequired { head: EventSeq(8) })
    );
    assert_eq!(device_acked_seq(&pool, carol_dev).await, 0);
    let _ = m1;

    pool.close().await;
}

#[tokio::test]
async fn upgrade_baseline_repeated_lower_two_devices_revoked_and_several_senders() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let pool = connect_container(&container).await;

    // 1. Apply migrations through 0006 (N-1 schema), seed historical chats, then apply 0007.
    let mut migrator = Migrator::new(std::path::Path::new("migrations"))
        .await
        .unwrap();
    migrator.migrations.to_mut().retain(|m| m.version <= 6);
    migrator.run(&pool).await.unwrap();

    let rcpt_user = insert_user(&pool, "rcpt_upgrade").await;
    let s1 = insert_user_with_id(
        &pool,
        UserId(Uuid::from_u128(0x019b_0000_0000_7000_8000_0000_0000_0001)),
        "sender_a",
    )
    .await;
    let s2 = insert_user_with_id(
        &pool,
        UserId(Uuid::from_u128(0x019b_0000_0000_7000_8000_0000_0000_0002)),
        "sender_b",
    )
    .await;
    let s3 = insert_user_with_id(
        &pool,
        UserId(Uuid::from_u128(0x019b_0000_0000_7000_8000_0000_0000_0003)),
        "sender_c",
    )
    .await;
    let d1 = insert_device(&pool, rcpt_user).await;
    let d2 = insert_device(&pool, rcpt_user).await;
    let d_revoked = insert_device(&pool, rcpt_user).await;
    sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
        .bind(d_revoked.0)
        .execute(&pool)
        .await
        .unwrap();
    let ds1 = insert_device(&pool, s1).await;
    let ds2 = insert_device(&pool, s2).await;
    let ds3 = insert_device(&pool, s3).await;

    let c1 = create_direct_chat(&pool, rcpt_user, s1).await;
    let c_own_only = create_direct_chat(&pool, rcpt_user, s2).await;

    // Seed messages and user_events directly on N-1 schema (no 0007 columns yet).
    let mut c1_peer_last_id = Uuid::nil();
    for (idx, (conv, sender, dev, seq, ev_seq)) in [
        (c1, s1, ds1, 1_i64, 1_i64),
        (c1, s1, ds1, 2_i64, 2_i64),
        (c1, rcpt_user, d1, 3_i64, 3_i64),
        (c_own_only, rcpt_user, d1, 1_i64, 4_i64),
    ]
    .into_iter()
    .enumerate()
    {
        let msg_id = Uuid::now_v7();
        if idx == 1 {
            c1_peer_last_id = msg_id;
        }
        sqlx::query(
            "UPDATE conversation_counters SET last_sequence = $2 WHERE conversation_id = $1",
        )
        .bind(conv.0)
        .bind(seq)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO messages (id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, body)
             VALUES ($1, $2, $3, $4, $5, $6, 'text/plain', '\\x6869')",
        )
        .bind(msg_id)
        .bind(conv.0)
        .bind(seq)
        .bind(sender.0)
        .bind(dev.0)
        .bind(Uuid::now_v7())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO user_event_counters (user_id, last_event_seq)
             VALUES ($1, $2)
             ON CONFLICT (user_id) DO UPDATE SET last_event_seq = $2",
        )
        .bind(rcpt_user.0)
        .bind(ev_seq)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO user_events (user_id, event_seq, event_type, conversation_id, message_id, sequence_number)
             VALUES ($1, $2, 'message.new', $3, $4, $5)",
        )
        .bind(rcpt_user.0)
        .bind(ev_seq)
        .bind(conv.0)
        .bind(msg_id)
        .bind(seq)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Upgrade to 0007.
    postgres::run_migrations(&pool).await.unwrap();
    let msg_svc = messaging_service(pool.clone());
    let rcpt_svc = receipts_service(pool.clone());

    // Revoked device is rejected.
    assert_eq!(
        rcpt_svc.ack_cursor(rcpt_user, d_revoked, EventSeq(1)).await,
        Err(ReceiptsError::Inactive(InactiveCause::DeviceRevoked))
    );

    // Two active devices of the same user ack concurrently -> at most one receipt per chat!
    sqlx::raw_sql(
        "CREATE FUNCTION pause_first_device_ack() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.acked_event_seq = 4 THEN
                PERFORM pg_advisory_xact_lock(802);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_first_device_ack AFTER UPDATE OF acked_event_seq ON devices
        FOR EACH ROW EXECUTE FUNCTION pause_first_device_ack();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(802)")
        .execute(&mut *blocker)
        .await
        .unwrap();

    let r1 = Arc::clone(&rcpt_svc);
    let t1 = tokio::spawn(async move { r1.ack_cursor(rcpt_user, d1, EventSeq(4)).await });
    wait_for_wait_event_count(&pool, "advisory", 1).await;

    let r2 = Arc::clone(&rcpt_svc);
    let t2 = tokio::spawn(async move { r2.ack_cursor(rcpt_user, d2, EventSeq(4)).await });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;

    blocker.commit().await.unwrap();
    let (res1, res2) = tokio::join!(t1, t2);
    assert_eq!(res1.unwrap().unwrap().receipts_emitted, 1);
    assert_eq!(res2.unwrap().unwrap().receipts_emitted, 0);

    // First ack after upgrade emitted 1 cumulative receipt for c1 (peer's seq 2) and 0 for c_own_only.
    let s1_events = delivered_events_for(&pool, s1).await;
    assert_eq!(s1_events.len(), 1);
    assert_eq!(s1_events[0].0, c1.0);
    assert_eq!(s1_events[0].1, c1_peer_last_id);
    assert_eq!(s1_events[0].2, 2);
    assert_eq!(s1_events[0].3, Some(rcpt_user.0));
    assert!(delivered_events_for(&pool, s2).await.is_empty());
    assert_eq!(member_delivered_seq(&pool, c1, rcpt_user).await, 3);
    assert_eq!(member_delivered_seq(&pool, c_own_only, rcpt_user).await, 1);

    // Repeated and lower cursors emit zero receipts and never move device cursors backwards.
    let repeat = rcpt_svc
        .ack_cursor(rcpt_user, d1, EventSeq(4))
        .await
        .unwrap();
    assert_eq!(repeat.receipts_emitted, 0);
    let lower = rcpt_svc
        .ack_cursor(rcpt_user, d1, EventSeq(2))
        .await
        .unwrap();
    assert_eq!(lower.receipts_emitted, 0);
    assert_eq!(device_acked_seq(&pool, d1).await, 4);

    // Revoked device's acked_event_seq still counts toward prev_max: revoke d1 (at 4), add d3 (at 0),
    // d3 acking 2 moves d3 to 2 and emits 0 receipts because prev_max = 4.
    sqlx::raw_sql(
        "DROP TRIGGER pause_first_device_ack ON devices; DROP FUNCTION pause_first_device_ack();",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
        .bind(d1.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
        .bind(d2.0)
        .execute(&pool)
        .await
        .unwrap();
    let d3 = insert_device(&pool, rcpt_user).await;
    let partial = rcpt_svc
        .ack_cursor(rcpt_user, d3, EventSeq(2))
        .await
        .unwrap();
    assert_eq!(partial.prev_max, EventSeq(4));
    assert_eq!(partial.receipts_emitted, 0);
    assert_eq!(device_acked_seq(&pool, d3).await, 2);

    // Several senders in one ack (s3, s2, s1) -> each receives one cumulative receipt + wake row.
    let c3 = create_direct_chat(&pool, rcpt_user, s3).await;
    let m_s3 = msg_svc.send(s3, ds3, send_cmd(c3)).await.unwrap();
    let m_s2 = msg_svc.send(s2, ds2, send_cmd(c_own_only)).await.unwrap();
    let m_s1 = msg_svc.send(s1, ds1, send_cmd(c1)).await.unwrap();
    let head_now: i64 =
        sqlx::query_scalar("SELECT last_event_seq FROM user_event_counters WHERE user_id = $1")
            .bind(rcpt_user.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    let outbox_before_multi = max_outbox_id(&pool).await;
    let multi = rcpt_svc
        .ack_cursor(rcpt_user, d3, EventSeq(u64::try_from(head_now).unwrap()))
        .await
        .unwrap();
    assert_eq!(multi.receipts_emitted, 3);
    assert_eq!(
        delivered_events_for(&pool, s1).await.last().unwrap().1,
        m_s1.message_id.0
    );
    assert_eq!(
        delivered_events_for(&pool, s2).await.last().unwrap().1,
        m_s2.message_id.0
    );
    assert_eq!(
        delivered_events_for(&pool, s3).await.last().unwrap().1,
        m_s3.message_id.0
    );

    for s in [s1, s2, s3] {
        let heads = wake_heads_since(&pool, s, outbox_before_multi).await;
        let receipt_seq = latest_delivered_event_seq(&pool, s).await;
        assert_eq!(
            heads,
            vec![receipt_seq],
            "ack must insert exactly one wake row with event_head equal to receipt event_seq"
        );
    }

    let outbox_before_repeat = max_outbox_id(&pool).await;
    let repeat_multi = rcpt_svc
        .ack_cursor(rcpt_user, d3, EventSeq(u64::try_from(head_now).unwrap()))
        .await
        .unwrap();
    assert_eq!(repeat_multi.receipts_emitted, 0);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM outbox_events WHERE id > $1")
            .bind(outbox_before_repeat)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0,
        "repeated ack must not insert wake rows"
    );

    pool.close().await;
}

#[tokio::test]
async fn ack_reciprocal_disjoint_counters() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_recip").await;
    let bob = insert_user(&pool, "bob_recip").await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    let msg_svc = messaging_service(pool.clone());
    let rcpt_svc = receipts_service(pool.clone());

    msg_svc.send(alice, dev_a, send_cmd(conv)).await.unwrap();
    msg_svc.send(bob, dev_b, send_cmd(conv)).await.unwrap();

    // Pause Alice's ack while she holds devices(alice) and cm(conv, alice) before touching Bob's counter.
    sqlx::raw_sql(
        "CREATE FUNCTION pause_recip_ack() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.last_delivered_sequence > 0 THEN
                PERFORM pg_advisory_xact_lock(810);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_recip_ack AFTER UPDATE OF last_delivered_sequence ON conversation_members
        FOR EACH ROW EXECUTE FUNCTION pause_recip_ack();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(810)")
        .execute(&mut *blocker)
        .await
        .unwrap();

    let r1 = Arc::clone(&rcpt_svc);
    let t_alice = tokio::spawn(async move { r1.ack_cursor(alice, dev_a, EventSeq(2)).await });
    wait_for_wait_event_count(&pool, "advisory", 1).await;

    let r2 = Arc::clone(&rcpt_svc);
    let t_bob = tokio::spawn(async move { r2.ack_cursor(bob, dev_b, EventSeq(2)).await });
    wait_for_wait_event_count(&pool, "advisory", 2).await;

    blocker.commit().await.unwrap();
    let (ra, rb) = tokio::join!(t_alice, t_bob);
    assert_eq!(ra.unwrap().unwrap().receipts_emitted, 1);
    assert_eq!(rb.unwrap().unwrap().receipts_emitted, 1);
    assert_eq!(deadlock_count(&pool).await, 0);

    pool.close().await;
}

#[tokio::test]
async fn ack_and_peer_send_shared_counters_sorted() {
    let (_container, pool) = setup_db().await;
    // Order S1 < S2 < R deterministically.
    let s1 = insert_user_with_id(
        &pool,
        UserId(Uuid::from_u128(0x019b_0000_0000_7000_8000_0000_0000_0010)),
        "s1_sorted",
    )
    .await;
    let s2 = insert_user_with_id(
        &pool,
        UserId(Uuid::from_u128(0x019b_0000_0000_7000_8000_0000_0000_0020)),
        "s2_sorted",
    )
    .await;
    let r = insert_user_with_id(
        &pool,
        UserId(Uuid::from_u128(0x019b_0000_0000_7000_8000_0000_0000_0030)),
        "r_sorted",
    )
    .await;
    let d_s1 = insert_device(&pool, s1).await;
    let d_s2 = insert_device(&pool, s2).await;
    let d_r = insert_device(&pool, r).await;

    let conv_r_s1 = create_direct_chat(&pool, r, s1).await;
    let conv_r_s2 = create_direct_chat(&pool, r, s2).await;
    let conv_s1_s2 = create_direct_chat(&pool, s1, s2).await;

    let msg_svc = messaging_service(pool.clone());
    let rcpt_svc = receipts_service(pool.clone());

    msg_svc.send(s1, d_s1, send_cmd(conv_r_s1)).await.unwrap();
    msg_svc.send(s2, d_s2, send_cmd(conv_r_s2)).await.unwrap();

    // Pause send(s1 -> s2) immediately after it locks user_event_counters(s1), BEFORE locking s2!
    sqlx::raw_sql(
        "CREATE FUNCTION pause_s1_counter() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.user_id = '019b0000-0000-7000-8000-000000000010'::uuid AND NEW.last_event_seq = 2 THEN
                PERFORM pg_advisory_xact_lock(811);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_s1_counter AFTER UPDATE ON user_event_counters
        FOR EACH ROW EXECUTE FUNCTION pause_s1_counter();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(811)")
        .execute(&mut *blocker)
        .await
        .unwrap();

    let m_clone = Arc::clone(&msg_svc);
    let send_task = tokio::spawn(async move { m_clone.send(s1, d_s1, send_cmd(conv_s1_s2)).await });
    wait_for_wait_event_count(&pool, "advisory", 1).await;

    // ack(r) needs counters(s1) and counters(s2). Sorted order acquires s1 first, so it waits on s1.
    // If ack(r)'s order were reversed (s2 then s1), ack would hold s2 and wait on s1 while send holds s1 and waits on s2 -> deadlock!
    let r_clone = Arc::clone(&rcpt_svc);
    let ack_task = tokio::spawn(async move { r_clone.ack_cursor(r, d_r, EventSeq(2)).await });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;

    blocker.commit().await.unwrap();
    let (send_res, ack_res) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(send_task, ack_task)
    })
    .await
    .expect("sorted counter order must not deadlock");

    send_res.unwrap().unwrap();
    assert_eq!(ack_res.unwrap().unwrap().receipts_emitted, 2);
    assert_eq!(deadlock_count(&pool).await, 0);

    pool.close().await;
}

#[tokio::test]
async fn ack_and_password_reset_and_revoke_device_serialize_without_deadlock() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = auth_service(pool.clone(), &sender);
    let msg_svc = messaging_service(pool.clone());
    let rcpt_svc = receipts_service(pool.clone());

    auth.register(
        Handle::parse("alice_rst").unwrap(),
        Email::parse("alice.rst@example.com").unwrap(),
        Password::parse("valid password").unwrap(),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    auth.verify_email(
        "alice.rst@example.com",
        &sender.last_verify_code(),
        "valid password",
        None,
    )
    .await
    .unwrap();
    let login = auth
        .login(
            Handle::parse("alice_rst").unwrap(),
            Password::parse("valid password").unwrap(),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let alice = login.user_id;
    let dev_a = login.device_id;
    let bob = insert_user(&pool, "bob_rst").await;
    let dev_b = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    msg_svc.send(bob, dev_b, send_cmd(conv)).await.unwrap();

    // Pause ack right after locking devices(alice) FOR NO KEY UPDATE.
    sqlx::raw_sql(
        "CREATE FUNCTION pause_ack_on_device() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.acked_event_seq = 1 THEN
                PERFORM pg_advisory_xact_lock(812);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_ack_on_device AFTER UPDATE OF acked_event_seq ON devices
        FOR EACH ROW EXECUTE FUNCTION pause_ack_on_device();",
    )
    .execute(&pool)
    .await
    .unwrap();

    // 1. ack_and_revoke_device_disjoint_or_serial
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(812)")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let r_clone = Arc::clone(&rcpt_svc);
    let ack_task = tokio::spawn(async move { r_clone.ack_cursor(alice, dev_a, EventSeq(1)).await });
    wait_for_wait_event_count(&pool, "advisory", 1).await;

    let caller = relay_server::modules::auth::AuthenticatedCaller {
        user_id: alice,
        device_id: dev_a,
        session_id: login.session_id,
    };
    let auth_clone = Arc::clone(&auth);
    let revoke_task = tokio::spawn(async move { auth_clone.revoke_device(caller, dev_a).await });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;

    blocker.commit().await.unwrap();
    let (ack_res, revoke_res) = tokio::join!(ack_task, revoke_task);
    assert_eq!(ack_res.unwrap().unwrap().receipts_emitted, 1);
    revoke_res.unwrap().unwrap();

    // 2. ack_and_password_reset_no_user_cycle (new device + new message)
    let login2 = auth
        .login(
            Handle::parse("alice_rst").unwrap(),
            Password::parse("valid password").unwrap(),
            Platform::Ios,
            None,
        )
        .await
        .unwrap();
    let dev_a2 = login2.device_id;
    msg_svc.send(bob, dev_b, send_cmd(conv)).await.unwrap();

    sqlx::query("UPDATE email_codes SET created_at = created_at - interval '1 hour'")
        .execute(&pool)
        .await
        .unwrap();
    auth.request_password_reset("alice.rst@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    let reset_code = sender.last_reset_code();

    sqlx::raw_sql(
        "DROP TRIGGER pause_ack_on_device ON devices;
        CREATE OR REPLACE FUNCTION pause_ack_on_device() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.acked_event_seq = 2 THEN
                PERFORM pg_advisory_xact_lock(812);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_ack_on_device AFTER UPDATE OF acked_event_seq ON devices
        FOR EACH ROW EXECUTE FUNCTION pause_ack_on_device();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(812)")
        .execute(&mut *blocker)
        .await
        .unwrap();

    let r_clone = Arc::clone(&rcpt_svc);
    let ack_task =
        tokio::spawn(async move { r_clone.ack_cursor(alice, dev_a2, EventSeq(2)).await });
    wait_for_wait_event_count(&pool, "advisory", 1).await;

    let auth_clone = Arc::clone(&auth);
    let reset_task = tokio::spawn(async move {
        auth_clone
            .confirm_password_reset(
                "alice.rst@example.com",
                &reset_code,
                Password::parse("new valid password").unwrap(),
            )
            .await
    });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;

    blocker.commit().await.unwrap();
    let (ack_res, reset_res) = tokio::join!(ack_task, reset_task);
    assert_eq!(ack_res.unwrap().unwrap().receipts_emitted, 1);
    reset_res.unwrap().unwrap();
    assert_eq!(deadlock_count(&pool).await, 0);

    pool.close().await;
}

#[tokio::test]
async fn three_way_ack_send_and_password_reset_no_deadlock() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = auth_service(pool.clone(), &sender);
    let msg_svc = messaging_service(pool.clone());
    let rcpt_svc = receipts_service(pool.clone());

    // Create verified user R via auth_service, and peer S < R.
    auth.register(
        Handle::parse("alice_3w").unwrap(),
        Email::parse("alice.3w@example.com").unwrap(),
        Password::parse("valid password").unwrap(),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    auth.verify_email(
        "alice.3w@example.com",
        &sender.last_verify_code(),
        "valid password",
        None,
    )
    .await
    .unwrap();
    let login = auth
        .login(
            Handle::parse("alice_3w").unwrap(),
            Password::parse("valid password").unwrap(),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let r = login.user_id;
    let dev_r = login.device_id;

    // Ensure S < R in UUID order so send(S -> R) updates user_event_counters(S) first, then inserts user_events(R) taking KEY SHARE on users(R).
    let s = insert_user_with_id(
        &pool,
        UserId(Uuid::from_u128(0x0000_0000_0000_7000_8000_0000_0000_0001)),
        "peer_s_3w",
    )
    .await;
    assert!(s.0 < r.0);
    let dev_s = insert_device(&pool, s).await;
    let conv = create_direct_chat(&pool, s, r).await;

    // Seed message 1 from S -> R so R has something to ack (event_seq = 1) and S has counter = 1.
    msg_svc.send(s, dev_s, send_cmd(conv)).await.unwrap();

    auth.request_password_reset("alice.3w@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    let reset_code = sender.last_reset_code();

    // Barrier 1: pause ack(R) after it locks devices(R) FOR NO KEY UPDATE.
    // Barrier 2: pause send(S -> R) after it updates user_event_counters(S) (holding S), before inserting user_events(R) (KEY SHARE on users(R)).
    sqlx::raw_sql(
        "CREATE FUNCTION pause_3w_device() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.acked_event_seq = 1 THEN
                PERFORM pg_advisory_xact_lock(821);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_3w_device AFTER UPDATE OF acked_event_seq ON devices
        FOR EACH ROW EXECUTE FUNCTION pause_3w_device();

        CREATE FUNCTION pause_3w_send_s() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.user_id = '00000000-0000-7000-8000-000000000001'::uuid AND NEW.last_event_seq = 2 THEN
                PERFORM pg_advisory_xact_lock(822);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_3w_send_s AFTER UPDATE ON user_event_counters
        FOR EACH ROW EXECUTE FUNCTION pause_3w_send_s();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut b_ack = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(821)")
        .execute(&mut *b_ack)
        .await
        .unwrap();

    let mut b_send = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(822)")
        .execute(&mut *b_send)
        .await
        .unwrap();

    // 1. ack(R) locks devices(R) and pauses at 821.
    let rcpt_clone = Arc::clone(&rcpt_svc);
    let ack_task = tokio::spawn(async move { rcpt_clone.ack_cursor(r, dev_r, EventSeq(1)).await });
    wait_for_wait_event_count(&pool, "advisory", 1).await;

    // 2. send(S -> R) locks users(S, R) FOR SHARE (`ADR-063`) and user_event_counters(S), then pauses at 822.
    let m_clone = Arc::clone(&msg_svc);
    let send_task = tokio::spawn(async move { m_clone.send(s, dev_s, send_cmd(conv)).await });
    wait_for_wait_event_count(&pool, "advisory", 2).await;

    // 3. reset(R) waits on users(R) FOR NO KEY UPDATE (held FOR SHARE by send) (transactionid).
    let auth_clone = Arc::clone(&auth);
    let reset_task = tokio::spawn(async move {
        auth_clone
            .confirm_password_reset(
                "alice.3w@example.com",
                &reset_code,
                Password::parse("new valid password").unwrap(),
            )
            .await
    });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;

    // Release ack(R) -> ack(R) now holds devices(R) and blocks on user_event_counters(S) (2 transactionid waits).
    b_ack.commit().await.unwrap();
    wait_for_wait_event_count(&pool, "transactionid", 2).await;

    // Release send(S -> R) -> send inserts user_events(R) (KEY SHARE on users(R)) and commits, unblocking ack(R) and reset(R).
    b_send.commit().await.unwrap();

    let (ack_res, reset_res, send_res) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(ack_task, reset_task, send_task)
    })
    .await
    .expect("3-way ack + send + reset must not deadlock");

    assert_eq!(ack_res.unwrap().unwrap().receipts_emitted, 1);
    reset_res.unwrap().unwrap();
    send_res.unwrap().unwrap();
    let deadlocks_before = deadlock_count(&pool).await;
    assert_eq!(deadlocks_before, 0);

    // Case 2 (dangerous order): ack holds devices(R) and is paused; reset holds users(R) and
    // waits for devices(R); send waits for users(R) and holds no counter; release ack.
    // A send that took event counters before user rows would deadlock here.
    let login2 = auth
        .login(
            Handle::parse("alice_3w").unwrap(),
            Password::parse("new valid password").unwrap(),
            Platform::Ios,
            None,
        )
        .await
        .unwrap();
    let dev_r2 = login2.device_id;
    msg_svc.send(s, dev_s, send_cmd(conv)).await.unwrap();

    sqlx::query("UPDATE email_codes SET created_at = created_at - interval '1 hour'")
        .execute(&pool)
        .await
        .unwrap();
    auth.request_password_reset("alice.3w@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    let reset_code_2 = sender.last_reset_code();

    sqlx::raw_sql(
        "DROP TRIGGER pause_3w_send_s ON user_event_counters;
        DROP FUNCTION pause_3w_send_s();
        DROP TRIGGER pause_3w_device ON devices;
        CREATE OR REPLACE FUNCTION pause_3w_device() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.acked_event_seq = 3 THEN
                PERFORM pg_advisory_xact_lock(821);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_3w_device AFTER UPDATE OF acked_event_seq ON devices
        FOR EACH ROW EXECUTE FUNCTION pause_3w_device();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut b_ack = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(821)")
        .execute(&mut *b_ack)
        .await
        .unwrap();

    // 1. ack(R) locks devices(R) and pauses at 821.
    let rcpt_clone = Arc::clone(&rcpt_svc);
    let ack_task = tokio::spawn(async move { rcpt_clone.ack_cursor(r, dev_r2, EventSeq(3)).await });
    wait_for_wait_event_count(&pool, "advisory", 1).await;

    // 2. reset(R) locks users(R) FOR NO KEY UPDATE and waits on devices(R) FOR UPDATE.
    let auth_clone = Arc::clone(&auth);
    let reset_task = tokio::spawn(async move {
        auth_clone
            .confirm_password_reset(
                "alice.3w@example.com",
                &reset_code_2,
                Password::parse("third valid password").unwrap(),
            )
            .await
    });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;

    // 3. send(S -> R) waits on users(R) FOR SHARE without holding any user_event_counters row.
    let m_clone = Arc::clone(&msg_svc);
    let send_task = tokio::spawn(async move { m_clone.send(s, dev_s, send_cmd(conv)).await });
    wait_for_wait_event_count(&pool, "transactionid", 2).await;

    // 4. Release ack(R): ack locks user_event_counters(S) (free) and finishes, unblocking reset and send.
    b_ack.commit().await.unwrap();

    let (ack_res, reset_res, send_res) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(ack_task, reset_task, send_task)
    })
    .await
    .expect("dangerous-order 3-way ack + reset + send must not deadlock");

    assert_eq!(ack_res.unwrap().unwrap().receipts_emitted, 1);
    reset_res.unwrap().unwrap();
    send_res.unwrap().unwrap();
    assert_eq!(deadlock_count(&pool).await, deadlocks_before);

    pool.close().await;
}

#[tokio::test]
async fn two_auth_operations_remain_serialized_under_for_no_key_update() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = auth_service(pool.clone(), &sender);

    auth.register(
        Handle::parse("alice_auth2").unwrap(),
        Email::parse("alice.auth2@example.com").unwrap(),
        Password::parse("old valid password").unwrap(),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    auth.verify_email(
        "alice.auth2@example.com",
        &sender.last_verify_code(),
        "old valid password",
        None,
    )
    .await
    .unwrap();

    // 1. Login with old password racing confirm_password_reset:
    // Pause reset right after it holds users(U) FOR NO KEY UPDATE + locks email_codes,
    // wait for login to block on users(U) FOR NO KEY UPDATE (transactionid), then let reset finish.
    auth.request_password_reset("alice.auth2@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    let reset_code = sender.last_reset_code();

    sqlx::raw_sql(
        "CREATE FUNCTION pause_auth_reset() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.used_at IS NOT NULL AND OLD.used_at IS NULL THEN
                PERFORM pg_advisory_xact_lock(831);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_auth_reset AFTER UPDATE OF used_at ON email_codes
        FOR EACH ROW EXECUTE FUNCTION pause_auth_reset();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(831)")
        .execute(&mut *blocker)
        .await
        .unwrap();

    let a1 = Arc::clone(&auth);
    let reset_task = tokio::spawn(async move {
        a1.confirm_password_reset(
            "alice.auth2@example.com",
            &reset_code,
            Password::parse("new valid password").unwrap(),
        )
        .await
    });
    wait_for_wait_event_count(&pool, "advisory", 1).await;

    let a2 = Arc::clone(&auth);
    let login_task = tokio::spawn(async move {
        a2.login(
            Handle::parse("alice_auth2").unwrap(),
            Password::parse("old valid password").unwrap(),
            Platform::Android,
            None,
        )
        .await
    });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;

    blocker.commit().await.unwrap();
    let (reset_res, login_res) = tokio::join!(reset_task, login_task);
    reset_res.unwrap().unwrap();
    assert!(
        matches!(
            login_res.unwrap(),
            Err(AuthServiceError::InvalidCredentials)
        ),
        "serialized login must see updated password hash and fail"
    );

    sqlx::raw_sql(
        "DROP TRIGGER pause_auth_reset ON email_codes; DROP FUNCTION pause_auth_reset();",
    )
    .execute(&pool)
    .await
    .unwrap();

    // 2. Concurrent logins at 4/5 devices serialize on users(U) FOR NO KEY UPDATE:
    // exactly one succeeds (5th device) and one hits DeviceLimit.
    for _ in 0..4 {
        auth.login(
            Handle::parse("alice_auth2").unwrap(),
            Password::parse("new valid password").unwrap(),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    }
    let barrier = Arc::new(Barrier::new(2));
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..2 {
        let a = Arc::clone(&auth);
        let b = Arc::clone(&barrier);
        tasks.spawn(async move {
            b.wait().await;
            a.login(
                Handle::parse("alice_auth2").unwrap(),
                Password::parse("new valid password").unwrap(),
                Platform::Ios,
                None,
            )
            .await
        });
    }
    let mut ok_count = 0;
    let mut limit_count = 0;
    while let Some(res) = tasks.join_next().await {
        match res.unwrap() {
            Ok(_) => ok_count += 1,
            Err(err) => {
                assert!(matches!(err, AuthServiceError::DeviceLimit), "{err:?}");
                limit_count += 1;
            }
        }
    }
    assert_eq!(ok_count, 1);
    assert_eq!(limit_count, 1);
    assert_eq!(deadlock_count(&pool).await, 0);

    pool.close().await;
}

#[tokio::test]
async fn query_plans_use_user_indexes_without_seq_scans() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "alice_plan").await;
    let bob = insert_user(&pool, "bob_plan").await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b = insert_device(&pool, bob).await;
    let conv_a = create_direct_chat(&pool, alice, bob).await;
    let msg_svc = messaging_service(pool.clone());
    msg_svc.send(bob, dev_b, send_cmd(conv_a)).await.unwrap();
    msg_svc.send(bob, dev_b, send_cmd(conv_a)).await.unwrap();
    let _ = dev_a;

    // Seed several thousand rows belonging to other users across devices, conversations,
    // conversation_members, and user_events so ANALYZE reflects non-trivial table sizes.
    sqlx::raw_sql(
        "WITH other_users AS (
             INSERT INTO users (id, handle, email, email_verified_at, password_hash)
             SELECT
                 gen_random_uuid(),
                 'other_' || g,
                 'other_' || g || '@example.com',
                 now(),
                 '$argon2id$v=19$m=19456,t=2,p=1$salt$hash'
             FROM generate_series(1, 3000) AS g
             RETURNING id
         ),
         other_devs AS (
             INSERT INTO devices (id, user_id, platform)
             SELECT gen_random_uuid(), id, 'android'
             FROM other_users
         ),
         other_convs AS (
             INSERT INTO conversations (id, kind, direct_key)
             SELECT gen_random_uuid(), 'direct', 'plan_' || g
             FROM generate_series(1, 1500) AS g
             RETURNING id
         ),
         numbered_users AS (
             SELECT id, row_number() OVER () AS rn FROM other_users
         ),
         numbered_convs AS (
             SELECT id, row_number() OVER () AS rn FROM other_convs
         )
         INSERT INTO conversation_members (conversation_id, user_id)
         SELECT c.id, u.id
         FROM numbered_users u
         JOIN numbered_convs c ON c.rn = ((u.rn - 1) % 1500) + 1;

         WITH some_users AS (
             SELECT id FROM users WHERE handle LIKE 'other_%' LIMIT 100
         )
         INSERT INTO user_events (user_id, event_seq, event_type, conversation_id, sequence_number)
         SELECT u.id, s, 'message.new', gen_random_uuid(), s
         FROM some_users u
         CROSS JOIN generate_series(1, 40) AS s;

         ANALYZE devices;
         ANALYZE conversation_members;
         ANALYZE conversation_counters;
         ANALYZE user_events;
         ANALYZE user_event_counters;
         ANALYZE messages;",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut tx = pool.begin().await.unwrap();

    let lock_devices_plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN (ANALYZE, FORMAT TEXT)
         SELECT id, acked_event_seq, revoked_at
         FROM devices
         WHERE user_id = $1
         ORDER BY id ASC
         FOR NO KEY UPDATE",
    )
    .bind(alice.0)
    .fetch_all(&mut *tx)
    .await
    .unwrap();

    let discover_plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN (ANALYZE, FORMAT TEXT)
         WITH ctr AS (
             SELECT
                 COALESCE((SELECT last_event_seq FROM user_event_counters WHERE user_id = $1), 0) AS head,
                 COALESCE((SELECT pruned_before_seq FROM user_event_counters WHERE user_id = $1), 0) AS pruned_before_seq
         ),
         touched AS MATERIALIZED (
             SELECT ue.conversation_id
             FROM ctr
             JOIN user_events ue
               ON $2 >= ctr.pruned_before_seq
              AND ue.user_id = $1
              AND ue.event_seq > $2
              AND ue.event_seq <= $3
              AND ue.event_type = 'message.new'
              AND ue.conversation_id IS NOT NULL
             GROUP BY ue.conversation_id
         ),
         cands AS (
             SELECT cm.conversation_id
             FROM touched t
             JOIN conversation_members cm
               ON cm.user_id = $1
              AND cm.conversation_id = t.conversation_id
             JOIN conversation_counters cc
               ON cc.conversation_id = cm.conversation_id
             WHERE cm.last_delivered_sequence < cc.last_sequence
             UNION ALL
             SELECT cm.conversation_id
             FROM ctr
             JOIN conversation_members cm
               ON cm.user_id = $1
             JOIN conversation_counters cc
               ON cc.conversation_id = cm.conversation_id
             WHERE $2 < ctr.pruned_before_seq
               AND cm.last_delivered_sequence < cc.last_sequence
         )
         SELECT ctr.head, ctr.pruned_before_seq, cands.conversation_id
         FROM ctr
         LEFT JOIN cands ON true
         ORDER BY cands.conversation_id ASC",
    )
    .bind(alice.0)
    .bind(0_i64)
    .bind(1_i64)
    .fetch_all(&mut *tx)
    .await
    .unwrap();

    let conv_ids = vec![conv_a.0];
    let old_delivered = vec![0_i64];

    let lock_members_plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN (ANALYZE, FORMAT TEXT)
         WITH next_above AS MATERIALIZED (
             SELECT ue.conversation_id, MIN(ue.sequence_number) AS min_seq
             FROM user_events ue
             WHERE ue.user_id = $1
               AND ue.event_seq > $3
               AND ue.event_type = 'message.new'
               AND ue.conversation_id IS NOT NULL
               AND ue.sequence_number IS NOT NULL
             GROUP BY ue.conversation_id
         )
         SELECT cm.conversation_id, cm.last_delivered_sequence
         FROM conversation_members cm
         JOIN conversation_counters cc ON cc.conversation_id = cm.conversation_id
         LEFT JOIN next_above na ON na.conversation_id = cm.conversation_id
         WHERE cm.user_id = $1
           AND cm.conversation_id = ANY($2)
           AND COALESCE(na.min_seq - 1, cc.last_sequence) > cm.last_delivered_sequence
         ORDER BY cm.conversation_id ASC
         FOR UPDATE OF cm",
    )
    .bind(alice.0)
    .bind(&conv_ids)
    .bind(1_i64)
    .fetch_all(&mut *tx)
    .await
    .unwrap();

    let recompute_plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN (ANALYZE, FORMAT TEXT)
         WITH ctr AS (
             SELECT
                 COALESCE((SELECT last_event_seq FROM user_event_counters WHERE user_id = $1), 0) AS head,
                 COALESCE((SELECT pruned_before_seq FROM user_event_counters WHERE user_id = $1), 0) AS pruned_before_seq
         ),
         locked AS (
             SELECT conv_id, old_delivered
             FROM UNNEST($3::uuid[], $4::bigint[]) AS t(conv_id, old_delivered)
         ),
         next_above AS MATERIALIZED (
             SELECT ue.conversation_id, MIN(ue.sequence_number) AS min_seq
             FROM user_events ue
             WHERE ue.user_id = $1
               AND ue.event_seq > $2
               AND ue.event_type = 'message.new'
               AND ue.conversation_id IS NOT NULL
               AND ue.sequence_number IS NOT NULL
             GROUP BY ue.conversation_id
         ),
         recomputed AS (
             SELECT
                 l.conv_id,
                 l.old_delivered,
                 COALESCE(na.min_seq - 1, cc.last_sequence) AS covered_seq
             FROM locked l
             JOIN conversation_counters cc ON cc.conversation_id = l.conv_id
             LEFT JOIN next_above na ON na.conversation_id = l.conv_id
         ),
         peer_msgs AS (
             SELECT r.conv_id, r.covered_seq, m.id, m.sender_id, m.sequence_number
             FROM recomputed r
             LEFT JOIN LATERAL (
                 SELECT id, sender_id, sequence_number
                 FROM messages
                 WHERE conversation_id = r.conv_id
                   AND sequence_number > r.old_delivered
                   AND sequence_number <= r.covered_seq
                   AND sender_id <> $1
                 ORDER BY sequence_number DESC
                 LIMIT 1
             ) m ON true
             WHERE r.covered_seq > r.old_delivered
         )
         SELECT ctr.head, ctr.pruned_before_seq, pm.conv_id, pm.covered_seq, pm.id, pm.sender_id, pm.sequence_number
         FROM ctr
         LEFT JOIN peer_msgs pm ON true
         ORDER BY pm.conv_id ASC",
    )
    .bind(alice.0)
    .bind(1_i64)
    .bind(&conv_ids)
    .bind(&old_delivered)
    .fetch_all(&mut *tx)
    .await
    .unwrap();

    tx.rollback().await.unwrap();

    for (name, plan) in [
        ("lock_for_ack", &lock_devices_plan),
        ("discover_candidates", &discover_plan),
        ("lock_advancing_members", &lock_members_plan),
        ("recompute_and_check_pruning", &recompute_plan),
    ] {
        let joined = plan.join("\n");
        eprintln!("=== EXPLAIN {name} ===\n{joined}");
        assert!(
            !joined.contains("Seq Scan on devices"),
            "{name} used Seq Scan on devices:\n{joined}"
        );
        assert!(
            !joined.contains("Seq Scan on conversation_members"),
            "{name} used Seq Scan on conversation_members:\n{joined}"
        );
        assert!(
            !joined.contains("Seq Scan on user_events"),
            "{name} used Seq Scan on user_events:\n{joined}"
        );
    }

    assert!(
        lock_devices_plan
            .join("\n")
            .contains("devices_user_id_id_idx")
    );
    let discover_text = discover_plan.join("\n");
    assert!(
        discover_text.contains("Index") && discover_text.contains("user_events"),
        "discover_candidates must use index on user_events:\n{discover_text}"
    );
    assert!(
        discover_text.contains("conversation_members"),
        "discover_candidates must access conversation_members by index:\n{discover_text}"
    );
    assert!(
        lock_members_plan.join("\n").contains("Index")
            && lock_members_plan.join("\n").contains("user_events"),
        "lock_advancing_members must use index on user_events"
    );
    assert!(
        recompute_plan.join("\n").contains("Index")
            && recompute_plan.join("\n").contains("user_events"),
        "recompute_and_check_pruning must use index on user_events"
    );

    pool.close().await;
}

// ---------------------------------------------------------------------------------------------
// ReceiptsService::mark_read (BE-024, BE-025, PRO-040, SEC-014)
// ---------------------------------------------------------------------------------------------

/// Two fixed users with `first.0 < second.0`, so tests know who is served first.
async fn insert_ordered_pair(pool: &PgPool) -> (UserId, UserId) {
    let first = UserId(Uuid::from_u128(0x019b_0000_0000_7000_8000_0000_0000_0041));
    let second = UserId(Uuid::from_u128(0x019b_0000_0000_7000_8000_0000_0000_0042));
    insert_user_with_id(pool, first, "read_first").await;
    insert_user_with_id(pool, second, "read_second").await;
    (first, second)
}

async fn send_n(pool: &PgPool, from: UserId, device: DeviceId, conv: ConversationId, n: usize) {
    let svc = messaging_service(pool.clone());
    for _ in 0..n {
        svc.send(from, device, send_cmd(conv)).await.unwrap();
    }
}

fn advanced(seq: u64) -> Result<ReadOutcome, ReceiptsError> {
    Ok(ReadOutcome {
        last_read_sequence: SequenceNumber(seq),
        advanced: true,
    })
}

fn not_advanced(seq: u64) -> Result<ReadOutcome, ReceiptsError> {
    Ok(ReadOutcome {
        last_read_sequence: SequenceNumber(seq),
        advanced: false,
    })
}

async fn member_read_seq(pool: &PgPool, conv: ConversationId, user: UserId) -> i64 {
    sqlx::query_scalar(
        "SELECT last_read_sequence FROM conversation_members
         WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv.0)
    .bind(user.0)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// `(conversation_id, message_id, sequence_number, actor_id)` of one stored event.
type StoredReceipt = (Uuid, Option<Uuid>, i64, Option<Uuid>);

async fn read_events_for(pool: &PgPool, user: UserId) -> Vec<StoredReceipt> {
    sqlx::query_as(
        "SELECT conversation_id, message_id, sequence_number, actor_id
         FROM user_events
         WHERE user_id = $1 AND event_type = 'message.read'
         ORDER BY event_seq ASC",
    )
    .bind(user.0)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn event_log(pool: &PgPool, user: UserId) -> Vec<(i64, String, i64)> {
    sqlx::query_as(
        "SELECT event_seq, event_type, sequence_number
         FROM user_events WHERE user_id = $1 ORDER BY event_seq ASC",
    )
    .bind(user.0)
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Every row a read could change; equal snapshots prove that nothing was written.
async fn durable_state(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT line FROM (
             SELECT 'member ' || t::text AS line FROM conversation_members t
             UNION ALL SELECT 'head ' || t::text FROM conversation_counters t
             UNION ALL SELECT 'counter ' || t::text FROM user_event_counters t
             UNION ALL SELECT 'event ' || t::text FROM user_events t
             UNION ALL SELECT 'outbox ' || t::text FROM outbox_events t
             UNION ALL SELECT 'device ' || t::text FROM devices t
         ) AS all_rows ORDER BY line",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Test-database trigger that waits on advisory lock `key` after a matching write.
async fn pause_after(pool: &PgPool, name: &str, write: &str, table: &str, when: &str, key: i64) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE FUNCTION {name}() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             PERFORM pg_advisory_xact_lock({key});
             RETURN NEW;
         END $$;
         CREATE TRIGGER {name} AFTER {write} ON {table}
         FOR EACH ROW WHEN ({when}) EXECUTE FUNCTION {name}();"
    )))
    .execute(pool)
    .await
    .unwrap();
}

async fn hold_advisory(pool: &PgPool, key: i64) -> PgTx {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(key)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx
}

async fn hold_member_row(pool: &PgPool, conv: ConversationId, user: UserId) -> PgTx {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "SELECT 1 FROM conversation_members
         WHERE conversation_id = $1 AND user_id = $2 FOR UPDATE",
    )
    .bind(conv.0)
    .bind(user.0)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx
}

/// Waits until `count` transactions queue for a row of `table` (a row waiter owns or awaits the
/// tuple lock), which names the contended table where a bare wait-event count cannot. An
/// `INSERT .. ON CONFLICT` waits without a tuple lock, so it is not seen here.
async fn wait_for_row_waiters(pool: &PgPool, table: &str, count: i64) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT COUNT(DISTINCT l.pid)
                 FROM pg_locks l
                 JOIN pg_stat_activity a ON a.pid = l.pid AND a.wait_event_type = 'Lock'
                 WHERE l.locktype = 'tuple' AND l.relation = $1::text::regclass",
            )
            .bind(table)
            .fetch_one(pool)
            .await
            .unwrap();
            if waiting >= count {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("a transaction must wait for a row of {table}"))
    .unwrap();
}

/// Fails at once when any open transaction already holds an event counter of `users`.
async fn assert_event_counters_unlocked(pool: &PgPool, users: [UserId; 2]) {
    let mut tx = pool.begin().await.unwrap();
    for user in users {
        sqlx::query("SELECT 1 FROM user_event_counters WHERE user_id = $1 FOR UPDATE NOWAIT")
            .bind(user.0)
            .fetch_one(&mut *tx)
            .await
            .expect("event counters must stay unlocked until the member row is held");
    }
    tx.rollback().await.unwrap();
}

async fn within_deadline<T>(what: &str, work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), work)
        .await
        .map_err(|_| format!("{what} must finish"))
        .unwrap()
}

/// Spawned contending work; each task keeps a receiver open until it ends.
struct Contenders(watch::Sender<()>);

impl Contenders {
    fn new() -> Self {
        Self(watch::Sender::new(()))
    }

    fn spawn<F>(&self, work: F) -> JoinHandle<F::Output>
    where
        F: Future<Output: Send> + Send + 'static,
    {
        let running = self.0.subscribe();
        tokio::spawn(async move {
            let _running = running;
            work.await
        })
    }

    async fn all_ended(&self) {
        self.0.closed().await;
    }
}

/// Runs `steps`, which take row or advisory locks and spawn the contending work on `tasks`.
///
/// `steps` must own every lock it takes. When it panics or overruns the deadline, dropping it
/// rolls those locks back, and the spawned work is joined before the failure is reported.
async fn contend<T>(tasks: &Contenders, steps: impl Future<Output = T>) -> T {
    let mut steps = Box::pin(steps);
    let caught = std::future::poll_fn(|cx| {
        let polled = std::panic::AssertUnwindSafe(|| steps.as_mut().poll(cx));
        match std::panic::catch_unwind(polled) {
            Ok(poll) => poll.map(Ok),
            Err(panic) => std::task::Poll::Ready(Err(panic)),
        }
    });
    let outcome = tokio::time::timeout(Duration::from_secs(180), caught)
        .await
        .map_err(|_| "contending steps must finish");
    if !matches!(outcome, Ok(Ok(_))) {
        drop(steps);
        let joined = tokio::time::timeout(Duration::from_secs(60), tasks.all_ended()).await;
        if joined.is_err() {
            eprintln!("spawned work still runs after the locks were released");
        }
    }
    outcome
        .unwrap()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

#[tokio::test]
async fn read_reaches_every_member_device_and_repeats_write_nothing() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b1 = insert_device(&pool, bob).await;
    let dev_b2 = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    send_n(&pool, alice, dev_a, conv, 3).await;
    // Another chat puts Bob's log ahead of Alice's, so a wake with the other user's head shows.
    let carol = insert_user(&pool, "carol_read").await;
    let dev_c = insert_device(&pool, carol).await;
    let other_chat = create_direct_chat(&pool, carol, bob).await;
    send_n(&pool, carol, dev_c, other_chat, 2).await;
    let svc = receipts_service(pool.clone());

    let outbox_before = max_outbox_id(&pool).await;
    let read = svc.mark_read(bob, dev_b1, conv, SequenceNumber(2)).await;
    assert_eq!(read, advanced(2));
    assert_eq!(member_read_seq(&pool, conv, bob).await, 2);
    assert_eq!(member_read_seq(&pool, conv, alice).await, 0);

    // Alice's devices and Bob's other device follow their user's log, so both logs get the event.
    let expected = vec![(conv.0, None, 2, Some(bob.0))];
    for (user, new_head) in [(alice, 4), (bob, 6)] {
        assert_eq!(read_events_for(&pool, user).await, expected);
        assert_eq!(
            event_log(&pool, user).await.last().unwrap(),
            &(new_head, "message.read".to_owned(), 2)
        );
        assert_eq!(
            wake_heads_since(&pool, user, outbox_before).await,
            vec![new_head],
            "exactly one wake, at the user's own read event"
        );
    }
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM outbox_events WHERE id > $1")
        .bind(outbox_before)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 2, "a read must not push");

    // The same and lower positions succeed from either device and leave every row as it was.
    let before = durable_state(&pool).await;
    for (device, seq) in [(dev_b1, 2), (dev_b2, 2), (dev_b2, 1), (dev_b1, 0)] {
        let repeat = svc.mark_read(bob, device, conv, SequenceNumber(seq)).await;
        assert_eq!(repeat, not_advanced(2));
    }
    assert_eq!(durable_state(&pool).await, before);

    // The other device can move the shared position on.
    let read = svc.mark_read(bob, dev_b2, conv, SequenceNumber(3)).await;
    assert_eq!(read, advanced(3));
    assert_eq!(read_events_for(&pool, alice).await.len(), 2);

    pool.close().await;
}

#[tokio::test]
async fn read_covers_own_and_parked_messages_and_a_deleted_peer() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    let svc = receipts_service(pool.clone());

    // Only Alice's own messages are covered: the cursor still moves and is still announced.
    send_n(&pool, alice, dev_a, conv, 2).await;
    assert_eq!(
        svc.mark_read(alice, dev_a, conv, SequenceNumber(2)).await,
        advanced(2)
    );
    for user in [alice, bob] {
        assert_eq!(
            read_events_for(&pool, user).await,
            vec![(conv.0, None, 2, Some(alice.0))]
        );
    }

    // A parked message keeps its place in the sequence and stays stored (ADR-022).
    sqlx::query("UPDATE messages SET parked_at = now(), parked_by = $2 WHERE conversation_id = $1")
        .bind(conv.0)
        .bind(alice.0)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        svc.mark_read(bob, dev_b, conv, SequenceNumber(1)).await,
        advanced(1)
    );
    let parked: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM messages WHERE parked_at IS NOT NULL AND body IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(parked, 2);

    // Create sequence 3 before Alice is deleted (`ADR-063` refuses `send` to a deleted peer,
    // while `mark_read` still treats a deleted peer as a member).
    let outbox_before = max_outbox_id(&pool).await;
    send_n(&pool, bob, dev_b, conv, 1).await;
    assert_eq!(wake_heads_since(&pool, alice, outbox_before).await.len(), 1);
    common::delete_user(&pool, alice).await.unwrap();
    let events_before = read_events_for(&pool, alice).await;
    let counter_before: i64 =
        sqlx::query_scalar("SELECT last_event_seq FROM user_event_counters WHERE user_id = $1")
            .bind(alice.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    let outbox_before = max_outbox_id(&pool).await;
    assert_eq!(
        svc.mark_read(bob, dev_b, conv, SequenceNumber(3)).await,
        advanced(3)
    );
    // ADR-062: deleted recipients get no new receipt, counter increment or wake.
    assert_eq!(read_events_for(&pool, alice).await, events_before);
    let counter_after: i64 =
        sqlx::query_scalar("SELECT last_event_seq FROM user_event_counters WHERE user_id = $1")
            .bind(alice.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(counter_after, counter_before);
    assert!(
        wake_heads_since(&pool, alice, outbox_before)
            .await
            .is_empty()
    );
    assert_eq!(
        read_events_for(&pool, bob).await.last().unwrap(),
        &(conv.0, None, 3, Some(bob.0))
    );

    pool.close().await;
}

#[tokio::test]
async fn read_and_ack_deleted_recipient() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    send_n(&pool, alice, dev_a, conv, 1).await;
    let head: i64 =
        sqlx::query_scalar("SELECT last_event_seq FROM user_event_counters WHERE user_id = $1")
            .bind(bob.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    let before: i64 =
        sqlx::query_scalar("SELECT last_event_seq FROM user_event_counters WHERE user_id = $1")
            .bind(alice.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    common::delete_user(&pool, alice).await.unwrap();
    let outbox_before = max_outbox_id(&pool).await;
    let svc = receipts_service(pool.clone());
    let ack = svc
        .ack_cursor(bob, dev_b, EventSeq(head as u64))
        .await
        .unwrap();
    assert_eq!(ack.receipts_emitted, 0);
    assert_eq!(member_delivered_seq(&pool, conv, bob).await, 1);
    assert_eq!(
        svc.mark_read(bob, dev_b, conv, SequenceNumber(1)).await,
        advanced(1)
    );
    assert!(delivered_events_for(&pool, alice).await.is_empty());
    assert!(read_events_for(&pool, alice).await.is_empty());
    assert_eq!(read_events_for(&pool, bob).await.len(), 1);
    let after: i64 =
        sqlx::query_scalar("SELECT last_event_seq FROM user_event_counters WHERE user_id = $1")
            .bind(alice.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(before, after);
    assert!(
        wake_heads_since(&pool, alice, outbox_before)
            .await
            .is_empty()
    );
    assert_no_event_gaps(&pool, bob).await;
    pool.close().await;
}

async fn race_receipt(
    svc: Arc<ReceiptsService<PgReceiptsPorts>>,
    ack: bool,
    caller: UserId,
    device: DeviceId,
    conv: ConversationId,
    seq: u64,
) {
    if ack {
        svc.ack_cursor(caller, device, EventSeq(seq)).await.unwrap();
    } else {
        assert_eq!(
            svc.mark_read(caller, device, conv, SequenceNumber(seq))
                .await,
            advanced(seq)
        );
    }
}

async fn counter_and_events(
    pool: &PgPool,
    user: UserId,
) -> (Option<(i64, i64)>, Vec<(i64, String, i64)>) {
    let counter = sqlx::query_as(
        "SELECT last_event_seq, pruned_before_seq FROM user_event_counters WHERE user_id = $1",
    )
    .bind(user.0)
    .fetch_optional(pool)
    .await
    .unwrap();
    (counter, event_log(pool, user).await)
}

async fn assert_no_event_gaps(pool: &PgPool, user: UserId) {
    let seqs: Vec<i64> = sqlx::query_scalar(
        "SELECT event_seq FROM user_events WHERE user_id = $1 ORDER BY event_seq",
    )
    .bind(user.0)
    .fetch_all(pool)
    .await
    .unwrap();
    for (index, seq) in seqs.iter().enumerate() {
        assert_eq!(*seq, i64::try_from(index + 1).unwrap());
    }
    let head: i64 =
        sqlx::query_scalar("SELECT last_event_seq FROM user_event_counters WHERE user_id = $1")
            .bind(user.0)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(head, i64::try_from(seqs.len()).unwrap());
}

#[tokio::test]
async fn receipt_vs_delete_both_orders() {
    for ack in [false, true] {
        let (_container, pool) = setup_db().await;
        let (alice, bob) = insert_ordered_pair(&pool).await;
        let dev_a = insert_device(&pool, alice).await;
        let dev_b = insert_device(&pool, bob).await;
        let conv = create_direct_chat(&pool, alice, bob).await;
        send_n(&pool, alice, dev_a, conv, 2).await;
        let svc = receipts_service(pool.clone());

        // The receipt holds Alice's counter before deletion attempts to acquire it.
        pause_after(
            &pool,
            "pause_receipt_delete",
            "UPDATE",
            "user_event_counters",
            &format!("NEW.user_id = '{}'::uuid", alice.0),
            91201,
        )
        .await;
        let tasks = Contenders::new();
        contend(&tasks, async {
            let barrier = hold_advisory(&pool, 91201).await;
            let read = tasks.spawn({
                let svc = Arc::clone(&svc);
                async move { race_receipt(svc, ack, bob, dev_b, conv, 1).await }
            });
            wait_for_wait_event_count(&pool, "advisory", 1).await;
            let deletion = tasks.spawn({
                let pool = pool.clone();
                async move {
                    let mut tx = pool.begin().await.unwrap();
                    sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")
                        .bind(alice.0)
                        .fetch_one(&mut *tx)
                        .await
                        .unwrap();
                    sqlx::query(
                        "SELECT user_id FROM user_event_counters WHERE user_id = $1 FOR UPDATE",
                    )
                    .bind(alice.0)
                    .fetch_one(&mut *tx)
                    .await
                    .unwrap();
                    common::delete_user(&mut *tx, alice).await.unwrap();
                    tx.commit().await.unwrap();
                }
            });
            wait_for_wait_event_count(&pool, "transactionid", 1).await;
            barrier.commit().await.unwrap();
            within_deadline("receipt", read).await.unwrap();
            within_deadline("deletion", deletion).await.unwrap();
        })
        .await;
        assert_eq!(event_log(&pool, alice).await.len(), 3);
        pool.close().await;

        let (_container, pool) = setup_db().await;
        let (alice, bob) = insert_ordered_pair(&pool).await;
        let dev_a = insert_device(&pool, alice).await;
        let dev_b = insert_device(&pool, bob).await;
        let conv = create_direct_chat(&pool, alice, bob).await;
        send_n(&pool, alice, dev_a, conv, 2).await;
        let svc = receipts_service(pool.clone());

        // Deletion holds the counter and commits before the waiting receipt reads the tombstone.
        let mut deletion = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")
            .bind(alice.0)
            .fetch_one(&mut *deletion)
            .await
            .unwrap();
        sqlx::query("SELECT user_id FROM user_event_counters WHERE user_id = $1 FOR UPDATE")
            .bind(alice.0)
            .fetch_one(&mut *deletion)
            .await
            .unwrap();
        common::delete_user(&mut *deletion, alice).await.unwrap();
        let before = counter_and_events(&pool, alice).await;
        let outbox_before = max_outbox_id(&pool).await;
        let read = tokio::spawn({
            let svc = Arc::clone(&svc);
            async move { race_receipt(svc, ack, bob, dev_b, conv, 2).await }
        });
        wait_for_wait_event_count(&pool, "transactionid", 1).await;
        deletion.commit().await.unwrap();
        within_deadline("receipt after deletion", read)
            .await
            .unwrap();
        assert_eq!(counter_and_events(&pool, alice).await, before);
        assert!(
            wake_heads_since(&pool, alice, outbox_before)
                .await
                .is_empty()
        );
        assert_no_event_gaps(&pool, bob).await;
        pool.close().await;
    }
}

#[tokio::test]
async fn receipt_vs_removal_both_orders() {
    for ack in [false, true] {
        for absent in [false, true] {
            let (_container, pool) = setup_db().await;
            let (alice, bob) = insert_ordered_pair(&pool).await;
            let dev_a = insert_device(&pool, alice).await;
            let dev_b = insert_device(&pool, bob).await;
            let conv = create_direct_chat(&pool, alice, bob).await;
            send_n(&pool, alice, dev_a, conv, 1).await;
            common::delete_user(&pool, alice).await.unwrap();
            if absent {
                sqlx::query("DELETE FROM user_events WHERE user_id = $1")
                    .bind(alice.0)
                    .execute(&pool)
                    .await
                    .unwrap();
                sqlx::query("DELETE FROM user_event_counters WHERE user_id = $1")
                    .bind(alice.0)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            // Stop at the member update, before the receipt acquires a counter.
            pause_after(
                &pool,
                "pause_before_removal",
                "UPDATE",
                "conversation_members",
                &format!("NEW.user_id = '{}'::uuid", bob.0),
                91202,
            )
            .await;
            let svc = receipts_service(pool.clone());
            let tasks = Contenders::new();
            contend(&tasks, async {
                let barrier = hold_advisory(&pool, 91202).await;
                let read = tasks.spawn({
                    let svc = Arc::clone(&svc);
                    async move { race_receipt(svc, ack, bob, dev_b, conv, 1).await }
                });
                wait_for_wait_event_count(&pool, "advisory", 1).await;
                let mut removal = pool.begin().await.unwrap();
                sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")
                    .bind(alice.0)
                    .fetch_one(&mut *removal)
                    .await
                    .unwrap();
                sqlx::query(
                    "SELECT user_id FROM user_event_counters WHERE user_id = $1 FOR UPDATE",
                )
                .bind(alice.0)
                .fetch_optional(&mut *removal)
                .await
                .unwrap();
                sqlx::query("DELETE FROM user_events WHERE user_id = $1")
                    .bind(alice.0)
                    .execute(&mut *removal)
                    .await
                    .unwrap();
                sqlx::query("DELETE FROM user_event_counters WHERE user_id = $1")
                    .bind(alice.0)
                    .execute(&mut *removal)
                    .await
                    .unwrap();
                removal.commit().await.unwrap();
                let before = max_outbox_id(&pool).await;
                barrier.commit().await.unwrap();
                within_deadline("receipt after removal", read)
                    .await
                    .unwrap();
                assert!(event_log(&pool, alice).await.is_empty());
                let exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM user_event_counters WHERE user_id = $1)",
                )
                .bind(alice.0)
                .fetch_one(&pool)
                .await
                .unwrap();
                assert!(!exists);
                assert!(wake_heads_since(&pool, alice, before).await.is_empty());
            })
            .await;
            assert_no_event_gaps(&pool, bob).await;
            pool.close().await;
        }
    }
}

#[tokio::test]
async fn removal_waits_for_receipt_counter() {
    for ack in [false, true] {
        let (_container, pool) = setup_db().await;
        let (alice, bob) = insert_ordered_pair(&pool).await;
        let dev_a = insert_device(&pool, alice).await;
        let dev_b = insert_device(&pool, bob).await;
        let conv = create_direct_chat(&pool, alice, bob).await;
        send_n(&pool, alice, dev_a, conv, 1).await;
        common::delete_user(&pool, alice).await.unwrap();
        pause_after(
            &pool,
            "pause_counter_removal",
            "UPDATE",
            "user_event_counters",
            &format!("NEW.user_id = '{}'::uuid", alice.0),
            91203,
        )
        .await;
        let outbox_before = max_outbox_id(&pool).await;
        let svc = receipts_service(pool.clone());
        let tasks = Contenders::new();
        contend(&tasks, async {
            let barrier = hold_advisory(&pool, 91203).await;
            let read = tasks.spawn({
                let svc = Arc::clone(&svc);
                async move { race_receipt(svc, ack, bob, dev_b, conv, 1).await }
            });
            wait_for_wait_event_count(&pool, "advisory", 1).await;
            let removal = tasks.spawn({
                let pool = pool.clone();
                async move {
                    let mut tx = pool.begin().await.unwrap();
                    sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")
                        .bind(alice.0)
                        .fetch_one(&mut *tx)
                        .await
                        .unwrap();
                    sqlx::query(
                        "SELECT user_id FROM user_event_counters WHERE user_id = $1 FOR UPDATE",
                    )
                    .bind(alice.0)
                    .fetch_one(&mut *tx)
                    .await
                    .unwrap();
                    sqlx::query("DELETE FROM user_events WHERE user_id = $1")
                        .bind(alice.0)
                        .execute(&mut *tx)
                        .await
                        .unwrap();
                    sqlx::query("DELETE FROM user_event_counters WHERE user_id = $1")
                        .bind(alice.0)
                        .execute(&mut *tx)
                        .await
                        .unwrap();
                    tx.commit().await.unwrap();
                }
            });
            wait_for_wait_event_count(&pool, "transactionid", 1).await;
            barrier.commit().await.unwrap();
            within_deadline("receipt before removal", read)
                .await
                .unwrap();
            within_deadline("removal", removal).await.unwrap();
        })
        .await;
        assert!(read_events_for(&pool, alice).await.is_empty());
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM user_event_counters WHERE user_id = $1)",
        )
        .bind(alice.0)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(!exists);
        assert!(event_log(&pool, alice).await.is_empty());
        assert!(
            wake_heads_since(&pool, alice, outbox_before)
                .await
                .is_empty()
        );
        assert_no_event_gaps(&pool, bob).await;
        pool.close().await;
    }
}

#[tokio::test]
async fn receipt_waits_for_deletion_creating_counter() {
    for ack in [false, true] {
        let (_container, pool) = setup_db().await;
        let (alice, bob) = insert_ordered_pair(&pool).await;
        let dev_a = insert_device(&pool, alice).await;
        let dev_b = insert_device(&pool, bob).await;
        let conv = create_direct_chat(&pool, alice, bob).await;
        send_n(&pool, alice, dev_a, conv, 1).await;
        sqlx::query("DELETE FROM user_events WHERE user_id = $1")
            .bind(alice.0)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM user_event_counters WHERE user_id = $1")
            .bind(alice.0)
            .execute(&pool)
            .await
            .unwrap();
        let outbox_before = max_outbox_id(&pool).await;
        let mut deletion = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")
            .bind(alice.0)
            .fetch_one(&mut *deletion)
            .await
            .unwrap();
        sqlx::query("INSERT INTO user_event_counters (user_id) VALUES ($1)")
            .bind(alice.0)
            .execute(&mut *deletion)
            .await
            .unwrap();
        common::delete_user(&mut *deletion, alice).await.unwrap();
        let receipt = tokio::spawn({
            let svc = receipts_service(pool.clone());
            async move { race_receipt(svc, ack, bob, dev_b, conv, 1).await }
        });
        wait_for_wait_event_count(&pool, "transactionid", 1).await;
        deletion.commit().await.unwrap();
        within_deadline("receipt after counter creation", receipt)
            .await
            .unwrap();
        assert_eq!(
            counter_and_events(&pool, alice).await,
            (Some((0, 0)), vec![])
        );
        assert!(
            wake_heads_since(&pool, alice, outbox_before)
                .await
                .is_empty()
        );
        assert_no_event_gaps(&pool, bob).await;
        pool.close().await;
    }
}

#[tokio::test]
async fn receipt_lock_cycles() {
    for ack in [false, true] {
        for reverse in [false, true] {
            for opponent in ["send", "stop", "delete", "remove"] {
                let (_container, pool) = setup_db().await;
                let (alice, bob) = insert_ordered_pair(&pool).await;
                let carol = insert_user(&pool, "cycles_carol").await;
                let (sender, caller) = if reverse { (bob, alice) } else { (alice, bob) };
                let sender_device = insert_device(&pool, sender).await;
                let caller_device = insert_device(&pool, caller).await;
                let carol_device = insert_device(&pool, carol).await;
                let chat = create_direct_chat(&pool, sender, caller).await;
                let other_chat = create_direct_chat(&pool, carol, caller).await;
                send_n(&pool, sender, sender_device, chat, 1).await;
                send_n(&pool, carol, carol_device, other_chat, 1).await;
                let head: i64 = sqlx::query_scalar(
                    "SELECT last_event_seq FROM user_event_counters WHERE user_id = $1",
                )
                .bind(caller.0)
                .fetch_one(&pool)
                .await
                .unwrap();
                if opponent == "remove" {
                    common::delete_user(&pool, sender).await.unwrap();
                }
                let outbox_before = max_outbox_id(&pool).await;
                pause_after(
                    &pool,
                    "pause_cycle",
                    "UPDATE",
                    "user_event_counters",
                    &format!("NEW.user_id = '{}'::uuid", sender.0),
                    91204,
                )
                .await;
                let tasks = Contenders::new();
                contend(&tasks, async {
                    let barrier = hold_advisory(&pool, 91204).await;
                    let receipt = tasks.spawn({
                        let svc = receipts_service(pool.clone());
                        async move {
                            if ack {
                                svc.ack_cursor(caller, caller_device, EventSeq(head as u64)).await.unwrap();
                            } else {
                                assert_eq!(svc.mark_read(caller, caller_device, chat, SequenceNumber(1)).await, advanced(1));
                            }
                        }
                    });
                    wait_for_wait_event_count(&pool, "advisory", 1).await;
                    let other = tasks.spawn({
                        let pool = pool.clone();
                        async move {
                            match opponent {
                                "send" => {
                                    messaging_service(pool.clone()).send(sender, sender_device, send_cmd(chat)).await.unwrap();
                                }
                                "stop" => {
                                    let stops = ContactStopsService::new(
                                        PgUnitOfWork::new(pool.clone()), PgConversationRepository,
                                        UserService::new(PgUserRepository::new(pool.clone())),
                                        SyncService::new(PgUnitOfWork::new(pool.clone()), PgSyncRepository),
                                        PgOutboxWriter,
                                    );
                                    stops.create(caller, sender, ContactStopReason::Block).await.unwrap();
                                }
                                _ => {
                                    let mut tx = pool.begin().await.unwrap();
                                    sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")
                                        .bind(sender.0).fetch_one(&mut *tx).await.unwrap();
                                    sqlx::query("SELECT user_id FROM user_event_counters WHERE user_id = $1 FOR UPDATE")
                                        .bind(sender.0).fetch_one(&mut *tx).await.unwrap();
                                    if opponent == "delete" {
                                        common::delete_user(&mut *tx, sender).await.unwrap();
                                    } else {
                                        sqlx::query("DELETE FROM user_events WHERE user_id = $1")
                                            .bind(sender.0).execute(&mut *tx).await.unwrap();
                                        sqlx::query("DELETE FROM user_event_counters WHERE user_id = $1")
                                            .bind(sender.0).execute(&mut *tx).await.unwrap();
                                    }
                                    tx.commit().await.unwrap();
                                }
                            }
                        }
                    });
                    if opponent == "stop" {
                        wait_for_row_waiters(&pool, "conversation_members", 1).await;
                    } else {
                        wait_for_wait_event_count(&pool, "transactionid", 1).await;
                    }
                    barrier.commit().await.unwrap();
                    let (receipt, other) = within_deadline("receipt and competing transaction", async {
                        tokio::join!(receipt, other)
                    }).await;
                    receipt.unwrap();
                    other.unwrap();
                }).await;
                assert_eq!(
                    deadlock_count(&pool).await,
                    0,
                    "{opponent}, ack={ack}, reverse={reverse}"
                );
                if opponent == "remove" {
                    assert_eq!(counter_and_events(&pool, sender).await, (None, vec![]));
                    assert!(
                        wake_heads_since(&pool, sender, outbox_before)
                            .await
                            .is_empty()
                    );
                }
                assert_no_event_gaps(&pool, caller).await;
                assert_no_event_gaps(&pool, carol).await;
                pool.close().await;
            }
        }
    }
}

#[tokio::test]
async fn read_bounds_follow_the_head_seen_under_the_member_lock() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    let svc = receipts_service(pool.clone());
    let too_big = u64::try_from(i64::MAX).unwrap() + 1;

    // Empty chat: only position 0 exists.
    let before = durable_state(&pool).await;
    assert_eq!(
        svc.mark_read(bob, dev_b, conv, SequenceNumber(0)).await,
        not_advanced(0)
    );
    assert_eq!(
        svc.mark_read(bob, dev_b, conv, SequenceNumber(1)).await,
        Err(ReceiptsError::InvalidReadSequence)
    );
    assert_eq!(durable_state(&pool).await, before);

    // Above the head, and above what PostgreSQL can store: refused, never clamped.
    send_n(&pool, alice, dev_a, conv, 1).await;
    let before = durable_state(&pool).await;
    for seq in [2, too_big - 1, too_big, u64::MAX] {
        assert_eq!(
            svc.mark_read(bob, dev_b, conv, SequenceNumber(seq)).await,
            Err(ReceiptsError::InvalidReadSequence)
        );
    }
    assert_eq!(durable_state(&pool).await, before);

    // A message committed while the read waits for its member row is inside the bounds.
    let tasks = Contenders::new();
    let read = contend(&tasks, async {
        let member_row = hold_member_row(&pool, conv, bob).await;
        let r = Arc::clone(&svc);
        let read =
            tasks.spawn(async move { r.mark_read(bob, dev_b, conv, SequenceNumber(2)).await });
        wait_for_row_waiters(&pool, "conversation_members", 1).await;
        within_deadline(
            "a send while the read waits",
            send_n(&pool, alice, dev_a, conv, 1),
        )
        .await;
        member_row.commit().await.unwrap();
        within_deadline("read", read).await.unwrap()
    })
    .await;
    assert_eq!(read, advanced(2));

    pool.close().await;
}

#[tokio::test]
async fn concurrent_reads_never_regress_and_announce_each_advance_once() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b1 = insert_device(&pool, bob).await;
    let dev_b2 = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    send_n(&pool, alice, dev_a, conv, 8).await;
    let svc = receipts_service(pool.clone());
    pause_after(
        &pool,
        "pause_read_cursor",
        "UPDATE OF last_read_sequence",
        "conversation_members",
        "true",
        840,
    )
    .await;

    // First the higher position wins the row, then the lower one does.
    for (first, second, second_outcome, announced) in [
        (5, 3, not_advanced(5), vec![5]),
        (6, 8, advanced(8), vec![5, 6, 8]),
    ] {
        let tasks = Contenders::new();
        let (r1, r2) = contend(&tasks, async {
            let barrier = hold_advisory(&pool, 840).await;
            let r = Arc::clone(&svc);
            let t1 = tasks
                .spawn(async move { r.mark_read(bob, dev_b1, conv, SequenceNumber(first)).await });
            wait_for_wait_event_count(&pool, "advisory", 1).await;
            let r = Arc::clone(&svc);
            let t2 = tasks
                .spawn(async move { r.mark_read(bob, dev_b2, conv, SequenceNumber(second)).await });
            wait_for_row_waiters(&pool, "conversation_members", 1).await;
            barrier.commit().await.unwrap();
            within_deadline("both reads", async { tokio::join!(t1, t2) }).await
        })
        .await;
        assert_eq!(r1.unwrap(), advanced(first));
        assert_eq!(r2.unwrap(), second_outcome);
        for user in [alice, bob] {
            let seqs: Vec<i64> = read_events_for(&pool, user)
                .await
                .iter()
                .map(|event| event.2)
                .collect();
            assert_eq!(seqs, announced);
        }
    }
    assert_eq!(member_read_seq(&pool, conv, bob).await, 8);
    assert_eq!(deadlock_count(&pool).await, 0);

    pool.close().await;
}

#[tokio::test]
async fn read_rejects_non_members_and_inactive_callers_without_writing() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let mallory = insert_user(&pool, "mallory_read").await;
    let gone = insert_user(&pool, "gone_read").await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b = insert_device(&pool, bob).await;
    let dev_m = insert_device(&pool, mallory).await;
    let dev_gone = insert_device(&pool, gone).await;
    let dev_revoked = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    let conv_gone = create_direct_chat(&pool, alice, gone).await;
    send_n(&pool, alice, dev_a, conv, 2).await;
    send_n(&pool, alice, dev_a, conv_gone, 2).await;
    sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
        .bind(dev_revoked.0)
        .execute(&pool)
        .await
        .unwrap();
    common::delete_user(&pool, gone).await.unwrap();
    let svc = receipts_service(pool.clone());
    let unknown_conv = ConversationId(Uuid::now_v7());
    let unknown_dev = DeviceId(Uuid::now_v7());

    let before = durable_state(&pool).await;
    // Position 0 would be a no-op for a rightful caller; it must be refused just the same.
    for seq in [0, 1, 2, 3] {
        for (case, user, device, conversation, expected) in [
            ("non-member", mallory, dev_m, conv, ReceiptsError::NotFound),
            (
                "unknown chat",
                bob,
                dev_b,
                unknown_conv,
                ReceiptsError::NotFound,
            ),
            (
                "foreign device",
                bob,
                dev_a,
                conv,
                ReceiptsError::Inactive(InactiveCause::UnknownDevice),
            ),
            (
                "missing device",
                bob,
                unknown_dev,
                conv,
                ReceiptsError::Inactive(InactiveCause::UnknownDevice),
            ),
            (
                "revoked device",
                bob,
                dev_revoked,
                conv,
                ReceiptsError::Inactive(InactiveCause::DeviceRevoked),
            ),
            (
                "deleted user",
                gone,
                dev_gone,
                conv_gone,
                ReceiptsError::Inactive(InactiveCause::UserDeleted),
            ),
            (
                "deleted user without a device row",
                gone,
                unknown_dev,
                conv_gone,
                ReceiptsError::Inactive(InactiveCause::UserDeleted),
            ),
        ] {
            let res = svc
                .mark_read(user, device, conversation, SequenceNumber(seq))
                .await;
            assert_eq!(res, Err(expected), "{case} at {seq}");
        }
    }
    assert_eq!(durable_state(&pool).await, before);

    pool.close().await;
}

#[tokio::test]
async fn revocation_or_deletion_before_the_check_denies_and_after_it_follows_the_read() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    send_n(&pool, alice, dev_a, conv, 4).await;
    let svc = receipts_service(pool.clone());
    pause_after(
        &pool,
        "pause_authorized_read",
        "UPDATE OF last_read_sequence",
        "conversation_members",
        "true",
        841,
    )
    .await;

    async fn withdraw(pool: &PgPool, user: UserId, cause: InactiveCause, what: &str) {
        let revoke =
            "UPDATE devices SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL";
        match cause {
            InactiveCause::DeviceRevoked => {
                within_deadline(what, sqlx::query(revoke).bind(user.0).execute(pool))
                    .await
                    .unwrap();
            }
            InactiveCause::UserDeleted => {
                within_deadline(what, common::delete_user(pool, user))
                    .await
                    .unwrap();
            }
            other => unreachable!("no withdrawal is written for {other:?}"),
        }
    }
    for (cause, after_check, denied_at) in [
        (InactiveCause::DeviceRevoked, 1, 2),
        (InactiveCause::UserDeleted, 3, 4),
    ] {
        // After the check: the withdrawal commits while the read is still open. That it can do so
        // shows that the check holds no row lock; the read is ordered first and completes.
        let dev_b = insert_device(&pool, bob).await;
        let tasks = Contenders::new();
        let read = contend(&tasks, async {
            let barrier = hold_advisory(&pool, 841).await;
            let r = Arc::clone(&svc);
            let read = tasks.spawn(async move {
                r.mark_read(bob, dev_b, conv, SequenceNumber(after_check))
                    .await
            });
            wait_for_wait_event_count(&pool, "advisory", 1).await;
            withdraw(&pool, bob, cause, "withdrawal during an open read").await;
            barrier.commit().await.unwrap();
            within_deadline("read", read).await.unwrap()
        })
        .await;
        assert_eq!(read, advanced(after_check));

        // Before the check: the withdrawal commits while the read still waits for its member row.
        common::undelete_user(
            &pool,
            bob,
            "restored_bob",
            "restored_bob@example.com",
            "test hash",
        )
        .await
        .unwrap();
        let dev_b = insert_device(&pool, bob).await;
        let tasks = Contenders::new();
        let (read, before) = contend(&tasks, async {
            let member_row = hold_member_row(&pool, conv, bob).await;
            let r = Arc::clone(&svc);
            let read = tasks.spawn(async move {
                r.mark_read(bob, dev_b, conv, SequenceNumber(denied_at))
                    .await
            });
            wait_for_row_waiters(&pool, "conversation_members", 1).await;
            withdraw(&pool, bob, cause, "withdrawal while the read waits").await;
            let before = durable_state(&pool).await;
            member_row.commit().await.unwrap();
            (within_deadline("read", read).await.unwrap(), before)
        })
        .await;
        assert_eq!(read, Err(ReceiptsError::Inactive(cause)));
        assert_eq!(durable_state(&pool).await, before);
        assert_eq!(
            read_events_for(&pool, alice).await.last().unwrap().2,
            i64::try_from(after_check).unwrap()
        );
    }

    pool.close().await;
}

#[tokio::test]
async fn failed_read_rolls_back_cursor_events_and_wakes() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    send_n(&pool, alice, dev_a, conv, 1).await;
    let svc = receipts_service(pool.clone());
    sqlx::raw_sql(
        "CREATE FUNCTION fail_read() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'injected failure'; END $$;",
    )
    .execute(&pool)
    .await
    .unwrap();

    // Right after the cursor update, at the second member's event, and at the last write.
    let before = durable_state(&pool).await;
    for (write, table, when) in [
        ("UPDATE", "user_event_counters", "true".to_owned()),
        (
            "INSERT",
            "user_events",
            format!("NEW.user_id = '{}'", bob.0),
        ),
        (
            "INSERT",
            "outbox_events",
            format!("NEW.user_id = '{}'", bob.0),
        ),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "CREATE TRIGGER fail_read AFTER {write} ON {table}
             FOR EACH ROW WHEN ({when}) EXECUTE FUNCTION fail_read();"
        )))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            svc.mark_read(bob, dev_b, conv, SequenceNumber(1)).await,
            Err(ReceiptsError::Storage(StorageError)),
            "failure in {table}"
        );
        assert_eq!(durable_state(&pool).await, before, "failure in {table}");
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "DROP TRIGGER fail_read ON {table};"
        )))
        .execute(&pool)
        .await
        .unwrap();
    }

    assert_eq!(
        svc.mark_read(bob, dev_b, conv, SequenceNumber(1)).await,
        advanced(1),
        "a retry after the failure must advance"
    );

    pool.close().await;
}

#[tokio::test]
async fn read_and_delivery_positions_stay_independent() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    let svc = receipts_service(pool.clone());

    // Read first: no delivery is claimed, and the first covering ack still announces it.
    send_n(&pool, alice, dev_a, conv, 3).await;
    assert_eq!(
        svc.mark_read(bob, dev_b, conv, SequenceNumber(3)).await,
        advanced(3)
    );
    assert_eq!(member_delivered_seq(&pool, conv, bob).await, 0);
    assert_eq!(device_acked_seq(&pool, dev_b).await, 0);
    assert!(delivered_events_for(&pool, alice).await.is_empty());

    let ack = svc.ack_cursor(bob, dev_b, EventSeq(4)).await.unwrap();
    assert_eq!(ack.receipts_emitted, 1);
    assert_eq!(member_delivered_seq(&pool, conv, bob).await, 3);
    let delivered = delivered_events_for(&pool, alice).await;
    assert_eq!(delivered.len(), 1);
    assert_eq!((delivered[0].2, delivered[0].3), (3, Some(bob.0)));

    // Ack first: the read position stays, and the later read adds no second delivery.
    send_n(&pool, alice, dev_a, conv, 1).await;
    let ack = svc.ack_cursor(bob, dev_b, EventSeq(5)).await.unwrap();
    assert_eq!(ack.receipts_emitted, 1);
    assert_eq!(member_read_seq(&pool, conv, bob).await, 3);
    assert_eq!(
        svc.mark_read(bob, dev_b, conv, SequenceNumber(4)).await,
        advanced(4)
    );
    assert_eq!(delivered_events_for(&pool, alice).await.len(), 2);
    assert_eq!(member_delivered_seq(&pool, conv, bob).await, 4);

    pool.close().await;
}

#[tokio::test]
async fn ack_and_read_member_before_counter() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    send_n(&pool, alice, dev_a, conv, 2).await;
    let svc = receipts_service(pool.clone());
    for (name, column, key) in [
        ("pause_member_read", "last_read_sequence", 850),
        ("pause_member_ack", "last_delivered_sequence", 851),
    ] {
        pause_after(
            &pool,
            name,
            &format!("UPDATE OF {column}"),
            "conversation_members",
            "true",
            key,
        )
        .await;
    }

    // Each side once holds the member row while the other one waits for it. Neither may own an
    // event counter yet: with counters first, holder and waiter could wait for each other.
    for (key, seq, read_first) in [(850, 1, true), (851, 2, false)] {
        let tasks = Contenders::new();
        let (read, ack) = contend(&tasks, async {
            let barrier = hold_advisory(&pool, key).await;
            let r = Arc::clone(&svc);
            let read = async move { r.mark_read(bob, dev_b, conv, SequenceNumber(seq)).await };
            let r = Arc::clone(&svc);
            let ack = async move { r.ack_cursor(bob, dev_b, EventSeq(seq)).await };
            let (read, ack) = if read_first {
                let read = tasks.spawn(read);
                wait_for_wait_event_count(&pool, "advisory", 1).await;
                (read, tasks.spawn(ack))
            } else {
                let ack = tasks.spawn(ack);
                wait_for_wait_event_count(&pool, "advisory", 1).await;
                (tasks.spawn(read), ack)
            };
            wait_for_row_waiters(&pool, "conversation_members", 1).await;
            assert_event_counters_unlocked(&pool, [alice, bob]).await;
            barrier.commit().await.unwrap();

            within_deadline("ack and read", async { tokio::join!(read, ack) }).await
        })
        .await;
        assert_eq!(read.unwrap(), advanced(seq));
        assert_eq!(ack.unwrap().unwrap().receipts_emitted, 1);
        let expected = i64::try_from(seq).unwrap();
        assert_eq!(member_read_seq(&pool, conv, bob).await, expected);
        assert_eq!(member_delivered_seq(&pool, conv, bob).await, expected);
        assert_eq!(
            read_events_for(&pool, alice).await.last().unwrap().2,
            expected
        );
        assert_eq!(
            delivered_events_for(&pool, alice).await.last().unwrap().2,
            expected
        );
    }
    assert_eq!(deadlock_count(&pool).await, 0);

    pool.close().await;
}

#[tokio::test]
async fn three_way_ack_read_and_password_reset_no_deadlock() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = auth_service(pool.clone(), &sender);
    let svc = receipts_service(pool.clone());
    let email = "bob.3wr@example.com";
    let password = || Password::parse("valid password").unwrap();

    auth.register(
        Handle::parse("bob_3wr").unwrap(),
        Email::parse(email).unwrap(),
        password(),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    auth.verify_email(email, &sender.last_verify_code(), "valid password", None)
        .await
        .unwrap();
    let login = auth
        .login(
            Handle::parse("bob_3wr").unwrap(),
            password(),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let (bob, dev_b) = (login.user_id, login.device_id);
    let alice = insert_user(&pool, "alice_3wr").await;
    let dev_a = insert_device(&pool, alice).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    send_n(&pool, alice, dev_a, conv, 1).await;
    auth.request_password_reset(email).await.unwrap();
    auth.flush_email().await;
    let reset_code = sender.last_reset_code();

    pause_after(
        &pool,
        "pause_3w_read",
        "UPDATE OF last_read_sequence",
        "conversation_members",
        "true",
        860,
    )
    .await;
    let outbox_before = max_outbox_id(&pool).await;
    let tasks = Contenders::new();
    let (read, ack, reset) = contend(&tasks, async {
        let barrier = hold_advisory(&pool, 860).await;

        // 1. The authorized read holds member(conv, bob).
        let r = Arc::clone(&svc);
        let read =
            tasks.spawn(async move { r.mark_read(bob, dev_b, conv, SequenceNumber(1)).await });
        wait_for_wait_event_count(&pool, "advisory", 1).await;
        // 2. The ack holds devices(bob) and waits for member(conv, bob).
        let r = Arc::clone(&svc);
        let ack = tasks.spawn(async move { r.ack_cursor(bob, dev_b, EventSeq(1)).await });
        wait_for_row_waiters(&pool, "conversation_members", 1).await;
        // 3. The reset holds users(bob) and waits for devices(bob).
        let a = Arc::clone(&auth);
        let reset = tasks.spawn(async move {
            a.confirm_password_reset(
                email,
                &reset_code,
                Password::parse("new valid password").unwrap(),
            )
            .await
        });
        wait_for_row_waiters(&pool, "devices", 1).await;

        // The read now needs KEY SHARE on users(bob) for his event. A reset holding FOR UPDATE there
        // would close the cycle read -> reset -> ack -> read.
        barrier.commit().await.unwrap();
        within_deadline("read, ack and reset", async {
            tokio::join!(read, ack, reset)
        })
        .await
    })
    .await;
    assert_eq!(read.unwrap(), advanced(1));
    assert_eq!(ack.unwrap().unwrap().receipts_emitted, 1);
    reset.unwrap().unwrap();
    assert_eq!(deadlock_count(&pool).await, 0);
    for user in [alice, bob] {
        assert_eq!(
            read_events_for(&pool, user).await,
            vec![(conv.0, None, 1, Some(bob.0))]
        );
    }
    // Alice is woken for the read (2) and then for the delivery (3), Bob for his own read (2).
    assert_eq!(
        wake_heads_since(&pool, alice, outbox_before).await,
        vec![2, 3]
    );
    assert_eq!(wake_heads_since(&pool, bob, outbox_before).await, vec![2]);

    pool.close().await;
}

#[tokio::test]
async fn send_and_read_no_counter_cycle() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    send_n(&pool, alice, dev_a, conv, 1).await;
    let svc = receipts_service(pool.clone());
    pause_after(
        &pool,
        "pause_send_head",
        "UPDATE",
        "conversation_counters",
        "true",
        870,
    )
    .await;
    pause_after(
        &pool,
        "pause_read_event",
        "INSERT",
        "user_events",
        "NEW.event_type = 'message.read'",
        871,
    )
    .await;
    let tasks = Contenders::new();
    let (send, read) = contend(&tasks, async {
        let send_barrier = hold_advisory(&pool, 870).await;
        let read_barrier = hold_advisory(&pool, 871).await;

        // 1. The send holds conversation_counters(conv) and no user counter yet.
        let m = messaging_service(pool.clone());
        let send = tasks.spawn(async move { m.send(alice, dev_a, send_cmd(conv)).await });
        wait_for_wait_event_count(&pool, "advisory", 1).await;
        // 2. The read passes the head read all the same and stops owning its first user counter.
        let r = Arc::clone(&svc);
        let read =
            tasks.spawn(async move { r.mark_read(bob, dev_b, conv, SequenceNumber(1)).await });
        wait_for_wait_event_count(&pool, "advisory", 2).await;
        // 3. The send runs into that counter. A read that took its counters in another order than
        //    the send, or that still needed conversation_counters, would now close a cycle.
        send_barrier.commit().await.unwrap();
        wait_for_wait_event_count(&pool, "transactionid", 1).await;
        read_barrier.commit().await.unwrap();

        within_deadline("send and read", async { tokio::join!(send, read) }).await
    })
    .await;
    assert_eq!(send.unwrap().unwrap().sequence_number, SequenceNumber(2));
    assert_eq!(read.unwrap(), advanced(1));
    assert_eq!(deadlock_count(&pool).await, 0);
    for user in [alice, bob] {
        assert_eq!(
            event_log(&pool, user).await,
            vec![
                (1, "message.new".to_owned(), 1),
                (2, "message.read".to_owned(), 1),
                (3, "message.new".to_owned(), 2),
            ]
        );
    }

    pool.close().await;
}

// ---------------------------------------------------------------------------------------------
// Refused ack callers: which cause, and before which other check (BE-016, SEC-014, SEC-015)
// ---------------------------------------------------------------------------------------------

/// Gives `user` a long, empty event log and `device` an acknowledged position inside it.
async fn seed_long_log(pool: &PgPool, user: UserId, device: DeviceId, head: u64, acked: u64) {
    sqlx::query("INSERT INTO user_event_counters (user_id, last_event_seq) VALUES ($1, $2)")
        .bind(user.0)
        .bind(i64::try_from(head).unwrap())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE devices SET acked_event_seq = $2 WHERE id = $1")
        .bind(device.0)
        .bind(i64::try_from(acked).unwrap())
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn ack_refusal_names_its_cause_for_every_cursor_and_writes_nothing() {
    let (_container, pool) = setup_db().await;
    let bob = insert_user(&pool, "bob_cause").await;
    let gone = insert_user(&pool, "gone_cause").await;
    let mallory = insert_user(&pool, "mallory_cause").await;
    let dev_b = insert_device(&pool, bob).await;
    let dev_revoked = insert_device(&pool, bob).await;
    let dev_gone = insert_device(&pool, gone).await;
    let dev_gone_revoked = insert_device(&pool, gone).await;
    let dev_m = insert_device(&pool, mallory).await;
    let unknown_dev = DeviceId(Uuid::now_v7());
    let unknown_user = UserId(Uuid::now_v7());

    let (head, equal) = (RESET_THRESHOLD + 50, RESET_THRESHOLD + 20);
    let (advancing, stale, above_head) = (equal + 10, 5, head + 1);
    seed_long_log(&pool, bob, dev_b, head, equal).await;
    seed_long_log(&pool, gone, dev_gone, head, equal).await;
    // The revoked devices hold the same position, so `equal` is each device's own cursor.
    sqlx::query("UPDATE devices SET revoked_at = now(), acked_event_seq = $3 WHERE id IN ($1, $2)")
        .bind(dev_revoked.0)
        .bind(dev_gone_revoked.0)
        .bind(i64::try_from(equal).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    common::delete_user(&pool, gone).await.unwrap();
    let svc = receipts_service(pool.clone());

    let before = durable_state(&pool).await;
    for (case, user, device, cause) in [
        ("revoked", bob, dev_revoked, InactiveCause::DeviceRevoked),
        ("deleted user", gone, dev_gone, InactiveCause::UserDeleted),
        (
            "deleted user, revoked device",
            gone,
            dev_gone_revoked,
            InactiveCause::UserDeleted,
        ),
        (
            "deleted user, no device row",
            gone,
            unknown_dev,
            InactiveCause::UserDeleted,
        ),
        (
            "no device row",
            bob,
            unknown_dev,
            InactiveCause::UnknownDevice,
        ),
        ("foreign device", bob, dev_m, InactiveCause::UnknownDevice),
        (
            "unknown user",
            unknown_user,
            dev_b,
            InactiveCause::UnknownDevice,
        ),
    ] {
        for cursor in [advancing, equal, stale, above_head] {
            assert_eq!(
                svc.ack_cursor(user, device, EventSeq(cursor)).await,
                Err(ReceiptsError::Inactive(cause)),
                "{case} at {cursor}"
            );
        }
    }
    assert_eq!(durable_state(&pool).await, before);

    // The same cursors from an active caller keep their own answers.
    assert_eq!(
        svc.ack_cursor(bob, dev_b, EventSeq(stale)).await,
        Err(ReceiptsError::ResetRequired {
            head: EventSeq(head)
        })
    );
    assert_eq!(
        svc.ack_cursor(bob, dev_b, EventSeq(above_head)).await,
        Err(ReceiptsError::InvalidCursor)
    );
    svc.ack_cursor(bob, dev_b, EventSeq(equal)).await.unwrap();
    assert_eq!(durable_state(&pool).await, before);
    svc.ack_cursor(bob, dev_b, EventSeq(advancing))
        .await
        .unwrap();
    assert_eq!(
        device_acked_seq(&pool, dev_b).await,
        i64::try_from(advancing).unwrap()
    );

    pool.close().await;
}

#[tokio::test]
async fn ack_and_device_revocation_are_ordered_by_the_device_row() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b1 = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    send_n(&pool, alice, dev_a, conv, 2).await;
    let svc = receipts_service(pool.clone());
    let revoke = "UPDATE devices SET revoked_at = now() WHERE id = $1";

    // The revocation has the row first: the waiting ack sees it and is refused.
    let outbox_before = max_outbox_id(&pool).await;
    let tasks = Contenders::new();
    let ack = contend(&tasks, async {
        let mut revocation = pool.begin().await.unwrap();
        sqlx::query(revoke)
            .bind(dev_b1.0)
            .execute(&mut *revocation)
            .await
            .unwrap();
        let r = Arc::clone(&svc);
        let ack = tasks.spawn(async move { r.ack_cursor(bob, dev_b1, EventSeq(1)).await });
        wait_for_row_waiters(&pool, "devices", 1).await;
        revocation.commit().await.unwrap();
        within_deadline("ack", ack).await.unwrap()
    })
    .await;
    assert_eq!(
        ack,
        Err(ReceiptsError::Inactive(InactiveCause::DeviceRevoked))
    );
    assert_eq!(device_acked_seq(&pool, dev_b1).await, 0);
    assert_eq!(member_delivered_seq(&pool, conv, bob).await, 0);
    assert!(delivered_events_for(&pool, alice).await.is_empty());
    assert_eq!(max_outbox_id(&pool).await, outbox_before);

    // The ack has the row first: it completes, and the waiting revocation follows it.
    let dev_b2 = insert_device(&pool, bob).await;
    pause_after(
        &pool,
        "pause_ack_before_revoke",
        "UPDATE OF acked_event_seq",
        "devices",
        "true",
        880,
    )
    .await;
    let tasks = Contenders::new();
    let ack = contend(&tasks, async {
        let barrier = hold_advisory(&pool, 880).await;
        let r = Arc::clone(&svc);
        let ack = tasks.spawn(async move { r.ack_cursor(bob, dev_b2, EventSeq(1)).await });
        wait_for_wait_event_count(&pool, "advisory", 1).await;
        let p = pool.clone();
        let revocation =
            tasks.spawn(async move { sqlx::query(revoke).bind(dev_b2.0).execute(&p).await });
        wait_for_row_waiters(&pool, "devices", 1).await;
        barrier.commit().await.unwrap();
        let (ack, revocation) = within_deadline("ack and revocation", async {
            tokio::join!(ack, revocation)
        })
        .await;
        assert_eq!(revocation.unwrap().unwrap().rows_affected(), 1);
        ack.unwrap()
    })
    .await;
    assert_eq!(ack.unwrap().receipts_emitted, 1);
    assert_eq!(device_acked_seq(&pool, dev_b2).await, 1);
    assert_eq!(member_delivered_seq(&pool, conv, bob).await, 1);
    assert_eq!(
        svc.ack_cursor(bob, dev_b2, EventSeq(2)).await,
        Err(ReceiptsError::Inactive(InactiveCause::DeviceRevoked))
    );
    assert_eq!(deadlock_count(&pool).await, 0);

    pool.close().await;
}

#[tokio::test]
async fn ack_and_user_deletion_are_ordered_by_the_check_and_not_by_a_lock() {
    let (_container, pool) = setup_db().await;
    let (alice, bob) = insert_ordered_pair(&pool).await;
    let dev_a = insert_device(&pool, alice).await;
    let dev_b = insert_device(&pool, bob).await;
    let conv = create_direct_chat(&pool, alice, bob).await;
    send_n(&pool, alice, dev_a, conv, 2).await;
    let svc = receipts_service(pool.clone());

    // The deletion commits while the ack still waits for its device row: refused.
    let outbox_before = max_outbox_id(&pool).await;
    let tasks = Contenders::new();
    let ack = contend(&tasks, async {
        let mut device_row = pool.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM devices WHERE id = $1 FOR UPDATE")
            .bind(dev_b.0)
            .fetch_one(&mut *device_row)
            .await
            .unwrap();
        let r = Arc::clone(&svc);
        let ack = tasks.spawn(async move { r.ack_cursor(bob, dev_b, EventSeq(1)).await });
        wait_for_row_waiters(&pool, "devices", 1).await;
        within_deadline(
            "deletion while the ack waits",
            common::delete_user(&pool, bob),
        )
        .await
        .unwrap();
        device_row.commit().await.unwrap();
        within_deadline("ack", ack).await.unwrap()
    })
    .await;
    assert_eq!(
        ack,
        Err(ReceiptsError::Inactive(InactiveCause::UserDeleted))
    );
    assert_eq!(device_acked_seq(&pool, dev_b).await, 0);
    assert_eq!(member_delivered_seq(&pool, conv, bob).await, 0);
    assert!(delivered_events_for(&pool, alice).await.is_empty());
    assert_eq!(max_outbox_id(&pool).await, outbox_before);

    // The deletion commits while a checked ack is still open. That it can do so shows that the
    // ack holds no lock on the user row; the ack is ordered first and completes.
    common::undelete_user(
        &pool,
        bob,
        "restored_bob",
        "restored_bob@example.com",
        "test hash",
    )
    .await
    .unwrap();
    pause_after(
        &pool,
        "pause_ack_before_delete",
        "UPDATE OF acked_event_seq",
        "devices",
        "true",
        881,
    )
    .await;
    let tasks = Contenders::new();
    let ack = contend(&tasks, async {
        let barrier = hold_advisory(&pool, 881).await;
        let r = Arc::clone(&svc);
        let ack = tasks.spawn(async move { r.ack_cursor(bob, dev_b, EventSeq(1)).await });
        wait_for_wait_event_count(&pool, "advisory", 1).await;
        within_deadline(
            "deletion during an open ack",
            common::delete_user(&pool, bob),
        )
        .await
        .unwrap();
        barrier.commit().await.unwrap();
        within_deadline("ack", ack).await.unwrap()
    })
    .await;
    assert_eq!(ack.unwrap().receipts_emitted, 1);
    assert_eq!(member_delivered_seq(&pool, conv, bob).await, 1);
    assert_eq!(
        svc.ack_cursor(bob, dev_b, EventSeq(2)).await,
        Err(ReceiptsError::Inactive(InactiveCause::UserDeleted))
    );

    pool.close().await;
}

#![allow(clippy::unwrap_used, clippy::expect_used)]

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
use relay_domain::{ClientMessageId, ConversationId, DeviceId, EventSeq, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgTx, PgUnitOfWork,
        conversations::PgConversationRepository,
        devices::PgDeviceRepository,
        outbox::PgOutboxWriter,
        ports::{PgAuthPorts, PgMessagingPorts, PgReceiptsPorts},
        sync::PgSyncRepository,
    },
    modules::{
        auth::{
            AuthService, AuthServiceError, PasswordHasherPool, SessionKicker, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        conversations::AdvancingMember,
        devices::Platform,
        messaging::{ContentType, MessageBody, MessagingService, SendCommand},
        receipts::{
            DeliveryCandidateSnapshot, DeliveryRecomputeSnapshot, DeliverySnapshotRepository,
            ReceiptsError, ReceiptsPorts, ReceiptsService,
        },
        sync::{RESET_THRESHOLD, SyncService},
        uow::StorageError,
        users::{Email, Handle, Password},
    },
};
use sqlx::{PgPool, migrate::Migrator};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use tokio::sync::Barrier;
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
        Err(ReceiptsError::DeviceInactive)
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

    // 2. reset(R) locks users(R) FOR NO KEY UPDATE, verifies code, then waits on devices(R) (transactionid).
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

    // 3. send(S -> R) locks user_event_counters(S) and pauses at 822.
    let m_clone = Arc::clone(&msg_svc);
    let send_task = tokio::spawn(async move { m_clone.send(s, dev_s, send_cmd(conv)).await });
    wait_for_wait_event_count(&pool, "advisory", 2).await;

    // Release ack(R) -> ack(R) now holds devices(R) and blocks on user_event_counters(S) (2 transactionid waits).
    b_ack.commit().await.unwrap();
    wait_for_wait_event_count(&pool, "transactionid", 2).await;

    // Release send(S -> R) -> send inserts user_events(R) (KEY SHARE on users(R) while reset holds FOR NO KEY UPDATE!).
    b_send.commit().await.unwrap();

    let (ack_res, reset_res, send_res) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(ack_task, reset_task, send_task)
    })
    .await
    .expect("3-way ack + send + reset must not deadlock");

    assert_eq!(ack_res.unwrap().unwrap().receipts_emitted, 1);
    reset_res.unwrap().unwrap();
    send_res.unwrap().unwrap();
    assert_eq!(deadlock_count(&pool).await, 0);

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

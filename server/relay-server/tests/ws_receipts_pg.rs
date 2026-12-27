#![allow(clippy::unwrap_used, clippy::expect_used)]
//! End-to-end WebSocket receipt tests (`sync.ack` and `conversation.read`) against real
//! PostgreSQL, real sockets and the real outbox publisher (`BE-023`..`BE-026`, `PRO-040`,
//! `SEC-001`, `SEC-011`, `SEC-014`, `SEC-015`, `SEC-037`, `TST-004`, `TST-009`).

#[path = "common/database.rs"]
mod database;

mod common;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{
    ConversationId, DeviceId, EventSeq, MessageId, SequenceNumber, SessionId, UserId,
    UuidV7Generator,
};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::{
        outbox::{
            InProcessWakeBus, OutboxError, WakeBus,
            publisher::{AtomicOutboxMetrics, OutboxPublisher},
            push_handover::PushHandoverWorker,
        },
        postgres::{
            self, PgUnitOfWork,
            conversations::PgConversationRepository,
            messaging::PgMessageRepository,
            outbox::{PgOutboxStore, PgOutboxWriter},
            ports::{PgAuthPorts, PgMessagingPorts, PgReceiptsPorts},
            push_handover::PgPushHandoverStore,
            sync::PgSyncRepository,
            users::PgUserRepository,
        },
    },
    modules::{
        auth::{
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, AuthenticatedCaller,
            PasswordHasherPool, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
            hash_token,
        },
        conversations::{ConversationApi, ConversationHttpService, ConversationsService},
        messaging::MessagingService,
        receipts::{AckOutcome, ReadOutcome, ReceiptsError, ReceiptsService},
        sync::{EventPage, EventType, NewUserEvent, RESET_THRESHOLD, SyncError, SyncService},
        uow::{StorageError, UnitOfWork},
        users::{Handle, UserService},
    },
    observability::ServerMetrics,
    telemetry::RedactingMakeWriter,
    transport::{
        http::{self, state::AppState},
        ws::{
            CLOSE_TIMEOUT, ConnectionRegistry, EventSyncer, ReceiptWriter, WsState,
            kicker::RegistryKicker,
        },
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use time::OffsetDateTime;
use tokio::{sync::watch, task::JoinHandle};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Error as WsError, Message, client::IntoClientRequest, http::HeaderValue},
};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::fmt::MakeWriter;
use uuid::Uuid;

type Ws = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

struct UnusedEmail;
impl EmailSender for UnusedEmail {
    async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
        Err(EmailError::Delivery)
    }
}

async fn setup_db() -> (database::Guard, PgPool) {
    let (container, db_url) = database::start().await;
    let config = DatabaseConfig::from_env(|key| match key {
        "RELAY_DATABASE_URL" => Some(db_url.clone()),
        _ => None,
    })
    .unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    (container, pool)
}

async fn insert_user(pool: &PgPool, handle: &str) -> UserId {
    let id = UserId(Uuid::now_v7());
    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1, $2, $3, 'hash', now())",
    )
    .bind(id.0)
    .bind(handle)
    .bind(format!("{handle}@example.com"))
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn issue_token(
    pool: &PgPool,
    keys: &TokenKeyring,
    user: UserId,
) -> (String, DeviceId, SessionId, String) {
    // Give each device a 14-second first poll phase.
    let device = common::late_poll_device_id();
    let session = SessionId(Uuid::now_v7());
    let refresh = format!("refresh-{}", Uuid::now_v7());
    let now = OffsetDateTime::now_utc();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(device.0)
        .bind(user.0)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(session.0)
    .bind(device.0)
    .bind(Uuid::now_v7())
    .bind(hash_token(&refresh).as_slice())
    .bind(now + time::Duration::days(1))
    .execute(pool)
    .await
    .unwrap();
    let access = keys
        .issue(&AccessClaims {
            user_id: user,
            device_id: device,
            session_id: session,
            issued_at: now,
            expires_at: now + ACCESS_TOKEN_LIFETIME,
        })
        .unwrap();
    (access, device, session, refresh)
}

async fn connect_ws(url: &str, token: &str) -> Ws {
    let mut req = url.into_client_request().unwrap();
    req.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    connect_async(req).await.unwrap().0
}

async fn upgrade_status(url: &str, token: &str) -> u16 {
    let mut req = url.into_client_request().unwrap();
    req.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    match connect_async(req).await {
        Err(WsError::Http(resp)) => resp.status().as_u16(),
        Ok(_) | Err(_) => 0,
    }
}

async fn send_frame(ws: &mut Ws, frame: Value) {
    ws.send(Message::Text(frame.to_string().into()))
        .await
        .unwrap();
}

async fn recv_json(ws: &mut Ws) -> Value {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match ws.next().await.unwrap().unwrap() {
                Message::Text(text) => return serde_json::from_str(&text).unwrap(),
                Message::Ping(_) | Message::Pong(_) => continue,
                other => assert_eq!(other, Message::Text(Default::default())),
            }
        }
    })
    .await
    .unwrap()
}

async fn recv_close(ws: &mut Ws) -> Option<u16> {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Close(Some(frame)))) => break Some(u16::from(frame.code)),
                Some(Ok(Message::Close(None))) => break None,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                Some(Ok(other)) => {
                    assert_eq!(
                        other,
                        Message::Close(None),
                        "expected close without extra frame"
                    );
                    break None;
                }
                _ => break None,
            }
        }
    })
    .await
    .unwrap()
}

async fn hello_and_drain(ws: &mut Ws, cursor: u64) -> Value {
    let req = Uuid::now_v7();
    send_frame(
        ws,
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req,
            "payload": { "cursor": cursor }
        }),
    )
    .await;
    loop {
        let frame = recv_json(ws).await;
        if frame["type"] == "sync.caught_up" && frame["request_id"] == req.to_string() {
            return frame;
        }
        assert_eq!(
            frame["type"], "event",
            "unexpected frame while draining sync.hello: {frame}"
        );
    }
}

async fn send_message_next(ws: &mut Ws, conv: ConversationId, body: &str) -> Value {
    let req = Uuid::now_v7();
    send_frame(
        ws,
        json!({
            "version": 1,
            "type": "message.send",
            "request_id": req,
            "payload": {
                "client_message_id": Uuid::now_v7(),
                "conversation_id": conv,
                "content_type": "text/plain",
                "body": body
            }
        }),
    )
    .await;
    let frame = recv_json(ws).await;
    assert_eq!(frame["type"], "message.accepted");
    assert_eq!(frame["request_id"], req.to_string());
    frame
}

async fn send_ack(ws: &mut Ws, cursor: u64) -> Uuid {
    let req = Uuid::now_v7();
    send_frame(
        ws,
        json!({
            "version": 1,
            "type": "sync.ack",
            "request_id": req,
            "payload": { "cursor": cursor }
        }),
    )
    .await;
    req
}

async fn send_read(ws: &mut Ws, conv: ConversationId, seq: u64) -> Uuid {
    let req = Uuid::now_v7();
    send_frame(
        ws,
        json!({
            "version": 1,
            "type": "conversation.read",
            "request_id": req,
            "payload": {
                "conversation_id": conv,
                "last_read_sequence": seq
            }
        }),
    )
    .await;
    req
}

async fn wait_for_device_acked(pool: &PgPool, device: DeviceId, expected: i64) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let current: i64 =
                sqlx::query_scalar("SELECT acked_event_seq FROM devices WHERE id = $1")
                    .bind(device.0)
                    .fetch_one(pool)
                    .await
                    .unwrap();
            if current >= expected {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

async fn wait_for_read_cursor(pool: &PgPool, conv: ConversationId, user: UserId, expected: i64) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let current: i64 = sqlx::query_scalar(
                "SELECT last_read_sequence FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
            )
            .bind(conv.0)
            .bind(user.0)
            .fetch_one(pool)
            .await
            .unwrap();
            if current >= expected {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

async fn wait_for_outbox_published(pool: &PgPool) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let pending: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM outbox_events WHERE published_at IS NULL AND NOT dead",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if pending == 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

async fn wait_for_blocked_receipt_tx(pool: &PgPool, blocker_pid: i32) -> (i32, OffsetDateTime) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let row: Option<(i32, OffsetDateTime)> = sqlx::query_as(
                "SELECT pid, xact_start
                 FROM pg_stat_activity
                 WHERE datname = current_database()
                   AND pid <> $1
                   AND wait_event = 'advisory'
                   AND xact_start IS NOT NULL
                   AND $1 = ANY(pg_blocking_pids(pid))",
            )
            .bind(blocker_pid)
            .fetch_optional(pool)
            .await
            .unwrap();
            if let Some(found) = row {
                return found;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap()
}

async fn wait_for_tx_ended(pool: &PgPool, backend_pid: i32, initial_xact_start: OffsetDateTime) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let row: Option<(Option<OffsetDateTime>,)> = sqlx::query_as(
                "SELECT xact_start
                 FROM pg_stat_activity
                 WHERE pid = $1 AND datname = current_database()",
            )
            .bind(backend_pid)
            .fetch_optional(pool)
            .await
            .unwrap();
            match row {
                None | Some((None,)) => break,
                Some((Some(xact_start),)) if xact_start != initial_xact_start => break,
                Some((Some(_),)) => {}
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

async fn delivered_cursor(pool: &PgPool, conv: ConversationId, user: UserId) -> i64 {
    sqlx::query_scalar(
        "SELECT last_delivered_sequence FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv.0)
    .bind(user.0)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn read_cursor(pool: &PgPool, conv: ConversationId, user: UserId) -> i64 {
    sqlx::query_scalar(
        "SELECT last_read_sequence FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv.0)
    .bind(user.0)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn count_user_events_of_type(pool: &PgPool, user: UserId, event_type: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM user_events WHERE user_id = $1 AND event_type = $2")
        .bind(user.0)
        .bind(event_type)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn outbox_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM outbox_events")
        .fetch_one(pool)
        .await
        .unwrap()
}

type HttpChatSvc = ConversationHttpService<
    PgUnitOfWork,
    PgConversationRepository,
    UuidV7Generator,
    PgUserRepository,
    PgSyncRepository,
    PgOutboxWriter,
    PgMessageRepository,
>;

struct ServerHarness<R: ReceiptWriter = ReceiptsService<PgReceiptsPorts>> {
    pool: PgPool,
    keys: TokenKeyring,
    auth: Arc<AuthService<PgAuthPorts<UnusedEmail, RegistryKicker>>>,
    conversations: Arc<HttpChatSvc>,
    ws_state: WsState<
        MessagingService<PgMessagingPorts>,
        SyncService<PgUnitOfWork, PgSyncRepository>,
        R,
        InProcessWakeBus,
    >,
    ws_url: String,
    cancel: CancellationToken,
    publisher_task: Option<JoinHandle<()>>,
    server: JoinHandle<std::io::Result<()>>,
}

impl ServerHarness<ReceiptsService<PgReceiptsPorts>> {
    async fn start(pool: PgPool, with_publisher: bool) -> Self {
        let receipts = Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone())));
        Self::start_with_receipts(pool, receipts, with_publisher).await
    }
}

impl<R: ReceiptWriter> ServerHarness<R> {
    async fn start_with_receipts(pool: PgPool, receipts: Arc<R>, with_publisher: bool) -> Self {
        let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
        let keys = TokenKeyring::new(
            "rcpt-test".into(),
            vec![("rcpt-test".into(), pair.secret.clone())],
        )
        .unwrap();
        let auth_keys =
            TokenKeyring::new("rcpt-test".into(), vec![("rcpt-test".into(), pair.secret)]).unwrap();
        let registry = ConnectionRegistry::default();
        let auth = Arc::new(AuthService::new(
            PgAuthPorts::new(
                pool.clone(),
                UnusedEmail,
                RegistryKicker::new(registry.clone()),
            ),
            PasswordHasherPool::new(2),
            auth_keys,
            "http://127.0.0.1".into(),
        ));
        let uow = PgUnitOfWork::new(pool.clone());
        let conversations = Arc::new(ConversationHttpService::new(
            ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
            UserService::new(PgUserRepository::new(pool.clone())),
            SyncService::new(uow.clone(), PgSyncRepository),
            PgOutboxWriter,
            PgMessageRepository,
        ));
        let messaging = Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone())));
        let sync = Arc::new(SyncService::new(uow, PgSyncRepository));
        let wake_bus = Arc::new(InProcessWakeBus::default());
        let cancel = CancellationToken::new();

        let publisher_task = if with_publisher {
            let publisher = OutboxPublisher::new(
                PgOutboxStore::new(pool.clone()),
                Arc::clone(&wake_bus),
                Arc::new(AtomicOutboxMetrics::default()),
            );
            // `wait_for_outbox_published` covers push jobs, which have their own worker (ADR-059).
            let pushes = PushHandoverWorker::new(
                PgPushHandoverStore::new(pool.clone()),
                Arc::new(ServerMetrics::new().outbox()),
            );
            let (wake_cancel, push_cancel) = (cancel.clone(), cancel.clone());
            Some(tokio::spawn(async move {
                tokio::join!(publisher.run(wake_cancel), pushes.run(push_cancel));
            }))
        } else {
            None
        };

        let ws_state = WsState::new(
            messaging,
            sync,
            receipts,
            Arc::clone(&wake_bus),
            registry,
            cancel.clone(),
        );
        let router = http::router_with_chat(
            AppState::new(Arc::clone(&auth)),
            Arc::clone(&conversations),
            ws_state.clone(),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ws_url = format!("ws://{}/v1/ws", listener.local_addr().unwrap());
        let server = tokio::spawn(http::serve(listener, router, cancel.clone()));

        Self {
            pool,
            keys,
            auth,
            conversations,
            ws_state,
            ws_url,
            cancel,
            publisher_task,
            server,
        }
    }

    async fn shutdown(mut self) {
        self.cancel.cancel();
        self.ws_state.shutdown().await;
        if let Some(pub_task) = self.publisher_task.take() {
            pub_task.await.unwrap();
        }
        self.server.await.unwrap().unwrap();
        self.pool.close().await;
    }
}

/// Test 1: Sent, delivered, read with two devices of Bob.
/// Catches: `message.delivered` emitted on socket write, per-device delivery receipts instead of
/// per-user, caller's own devices omitted from `message.read`, or acking receipt events creating
/// another receipt loop.
/// Positive control: `message.new` and marker messages stream through the real publisher cleanly.
#[tokio::test]
async fn sent_delivered_and_read_with_two_devices_and_no_receipt_loop() {
    let (_container, pool) = setup_db().await;
    let h = ServerHarness::start(pool.clone(), true).await;
    let alice = insert_user(&pool, "t1_alice").await;
    let bob = insert_user(&pool, "t1_bob").await;
    let (alice_tok, alice_dev, _, _) = issue_token(&pool, &h.keys, alice).await;
    let (bob1_tok, bob1_dev, _, _) = issue_token(&pool, &h.keys, bob).await;
    let (bob2_tok, bob2_dev, _, _) = issue_token(&pool, &h.keys, bob).await;

    let (conv, _) = h
        .conversations
        .open_direct_by_handle(alice, Handle::parse("t1_bob").unwrap())
        .await
        .unwrap();

    let mut alice_ws = connect_ws(&h.ws_url, &alice_tok).await;
    let mut bob1_ws = connect_ws(&h.ws_url, &bob1_tok).await;
    let mut bob2_ws = connect_ws(&h.ws_url, &bob2_tok).await;

    assert_eq!(
        hello_and_drain(&mut alice_ws, 0).await["payload"]["head"],
        1
    );
    assert_eq!(hello_and_drain(&mut bob1_ws, 0).await["payload"]["head"], 1);
    assert_eq!(hello_and_drain(&mut bob2_ws, 0).await["payload"]["head"], 1);

    // 1. Alice sends m1; Bob's two devices receive `message.new`, nothing delivered before ack.
    let m1 = send_message_next(&mut alice_ws, conv.id, "m1").await;
    let m1_id = m1["payload"]["message_id"].as_str().unwrap().to_owned();
    let alice_ev2 = recv_json(&mut alice_ws).await;
    assert_eq!(alice_ev2["type"], "event");
    assert_eq!(alice_ev2["payload"]["event_type"], "message.new");
    assert_eq!(alice_ev2["payload"]["event_seq"], 2);
    for bob_ws in [&mut bob1_ws, &mut bob2_ws] {
        let ev = recv_json(bob_ws).await;
        assert_eq!(ev["type"], "event");
        assert_eq!(ev["payload"]["event_type"], "message.new");
        assert_eq!(ev["payload"]["event_seq"], 2);
        assert_eq!(ev["payload"]["message_id"], m1_id);
    }

    // Drain outbox and send a marker message m2 before any ack: Alice sees m2 directly, no delivered.
    wait_for_outbox_published(&pool).await;
    assert_eq!(delivered_cursor(&pool, conv.id, bob).await, 0);
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.delivered").await,
        0
    );
    let _m2 = send_message_next(&mut alice_ws, conv.id, "m2").await;
    let alice_ev3 = recv_json(&mut alice_ws).await;
    assert_eq!(alice_ev3["type"], "event");
    assert_eq!(alice_ev3["payload"]["event_type"], "message.new");
    assert_eq!(alice_ev3["payload"]["sequence_number"], 2);
    for bob_ws in [&mut bob1_ws, &mut bob2_ws] {
        let ev = recv_json(bob_ws).await;
        assert_eq!(ev["type"], "event");
        assert_eq!(ev["payload"]["event_type"], "message.new");
        assert_eq!(ev["payload"]["event_seq"], 3);
    }

    // 2. First Bob device acks cursor 3 -> one `message.delivered` to Alice (for m2, seq 2), none to Bob.
    send_ack(&mut bob1_ws, 3).await;
    wait_for_device_acked(&pool, bob1_dev, 3).await;
    wait_for_outbox_published(&pool).await;
    assert_eq!(delivered_cursor(&pool, conv.id, bob).await, 2);
    let alice_deliv = recv_json(&mut alice_ws).await;
    assert_eq!(alice_deliv["type"], "event");
    assert_eq!(alice_deliv["payload"]["event_type"], "message.delivered");
    assert_eq!(alice_deliv["payload"]["sequence_number"], 2);
    assert_eq!(alice_deliv["payload"]["actor_id"], bob.0.to_string());
    let alice_deliv_seq = alice_deliv["payload"]["event_seq"].as_u64().unwrap();

    // 3. Second Bob device acks cursor 3 -> no second `message.delivered` to Alice or Bob.
    send_ack(&mut bob2_ws, 3).await;
    wait_for_device_acked(&pool, bob2_dev, 3).await;
    wait_for_outbox_published(&pool).await;
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.delivered").await,
        1
    );
    assert_eq!(
        count_user_events_of_type(&pool, bob, "message.delivered").await,
        0
    );

    // Marker confirms no extra events sit on any stream before acking m3.
    let _m3 = send_message_next(&mut alice_ws, conv.id, "m3").await;
    let alice_m3 = recv_json(&mut alice_ws).await;
    assert_eq!(alice_m3["type"], "event");
    assert_eq!(alice_m3["payload"]["event_type"], "message.new");
    assert_eq!(alice_m3["payload"]["sequence_number"], 3);
    let alice_m3_seq = alice_m3["payload"]["event_seq"].as_u64().unwrap();
    for bob_ws in [&mut bob1_ws, &mut bob2_ws] {
        let ev = recv_json(bob_ws).await;
        assert_eq!(ev["type"], "event");
        assert_eq!(ev["payload"]["event_type"], "message.new");
        assert_eq!(ev["payload"]["event_seq"], 4);
    }

    // Acknowledge all ordinary messages (m3 on Bob1, Bob2, and Alice) before the receipt-loop check
    // and assert Bob's m3 delivery on its own.
    send_ack(&mut bob1_ws, 4).await;
    wait_for_device_acked(&pool, bob1_dev, 4).await;
    wait_for_outbox_published(&pool).await;
    assert_eq!(delivered_cursor(&pool, conv.id, bob).await, 3);
    let alice_deliv_m3 = recv_json(&mut alice_ws).await;
    assert_eq!(alice_deliv_m3["type"], "event");
    assert_eq!(alice_deliv_m3["payload"]["event_type"], "message.delivered");
    assert_eq!(alice_deliv_m3["payload"]["sequence_number"], 3);
    assert_eq!(alice_deliv_m3["payload"]["actor_id"], bob.0.to_string());

    send_ack(&mut bob2_ws, 4).await;
    wait_for_device_acked(&pool, bob2_dev, 4).await;
    send_ack(&mut alice_ws, alice_m3_seq).await;
    wait_for_device_acked(&pool, alice_dev, i64::try_from(alice_m3_seq).unwrap()).await;
    wait_for_outbox_published(&pool).await;
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.delivered").await,
        2
    );
    assert_eq!(
        count_user_events_of_type(&pool, bob, "message.delivered").await,
        0
    );

    // 4. Bob1 reads up to sequence 2 -> one `message.read` each to Alice, Bob1 and Bob2.
    send_read(&mut bob1_ws, conv.id, 2).await;
    wait_for_read_cursor(&pool, conv.id, bob, 2).await;
    wait_for_outbox_published(&pool).await;
    assert_eq!(read_cursor(&pool, conv.id, bob).await, 2);

    let alice_read = recv_json(&mut alice_ws).await;
    let bob1_read = recv_json(&mut bob1_ws).await;
    let bob2_read = recv_json(&mut bob2_ws).await;
    for ev in [&alice_read, &bob1_read, &bob2_read] {
        assert_eq!(ev["type"], "event");
        assert_eq!(ev["payload"]["event_type"], "message.read");
        assert_eq!(ev["payload"]["conversation_id"], conv.id.0.to_string());
        assert_eq!(ev["payload"]["sequence_number"], 2);
        assert_eq!(ev["payload"]["actor_id"], bob.0.to_string());
        assert!(ev["payload"].get("message_id").is_none());
    }

    // 5. Acking only receipt events on all devices creates no further receipt events.
    let alice_head = alice_read["payload"]["event_seq"].as_u64().unwrap();
    let bob_head = bob1_read["payload"]["event_seq"].as_u64().unwrap();
    assert!(alice_head > alice_deliv_seq);
    send_ack(&mut alice_ws, alice_head).await;
    send_ack(&mut bob1_ws, bob_head).await;
    send_ack(&mut bob2_ws, bob_head).await;
    wait_for_device_acked(&pool, alice_dev, i64::try_from(alice_head).unwrap()).await;
    wait_for_device_acked(&pool, bob1_dev, i64::try_from(bob_head).unwrap()).await;
    wait_for_device_acked(&pool, bob2_dev, i64::try_from(bob_head).unwrap()).await;
    wait_for_outbox_published(&pool).await;

    // Marker confirms no receipt loop on any stream.
    let _m4 = send_message_next(&mut bob1_ws, conv.id, "m4").await;
    for ws in [&mut alice_ws, &mut bob1_ws, &mut bob2_ws] {
        let ev = recv_json(ws).await;
        assert_eq!(ev["type"], "event");
        assert_eq!(ev["payload"]["event_type"], "message.new");
        assert_eq!(ev["payload"]["sequence_number"], 4);
    }
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.delivered").await,
        2
    );
    assert_eq!(
        count_user_events_of_type(&pool, bob, "message.delivered").await,
        0
    );
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.read").await,
        1
    );
    assert_eq!(
        count_user_events_of_type(&pool, bob, "message.read").await,
        1
    );

    for ws in [&mut alice_ws, &mut bob1_ws, &mut bob2_ws] {
        ws.close(None).await.unwrap();
    }
    h.shutdown().await;
}

/// Test 2: Equal and lower ack and read, on the same socket and after a reconnect.
/// Catches: duplicate receipt events or cursors moving backward.
/// Positive control: a subsequent higher read advances and produces one `message.read`.
#[tokio::test]
async fn equal_and_lower_ack_and_read_are_idempotent_across_same_socket_and_reconnect() {
    let (_container, pool) = setup_db().await;
    let h = ServerHarness::start(pool.clone(), true).await;
    let alice = insert_user(&pool, "t2_alice").await;
    let bob = insert_user(&pool, "t2_bob").await;
    let (alice_tok, _, _, _) = issue_token(&pool, &h.keys, alice).await;
    let (bob_tok, bob_dev, _, _) = issue_token(&pool, &h.keys, bob).await;

    let (conv, _) = h
        .conversations
        .open_direct_by_handle(alice, Handle::parse("t2_bob").unwrap())
        .await
        .unwrap();

    let mut alice_ws = connect_ws(&h.ws_url, &alice_tok).await;
    let mut bob_ws = connect_ws(&h.ws_url, &bob_tok).await;
    hello_and_drain(&mut alice_ws, 0).await;
    hello_and_drain(&mut bob_ws, 0).await;

    for (seq, body) in [(2, "one"), (3, "two"), (4, "three")] {
        send_message_next(&mut alice_ws, conv.id, body).await;
        let alice_ev = recv_json(&mut alice_ws).await;
        assert_eq!(alice_ev["type"], "event");
        assert_eq!(alice_ev["payload"]["event_seq"], seq);
        let bob_ev = recv_json(&mut bob_ws).await;
        assert_eq!(bob_ev["type"], "event");
        assert_eq!(bob_ev["payload"]["event_seq"], seq);
    }

    // Advance ack to 4 and read to 2.
    send_ack(&mut bob_ws, 4).await;
    wait_for_device_acked(&pool, bob_dev, 4).await;
    send_read(&mut bob_ws, conv.id, 2).await;
    wait_for_read_cursor(&pool, conv.id, bob, 2).await;
    wait_for_outbox_published(&pool).await;
    let alice_deliv = recv_json(&mut alice_ws).await;
    assert_eq!(alice_deliv["type"], "event");
    assert_eq!(alice_deliv["payload"]["event_type"], "message.delivered");
    let alice_read = recv_json(&mut alice_ws).await;
    assert_eq!(alice_read["type"], "event");
    assert_eq!(alice_read["payload"]["event_type"], "message.read");
    let bob_read = recv_json(&mut bob_ws).await;
    assert_eq!(bob_read["type"], "event");
    assert_eq!(bob_read["payload"]["event_type"], "message.read");

    // Equal and lower ack/read on the same socket: no reply frame, state unchanged.
    let outbox_before = outbox_count(&pool).await;
    for c in [4, 2, 0] {
        send_ack(&mut bob_ws, c).await;
    }
    for s in [2, 1, 0] {
        send_read(&mut bob_ws, conv.id, s).await;
    }
    // `message.send` reply comes first if no error replies were sent for the no-op receipts.
    let req_marker = Uuid::now_v7();
    send_frame(
        &mut bob_ws,
        json!({
            "version": 1,
            "type": "message.send",
            "request_id": req_marker,
            "payload": {
                "client_message_id": Uuid::now_v7(),
                "conversation_id": conv.id,
                "content_type": "text/plain",
                "body": "marker"
            }
        }),
    )
    .await;
    let first_reply = recv_json(&mut bob_ws).await;
    assert_eq!(first_reply["type"], "message.accepted");
    assert_eq!(first_reply["request_id"], req_marker.to_string());
    let bob_marker_ev = recv_json(&mut bob_ws).await;
    assert_eq!(bob_marker_ev["type"], "event");
    assert_eq!(bob_marker_ev["payload"]["event_type"], "message.new");
    let alice_marker_ev = recv_json(&mut alice_ws).await;
    assert_eq!(alice_marker_ev["type"], "event");
    assert_eq!(alice_marker_ev["payload"]["event_type"], "message.new");

    // Reconnect Bob and repeat equal/lower ack and read.
    bob_ws.close(None).await.unwrap();
    let mut bob_ws2 = connect_ws(&h.ws_url, &bob_tok).await;
    hello_and_drain(&mut bob_ws2, 6).await;
    send_ack(&mut bob_ws2, 4).await;
    send_ack(&mut bob_ws2, 1).await;
    send_read(&mut bob_ws2, conv.id, 2).await;
    send_read(&mut bob_ws2, conv.id, 1).await;

    // Positive control: a higher read (3) advances and delivers `message.read` with no duplicates before it.
    send_read(&mut bob_ws2, conv.id, 3).await;
    wait_for_read_cursor(&pool, conv.id, bob, 3).await;
    wait_for_outbox_published(&pool).await;
    let alice_next = recv_json(&mut alice_ws).await;
    assert_eq!(alice_next["type"], "event");
    assert_eq!(alice_next["payload"]["event_type"], "message.read");
    assert_eq!(alice_next["payload"]["sequence_number"], 3);
    let bob_next = recv_json(&mut bob_ws2).await;
    assert_eq!(bob_next["type"], "event");
    assert_eq!(bob_next["payload"]["event_type"], "message.read");
    assert_eq!(bob_next["payload"]["sequence_number"], 3);

    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT acked_event_seq FROM devices WHERE id = $1")
            .bind(bob_dev.0)
            .fetch_one(&pool)
            .await
            .unwrap(),
        4
    );
    assert_eq!(delivered_cursor(&pool, conv.id, bob).await, 3);
    assert_eq!(read_cursor(&pool, conv.id, bob).await, 3);
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.delivered").await,
        1
    );
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.read").await,
        2
    );
    assert!(outbox_count(&pool).await > outbox_before);

    alice_ws.close(None).await.unwrap();
    bob_ws2.close(None).await.unwrap();
    h.shutdown().await;
}

/// Test 3: N-1 client following v0.1.1's rules, with a test-local `Event` without `actor_id`.
/// Catches: adding a required wire field to `Event` (`PRO-014`) or claiming N-1 clients ack empty
/// catch-up immediately.
/// Positive control: N-1 client decodes real receipt events, sends messages, and triggers delivery
/// once its next event arrives and is acked.
#[tokio::test]
async fn n_minus_one_client_ignores_actor_id_still_sends_and_confirms_on_next_event() {
    #[derive(Debug, Deserialize)]
    struct NMinus1Envelope {
        version: u16,
        #[serde(rename = "type")]
        frame_type: String,
        payload: NMinus1Event,
    }

    #[derive(Debug, Deserialize)]
    struct NMinus1Event {
        event_seq: EventSeq,
        event_type: String,
        conversation_id: ConversationId,
        #[serde(default)]
        message_id: Option<MessageId>,
        #[serde(default)]
        sequence_number: Option<SequenceNumber>,
    }

    let (_container, pool) = setup_db().await;
    let h = ServerHarness::start(pool.clone(), true).await;
    let alice = insert_user(&pool, "t3_alice").await;
    let bob = insert_user(&pool, "t3_bob").await;
    let (alice_tok, _, _, _) = issue_token(&pool, &h.keys, alice).await;
    let (bob_tok, bob_dev, _, _) = issue_token(&pool, &h.keys, bob).await;

    let (conv, _) = h
        .conversations
        .open_direct_by_handle(alice, Handle::parse("t3_bob").unwrap())
        .await
        .unwrap();

    let mut alice_ws = connect_ws(&h.ws_url, &alice_tok).await;
    hello_and_drain(&mut alice_ws, 0).await;

    // Alice sends m1 while Bob is offline. Bob previously acked event 1 (`conversation.created`).
    send_message_next(&mut alice_ws, conv.id, "offline-m1").await;
    let alice_m1_ev = recv_json(&mut alice_ws).await;
    assert_eq!(alice_m1_ev["type"], "event");
    assert_eq!(alice_m1_ev["payload"]["event_type"], "message.new");

    // Bob (v0.1.1) opens at cursor 2 (already had m1 locally before an interrupted ack), gets an
    // empty `sync.caught_up`, and does NOT send `sync.ack`.
    let mut bob_ws = connect_ws(&h.ws_url, &bob_tok).await;
    let caught = hello_and_drain(&mut bob_ws, 2).await;
    assert_eq!(caught["payload"]["head"], 2);
    wait_for_outbox_published(&pool).await;
    assert_eq!(delivered_cursor(&pool, conv.id, bob).await, 0);
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.delivered").await,
        0
    );

    // N-1 client still sends messages.
    let m2 = send_message_next(&mut bob_ws, conv.id, "from-n-minus-1").await;
    assert_eq!(m2["payload"]["sequence_number"], 2);
    let alice_m2_ev = recv_json(&mut alice_ws).await;
    assert_eq!(alice_m2_ev["type"], "event");
    assert_eq!(alice_m2_ev["payload"]["event_type"], "message.new");
    let bob_m2_raw = recv_json(&mut bob_ws).await;
    assert_eq!(bob_m2_raw["type"], "event");
    let bob_m2: NMinus1Envelope = serde_json::from_value(bob_m2_raw).unwrap();
    assert_eq!(bob_m2.version, 1);
    assert_eq!(bob_m2.frame_type, "event");
    assert_eq!(bob_m2.payload.event_type, "message.new");
    assert_eq!(bob_m2.payload.event_seq, EventSeq(3));

    // Delivery of m1 remained pending until Bob's next event (m2, seq 3) is acked.
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.delivered").await,
        0
    );
    send_ack(&mut bob_ws, 3).await;
    wait_for_device_acked(&pool, bob_dev, 3).await;
    wait_for_outbox_published(&pool).await;
    assert_eq!(delivered_cursor(&pool, conv.id, bob).await, 2);

    // N-1 client decodes `message.delivered` (ignoring `actor_id`).
    let alice_deliv_raw = recv_json(&mut alice_ws).await;
    assert_eq!(alice_deliv_raw["type"], "event");
    assert!(alice_deliv_raw["payload"].get("actor_id").is_some());
    let alice_deliv: NMinus1Envelope = serde_json::from_value(alice_deliv_raw).unwrap();
    assert_eq!(alice_deliv.payload.event_type, "message.delivered");
    assert_eq!(alice_deliv.payload.conversation_id, conv.id);
    assert!(alice_deliv.payload.message_id.is_some());
    assert_eq!(alice_deliv.payload.sequence_number, Some(SequenceNumber(1)));

    // Alice reads seq 2; N-1 Bob decodes `message.read` without `actor_id`.
    send_read(&mut alice_ws, conv.id, 2).await;
    wait_for_read_cursor(&pool, conv.id, alice, 2).await;
    wait_for_outbox_published(&pool).await;
    let bob_read_raw = recv_json(&mut bob_ws).await;
    assert_eq!(bob_read_raw["type"], "event");
    assert!(bob_read_raw["payload"].get("actor_id").is_some());
    let bob_read: NMinus1Envelope = serde_json::from_value(bob_read_raw).unwrap();
    assert_eq!(bob_read.payload.event_type, "message.read");
    assert_eq!(bob_read.payload.conversation_id, conv.id);
    assert_eq!(bob_read.payload.message_id, None);
    assert_eq!(bob_read.payload.sequence_number, Some(SequenceNumber(2)));

    alice_ws.close(None).await.unwrap();
    bob_ws.close(None).await.unwrap();
    h.shutdown().await;
}

/// Test 4: Unknown chat and non-member give identical `forbidden`; above-head, malformed payload
/// and missing `request_id` give `invalid_frame` (echoed when present); socket stays usable.
/// Catches: existence/membership leaks (`SEC-014`), clamping invalid inputs, or closing on input errors.
/// Positive control: a valid `conversation.read` and `message.send` succeed on the same socket after.
#[tokio::test]
async fn input_and_membership_errors_leave_socket_usable_and_hide_membership() {
    let (_container, pool) = setup_db().await;
    let h = ServerHarness::start(pool.clone(), true).await;
    let alice = insert_user(&pool, "t4_alice").await;
    let _bob = insert_user(&pool, "t4_bob").await;
    let outsider = insert_user(&pool, "t4_outsider").await;
    let (alice_tok, _, _, _) = issue_token(&pool, &h.keys, alice).await;
    let (outsider_tok, _, _, _) = issue_token(&pool, &h.keys, outsider).await;

    let (alice_bob_conv, _) = h
        .conversations
        .open_direct_by_handle(alice, Handle::parse("t4_bob").unwrap())
        .await
        .unwrap();
    let (outsider_conv, _) = h
        .conversations
        .open_direct_by_handle(outsider, Handle::parse("t4_bob").unwrap())
        .await
        .unwrap();

    let mut alice_ws = connect_ws(&h.ws_url, &alice_tok).await;
    hello_and_drain(&mut alice_ws, 0).await;
    send_message_next(&mut alice_ws, alice_bob_conv.id, "hello").await;
    let alice_hello_ev = recv_json(&mut alice_ws).await;
    assert_eq!(alice_hello_ev["type"], "event");
    assert_eq!(alice_hello_ev["payload"]["event_type"], "message.new");

    let mut outsider_ws = connect_ws(&h.ws_url, &outsider_tok).await;
    hello_and_drain(&mut outsider_ws, 0).await;

    // Unknown chat vs existing non-member chat: identical `forbidden` payload.
    let unknown_conv = ConversationId(Uuid::now_v7());
    let req_unknown = send_read(&mut outsider_ws, unknown_conv, 1).await;
    let err_unknown = recv_json(&mut outsider_ws).await;
    assert_eq!(err_unknown["type"], "error");
    let req_non_member = send_read(&mut outsider_ws, alice_bob_conv.id, 1).await;
    let err_non_member = recv_json(&mut outsider_ws).await;
    assert_eq!(err_non_member["type"], "error");
    assert_eq!(err_unknown["request_id"], req_unknown.to_string());
    assert_eq!(err_non_member["request_id"], req_non_member.to_string());
    assert_eq!(err_unknown["payload"], err_non_member["payload"]);
    assert_eq!(err_unknown["payload"]["code"], "forbidden");
    assert_eq!(err_unknown["payload"]["retryable"], false);

    // Above head on ack and read -> `invalid_frame` echoing `request_id`.
    let req_ack_high = send_ack(&mut outsider_ws, 999).await;
    let err_ack_high = recv_json(&mut outsider_ws).await;
    assert_eq!(err_ack_high["type"], "error");
    assert_eq!(err_ack_high["request_id"], req_ack_high.to_string());
    assert_eq!(err_ack_high["payload"]["code"], "invalid_frame");
    assert_eq!(err_ack_high["payload"]["retryable"], false);

    let req_read_high = send_read(&mut outsider_ws, outsider_conv.id, 999).await;
    let err_read_high = recv_json(&mut outsider_ws).await;
    assert_eq!(err_read_high["type"], "error");
    assert_eq!(err_read_high["request_id"], req_read_high.to_string());
    assert_eq!(err_read_high["payload"]["code"], "invalid_frame");
    assert_eq!(err_read_high["payload"]["retryable"], false);

    // Malformed payloads with request_id -> `invalid_frame` echoing `request_id`.
    for (frame_type, payload) in [
        ("sync.ack", json!({ "wrong": 1 })),
        (
            "conversation.read",
            json!({ "conversation_id": outsider_conv.id }),
        ),
    ] {
        let req = Uuid::now_v7();
        send_frame(
            &mut outsider_ws,
            json!({
                "version": 1,
                "type": frame_type,
                "request_id": req,
                "payload": payload
            }),
        )
        .await;
        let err = recv_json(&mut outsider_ws).await;
        assert_eq!(err["type"], "error");
        assert_eq!(err["request_id"], req.to_string());
        assert_eq!(err["payload"]["code"], "invalid_frame");
        assert_eq!(err["payload"]["retryable"], false);
    }

    // Missing `request_id` -> `invalid_frame` without `request_id`.
    for (frame_type, payload) in [
        ("sync.ack", json!({ "cursor": 1 })),
        (
            "conversation.read",
            json!({ "conversation_id": outsider_conv.id, "last_read_sequence": 1 }),
        ),
    ] {
        send_frame(
            &mut outsider_ws,
            json!({
                "version": 1,
                "type": frame_type,
                "payload": payload
            }),
        )
        .await;
        let err = recv_json(&mut outsider_ws).await;
        assert_eq!(err["type"], "error");
        assert!(err.get("request_id").is_none());
        assert_eq!(err["payload"]["code"], "invalid_frame");
        assert_eq!(err["payload"]["retryable"], false);
    }

    // Positive control: socket is still usable for a valid send and read.
    let accepted = send_message_next(&mut outsider_ws, outsider_conv.id, "still alive").await;
    assert_eq!(accepted["payload"]["sequence_number"], 1);
    send_read(&mut outsider_ws, outsider_conv.id, 1).await;
    wait_for_read_cursor(&pool, outsider_conv.id, outsider, 1).await;

    alice_ws.close(None).await.unwrap();
    outsider_ws.close(None).await.unwrap();
    h.shutdown().await;
}

/// Test 5: Direct SQL revocation and user deletion without a kick, on separate sockets for ack and
/// read: both close with `4002` within the close deadline, and subsequent upgrade & refresh fail.
/// Catches: relying on the upgrade-time check alone or mixing up `4001` vs `4002`.
/// Positive control: before the SQL mutation, the same receipt operation succeeds without closing.
#[tokio::test]
async fn direct_sql_revocation_and_deletion_close_live_sockets_4002_and_refuse_upgrade_and_refresh()
{
    let (_container, pool) = setup_db().await;
    let h = ServerHarness::start(pool.clone(), false).await;
    let _peer = insert_user(&pool, "t5_peer").await;
    let rev_user = insert_user(&pool, "t5_rev").await;
    let del_user = insert_user(&pool, "t5_del").await;
    let (conv_rev, _) = h
        .conversations
        .open_direct_by_handle(rev_user, Handle::parse("t5_peer").unwrap())
        .await
        .unwrap();
    let (conv_del, _) = h
        .conversations
        .open_direct_by_handle(del_user, Handle::parse("t5_peer").unwrap())
        .await
        .unwrap();

    for (case, target_user, conv_id) in [
        ("revoked_device", rev_user, conv_rev.id),
        ("deleted_user", del_user, conv_del.id),
    ] {
        for is_ack in [true, false] {
            let (tok, dev_id, _, refresh) = issue_token(&pool, &h.keys, target_user).await;
            let mut ws = connect_ws(&h.ws_url, &tok).await;

            // Positive control: before SQL mutation, a valid no-op ack/read leaves the socket open.
            if is_ack {
                send_ack(&mut ws, 0).await;
                wait_for_device_acked(&pool, dev_id, 0).await;
            } else {
                send_read(&mut ws, conv_id, 0).await;
            }
            let alive = send_message_next(&mut ws, conv_id, "before-mutation").await;
            assert!(alive["payload"]["sequence_number"].as_u64().unwrap() >= 1);

            if case == "revoked_device" {
                sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
                    .bind(dev_id.0)
                    .execute(&pool)
                    .await
                    .unwrap();
            } else {
                common::delete_user(&pool, target_user).await.unwrap();
            }

            if is_ack {
                send_ack(&mut ws, 1).await;
            } else {
                send_read(&mut ws, conv_id, 1).await;
            }

            let close =
                tokio::time::timeout(CLOSE_TIMEOUT + Duration::from_secs(2), recv_close(&mut ws))
                    .await
                    .expect("4002 close must complete within the close deadline");
            assert_eq!(close, Some(4002), "{case} is_ack={is_ack}");

            // Subsequent WS upgrade and HTTP refresh are both refused.
            assert_eq!(upgrade_status(&h.ws_url, &tok).await, 401);
            assert!(h.auth.refresh(&refresh).await.is_err());

            if case == "deleted_user" {
                // Restore active user before the second socket (`is_ack = false`) runs.
                common::undelete_user(
                    &pool,
                    target_user,
                    "restored_user",
                    "restored_user@example.com",
                    "test hash",
                )
                .await
                .unwrap();
            }
        }
    }

    h.shutdown().await;
}

struct CountingSyncer {
    service: SyncService<PgUnitOfWork, PgSyncRepository>,
    pages: AtomicUsize,
}

impl EventSyncer for CountingSyncer {
    async fn page(
        &self,
        user: UserId,
        after: EventSeq,
        limit: usize,
    ) -> Result<EventPage, SyncError> {
        self.pages.fetch_add(1, Ordering::SeqCst);
        self.service.page(user, after, limit).await
    }
}

struct ObservedWakeBus(watch::Sender<Option<EventSeq>>);

impl ObservedWakeBus {
    async fn unsubscribed(&self) {
        tokio::time::timeout(Duration::from_secs(20), self.0.closed())
            .await
            .expect("reset must end the wake subscription");
    }
}

impl WakeBus for ObservedWakeBus {
    async fn publish(&self, _: UserId, head: EventSeq) -> Result<(), OutboxError> {
        self.0.send_modify(|last| *last = (*last).max(Some(head)));
        Ok(())
    }

    async fn subscribe(&self, _: UserId) -> Result<watch::Receiver<Option<EventSeq>>, OutboxError> {
        Ok(self.0.subscribe())
    }
}

async fn append_conv_event(pool: &PgPool, user: UserId, conv: ConversationId) -> u64 {
    let uow = PgUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.unwrap();
    let seq = SyncService::new(uow.clone(), PgSyncRepository)
        .append(
            &mut tx,
            user,
            NewUserEvent {
                event_type: EventType::ConversationCreated,
                conversation_id: Some(conv),
                message_id: None,
                sequence_number: None,
                actor_id: None,
            },
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
    seq.0
}

/// Test 6: Both reset causes on `sync.ack` (> 1,000 behind; below pruned floor): exact `head`,
/// no event before a new hello, none missing after it.
/// Catches: `stop_stream()` skipped on ack `ResetRequired`, or wrong reset `head`.
/// Positive control: after a new `sync.hello { cursor: head }`, the missed event streams immediately.
#[tokio::test]
async fn ack_reset_for_lag_and_pruned_floor_stops_stream_until_next_hello() {
    let (_container, pool) = setup_db().await;
    let alice = insert_user(&pool, "t6_alice").await;
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("t6".into(), vec![("t6".into(), pair.secret)]).unwrap();
    let (tok, _, _, _) = issue_token(&pool, &keys, alice).await;

    let registry = ConnectionRegistry::default();
    let auth = Arc::new(AuthService::new(
        PgAuthPorts::new(
            pool.clone(),
            UnusedEmail,
            RegistryKicker::new(registry.clone()),
        ),
        PasswordHasherPool::new(2),
        keys,
        "http://127.0.0.1".into(),
    ));
    let uow = PgUnitOfWork::new(pool.clone());
    let conversations = Arc::new(ConversationHttpService::new(
        ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow.clone(), PgSyncRepository),
        PgOutboxWriter,
        PgMessageRepository,
    ));
    let sync = Arc::new(CountingSyncer {
        service: SyncService::new(uow, PgSyncRepository),
        pages: AtomicUsize::new(0),
    });
    let receipts = Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone())));
    let wake_bus = Arc::new(ObservedWakeBus(watch::Sender::new(None)));
    let cancel = CancellationToken::new();
    let ws_state = WsState::new(
        Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone()))),
        Arc::clone(&sync),
        receipts,
        Arc::clone(&wake_bus),
        registry,
        cancel.clone(),
    );
    let router = http::router_with_chat(AppState::new(auth), conversations, ws_state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws_url = format!("ws://{}/v1/ws", listener.local_addr().unwrap());
    let server = tokio::spawn(http::serve(listener, router, cancel.clone()));

    let mut ws = connect_ws(&ws_url, &tok).await;
    let conv = ConversationId(Uuid::now_v7());

    // 1. More than RESET_THRESHOLD (1,000) behind: head = 1005, ack(1) -> ResetRequired(1005).
    hello_and_drain(&mut ws, 0).await;
    let target_head = RESET_THRESHOLD + 5;
    let uow = PgUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.unwrap();
    let sync_service = SyncService::new(uow.clone(), PgSyncRepository);
    for _ in 0..target_head {
        sync_service
            .append(
                &mut tx,
                alice,
                NewUserEvent {
                    event_type: EventType::ConversationCreated,
                    conversation_id: Some(conv),
                    message_id: None,
                    sequence_number: None,
                    actor_id: None,
                },
            )
            .await
            .unwrap();
    }
    uow.commit(tx).await.unwrap();
    let req_lag = send_ack(&mut ws, 1).await;
    let reset = recv_json(&mut ws).await;
    assert_eq!(reset["type"], "sync.reset_required");
    assert_eq!(reset["request_id"], req_lag.to_string());
    assert_eq!(reset["payload"]["head"], target_head);
    wake_bus.unsubscribed().await;

    // A new event + wake produces no page read and no pushed event before the next hello.
    let pages_before = sync.pages.load(Ordering::SeqCst);
    let next_seq = append_conv_event(&pool, alice, conv).await;
    assert_eq!(next_seq, target_head + 1);
    wake_bus.publish(alice, EventSeq(next_seq)).await.unwrap();
    let err_marker = send_read(&mut ws, ConversationId(Uuid::now_v7()), 1).await;
    let err_frame = recv_json(&mut ws).await;
    assert_eq!(err_frame["type"], "error");
    assert_eq!(err_frame["request_id"], err_marker.to_string());
    assert_eq!(sync.pages.load(Ordering::SeqCst), pages_before);

    // Positive control: hello from `target_head` catches up `next_seq` without missing anything.
    let req_hello = Uuid::now_v7();
    send_frame(
        &mut ws,
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req_hello,
            "payload": { "cursor": target_head }
        }),
    )
    .await;
    let ev = recv_json(&mut ws).await;
    assert_eq!(ev["type"], "event");
    assert_eq!(ev["payload"]["event_seq"], next_seq);
    let caught = recv_json(&mut ws).await;
    assert_eq!(caught["type"], "sync.caught_up");
    assert_eq!(caught["request_id"], req_hello.to_string());
    assert_eq!(caught["payload"]["head"], next_seq);

    // 2. Below pruned floor: pruned_before_seq = next_seq + 1, head = next_seq + 2, ack(next_seq).
    let pruned_floor = next_seq + 1;
    let head2 = append_conv_event(&pool, alice, conv).await;
    let head3 = append_conv_event(&pool, alice, conv).await;
    assert_eq!(head2, pruned_floor);
    sqlx::query("UPDATE user_event_counters SET pruned_before_seq = $2 WHERE user_id = $1")
        .bind(alice.0)
        .bind(i64::try_from(pruned_floor).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let req_pruned = send_ack(&mut ws, next_seq).await;
    let reset2 = recv_json(&mut ws).await;
    assert_eq!(reset2["type"], "sync.reset_required");
    assert_eq!(reset2["request_id"], req_pruned.to_string());
    assert_eq!(reset2["payload"]["head"], head3);
    wake_bus.unsubscribed().await;

    let pages_before2 = sync.pages.load(Ordering::SeqCst);
    let after_pruned = append_conv_event(&pool, alice, conv).await;
    wake_bus
        .publish(alice, EventSeq(after_pruned))
        .await
        .unwrap();
    let err_marker2 = send_read(&mut ws, ConversationId(Uuid::now_v7()), 1).await;
    let err_frame2 = recv_json(&mut ws).await;
    assert_eq!(err_frame2["type"], "error");
    assert_eq!(err_frame2["request_id"], err_marker2.to_string());
    assert_eq!(sync.pages.load(Ordering::SeqCst), pages_before2);

    let req_hello2 = Uuid::now_v7();
    send_frame(
        &mut ws,
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": req_hello2,
            "payload": { "cursor": head3 }
        }),
    )
    .await;
    let ev2 = recv_json(&mut ws).await;
    assert_eq!(ev2["type"], "event");
    assert_eq!(ev2["payload"]["event_seq"], after_pruned);
    let caught2 = recv_json(&mut ws).await;
    assert_eq!(caught2["type"], "sync.caught_up");
    assert_eq!(caught2["request_id"], req_hello2.to_string());
    assert_eq!(caught2["payload"]["head"], after_pruned);

    ws.close(None).await.unwrap();
    cancel.cancel();
    ws_state.shutdown().await;
    server.await.unwrap().unwrap();
    pool.close().await;
}

#[derive(Clone, Default)]
struct LogBuf(Arc<Mutex<Vec<u8>>>);
impl<'a> MakeWriter<'a> for LogBuf {
    type Writer = LogBufWriter;
    fn make_writer(&'a self) -> Self::Writer {
        LogBufWriter(self.0.clone())
    }
}
struct LogBufWriter(Arc<Mutex<Vec<u8>>>);
impl std::io::Write for LogBufWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Test 7: Known rollback via trigger failing `outbox_events` insert: socket receives `internal`,
/// state is completely unchanged, redacted logs omit forbidden values, and repeat succeeds once.
/// Catches: partial commits on outbox failure, closing on storage errors, or PII in logs.
/// Positive control: dropping the trigger and repeating the exact frames commits once and logs error
/// lines on the failed attempt.
#[tokio::test]
async fn outbox_failure_rolls_back_logs_safely_and_repeat_succeeds_once() {
    let (_container, pool) = setup_db().await;
    let h = ServerHarness::start(pool.clone(), true).await;
    let alice = insert_user(&pool, "t7_alice").await;
    let bob = insert_user(&pool, "t7_bob").await;
    let (alice_tok, _, _, _) = issue_token(&pool, &h.keys, alice).await;
    let (bob_tok, bob_dev, _, _) = issue_token(&pool, &h.keys, bob).await;

    let (conv, _) = h
        .conversations
        .open_direct_by_handle(alice, Handle::parse("t7_bob").unwrap())
        .await
        .unwrap();

    let mut alice_ws = connect_ws(&h.ws_url, &alice_tok).await;
    let mut bob_ws = connect_ws(&h.ws_url, &bob_tok).await;
    hello_and_drain(&mut alice_ws, 0).await;
    hello_and_drain(&mut bob_ws, 0).await;
    send_message_next(&mut alice_ws, conv.id, "before-trigger").await;
    let alice_ev = recv_json(&mut alice_ws).await;
    assert_eq!(alice_ev["type"], "event");
    assert_eq!(alice_ev["payload"]["event_type"], "message.new");
    let bob_ev = recv_json(&mut bob_ws).await;
    assert_eq!(bob_ev["type"], "event");
    assert_eq!(bob_ev["payload"]["event_type"], "message.new");

    // Trigger fails every outbox_events insert.
    sqlx::raw_sql(
        "CREATE FUNCTION fail_outbox_insert() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            RAISE EXCEPTION 'injected outbox failure';
        END $$;
        CREATE TRIGGER fail_outbox_insert BEFORE INSERT ON outbox_events
        FOR EACH ROW EXECUTE FUNCTION fail_outbox_insert();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let log_buf = LogBuf::default();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_writer(RedactingMakeWriter::new(log_buf.clone()))
        .finish();
    let _log_guard = tracing::dispatcher::set_default(&tracing::Dispatch::new(subscriber));

    let req_ack = send_ack(&mut bob_ws, 2).await;
    let err_ack = recv_json(&mut bob_ws).await;
    assert_eq!(err_ack["type"], "error");
    assert_eq!(err_ack["request_id"], req_ack.to_string());
    assert_eq!(err_ack["payload"]["code"], "internal");
    assert_eq!(err_ack["payload"]["retryable"], true);

    let req_read = send_read(&mut bob_ws, conv.id, 1).await;
    let err_read = recv_json(&mut bob_ws).await;
    assert_eq!(err_read["type"], "error");
    assert_eq!(err_read["request_id"], req_read.to_string());
    assert_eq!(err_read["payload"]["code"], "internal");
    assert_eq!(err_read["payload"]["retryable"], true);

    drop(_log_guard);
    let logs = String::from_utf8(log_buf.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("receipt storage failed"), "{logs}");
    assert!(logs.contains(&bob_dev.0.to_string()), "{logs}");
    assert!(logs.contains(&req_ack.to_string()), "{logs}");
    assert!(logs.contains(&req_read.to_string()), "{logs}");
    assert!(!logs.contains(&bob.0.to_string()), "user_id leaked: {logs}");
    assert!(
        !logs.contains(&conv.id.0.to_string()),
        "conversation_id leaked: {logs}"
    );

    // Rolled back completely.
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT acked_event_seq FROM devices WHERE id = $1")
            .bind(bob_dev.0)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    assert_eq!(delivered_cursor(&pool, conv.id, bob).await, 0);
    assert_eq!(read_cursor(&pool, conv.id, bob).await, 0);
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.delivered").await,
        0
    );
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.read").await,
        0
    );

    // Positive control: drop trigger and repeat on the same open socket -> succeeds once.
    sqlx::raw_sql(
        "DROP TRIGGER fail_outbox_insert ON outbox_events;
         DROP FUNCTION fail_outbox_insert();",
    )
    .execute(&pool)
    .await
    .unwrap();

    send_ack(&mut bob_ws, 2).await;
    send_read(&mut bob_ws, conv.id, 1).await;
    wait_for_device_acked(&pool, bob_dev, 2).await;
    wait_for_read_cursor(&pool, conv.id, bob, 1).await;
    wait_for_outbox_published(&pool).await;

    let alice_deliv = recv_json(&mut alice_ws).await;
    assert_eq!(alice_deliv["type"], "event");
    assert_eq!(alice_deliv["payload"]["event_type"], "message.delivered");
    let alice_read = recv_json(&mut alice_ws).await;
    assert_eq!(alice_read["type"], "event");
    assert_eq!(alice_read["payload"]["event_type"], "message.read");
    let bob_read = recv_json(&mut bob_ws).await;
    assert_eq!(bob_read["type"], "event");
    assert_eq!(bob_read["payload"]["event_type"], "message.read");
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.delivered").await,
        1
    );
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.read").await,
        1
    );

    alice_ws.close(None).await.unwrap();
    bob_ws.close(None).await.unwrap();
    h.shutdown().await;
}

/// Test 8: Unknown commit outcome: decorator commits through the real service, then returns
/// `Storage` once; repeating the ack/read creates nothing new.
/// Catches: assuming a `Storage` error means rollback or duplicating receipts on retry.
/// Positive control: verifies the first call actually committed in DB before the repeat ran.
#[tokio::test]
async fn unknown_commit_outcome_allows_safe_idempotent_retry() {
    struct FailOnceAfterCommit<R> {
        inner: R,
        fail_next_ack: AtomicBool,
        fail_next_read: AtomicBool,
    }

    impl<R: ReceiptWriter> ReceiptWriter for FailOnceAfterCommit<R> {
        async fn ack_cursor(
            &self,
            caller: UserId,
            caller_device: DeviceId,
            cursor: EventSeq,
        ) -> Result<AckOutcome, ReceiptsError> {
            let outcome = self.inner.ack_cursor(caller, caller_device, cursor).await?;
            if self.fail_next_ack.swap(false, Ordering::SeqCst) {
                return Err(ReceiptsError::Storage(StorageError));
            }
            Ok(outcome)
        }

        async fn mark_read(
            &self,
            caller: UserId,
            caller_device: DeviceId,
            conversation_id: ConversationId,
            requested: SequenceNumber,
        ) -> Result<ReadOutcome, ReceiptsError> {
            let outcome = self
                .inner
                .mark_read(caller, caller_device, conversation_id, requested)
                .await?;
            if self.fail_next_read.swap(false, Ordering::SeqCst) {
                return Err(ReceiptsError::Storage(StorageError));
            }
            Ok(outcome)
        }
    }

    // Test 7 expects the "receipt storage failed" line that this test logs too. `tracing` caches
    // per process whether a callsite is of interest, so without a subscriber here this thread could
    // get it cached as "never" while test 7 captures.
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_writer(RedactingMakeWriter::new(LogBuf::default()))
        .finish();
    let _log_guard = tracing::dispatcher::set_default(&tracing::Dispatch::new(subscriber));

    let (_container, pool) = setup_db().await;
    let decorator = Arc::new(FailOnceAfterCommit {
        inner: ReceiptsService::new(PgReceiptsPorts::new(pool.clone())),
        fail_next_ack: AtomicBool::new(true),
        fail_next_read: AtomicBool::new(true),
    });
    let h = ServerHarness::start_with_receipts(pool.clone(), decorator, true).await;

    let alice = insert_user(&pool, "t8_alice").await;
    let bob = insert_user(&pool, "t8_bob").await;
    let (alice_tok, _, _, _) = issue_token(&pool, &h.keys, alice).await;
    let (bob_tok, bob_dev, _, _) = issue_token(&pool, &h.keys, bob).await;
    let (conv, _) = h
        .conversations
        .open_direct_by_handle(alice, Handle::parse("t8_bob").unwrap())
        .await
        .unwrap();

    let mut alice_ws = connect_ws(&h.ws_url, &alice_tok).await;
    let mut bob_ws = connect_ws(&h.ws_url, &bob_tok).await;
    hello_and_drain(&mut alice_ws, 0).await;
    hello_and_drain(&mut bob_ws, 0).await;
    send_message_next(&mut alice_ws, conv.id, "msg").await;
    let alice_msg_ev = recv_json(&mut alice_ws).await;
    assert_eq!(alice_msg_ev["type"], "event");
    assert_eq!(alice_msg_ev["payload"]["event_type"], "message.new");
    let bob_msg_ev = recv_json(&mut bob_ws).await;
    assert_eq!(bob_msg_ev["type"], "event");
    assert_eq!(bob_msg_ev["payload"]["event_type"], "message.new");

    // First ack & read commit inside DB, then decorator returns `Storage` -> `internal`.
    let req_ack = send_ack(&mut bob_ws, 2).await;
    let err_ack = recv_json(&mut bob_ws).await;
    assert_eq!(err_ack["type"], "error");
    assert_eq!(err_ack["request_id"], req_ack.to_string());
    assert_eq!(err_ack["payload"]["code"], "internal");

    let req_read = send_read(&mut bob_ws, conv.id, 1).await;
    let err_read = recv_json(&mut bob_ws).await;
    assert_eq!(err_read["type"], "error");
    assert_eq!(err_read["request_id"], req_read.to_string());
    assert_eq!(err_read["payload"]["code"], "internal");

    // Positive control: the commit DID happen despite the `internal` frames.
    wait_for_device_acked(&pool, bob_dev, 2).await;
    wait_for_read_cursor(&pool, conv.id, bob, 1).await;
    wait_for_outbox_published(&pool).await;
    let bob_first_read = recv_json(&mut bob_ws).await;
    assert_eq!(bob_first_read["type"], "event");
    assert_eq!(bob_first_read["payload"]["event_type"], "message.read");
    let outbox_after_first = outbox_count(&pool).await;
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.delivered").await,
        1
    );
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.read").await,
        1
    );

    // Repeat ack and read -> succeed idempotently with zero new events or outbox rows.
    send_ack(&mut bob_ws, 2).await;
    send_read(&mut bob_ws, conv.id, 1).await;
    let marker = send_message_next(&mut bob_ws, conv.id, "after-retry").await;
    assert_eq!(marker["payload"]["sequence_number"], 2);
    let bob_after_retry = recv_json(&mut bob_ws).await;
    assert_eq!(bob_after_retry["type"], "event");
    assert_eq!(bob_after_retry["payload"]["event_type"], "message.new");
    // `MessagingService::send` inserts 3 outbox rows: Wake for Bob, Wake for Alice, Push for Alice.
    assert_eq!(outbox_count(&pool).await, outbox_after_first + 3);
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.delivered").await,
        1
    );
    assert_eq!(
        count_user_events_of_type(&pool, alice, "message.read").await,
        1
    );

    alice_ws.close(None).await.unwrap();
    bob_ws.close(None).await.unwrap();
    h.shutdown().await;
}

/// Test 9: Pause a read and, separately, an ack before COMMIT with an advisory lock; trigger peer
/// close, server drain, and (for read only) logout. Close finishes WHILE the lock is held; after
/// releasing, nothing was written.
/// Catches: detached transactions or socket close/drain waiting for PostgreSQL.
/// Positive control: releasing the same paused read/ack without closing commits the write.
#[tokio::test]
async fn close_drain_and_logout_abort_in_flight_receipt_while_postgres_blocks() {
    #[derive(Clone, Copy)]
    enum Trigger {
        PeerClose,
        ServerDrain,
        Logout,
    }

    async fn run_case(is_ack: bool, trigger: Option<Trigger>) {
        let (_container, pool) = setup_db().await;
        let h = ServerHarness::start(pool.clone(), false).await;
        let alice = insert_user(&pool, "t9_alice").await;
        let bob = insert_user(&pool, "t9_bob").await;
        let (conv, _) = h
            .conversations
            .open_direct_by_handle(alice, Handle::parse("t9_bob").unwrap())
            .await
            .unwrap();
        let (_, alice_dev, _, _) = issue_token(&pool, &h.keys, alice).await;
        let (bob_tok, bob_dev, bob_session, _) = issue_token(&pool, &h.keys, bob).await;

        let msg_svc = MessagingService::new(PgMessagingPorts::new(pool.clone()));
        msg_svc
            .send(
                alice,
                alice_dev,
                relay_server::modules::messaging::SendCommand {
                    conversation_id: conv.id,
                    client_message_id: relay_domain::ClientMessageId(Uuid::now_v7()),
                    content_type: relay_server::modules::messaging::ContentType::TextPlain,
                    body: relay_server::modules::messaging::MessageBody::new("hi".into()).unwrap(),
                },
            )
            .await
            .unwrap();

        if is_ack {
            sqlx::raw_sql(
                "CREATE FUNCTION pause_ack_before_commit() RETURNS trigger LANGUAGE plpgsql AS $$
                BEGIN
                    IF NEW.acked_event_seq = 2 THEN
                        PERFORM pg_advisory_xact_lock(902);
                    END IF;
                    RETURN NEW;
                END $$;
                CREATE TRIGGER pause_ack_before_commit AFTER UPDATE OF acked_event_seq ON devices
                FOR EACH ROW EXECUTE FUNCTION pause_ack_before_commit();",
            )
            .execute(&pool)
            .await
            .unwrap();
        } else {
            sqlx::raw_sql(
                "CREATE FUNCTION pause_read_before_commit() RETURNS trigger LANGUAGE plpgsql AS $$
                BEGIN
                    IF NEW.last_read_sequence = 1 THEN
                        PERFORM pg_advisory_xact_lock(901);
                    END IF;
                    RETURN NEW;
                END $$;
                CREATE TRIGGER pause_read_before_commit AFTER UPDATE OF last_read_sequence ON conversation_members
                FOR EACH ROW EXECUTE FUNCTION pause_read_before_commit();",
            )
            .execute(&pool)
            .await
            .unwrap();
        }

        let lock_id: i64 = if is_ack { 902 } else { 901 };
        let mut blocker = pool.begin().await.unwrap();
        let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await
            .unwrap();
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(lock_id)
            .execute(&mut *blocker)
            .await
            .unwrap();

        let mut bob_ws = connect_ws(&h.ws_url, &bob_tok).await;
        if is_ack {
            send_ack(&mut bob_ws, 2).await;
        } else {
            send_read(&mut bob_ws, conv.id, 1).await;
        }
        let (receipt_pid, receipt_xact_start) =
            wait_for_blocked_receipt_tx(&pool, blocker_pid).await;

        match trigger {
            Some(Trigger::PeerClose) => {
                tokio::time::timeout(Duration::from_secs(5), async {
                    bob_ws.close(None).await.unwrap();
                    let _ = recv_close(&mut bob_ws).await;
                })
                .await
                .expect("peer close must finish while advisory lock is held");
            }
            Some(Trigger::ServerDrain) => {
                tokio::time::timeout(Duration::from_secs(5), async {
                    h.cancel.cancel();
                    h.ws_state.shutdown().await;
                    let close = recv_close(&mut bob_ws).await;
                    assert_eq!(close, Some(4010));
                })
                .await
                .expect("server drain must finish while advisory lock is held");
            }
            Some(Trigger::Logout) => {
                assert!(!is_ack, "logout case applies to read only");
                tokio::time::timeout(Duration::from_secs(5), async {
                    h.auth
                        .logout(AuthenticatedCaller {
                            user_id: bob,
                            device_id: bob_dev,
                            session_id: bob_session,
                        })
                        .await
                        .unwrap();
                    let close = recv_close(&mut bob_ws).await;
                    assert_eq!(close, Some(4002));
                })
                .await
                .expect("logout close must finish while advisory lock is held");
            }
            None => {
                // Positive control: release lock without closing -> transaction commits.
                blocker.rollback().await.unwrap();
                if is_ack {
                    wait_for_device_acked(&pool, bob_dev, 2).await;
                    assert_eq!(delivered_cursor(&pool, conv.id, bob).await, 1);
                } else {
                    wait_for_read_cursor(&pool, conv.id, bob, 1).await;
                    assert_eq!(read_cursor(&pool, conv.id, bob).await, 1);
                }
                bob_ws.close(None).await.unwrap();
                h.shutdown().await;
                return;
            }
        }

        // Release advisory lock after close/drain completed, and wait until this exact receipt
        // backend's transaction has ended before reading durable state.
        blocker.rollback().await.unwrap();
        wait_for_tx_ended(&pool, receipt_pid, receipt_xact_start).await;

        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT acked_event_seq FROM devices WHERE id = $1")
                .bind(bob_dev.0)
                .fetch_one(&pool)
                .await
                .unwrap(),
            0
        );
        assert_eq!(delivered_cursor(&pool, conv.id, bob).await, 0);
        assert_eq!(read_cursor(&pool, conv.id, bob).await, 0);
        assert_eq!(
            count_user_events_of_type(&pool, alice, "message.delivered").await,
            0
        );
        assert_eq!(
            count_user_events_of_type(&pool, alice, "message.read").await,
            0
        );

        h.shutdown().await;
    }

    // Positive controls: paused transactions commit when not closed.
    run_case(false, None).await;
    run_case(true, None).await;

    // Aborted before COMMIT:
    run_case(false, Some(Trigger::PeerClose)).await;
    run_case(false, Some(Trigger::ServerDrain)).await;
    run_case(false, Some(Trigger::Logout)).await;
    run_case(true, Some(Trigger::PeerClose)).await;
    run_case(true, Some(Trigger::ServerDrain)).await;
}

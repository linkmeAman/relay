#![allow(clippy::unwrap_used, clippy::expect_used)]
//! REL-016 server integration test: two authenticated clients use a Bearer-header
//! upgrade, live/backlog message exchange, and logout `4002` revocation on real
//! PostgreSQL via testcontainers (TST-009). In-band `auth.refresh` is covered in
//! `session_revocation_control_pg.rs` and `ws/upgrade/tests/refresh_tests.rs`.
//! The server has no Redis code yet to cover.

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use futures_util::{FutureExt, SinkExt, StreamExt};
use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{ConversationId, DeviceId, EventSeq, SessionId, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::{
        outbox::{
            InProcessWakeBus, OutboxError, WakeBus,
            publisher::{AtomicOutboxMetrics, NoopPushPublisher, OutboxPublisher},
        },
        postgres::{
            self, PgUnitOfWork,
            conversations::PgConversationRepository,
            messaging::PgMessageRepository,
            outbox::PgOutboxStore,
            outbox::PgOutboxWriter,
            ports::{PgAuthPorts, PgMessagingPorts, PgReceiptsPorts},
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
        conversations::{
            ContactStopReason, ContactStopsService, ConversationApi, ConversationHttpService,
            ConversationsService,
        },
        messaging::MessagingService,
        receipts::ReceiptsService,
        sync::{EventPage, EventType, NewUserEvent, SyncError, SyncService},
        uow::UnitOfWork,
        users::{Handle, UserService},
    },
    transport::{
        http::{self, state::AppState},
        ws::{
            ConnectionRegistry, EventSyncer, SafetyPollMetrics, SafetyPollOutcome, WsState,
            kicker::RegistryKicker,
        },
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use time::OffsetDateTime;
use tokio::sync::{Semaphore, mpsc, watch};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Error as WsError, Message, client::IntoClientRequest, http::HeaderValue},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

struct UnusedEmail;
impl EmailSender for UnusedEmail {
    async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
        Err(EmailError::Delivery)
    }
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
) -> (String, DeviceId, SessionId) {
    // Give each device a 14-second first poll phase.
    let device = common::late_poll_device_id();
    let session = SessionId(Uuid::now_v7());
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
    .bind(hash_token(&session.to_string()).as_slice())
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
    (access, device, session)
}

async fn connect_ws(
    url: &str,
    bearer: Option<&str>,
) -> WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>> {
    let mut req = url.into_client_request().unwrap();
    if let Some(token) = bearer {
        req.headers_mut().insert(
            "Authorization",
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );
    }
    let (stream, _) = connect_async(req).await.unwrap();
    stream
}

async fn send_frame(ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>, frame: Value) {
    ws.send(Message::Text(frame.to_string().into()))
        .await
        .unwrap();
}

async fn recv_json(ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>) -> Value {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let msg = ws.next().await.unwrap().unwrap();
            match msg {
                Message::Text(text) => return serde_json::from_str(&text).unwrap(),
                Message::Ping(_) | Message::Pong(_) => continue,
                other => {
                    assert_eq!(other, Message::Text(Default::default()));
                }
            }
        }
    })
    .await
    .unwrap()
}

async fn recv_of_type(
    ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
    frame_type: &str,
) -> Value {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let frame = recv_json(ws).await;
            if frame["type"] == frame_type {
                return frame;
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn server_integration_ws_chat_end_to_end_live_wake_reconnect_backlog_and_auth() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let db_url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.unwrap(),
        container.get_host_port_ipv4(5432).await.unwrap()
    );
    let db_config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();

    let alice = insert_user(&pool, "ws_alice").await;
    let bob = insert_user(&pool, "ws_bob").await;

    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("ws-test".into(), vec![("ws-test".into(), pair.secret)]).unwrap();
    let (alice_token, alice_device, alice_session) = issue_token(&pool, &keys, alice).await;
    let (bob_token, _, _) = issue_token(&pool, &keys, bob).await;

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
    let (conv, created) = conversations
        .open_direct_by_handle(alice, Handle::parse("ws_bob").unwrap())
        .await
        .unwrap();
    assert!(created);

    let messaging = Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone())));
    let sync = Arc::new(SyncService::new(uow, PgSyncRepository));
    let receipts = Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone())));
    let wake_bus = Arc::new(InProcessWakeBus::default());
    let cancel = CancellationToken::new();

    let publisher = OutboxPublisher::new(
        PgOutboxStore::new(pool.clone()),
        Arc::clone(&wake_bus),
        NoopPushPublisher,
        Arc::new(AtomicOutboxMetrics::default()),
    );
    let publisher_task = tokio::spawn(publisher.run(cancel.clone()));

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
        conversations,
        ws_state.clone(),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(http::serve(listener, router, cancel.clone()));
    let ws_url = format!("ws://{addr}/v1/ws");

    // 1. Bad/missing bearer and query-string tokens -> HTTP 401.
    for (url, hdr) in [
        (ws_url.as_str(), None),
        (&format!("{ws_url}?token={alice_token}"), None),
        (ws_url.as_str(), Some("invalid-token")),
    ] {
        let mut req = url.into_client_request().unwrap();
        if let Some(tok) = hdr {
            req.headers_mut().insert(
                "Authorization",
                HeaderValue::from_str(&format!("Bearer {tok}")).unwrap(),
            );
        }
        let err = connect_async(req).await.unwrap_err();
        assert!(
            matches!(err, WsError::Http(_)),
            "expected HTTP 401 rejection, got {err:?}"
        );
        if let WsError::Http(resp) = err {
            assert_eq!(resp.status().as_u16(), 401);
        }
    }

    // 2. Bob connects and syncs initial conversation.created event.
    let mut bob_ws = connect_ws(&ws_url, Some(&bob_token)).await;
    let bob_hello_req = Uuid::now_v7();
    send_frame(
        &mut bob_ws,
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": bob_hello_req,
            "payload": { "cursor": 0 }
        }),
    )
    .await;
    let bob_ev1 = recv_json(&mut bob_ws).await;
    assert_eq!(bob_ev1["type"], "event");
    assert!(bob_ev1.get("request_id").is_none());
    assert_eq!(bob_ev1["payload"]["event_seq"], 1);
    assert_eq!(bob_ev1["payload"]["event_type"], "conversation.created");
    let bob_caught = recv_json(&mut bob_ws).await;
    assert_eq!(bob_caught["type"], "sync.caught_up");
    assert_eq!(bob_caught["request_id"], bob_hello_req.to_string());
    assert_eq!(bob_caught["payload"]["head"], 1);

    // 3. Alice connects, syncs, and sends a message -> receives message.accepted (and duplicate retry).
    let mut alice_ws = connect_ws(&ws_url, Some(&alice_token)).await;
    send_frame(
        &mut alice_ws,
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": Uuid::now_v7(),
            "payload": { "cursor": 0 }
        }),
    )
    .await;
    assert_eq!(recv_json(&mut alice_ws).await["payload"]["event_seq"], 1);
    assert_eq!(recv_json(&mut alice_ws).await["type"], "sync.caught_up");

    let send_req = Uuid::now_v7();
    let client_msg_1 = Uuid::now_v7();
    send_frame(
        &mut alice_ws,
        json!({
            "version": 1,
            "type": "message.send",
            "request_id": send_req,
            "payload": {
                "client_message_id": client_msg_1,
                "conversation_id": conv.id,
                "content_type": "text/plain",
                "body": "hello bob"
            }
        }),
    )
    .await;
    let accepted = recv_of_type(&mut alice_ws, "message.accepted").await;
    assert_eq!(accepted["request_id"], send_req.to_string());
    assert_eq!(
        accepted["payload"]["conversation_id"],
        conv.id.0.to_string()
    );
    assert_eq!(accepted["payload"]["sequence_number"], 1);

    let retry_req = Uuid::now_v7();
    send_frame(
        &mut alice_ws,
        json!({
            "version": 1,
            "type": "message.send",
            "request_id": retry_req,
            "payload": {
                "client_message_id": client_msg_1,
                "conversation_id": conv.id,
                "content_type": "text/plain",
                "body": "hello bob"
            }
        }),
    )
    .await;
    let retry_accepted = recv_of_type(&mut alice_ws, "message.accepted").await;
    assert_eq!(retry_accepted["request_id"], retry_req.to_string());
    assert_eq!(
        retry_accepted["payload"]["message_id"],
        accepted["payload"]["message_id"]
    );

    // 4. Bob receives live message.new event via WakeBus push, then sends sync.ack.
    let bob_live = recv_json(&mut bob_ws).await;
    assert_eq!(bob_live["type"], "event");
    assert!(bob_live.get("request_id").is_none());
    assert_eq!(bob_live["payload"]["event_seq"], 2);
    assert_eq!(bob_live["payload"]["event_type"], "message.new");
    assert_eq!(
        bob_live["payload"]["message_id"],
        accepted["payload"]["message_id"]
    );
    assert_eq!(bob_live["payload"]["sequence_number"], 1);

    send_frame(
        &mut bob_ws,
        json!({
            "version": 1,
            "type": "sync.ack",
            "request_id": Uuid::now_v7(),
            "payload": { "cursor": 2 }
        }),
    )
    .await;

    // 5. Bob disconnects; Alice sends 2 more messages; Bob reconnects with old cursor=1 -> backlog + caught_up.
    bob_ws.close(None).await.unwrap();
    drop(bob_ws);

    for (expected_seq, body) in [(2, "second"), (3, "third")] {
        let req_id = Uuid::now_v7();
        send_frame(
            &mut alice_ws,
            json!({
                "version": 1,
                "type": "message.send",
                "request_id": req_id,
                "payload": {
                    "client_message_id": Uuid::now_v7(),
                    "conversation_id": conv.id,
                    "content_type": "text/plain",
                    "body": body
                }
            }),
        )
        .await;
        loop {
            let frame = recv_json(&mut alice_ws).await;
            if frame["type"] == "message.accepted" {
                assert_eq!(frame["request_id"], req_id.to_string());
                assert_eq!(frame["payload"]["sequence_number"], expected_seq);
                break;
            }
        }
    }

    let mut bob_ws_2 = connect_ws(&ws_url, Some(&bob_token)).await;
    let bob_reconnect_req = Uuid::now_v7();
    send_frame(
        &mut bob_ws_2,
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": bob_reconnect_req,
            "payload": { "cursor": 1 }
        }),
    )
    .await;
    for (expected_event_seq, expected_msg_seq) in [(2, 1), (3, 2), (4, 3)] {
        let ev = recv_json(&mut bob_ws_2).await;
        assert_eq!(ev["type"], "event");
        assert_eq!(ev["payload"]["event_seq"], expected_event_seq);
        assert_eq!(ev["payload"]["event_type"], "message.new");
        assert_eq!(ev["payload"]["sequence_number"], expected_msg_seq);
    }
    let caught_2 = recv_json(&mut bob_ws_2).await;
    assert_eq!(caught_2["type"], "sync.caught_up");
    assert_eq!(caught_2["request_id"], bob_reconnect_req.to_string());
    assert_eq!(caught_2["payload"]["head"], 4);

    // 6. Logout kicks live WS connection with close code 4002.
    auth.logout(AuthenticatedCaller {
        user_id: alice,
        device_id: alice_device,
        session_id: alice_session,
    })
    .await
    .unwrap();
    let close_code = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match alice_ws.next().await {
                Some(Ok(Message::Close(Some(frame)))) => break Some(u16::from(frame.code)),
                Some(Ok(_)) => continue,
                _ => break None,
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(close_code, Some(4002));

    bob_ws_2.close(None).await.unwrap();
    cancel.cancel();
    ws_state.shutdown().await;
    publisher_task.await.unwrap();
    server.await.unwrap().unwrap();
    pool.close().await;
}

/// The real sync service, counting its page reads.
struct CountingSyncer {
    service: SyncService<PgUnitOfWork, PgSyncRepository>,
    pages: AtomicUsize,
}

/// One connection's real sync service, with observable and gated reads.
struct SafetyPollPgSync {
    service: SyncService<PgUnitOfWork, PgSyncRepository>,
    gate_enabled: AtomicBool,
    gate: Semaphore,
    started: mpsc::Sender<EventSeq>,
    finished: mpsc::Sender<EventSeq>,
}

impl EventSyncer for SafetyPollPgSync {
    async fn page(
        &self,
        user: UserId,
        after: EventSeq,
        limit: usize,
    ) -> Result<EventPage, SyncError> {
        if self.gate_enabled.load(Ordering::SeqCst) {
            self.started.send(after).await.unwrap();
            self.gate.acquire().await.unwrap().forget();
        }
        let result = self.service.page(user, after, limit).await;
        self.finished.send(after).await.unwrap();
        result
    }
}

#[derive(Default)]
struct SafetyPollPgWakeBus {
    inner: InProcessWakeBus,
    drop_hints: AtomicBool,
    dropped: AtomicUsize,
    forwarded: AtomicUsize,
}

impl WakeBus for SafetyPollPgWakeBus {
    async fn publish(&self, user: UserId, head: EventSeq) -> Result<(), OutboxError> {
        if self.drop_hints.load(Ordering::SeqCst) {
            self.dropped.fetch_add(1, Ordering::SeqCst);
            Ok(())
        } else {
            self.forwarded.fetch_add(1, Ordering::SeqCst);
            self.inner.publish(user, head).await
        }
    }

    async fn subscribe(
        &self,
        user: UserId,
    ) -> Result<watch::Receiver<Option<EventSeq>>, OutboxError> {
        self.inner.subscribe(user).await
    }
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

/// Wake bus for one user that shows whether the server still listens. `InProcessWakeBus` hides
/// that; the end-to-end test above uses it (`TST-006`).
struct ObservedWakeBus(watch::Sender<Option<EventSeq>>);

impl ObservedWakeBus {
    /// Waits until no connection can take a wake any more.
    async fn unsubscribed(&self) {
        tokio::time::timeout(Duration::from_secs(20), self.0.closed())
            .await
            .expect("a reset must end the wake subscription");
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

/// Commits a `message.new` event; without a conversation it cannot be sent.
async fn commit_event(pool: &PgPool, user: UserId, conversation_id: Option<ConversationId>) {
    let uow = PgUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.unwrap();
    SyncService::new(uow.clone(), PgSyncRepository)
        .append(
            &mut tx,
            user,
            NewUserEvent {
                event_type: EventType::MessageNew,
                conversation_id,
                message_id: None,
                sequence_number: None,
                actor_id: None,
            },
        )
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();
}

/// ADR-056 on the wire: the same reset during catch-up and live delivery, then silence until the
/// next hello.
#[tokio::test]
async fn unrepresentable_event_resets_catch_up_and_live_delivery_until_the_next_hello() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let db_url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.unwrap(),
        container.get_host_port_ipv4(5432).await.unwrap()
    );
    let db_config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let alice = insert_user(&pool, "ws_reset").await;
    let conversation = Some(ConversationId(Uuid::now_v7()));

    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("ws-test".into(), vec![("ws-test".into(), pair.secret)]).unwrap();
    let (token, _, _) = issue_token(&pool, &keys, alice).await;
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
    let wake_bus = Arc::new(ObservedWakeBus(watch::Sender::new(None)));
    let cancel = CancellationToken::new();
    let ws_state = WsState::new(
        Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone()))),
        Arc::clone(&sync),
        Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone()))),
        Arc::clone(&wake_bus),
        registry,
        cancel.clone(),
    );
    let router = http::router_with_chat(AppState::new(auth), conversations, ws_state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws_url = format!("ws://{}/v1/ws", listener.local_addr().unwrap());
    let server = tokio::spawn(http::serve(listener, router, cancel.clone()));
    let mut ws = connect_ws(&ws_url, Some(&token)).await;

    // 1. Catch-up: event 1 is good, but its page also holds event 2.
    commit_event(&pool, alice, conversation).await;
    commit_event(&pool, alice, None).await;
    let hello = |cursor: u64, request_id: Uuid| {
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": request_id,
            "payload": { "cursor": cursor }
        })
    };
    let request_id = Uuid::now_v7();
    send_frame(&mut ws, hello(0, request_id)).await;
    let reset = recv_json(&mut ws).await;
    assert_eq!(reset["type"], "sync.reset_required", "{reset}");
    assert_eq!(reset["request_id"], request_id.to_string());
    assert_eq!(reset["payload"], json!({ "head": 2 }));
    wake_bus.unsubscribed().await;

    let request_id = Uuid::now_v7();
    send_frame(&mut ws, hello(2, request_id)).await;
    let caught_up = recv_json(&mut ws).await;
    assert_eq!(caught_up["type"], "sync.caught_up", "{caught_up}");
    assert_eq!(caught_up["request_id"], request_id.to_string());
    assert_eq!(caught_up["payload"]["head"], 2);

    // 2. Live delivery: the wake for event 3 gets the same answer, without a request id.
    commit_event(&pool, alice, None).await;
    wake_bus.publish(alice, EventSeq(3)).await.unwrap();
    let reset = recv_json(&mut ws).await;
    assert_eq!(reset["type"], "sync.reset_required", "{reset}");
    assert!(reset.get("request_id").is_none());
    assert_eq!(reset["payload"], json!({ "head": 3 }));

    // 3. Nothing is read or sent for a later good event. The server took no wake for it: its
    // subscription is gone before the wake is published, and still gone afterwards.
    wake_bus.unsubscribed().await;
    let pages = sync.pages.load(Ordering::SeqCst);
    commit_event(&pool, alice, conversation).await;
    wake_bus.publish(alice, EventSeq(4)).await.unwrap();
    let request_id = Uuid::now_v7();
    send_frame(
        &mut ws,
        json!({ "version": 1, "type": "sync.ack", "request_id": request_id, "payload": {} }),
    )
    .await;
    let marker = recv_json(&mut ws).await;
    assert_eq!(marker["type"], "error", "{marker}");
    assert_eq!(marker["request_id"], request_id.to_string());
    wake_bus.unsubscribed().await;
    assert_eq!(sync.pages.load(Ordering::SeqCst), pages);

    // 4. The next hello resumes from the reset head and misses nothing.
    let request_id = Uuid::now_v7();
    send_frame(&mut ws, hello(3, request_id)).await;
    let event = recv_json(&mut ws).await;
    assert_eq!(event["type"], "event", "{event}");
    assert_eq!(event["payload"]["event_seq"], 4);
    let caught_up = recv_json(&mut ws).await;
    assert_eq!(caught_up["type"], "sync.caught_up", "{caught_up}");
    assert_eq!(caught_up["request_id"], request_id.to_string());
    assert_eq!(caught_up["payload"]["head"], 4);
    assert_eq!(sync.pages.load(Ordering::SeqCst), pages + 1);

    ws.close(None).await.unwrap();
    cancel.cancel();
    ws_state.shutdown().await;
    server.await.unwrap().unwrap();
    pool.close().await;
}

#[derive(Default)]
struct PollMetrics(AtomicUsize);

impl SafetyPollMetrics for PollMetrics {
    fn record_poll(&self, outcome: SafetyPollOutcome) {
        if outcome == SafetyPollOutcome::Behind {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
}

#[tokio::test]
async fn safety_poll_pg_recovers_dropped_wakes_for_each_device() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let db_url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.unwrap(),
        container.get_host_port_ipv4(5432).await.unwrap()
    );
    let config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let alice = insert_user(&pool, "poll_alice").await;
    let bob = insert_user(&pool, "poll_bob").await;
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys =
        TokenKeyring::new("poll-test".into(), vec![("poll-test".into(), pair.secret)]).unwrap();
    let (alice_token, _, _) = issue_token(&pool, &keys, alice).await;
    let (bob_token, _, _) = issue_token(&pool, &keys, bob).await;
    let (bob_second_token, _, _) = issue_token(&pool, &keys, bob).await;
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
    let (conversation, created) = conversations
        .open_direct_by_handle(alice, Handle::parse("poll_bob").unwrap())
        .await
        .unwrap();
    assert!(created);
    let wake = Arc::new(SafetyPollPgWakeBus::default());
    let mut publisher = OutboxPublisher::new(
        PgOutboxStore::new(pool.clone()),
        Arc::clone(&wake),
        NoopPushPublisher,
        Arc::new(AtomicOutboxMetrics::default()),
    );
    publisher.publish_batch().await.unwrap();
    let cancel = CancellationToken::new();
    let mut sockets = Vec::new();
    let mut states = Vec::new();
    let mut servers = Vec::new();
    let mut syncers = Vec::new();
    let mut starts = Vec::new();
    let mut ends = Vec::new();
    let metrics = Arc::new(PollMetrics::default());
    for token in [&alice_token, &bob_token, &bob_second_token] {
        let (start_tx, start_rx) = mpsc::channel(16);
        let (end_tx, end_rx) = mpsc::channel(16);
        let sync = Arc::new(SafetyPollPgSync {
            service: SyncService::new(uow.clone(), PgSyncRepository),
            gate_enabled: AtomicBool::new(true),
            gate: Semaphore::new(1),
            started: start_tx,
            finished: end_tx,
        });
        let state = WsState::new(
            Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone()))),
            Arc::clone(&sync),
            Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone()))),
            Arc::clone(&wake),
            registry.clone(),
            cancel.clone(),
        )
        .with_safety_poll_metrics(metrics.clone());
        let router = http::router_with_chat(
            AppState::new(Arc::clone(&auth)),
            Arc::clone(&conversations),
            state.clone(),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v1/ws", listener.local_addr().unwrap());
        servers.push(tokio::spawn(http::serve(listener, router, cancel.clone())));
        sockets.push(connect_ws(&url, Some(token)).await);
        states.push(state);
        syncers.push(sync);
        starts.push(start_rx);
        ends.push(end_rx);
    }
    for i in 0..3 {
        send_frame(&mut sockets[i], json!({"version": 1, "type": "sync.hello", "request_id": Uuid::now_v7(), "payload": {"cursor": 0}})).await;
        assert_eq!(starts[i].recv().await, Some(EventSeq(0)));
        assert_eq!(ends[i].recv().await, Some(EventSeq(0)));
        assert_eq!(recv_json(&mut sockets[i]).await["type"], "event");
        assert_eq!(recv_json(&mut sockets[i]).await["type"], "sync.caught_up");
    }
    wake.drop_hints.store(true, Ordering::SeqCst);
    let request = Uuid::now_v7();
    send_frame(&mut sockets[0], json!({"version": 1, "type": "message.send", "request_id": request, "payload": {"client_message_id": Uuid::now_v7(), "conversation_id": conversation.id, "content_type": "text/plain", "body": "first"}})).await;
    let accepted = recv_json(&mut sockets[0]).await;
    assert_eq!(accepted["type"], "message.accepted");
    assert_eq!(accepted["request_id"], request.to_string());
    let unpublished: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE published_at IS NULL AND NOT dead",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(unpublished >= 2);
    assert!(publisher.publish_batch().await.unwrap() >= 2);
    assert!(wake.dropped.load(Ordering::SeqCst) >= 2);
    let remaining: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE published_at IS NULL AND NOT dead",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(remaining, 0);
    for end in &mut ends {
        assert!(end.try_recv().is_err());
    }
    for socket in &mut sockets {
        assert!(socket.next().now_or_never().is_none());
    }
    tokio::time::pause();
    tokio::time::advance(Duration::from_millis(15_005)).await;
    let mut seen = [false; 3];
    for _ in 0..10_000 {
        for i in 0..3 {
            if !seen[i]
                && let Ok(after) = starts[i].try_recv()
            {
                assert_eq!(after, EventSeq(1));
                seen[i] = true;
            }
        }
        if seen.iter().all(|value| *value) {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(seen.into_iter().all(|value| value));
    for end in &mut ends {
        assert!(end.try_recv().is_err());
    }
    for socket in &mut sockets {
        assert!(socket.next().now_or_never().is_none());
    }
    tokio::time::resume();
    for sync in &syncers {
        sync.gate_enabled.store(false, Ordering::SeqCst);
        sync.gate.add_permits(1);
    }
    for i in 0..3 {
        assert_eq!(ends[i].recv().await, Some(EventSeq(1)));
        let event = recv_json(&mut sockets[i]).await;
        assert_eq!(event["type"], "event");
        assert_eq!(event["payload"]["event_seq"], 2);
        assert_eq!(
            event["payload"]["message_id"],
            accepted["payload"]["message_id"]
        );
    }
    for _ in 0..10_000 {
        if metrics.0.load(Ordering::SeqCst) == 3 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(metrics.0.load(Ordering::SeqCst), 3);
    wake.drop_hints.store(false, Ordering::SeqCst);
    let before = wake.forwarded.load(Ordering::SeqCst);
    let request = Uuid::now_v7();
    send_frame(&mut sockets[0], json!({"version": 1, "type": "message.send", "request_id": request, "payload": {"client_message_id": Uuid::now_v7(), "conversation_id": conversation.id, "content_type": "text/plain", "body": "second"}})).await;
    let accepted = recv_json(&mut sockets[0]).await;
    assert_eq!(accepted["type"], "message.accepted");
    assert_eq!(accepted["request_id"], request.to_string());
    assert!(publisher.publish_batch().await.unwrap() >= 2);
    assert!(wake.forwarded.load(Ordering::SeqCst) >= before + 2);
    for socket in &mut sockets {
        let event = recv_json(socket).await;
        assert_eq!(event["type"], "event");
        assert_eq!(event["payload"]["event_seq"], 3);
        assert_eq!(
            event["payload"]["message_id"],
            accepted["payload"]["message_id"]
        );
        let marker = Uuid::now_v7();
        send_frame(
            socket,
            json!({"version": 1, "type": "sync.ack", "request_id": marker, "payload": {}}),
        )
        .await;
        let reply = recv_json(socket).await;
        assert_eq!(reply["type"], "error");
        assert_eq!(reply["request_id"], marker.to_string());
    }
    cancel.cancel();
    for state in states {
        state.shutdown().await;
    }
    for server in servers {
        server.await.unwrap().unwrap();
    }
    pool.close().await;
}

async fn recv_raw_text(ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>) -> String {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let msg = ws.next().await.unwrap().unwrap();
            match msg {
                Message::Text(text) => return text.to_string(),
                Message::Ping(_) | Message::Pong(_) => continue,
                other => {
                    assert!(
                        matches!(other, Message::Text(_)),
                        "expected text frame, got {other:?}"
                    );
                }
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn refused_send_error_frames_are_byte_identical_across_causes() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let db_url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.unwrap(),
        container.get_host_port_ipv4(5432).await.unwrap()
    );
    let db_config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();

    let alice = insert_user(&pool, "eq_alice").await;
    let _bob = insert_user(&pool, "eq_bob").await;
    let carol = insert_user(&pool, "eq_carol").await;
    let dave = insert_user(&pool, "eq_dave").await;
    let eve = insert_user(&pool, "eq_eve").await;
    let outsider = insert_user(&pool, "eq_outsider").await;

    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("eq-test".into(), vec![("eq-test".into(), pair.secret)]).unwrap();
    let (alice_token, _, _) = issue_token(&pool, &keys, alice).await;
    let (outsider_token, _, _) = issue_token(&pool, &keys, outsider).await;
    let (eve_token, _, _) = issue_token(&pool, &keys, eve).await;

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
    let (chat_open, _) = conversations
        .open_direct_by_handle(alice, Handle::parse("eq_bob").unwrap())
        .await
        .unwrap();
    let (chat_stopped, _) = conversations
        .open_direct_by_handle(alice, Handle::parse("eq_carol").unwrap())
        .await
        .unwrap();
    let (chat_deleted_peer, _) = conversations
        .open_direct_by_handle(alice, Handle::parse("eq_dave").unwrap())
        .await
        .unwrap();
    let (chat_deleted_sender, _) = conversations
        .open_direct_by_handle(alice, Handle::parse("eq_eve").unwrap())
        .await
        .unwrap();

    let stops = ContactStopsService::new(
        uow.clone(),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow.clone(), PgSyncRepository),
        PgOutboxWriter,
    );
    assert!(
        stops
            .create(carol, alice, ContactStopReason::Block)
            .await
            .unwrap()
    );
    sqlx::query("UPDATE users SET deleted_at = now() WHERE id = $1")
        .bind(dave.0)
        .execute(&pool)
        .await
        .unwrap();

    let messaging = Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone())));
    let sync = Arc::new(SyncService::new(uow, PgSyncRepository));
    let receipts = Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone())));
    let wake_bus = Arc::new(InProcessWakeBus::default());
    let cancel = CancellationToken::new();
    let ws_state = WsState::new(
        messaging,
        sync,
        receipts,
        wake_bus,
        registry,
        cancel.clone(),
    );
    let router = http::router_with_chat(AppState::new(auth), conversations, ws_state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(http::serve(listener, router, cancel.clone()));
    let ws_url = format!("ws://{addr}/v1/ws");

    let mut alice_ws = connect_ws(&ws_url, Some(&alice_token)).await;
    let mut outsider_ws = connect_ws(&ws_url, Some(&outsider_token)).await;
    let mut eve_ws = connect_ws(&ws_url, Some(&eve_token)).await;
    sqlx::query("UPDATE users SET deleted_at = now() WHERE id = $1")
        .bind(eve.0)
        .execute(&pool)
        .await
        .unwrap();

    enum Caller {
        Alice,
        Outsider,
        Eve,
    }
    let mut frames: Vec<(&str, String)> = Vec::new();
    for (label, caller, conv) in [
        ("non-member", Caller::Outsider, chat_open.id),
        (
            "unknown-chat",
            Caller::Alice,
            ConversationId(Uuid::now_v7()),
        ),
        ("stopped", Caller::Alice, chat_stopped.id),
        ("deleted-peer", Caller::Alice, chat_deleted_peer.id),
        ("deleted-sender", Caller::Eve, chat_deleted_sender.id),
    ] {
        let ws = match caller {
            Caller::Alice => &mut alice_ws,
            Caller::Outsider => &mut outsider_ws,
            Caller::Eve => &mut eve_ws,
        };
        let req_id = Uuid::now_v7();
        send_frame(
            ws,
            json!({
                "version": 1,
                "type": "message.send",
                "request_id": req_id,
                "payload": {
                    "client_message_id": Uuid::now_v7(),
                    "conversation_id": conv,
                    "content_type": "text/plain",
                    "body": "must be refused"
                }
            }),
        )
        .await;
        let raw = recv_raw_text(ws).await;
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["type"], "error", "{label}: {raw}");
        assert_eq!(parsed["request_id"], req_id.to_string(), "{label}: {raw}");
        assert_eq!(parsed["payload"]["code"], "forbidden", "{label}: {raw}");
        assert_eq!(parsed["payload"]["retryable"], false, "{label}: {raw}");
        assert_eq!(
            parsed["payload"]["message"], "Message not sent",
            "{label}: {raw}"
        );
        let stripped = raw.replacen(&req_id.to_string(), "", 1);
        assert_ne!(stripped, raw, "{label}: request_id missing from raw frame");
        frames.push((label, stripped));
    }

    let baseline = &frames[0].1;
    for (label, frame) in &frames[1..] {
        assert_eq!(
            frame.as_bytes(),
            baseline.as_bytes(),
            "{label} error frame differed from non-member frame"
        );
    }

    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, 0);

    alice_ws.close(None).await.unwrap();
    outsider_ws.close(None).await.unwrap();
    eve_ws.close(None).await.unwrap();
    cancel.cancel();
    ws_state.shutdown().await;
    server.await.unwrap().unwrap();
    pool.close().await;
}

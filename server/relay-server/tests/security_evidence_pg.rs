#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Focused security evidence tests (SEC-031, SEC-036). PG-backed; captain runs with Docker.

use std::{sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{DeviceId, SessionId, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::{
        outbox::{
            InProcessWakeBus,
            publisher::{AtomicOutboxMetrics, NoopPushPublisher, OutboxPublisher},
        },
        postgres::{
            self, PgUnitOfWork,
            conversations::PgConversationRepository,
            messaging::PgMessageRepository,
            outbox::{PgOutboxStore, PgOutboxWriter},
            ports::{PgAuthPorts, PgMessagingPorts, PgReceiptsPorts},
            sync::PgSyncRepository,
            users::PgUserRepository,
        },
    },
    modules::{
        auth::{
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, PasswordHasherPool, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
            hash_token,
        },
        conversations::{ConversationApi, ConversationHttpService, ConversationsService},
        messaging::MessagingService,
        receipts::ReceiptsService,
        sync::SyncService,
        users::{Handle, UserService},
    },
    transport::{
        http::{self, state::AppState},
        ws::{ConnectionRegistry, WsState, kicker::RegistryKicker},
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use time::OffsetDateTime;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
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

async fn issue_token(pool: &PgPool, keys: &TokenKeyring, user: UserId) -> String {
    let device = DeviceId(Uuid::now_v7());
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
    keys.issue(&AccessClaims {
        user_id: user,
        device_id: device,
        session_id: session,
        issued_at: now,
        expires_at: now + ACCESS_TOKEN_LIFETIME,
    })
    .unwrap()
}

async fn connect_ws(
    url: &str,
    bearer: &str,
) -> WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>> {
    let mut req = url.into_client_request().unwrap();
    req.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {bearer}")).unwrap(),
    );
    let (stream, _) = connect_async(req).await.unwrap();
    stream
}

async fn send_frame(ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>, frame: Value) {
    let _ = ws.send(Message::Text(frame.to_string().into())).await;
}

async fn recv_json(ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>) -> Value {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let msg = ws.next().await.unwrap().unwrap();
            if let Message::Text(text) = msg {
                return serde_json::from_str(&text).unwrap();
            }
        }
    })
    .await
    .unwrap()
}

async fn recv_json_or_close(
    ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
) -> Option<Value> {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let msg = match ws.next().await? {
                Ok(m) => m,
                Err(_) => return None,
            };
            match msg {
                Message::Text(text) => return Some(serde_json::from_str(&text).unwrap()),
                Message::Close(_) => return None,
                _ => continue,
            }
        }
    })
    .await
    .unwrap()
}

struct Harness {
    pool: PgPool,
    ws_url: String,
    alice_token: String,
    _container: testcontainers_modules::testcontainers::ContainerAsync<Postgres>,
    _shutdown: CancellationToken,
}

async fn harness() -> Harness {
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

    let alice = insert_user(&pool, "alice_sec").await;
    let bob = insert_user(&pool, "bob_sec").await;

    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("ws-test".into(), vec![("ws-test".into(), pair.secret)]).unwrap();
    let alice_token = issue_token(&pool, &keys, alice).await;
    let _bob_token = issue_token(&pool, &keys, bob).await;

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
    let _conv = conversations
        .open_direct_by_handle(alice, Handle::parse("bob_sec").unwrap())
        .await
        .unwrap()
        .0;

    let state = AppState::new(auth);
    let messaging = Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone())));
    let sync = Arc::new(SyncService::new(uow, PgSyncRepository));
    let receipts = Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone())));
    let shutdown = CancellationToken::new();
    let wake_bus = Arc::new(InProcessWakeBus::default());
    let publisher = OutboxPublisher::new(
        PgOutboxStore::new(pool.clone()),
        Arc::clone(&wake_bus),
        NoopPushPublisher,
        Arc::new(AtomicOutboxMetrics::default()),
    );
    tokio::spawn(publisher.run(shutdown.clone()));
    let ws_state = WsState::new(
        messaging,
        sync,
        receipts,
        Arc::clone(&wake_bus),
        registry,
        shutdown.clone(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(http::serve(
        listener,
        http::router_with_chat(state, conversations, ws_state),
        shutdown.clone(),
    ));
    Harness {
        pool,
        ws_url: format!("ws://{addr}/v1/ws"),
        alice_token,
        _container: container,
        _shutdown: shutdown,
    }
}

#[tokio::test]
async fn payload_size_and_type_limits_ws_frame_and_body() {
    let h = harness().await;

    // Oversized frame (> 64 KiB) must be rejected before parsing (SEC-031).
    let mut ws = connect_ws(&h.ws_url, &h.alice_token).await;
    let _ = ws
        .send(Message::Text(
            "x".repeat(relay_protocol::limits::MAX_FRAME_BYTES + 1)
                .into(),
        ))
        .await;
    // Valid server outcomes: app-level invalid_frame error, or transport close/reject by size.
    if let Some(err) = recv_json_or_close(&mut ws).await {
        assert_eq!(err["type"], "error");
        assert_eq!(err["payload"]["code"], "invalid_frame");
    }

    // Body over 8 KiB must be rejected (SEC-031). Fresh connection in case oversize closed it.
    let mut ws = connect_ws(&h.ws_url, &h.alice_token).await;
    send_frame(
        &mut ws,
        json!({
            "version": 1,
            "type": "message.send",
            "request_id": Uuid::now_v7(),
            "payload": {
                "client_message_id": Uuid::now_v7(),
                "conversation_id": Uuid::now_v7(),
                "content_type": "text/plain",
                "body": "x".repeat(relay_protocol::limits::MAX_BODY_BYTES + 1)
            }
        }),
    )
    .await;
    let err = recv_json(&mut ws).await;
    assert_eq!(err["type"], "error");
    assert_eq!(err["payload"]["code"], "invalid_frame");

    // Wrong-type payload must be rejected (SEC-031 type validation).
    send_frame(
        &mut ws,
        json!({
            "version": 1,
            "type": "message.send",
            "request_id": Uuid::now_v7(),
            "payload": 42
        }),
    )
    .await;
    let err = recv_json(&mut ws).await;
    assert_eq!(err["type"], "error");
    assert_eq!(err["payload"]["code"], "invalid_frame");
}

#[tokio::test]
async fn opaque_protocol_payload_round_trips_arbitrary_body() {
    let h = harness().await;
    let conv_id: (Uuid,) = sqlx::query_as("SELECT id FROM conversations LIMIT 1")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    let conv_id = conv_id.0;
    let mut ws = connect_ws(&h.ws_url, &h.alice_token).await;

    // Opaque body: protocol code must not inspect it (SEC-036).
    let body = " {\"json\":true}\n\tunicode: café Привет 😀 \u{0000}control ";
    let req_id = Uuid::now_v7();
    send_frame(
        &mut ws,
        json!({
            "version": 1,
            "type": "message.send",
            "request_id": req_id,
            "payload": {
                "client_message_id": Uuid::now_v7(),
                "conversation_id": conv_id,
                "content_type": "text/plain",
                "body": body
            }
        }),
    )
    .await;
    let accepted = recv_json(&mut ws).await;
    assert_eq!(accepted["type"], "message.accepted");
    assert_eq!(accepted["request_id"], req_id.to_string());
    assert!(accepted.get("payload").is_some());
    assert!(accepted["payload"].get("body").is_none()); // envelope/payload separated

    let stored: (Vec<u8>,) = sqlx::query_as("SELECT body FROM messages WHERE conversation_id = $1")
        .bind(conv_id)
        .fetch_one(&h.pool)
        .await
        .unwrap();
    assert_eq!(stored.0, body.as_bytes());

    // History returns the same opaque body byte-for-byte (SEC-036).
    let alice: (Uuid,) = sqlx::query_as("SELECT id FROM users WHERE handle = 'alice_sec'")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    let uow = PgUnitOfWork::new(h.pool.clone());
    let svc = ConversationHttpService::new(
        ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
        UserService::new(PgUserRepository::new(h.pool.clone())),
        SyncService::new(uow, PgSyncRepository),
        PgOutboxWriter,
        PgMessageRepository,
    );
    let history = svc
        .history(
            UserId(alice.0),
            relay_domain::ConversationId(conv_id),
            None,
            10,
        )
        .await
        .unwrap();
    assert_eq!(history.messages.len(), 1);
    assert_eq!(history.messages[0].body.as_str(), body);
}

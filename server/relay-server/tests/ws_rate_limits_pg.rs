#![allow(clippy::unwrap_used, clippy::expect_used)]
//! TST-020 server integration test for the WebSocket rate limits on real PostgreSQL via
//! testcontainers (TST-009): the `message.send` bucket is shared by all of a user's
//! devices (burst 20, refill 5/s, SEC-020), another user is unaffected, a refused send
//! gets `rate_limited` with `retry_after_ms` (PRO-025, BE-046), and a frame flood on
//! one connection (burst 100, 50/s, SEC-022) leaves other connections working.
//! The send limiter runs on a manual clock so refill needs no wall-clock wait (TST-004).

#[path = "common/database.rs"]
mod database;

use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{ConversationId, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::{
        outbox::InProcessWakeBus,
        postgres::{
            self, PgUnitOfWork,
            conversations::PgConversationRepository,
            messaging::PgMessageRepository,
            outbox::PgOutboxWriter,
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
        ws::{ConnectionRegistry, SendLimiter, WsState, kicker::RegistryKicker},
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;

use time::OffsetDateTime;
use tokio::time::Instant;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

type Ws = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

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

/// Registers a new device with an active session for `user` and returns its access token.
async fn issue_token(pool: &PgPool, keys: &TokenKeyring, user: UserId) -> String {
    let device = Uuid::now_v7();
    let session = Uuid::now_v7();
    let now = OffsetDateTime::now_utc();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(device)
        .bind(user.0)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(session)
    .bind(device)
    .bind(Uuid::now_v7())
    .bind(hash_token(&session.to_string()).as_slice())
    .bind(now + time::Duration::days(1))
    .execute(pool)
    .await
    .unwrap();
    keys.issue(&AccessClaims {
        user_id: user,
        device_id: relay_domain::DeviceId(device),
        session_id: relay_domain::SessionId(session),
        issued_at: now,
        expires_at: now + ACCESS_TOKEN_LIFETIME,
    })
    .unwrap()
}

async fn connect_ws(url: &str, token: &str) -> Ws {
    let mut req = url.into_client_request().unwrap();
    req.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    connect_async(req).await.unwrap().0
}

async fn send_frame(ws: &mut Ws, frame: Value) {
    ws.send(Message::Text(frame.to_string().into()))
        .await
        .unwrap();
}

/// Returns the next text frame whose `request_id` is `request_id`, or with none when `None`.
async fn recv_reply(ws: &mut Ws, request_id: Option<Uuid>) -> Value {
    let expected = request_id.map_or(Value::Null, |id| Value::String(id.to_string()));
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match ws.next().await.unwrap().unwrap() {
                Message::Text(text) => {
                    let frame: Value = serde_json::from_str(&text).unwrap();
                    if frame.get("request_id").cloned().unwrap_or(Value::Null) == expected {
                        return frame;
                    }
                }
                Message::Ping(_) | Message::Pong(_) => {}
                other => assert_eq!(other, Message::Text(Default::default())),
            }
        }
    })
    .await
    .unwrap()
}

/// Sends one `message.send` and returns the server's reply to it.
async fn send_message(ws: &mut Ws, conversation: ConversationId) -> Value {
    let request_id = Uuid::now_v7();
    send_frame(
        ws,
        json!({
            "version": 1,
            "type": "message.send",
            "request_id": request_id,
            "payload": {
                "client_message_id": Uuid::now_v7(),
                "conversation_id": conversation,
                "content_type": "text/plain",
                "body": "rate limit probe"
            }
        }),
    )
    .await;
    let reply = recv_reply(ws, Some(request_id)).await;
    assert_eq!(reply["request_id"], request_id.to_string());
    reply
}

fn assert_rate_limited(reply: &Value, retry_after_ms: u64) {
    assert_eq!(reply["type"], "error");
    assert_eq!(reply["payload"]["code"], "rate_limited");
    assert_eq!(reply["payload"]["retryable"], true);
    assert_eq!(reply["payload"]["retry_after_ms"], retry_after_ms);
}

#[tokio::test]
async fn message_send_rate_limit_is_shared_per_user_refills_and_frame_flood_is_isolated() {
    let (_container, db_url) = database::start().await;
    let db_config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();

    let alice = insert_user(&pool, "rl_alice").await;
    let bob = insert_user(&pool, "rl_bob").await;
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("rl-test".into(), vec![("rl-test".into(), pair.secret)]).unwrap();
    let alice_phone = issue_token(&pool, &keys, alice).await;
    let alice_laptop = issue_token(&pool, &keys, alice).await;
    let bob_phone = issue_token(&pool, &keys, bob).await;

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
    let (conv, _) = conversations
        .open_direct_by_handle(alice, Handle::parse("rl_bob").unwrap())
        .await
        .unwrap();

    // The send limiter reads a manual clock: `start + offset_ms`.
    let start = Instant::now();
    let offset_ms = Arc::new(AtomicU64::new(0));
    let clock = Arc::clone(&offset_ms);
    let limiter = SendLimiter::with_clock(move || {
        start + Duration::from_millis(clock.load(Ordering::SeqCst))
    });

    let cancel = CancellationToken::new();
    let ws_state = WsState::new(
        Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone()))),
        Arc::new(SyncService::new(uow, PgSyncRepository)),
        Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone()))),
        Arc::new(InProcessWakeBus::default()),
        registry,
        cancel.clone(),
    )
    .with_send_limiter(limiter);
    let router = http::router_with_chat(
        AppState::new(Arc::clone(&auth)),
        conversations,
        ws_state.clone(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(http::serve(listener, router, cancel.clone()));
    let ws_url = format!("ws://{addr}/v1/ws");

    let mut phone = connect_ws(&ws_url, &alice_phone).await;
    let mut laptop = connect_ws(&ws_url, &alice_laptop).await;
    let mut bob_ws = connect_ws(&ws_url, &bob_phone).await;

    // 1. SEC-020: Alice's two devices share one burst of 20 sends.
    for _ in 0..10 {
        assert_eq!(
            send_message(&mut phone, conv.id).await["type"],
            "message.accepted"
        );
        assert_eq!(
            send_message(&mut laptop, conv.id).await["type"],
            "message.accepted"
        );
    }
    assert_rate_limited(&send_message(&mut phone, conv.id).await, 200);
    assert_rate_limited(&send_message(&mut laptop, conv.id).await, 200);

    // 2. Another user has an independent bucket.
    for _ in 0..20 {
        assert_eq!(
            send_message(&mut bob_ws, conv.id).await["type"],
            "message.accepted"
        );
    }
    assert_rate_limited(&send_message(&mut bob_ws, conv.id).await, 200);

    // 3. After `retry_after_ms` one token has refilled, for either device, and no more.
    offset_ms.store(200, Ordering::SeqCst);
    assert_eq!(
        send_message(&mut laptop, conv.id).await["type"],
        "message.accepted"
    );
    assert_rate_limited(&send_message(&mut phone, conv.id).await, 200);
    offset_ms.store(1_200, Ordering::SeqCst);
    for _ in 0..5 {
        assert_eq!(
            send_message(&mut phone, conv.id).await["type"],
            "message.accepted"
        );
    }
    assert_rate_limited(&send_message(&mut phone, conv.id).await, 200);

    // 4. SEC-022: a frame flood on Bob's connection is refused with `rate_limited`,
    // while Alice's connections keep working. Uses `presence.update` rather than
    // `sync.ack` because each `sync.ack` now runs a PostgreSQL transaction, and a
    // slow disk could keep the flood below the 50/s frame limit (TST-044).
    for _ in 0..400 {
        let frame = json!({
            "version": 1,
            "type": "presence.update",
            "request_id": Uuid::now_v7(),
            "payload": {}
        });
        if bob_ws
            .send(Message::Text(frame.to_string().into()))
            .await
            .is_err()
        {
            break;
        }
    }
    let refused = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let Message::Text(text) = bob_ws.next().await.unwrap().unwrap() {
                let frame: Value = serde_json::from_str(&text).unwrap();
                if frame["type"] == "error" {
                    return frame;
                }
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(refused["payload"]["code"], "rate_limited");
    let wait = refused["payload"]["retry_after_ms"].as_u64().unwrap();
    assert!((1..=20).contains(&wait), "retry_after_ms {wait}");
    let close = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let Message::Close(frame) = bob_ws.next().await.unwrap().unwrap() {
                break frame.unwrap().code;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(u16::from(close), 4009);

    let hello = Uuid::now_v7();
    send_frame(
        &mut phone,
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": hello,
            "payload": { "cursor": 0 }
        }),
    )
    .await;
    assert_eq!(
        recv_reply(&mut phone, Some(hello)).await["type"],
        "sync.caught_up"
    );

    for ws in [&mut phone, &mut laptop] {
        ws.close(None).await.unwrap();
    }
    cancel.cancel();
    ws_state.shutdown().await;
    server.await.unwrap().unwrap();
    pool.close().await;
}

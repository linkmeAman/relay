#![allow(clippy::unwrap_used, clippy::expect_used)]
//! WebSocket upgrade credential evidence (SEC-008, SEC-009). PG-backed; needs Docker.
//!
//! Native clients present `Authorization: Bearer`; a token in the query string is never
//! accepted. Browser/WebView clients are future desktop work (ADR-017), so the
//! single-use ticket path is not exercised here.

use std::{net::SocketAddr, sync::Arc};

use futures_util::{SinkExt, StreamExt};
use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{DeviceId, SessionId, UserId, UuidV7Generator};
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
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, OpaqueToken, PasswordHasherPool,
            TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        conversations::{ConversationHttpService, ConversationsService},
        messaging::MessagingService,
        receipts::ReceiptsService,
        sync::SyncService,
        users::UserService,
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
    tungstenite::{Error as WsError, Message, client::IntoClientRequest, http::HeaderValue},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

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

/// Inserts one active device with one active session and returns its bearer token.
async fn issue_token(pool: &PgPool, keys: &TokenKeyring, user: UserId) -> String {
    let device = DeviceId(Uuid::now_v7());
    let session = SessionId(Uuid::now_v7());
    let now = OffsetDateTime::now_utc();
    let (_, refresh_token_hash) = OpaqueToken::generate().unwrap();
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
    .bind(refresh_token_hash.as_slice())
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

/// Returns the HTTP status of an upgrade attempt that the server refuses.
async fn rejection_status(url: &str, bearer: Option<&str>) -> u16 {
    let mut request = url.into_client_request().unwrap();
    if let Some(token) = bearer {
        request.headers_mut().insert(
            "Authorization",
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );
    }
    let error = connect_async(request)
        .await
        .expect_err("upgrade with a refused credential must not connect");
    assert!(
        matches!(error, WsError::Http(_)),
        "expected an HTTP rejection, got {error:?}"
    );
    match error {
        WsError::Http(response) => response.status().as_u16(),
        _ => 0,
    }
}

async fn connect(url: &str, bearer: &str) -> Socket {
    let mut request = url.into_client_request().unwrap();
    request.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {bearer}")).unwrap(),
    );
    let (socket, _) = connect_async(request).await.unwrap();
    socket
}

async fn send_frame(socket: &mut Socket, frame: Value) {
    socket
        .send(Message::Text(frame.to_string().into()))
        .await
        .unwrap();
}

async fn recv_json(socket: &mut Socket) -> Value {
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        loop {
            match socket.next().await.unwrap().unwrap() {
                Message::Text(text) => return serde_json::from_str(&text).unwrap(),
                _ => continue,
            }
        }
    })
    .await
    .unwrap()
}

struct Harness {
    _pool: PgPool,
    addr: SocketAddr,
    ws_url: String,
    alice_token: String,
    shutdown: CancellationToken,
    _container: testcontainers_modules::testcontainers::ContainerAsync<Postgres>,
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

    let alice = insert_user(&pool, "ws_upgrade_alice").await;
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new(
        "ws-upgrade".into(),
        vec![("ws-upgrade".into(), pair.secret)],
    )
    .unwrap();
    let alice_token = issue_token(&pool, &keys, alice).await;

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
    let messaging = Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone())));
    let sync = Arc::new(SyncService::new(uow, PgSyncRepository));
    let receipts = Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone())));
    let shutdown = CancellationToken::new();
    let ws_state = WsState::new(
        messaging,
        sync,
        receipts,
        Arc::new(InProcessWakeBus::default()),
        registry,
        shutdown.clone(),
    );
    let router = http::router_with_chat(AppState::new(Arc::clone(&auth)), conversations, ws_state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(http::serve(listener, router, shutdown.clone()));
    Harness {
        _pool: pool,
        addr,
        ws_url: format!("ws://{addr}/v1/ws"),
        alice_token,
        shutdown,
        _container: container,
    }
}

#[tokio::test]
async fn websocket_upgrade_auth_requires_bearer_and_rejects_query_token() {
    let h = harness().await;

    // SEC-009: the access token is never accepted from the query string.
    let query_token = format!("{}?token={}", h.ws_url, h.alice_token);
    assert_eq!(rejection_status(&query_token, None).await, 401);

    // SEC-008: no presented credential and an unverifiable bearer are both refused.
    assert_eq!(rejection_status(&h.ws_url, None).await, 401);
    assert_eq!(rejection_status(&h.ws_url, Some("not-a-token")).await, 401);

    // A verifiable bearer completes the upgrade and the socket reaches caught-up.
    let mut socket = connect(&h.ws_url, &h.alice_token).await;
    let request_id = Uuid::now_v7();
    send_frame(
        &mut socket,
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": request_id,
            "payload": { "cursor": 0 }
        }),
    )
    .await;
    let caught_up = recv_json(&mut socket).await;
    assert_eq!(caught_up["type"], "sync.caught_up");
    assert_eq!(caught_up["request_id"], request_id.to_string());
    assert_eq!(caught_up["payload"]["head"], 0);

    socket.close(None).await.unwrap();
    h.shutdown.cancel();
    let _: SocketAddr = h.addr;
}

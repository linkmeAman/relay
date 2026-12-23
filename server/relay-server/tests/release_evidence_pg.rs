#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Release and protocol evidence tests against real PostgreSQL (`REL-015`, `PRO-010`, `TST-001`, `TST-009`).

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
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
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, AuthServiceError, PasswordHasherPool,
            SessionKicker, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
            hash_token,
        },
        conversations::{ConversationApi, ConversationHttpService, ConversationsService},
        devices::Platform,
        messaging::MessagingService,
        receipts::ReceiptsService,
        sync::SyncService,
        users::{Email, Handle, Password, UserService},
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
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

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
}

#[derive(Clone, Default)]
struct RecordingKicker {
    sessions: Arc<Mutex<Vec<SessionId>>>,
}

impl SessionKicker for RecordingKicker {
    fn kick_session(&self, session_id: SessionId) {
        self.sessions.lock().unwrap().push(session_id);
    }

    fn kick_family(&self, _: relay_server::modules::auth::SessionFamily) {}

    fn kick_device(&self, _: DeviceId) {}

    fn kick_user(&self, _: UserId) {}
}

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

async fn http_get(address: SocketAddr, token: &str, path: &str) -> (u16, Value) {
    let wire = format!(
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .unwrap();
        stream.write_all(wire.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        let status = headers.split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, serde_json::from_str(body).unwrap())
    })
    .await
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

async fn recv_of_type(
    ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
    frame_type: &str,
) -> Value {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match ws.next().await.unwrap().unwrap() {
                Message::Text(text) => {
                    let frame: Value = serde_json::from_str(&text).unwrap();
                    if frame["type"] == frame_type {
                        return frame;
                    }
                }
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

#[tokio::test]
async fn token_reuse_and_revocation_rotates_30d_opaque_tokens_and_revokes_family() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret)]).unwrap();
    let service = AuthService::new(
        PgAuthPorts::new(pool.clone(), sender.clone(), kicker),
        PasswordHasherPool::new(2),
        keys,
        "https://relay.example".into(),
    );

    let pass = Password::parse("correct horse battery").unwrap();
    service
        .register(
            Handle::parse("alice").unwrap(),
            Email::parse("alice@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
    service.flush_email().await;
    service
        .verify_email(
            "alice@example.com",
            &sender.last_verify_code(),
            "correct horse battery",
            None,
        )
        .await
        .unwrap();

    let login = service
        .login(
            Handle::parse("alice").unwrap(),
            pass,
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let rotated = service.refresh(&login.refresh_token).await.unwrap();
    assert_ne!(login.refresh_token, rotated.refresh_token);

    let mut family_id = None;
    for raw in [&login.refresh_token, &rotated.refresh_token] {
        assert_eq!(URL_SAFE_NO_PAD.decode(raw).unwrap().len(), 32);
        let hash = hash_token(raw);
        let (stored_hash, row_family_id, created_at, expires_at): (
            Vec<u8>,
            Uuid,
            OffsetDateTime,
            OffsetDateTime,
        ) = sqlx::query_as(
            "SELECT refresh_token_hash, family_id, created_at, expires_at
             FROM sessions WHERE refresh_token_hash = $1",
        )
        .bind(hash.as_slice())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(stored_hash, hash);
        assert_ne!(stored_hash, raw.as_bytes());
        assert_eq!(expires_at - created_at, time::Duration::days(30));
        match family_id {
            None => family_id = Some(row_family_id),
            Some(expected) => assert_eq!(row_family_id, expected),
        }
    }

    assert!(matches!(
        service.refresh(&login.refresh_token).await,
        Err(AuthServiceError::TokenReused)
    ));

    let unrevoked_in_family: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions WHERE family_id = $1 AND revoked_at IS NULL",
    )
    .bind(family_id.unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(unrevoked_in_family, 0);

    assert!(matches!(
        service.refresh(&rotated.refresh_token).await,
        Err(AuthServiceError::Unauthorized)
    ));
    assert!(matches!(
        service.authenticate_bearer(&rotated.access_token).await,
        Err(AuthServiceError::Unauthorized)
    ));

    pool.close().await;
}

#[tokio::test]
async fn server_timestamps_assigns_utc_rfc3339_and_ignores_client_clock() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let registry = ConnectionRegistry::default();
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("ts-test".into(), vec![("ts-test".into(), pair.secret)]).unwrap();

    let alice = UserId(Uuid::now_v7());
    let bob = UserId(Uuid::now_v7());
    for (id, handle) in [(alice, "ts_alice"), (bob, "ts_bob")] {
        sqlx::query(
            "INSERT INTO users (id, handle, email, password_hash, email_verified_at)
             VALUES ($1, $2, $3, 'hash', now())",
        )
        .bind(id.0)
        .bind(handle)
        .bind(format!("{handle}@example.com"))
        .execute(&pool)
        .await
        .unwrap();
    }
    // Give this device a 14-second first poll phase.
    let alice_device = DeviceId(Uuid::from_u128(
        Uuid::now_v7().as_u128() / 15_000_000_000 * 15_000_000_000 + 14_000_000_000,
    ));
    let alice_session = SessionId(Uuid::now_v7());
    let now = OffsetDateTime::now_utc();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(alice_device.0)
        .bind(alice.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(alice_session.0)
    .bind(alice_device.0)
    .bind(Uuid::now_v7())
    .bind(hash_token(&alice_session.to_string()).as_slice())
    .bind(now + time::Duration::days(1))
    .execute(&pool)
    .await
    .unwrap();
    let alice_token = keys
        .issue(&AccessClaims {
            user_id: alice,
            device_id: alice_device,
            session_id: alice_session,
            issued_at: now,
            expires_at: now + ACCESS_TOKEN_LIFETIME,
        })
        .unwrap();

    let auth = Arc::new(AuthService::new(
        PgAuthPorts::new(pool.clone(), sender, RegistryKicker::new(registry.clone())),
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
        .open_direct_by_handle(alice, Handle::parse("ts_bob").unwrap())
        .await
        .unwrap();
    assert!(created);
    assert_eq!(conv.id.0.get_version_num(), 7);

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

    let mut ws = connect_ws(&format!("ws://{addr}/v1/ws"), &alice_token).await;
    ws.send(Message::Text(
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": Uuid::now_v7(),
            "payload": { "cursor": 0 }
        })
        .to_string()
        .into(),
    ))
    .await
    .unwrap();
    let _caught_up = recv_of_type(&mut ws, "sync.caught_up").await;

    let before_send = OffsetDateTime::now_utc();
    ws.send(Message::Text(
        json!({
            "version": 1,
            "type": "message.send",
            "request_id": Uuid::now_v7(),
            "payload": {
                "client_message_id": Uuid::now_v7(),
                "conversation_id": conv.id,
                "content_type": "text/plain",
                "body": "clock test",
                "created_at": "1999-01-01T00:00:00-05:00"
            }
        })
        .to_string()
        .into(),
    ))
    .await
    .unwrap();
    let accepted = recv_of_type(&mut ws, "message.accepted").await;
    let after_send = OffsetDateTime::now_utc();

    let message_id: Uuid = accepted["payload"]["message_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(message_id.get_version_num(), 7);

    let created_at_str = accepted["payload"]["created_at"].as_str().unwrap();
    assert!(
        created_at_str.ends_with('Z'),
        "created_at must be UTC RFC 3339 ending in Z, got {created_at_str}"
    );
    let parsed_ts = OffsetDateTime::parse(created_at_str, &Rfc3339).unwrap();
    assert_eq!(parsed_ts.offset(), UtcOffset::UTC);
    assert!(!created_at_str.starts_with("1999"));
    assert!(parsed_ts >= before_send - time::Duration::seconds(5));
    assert!(parsed_ts <= after_send + time::Duration::seconds(5));

    let (status, history) = http_get(
        addr,
        &alice_token,
        &format!("/v1/conversations/{}/messages", conv.id),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(history["messages"][0]["created_at"], created_at_str);

    ws.close(None).await.unwrap();
    cancel.cancel();
    ws_state.shutdown().await;
    server.await.unwrap().unwrap();
    pool.close().await;
}

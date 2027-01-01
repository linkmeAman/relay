#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Revocation delivery evidence (SEC-011, SEC-012). PG-backed; needs Docker.
//!
//! SEC-011: revoking a device sets `revoked_at` and closes its live connections with
//! `4002` through the session kicker. SEC-012: when that control message never
//! arrives, revocation still holds at the next token refresh, so a live socket
//! survives no longer than one 15-minute access token (ADR-017).
//!
//! PRO-032, PRO-033: a socket is bound to its refresh-token family, so it accepts an
//! in-band `auth.refresh` from the rotated session and still closes on revocation.

#[path = "common/database.rs"]
mod database;

#[allow(dead_code)]
#[path = "common/races.rs"]
mod races;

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
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, AuthenticatedCaller, OpaqueToken,
            PasswordHasherPool, SessionKicker, TokenKeyring,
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
        ws::{ConnectionRegistry, UpgradeHook, UpgradeStage, WsState, kicker::RegistryKicker},
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;

use time::OffsetDateTime;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Error as WsError, Message, client::IntoClientRequest, http::HeaderValue},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct UnusedEmail;

impl EmailSender for UnusedEmail {
    async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
        Err(EmailError::Delivery)
    }
}

/// Stands in for a control message that Redis would have carried while it is down.
#[derive(Clone)]
struct DroppingKicker;

impl SessionKicker for DroppingKicker {
    fn kick_session(&self, _: SessionId) {}

    fn kick_family(&self, _: relay_server::modules::auth::SessionFamily) {}

    fn kick_device(&self, _: DeviceId) {}

    fn kick_user(&self, _: UserId) {}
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

struct Credentials {
    access_token: String,
    refresh_token: String,
    device_id: DeviceId,
    session_id: SessionId,
}

/// Inserts one active device with one active session the caller can revoke.
async fn issue_credentials(pool: &PgPool, keys: &TokenKeyring, user: UserId) -> Credentials {
    let device = DeviceId(Uuid::now_v7());
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(device.0)
        .bind(user.0)
        .execute(pool)
        .await
        .unwrap();
    issue_session(pool, keys, user, device).await
}

/// Inserts an active session on `device` that starts its own refresh-token family.
async fn issue_session(
    pool: &PgPool,
    keys: &TokenKeyring,
    user: UserId,
    device: DeviceId,
) -> Credentials {
    let session = SessionId(Uuid::now_v7());
    let now = OffsetDateTime::now_utc();
    let (refresh_token, refresh_token_hash) = OpaqueToken::generate().unwrap();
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
    let access_token = keys
        .issue(&AccessClaims {
            user_id: user,
            device_id: device,
            session_id: session,
            issued_at: now,
            expires_at: now + ACCESS_TOKEN_LIFETIME,
        })
        .unwrap();
    Credentials {
        access_token,
        refresh_token,
        device_id: device,
        session_id: session,
    }
}

async fn http_request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    bearer: Option<&str>,
    body: Option<&str>,
) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let credential = bearer.map_or(String::new(), |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    let payload = body.unwrap_or("");
    let content_type = if body.is_some() {
        "Content-Type: application/json\r\n"
    } else {
        ""
    };
    let wire = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{credential}{content_type}Content-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    stream.write_all(wire.as_bytes()).await.unwrap();
    let mut response = String::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(60),
        stream.read_to_string(&mut response),
    )
    .await
    .unwrap()
    .unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    (
        headers.split_whitespace().nth(1).unwrap().parse().unwrap(),
        body.to_owned(),
    )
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

async fn upgrade_status(url: &str, bearer: &str) -> u16 {
    let mut request = url.into_client_request().unwrap();
    request.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {bearer}")).unwrap(),
    );
    let error = connect_async(request)
        .await
        .expect_err("upgrade with a revoked session must not connect");
    assert!(
        matches!(error, WsError::Http(_)),
        "expected an HTTP rejection, got {error:?}"
    );
    match error {
        WsError::Http(response) => response.status().as_u16(),
        _ => 0,
    }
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

/// Completes a `sync.hello` round trip, proving the connection is registered and live.
async fn hello(socket: &mut Socket) {
    send_frame(
        socket,
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": Uuid::now_v7(),
            "payload": { "cursor": 0 }
        }),
    )
    .await;
    while recv_json(socket).await["type"] != "sync.caught_up" {}
}

/// Waits for the server's close frame and returns its code.
async fn close_code(socket: &mut Socket) -> Option<u16> {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Close(Some(frame)))) => break Some(u16::from(frame.code)),
                Some(Ok(_)) => continue,
                _ => break None,
            }
        }
    })
    .await
    .expect("the server never closed the revoked connection")
}

/// Returns true while the server keeps the connection open for the whole window.
async fn stays_open(socket: &mut Socket, window: std::time::Duration) -> bool {
    let deadline = tokio::time::Instant::now() + window;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return true;
        }
        match tokio::time::timeout(left, socket.next()).await {
            Err(_) => return true,
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => return false,
            Ok(Some(Ok(_))) => continue,
        }
    }
}

/// Rotates over `POST /v1/auth/refresh`; returns the new access and refresh tokens.
async fn http_refresh(addr: SocketAddr, refresh_token: &str) -> (String, String) {
    let body = json!({ "refresh_token": refresh_token }).to_string();
    let (status, body) = http_request(addr, "POST", "/v1/auth/refresh", None, Some(&body)).await;
    assert_eq!(status, 200);
    let body: Value = serde_json::from_str(&body).unwrap();
    (
        body["access_token"].as_str().unwrap().to_owned(),
        body["refresh_token"].as_str().unwrap().to_owned(),
    )
}

/// Sends the in-band `auth.refresh` frame (PRO-032); success has no reply.
async fn in_band_refresh(socket: &mut Socket, access_token: &str) {
    send_frame(
        socket,
        json!({
            "version": 1,
            "type": "auth.refresh",
            "request_id": Uuid::now_v7(),
            "payload": { "access_token": access_token }
        }),
    )
    .await;
}

/// Connects, rotates over HTTP, then refreshes in-band with the rotated session's
/// access token. The `sync.hello` round trip after it proves the socket stayed open
/// and still delivers frames. Returns the socket and the rotated tokens.
async fn connect_and_rotate_in_band(
    addr: SocketAddr,
    ws_url: &str,
    credentials: &Credentials,
) -> (Socket, String, String) {
    let mut socket = connect(ws_url, &credentials.access_token).await;
    hello(&mut socket).await;
    let (access_token, refresh_token) = http_refresh(addr, &credentials.refresh_token).await;
    in_band_refresh(&mut socket, &access_token).await;
    hello(&mut socket).await;
    (socket, access_token, refresh_token)
}

struct Harness<K: SessionKicker + 'static> {
    pool: PgPool,
    addr: SocketAddr,
    ws_url: String,
    auth: Arc<AuthService<PgAuthPorts<UnusedEmail, K>>>,
    /// Signs extra access tokens with the server's key.
    issuer: TokenKeyring,
    alice: UserId,
    caller: Credentials,
    target: Credentials,
    #[allow(dead_code)]
    shutdown: CancellationToken,
    #[allow(dead_code)]
    container: database::Guard,
}

/// Builds the server; `kicker` receives the registry the WebSocket layer registers
/// live connections in, so revocation control reaches the real sockets.
async fn harness<K: SessionKicker + Clone + 'static>(
    kicker: impl FnOnce(ConnectionRegistry) -> K,
) -> Harness<K> {
    harness_with_hook(kicker, None).await
}

/// As [`harness`], with an optional seam awaited at each stage of every upgrade.
async fn harness_with_hook<K: SessionKicker + Clone + 'static>(
    kicker: impl FnOnce(ConnectionRegistry) -> K,
    hook: Option<UpgradeHook>,
) -> Harness<K> {
    let (container, db_url) = database::start().await;
    let db_config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();

    let alice = insert_user(&pool, "revocation_alice").await;
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new(
        "revocation".into(),
        vec![("revocation".into(), pair.secret.clone())],
    )
    .unwrap();
    let issuer = TokenKeyring::new(
        "revocation".into(),
        vec![("revocation".into(), pair.secret)],
    )
    .unwrap();
    let caller = issue_credentials(&pool, &keys, alice).await;
    let target = issue_credentials(&pool, &keys, alice).await;

    let registry = ConnectionRegistry::default();
    let auth = Arc::new(AuthService::new(
        PgAuthPorts::new(pool.clone(), UnusedEmail, kicker(registry.clone())),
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
    let mut ws_state = WsState::new(
        messaging,
        sync,
        receipts,
        Arc::new(InProcessWakeBus::default()),
        registry,
        shutdown.clone(),
    );
    if let Some(hook) = hook {
        ws_state = ws_state.with_upgrade_hook(hook);
    }
    let router = http::router_with_chat(AppState::new(Arc::clone(&auth)), conversations, ws_state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(http::serve(listener, router, shutdown.clone()));

    Harness {
        pool,
        addr,
        ws_url: format!("ws://{addr}/v1/ws"),
        auth,
        issuer,
        alice,
        caller,
        target,
        shutdown,
        container,
    }
}

#[tokio::test]
async fn registration_waiting_for_device_revocation_cannot_restore_address() {
    let h = harness(RegistryKicker::new).await;
    let target = AuthenticatedCaller {
        user_id: h.alice,
        device_id: h.target.device_id,
        session_id: h.target.session_id,
    };
    let store = postgres::devices::PgDeviceRepository::new(h.pool.clone());
    let now = OffsetDateTime::now_utc();
    store
        .register_push_address(target, Some(("fcm", "token", "before-revocation")), now)
        .await
        .unwrap();
    races::pause_after(&h.pool, "UPDATE", "devices", "NEW.revoked_at IS NOT NULL").await;
    let blocker = races::hold_advisory(&h.pool).await;
    let auth = Arc::clone(&h.auth);
    let owner = AuthenticatedCaller {
        user_id: h.alice,
        device_id: h.caller.device_id,
        session_id: h.caller.session_id,
    };
    let revoke = tokio::spawn(async move { auth.revoke_device(owner, target.device_id).await });
    races::wait_for_wait_event_count(&h.pool, "advisory", 1).await;
    let pending = tokio::spawn(async move {
        store
            .register_push_address(target, Some(("fcm", "token", "after-revocation")), now)
            .await
    });
    races::wait_for_wait_event_count(&h.pool, "transactionid", 1).await;
    blocker.commit().await.unwrap();
    revoke.await.unwrap().unwrap();
    assert!(matches!(
        pending.await.unwrap(),
        Err(postgres::devices::PushRegistrationError::Inactive)
    ));
    let row: (Option<String>, i64) =
        sqlx::query_as("SELECT push_token, push_generation FROM devices WHERE id = $1")
            .bind(target.device_id.0)
            .fetch_one(&h.pool)
            .await
            .unwrap();
    assert_eq!(row, (None, 2));
}

#[tokio::test]
async fn revoked_device_cannot_restore_a_push_registration() {
    let h = harness(RegistryKicker::new).await;
    let later = issue_credentials(&h.pool, &h.issuer, h.alice).await;
    let push_path = "/v1/devices/current/push-address";
    let body = r#"{"provider":"fcm","type":"token","address":"revocation-test"}"#;
    let first_auth = Some(h.target.access_token.as_str());
    assert_eq!(
        http_request(h.addr, "PUT", push_path, first_auth, Some(body))
            .await
            .0,
        204
    );
    let first_path = format!("/v1/devices/{}", h.target.device_id);
    assert_eq!(
        http_request(
            h.addr,
            "DELETE",
            &first_path,
            Some(&h.caller.access_token),
            None
        )
        .await
        .0,
        204
    );
    assert_eq!(
        http_request(h.addr, "PUT", push_path, first_auth, Some(body))
            .await
            .0,
        401
    );
    let later_path = format!("/v1/devices/{}", later.device_id);
    assert_eq!(
        http_request(
            h.addr,
            "DELETE",
            &later_path,
            Some(&h.caller.access_token),
            None
        )
        .await
        .0,
        204
    );
    assert_eq!(
        http_request(
            h.addr,
            "PUT",
            push_path,
            Some(&later.access_token),
            Some(body)
        )
        .await
        .0,
        401
    );
    let tokens: Vec<Option<String>> =
        sqlx::query_scalar("SELECT push_token FROM devices WHERE id = ANY($1)")
            .bind(&[h.target.device_id.0, later.device_id.0][..])
            .fetch_all(&h.pool)
            .await
            .unwrap();
    assert_eq!(tokens.len(), 2);
    assert!(tokens.iter().all(Option::is_none));
}

#[tokio::test]
async fn push_takeovers_count_toward_each_devices_hourly_limit() {
    let h = harness(RegistryKicker::new).await;
    let path = "/v1/devices/current/push-address";
    let body = r#"{"provider":"fcm","type":"token","address":"shared-address"}"#;
    for _ in 0..10 {
        for token in [&h.target.access_token, &h.caller.access_token] {
            assert_eq!(
                http_request(h.addr, "PUT", path, Some(token), Some(body))
                    .await
                    .0,
                204
            );
        }
    }
    assert_eq!(
        http_request(
            h.addr,
            "PUT",
            path,
            Some(&h.target.access_token),
            Some(body)
        )
        .await
        .0,
        429
    );
    let clear = r#"{"provider":null,"type":null,"address":null}"#;
    assert_eq!(
        http_request(
            h.addr,
            "PUT",
            path,
            Some(&h.caller.access_token),
            Some(clear)
        )
        .await
        .0,
        204
    );
}

#[tokio::test]
async fn push_registration_http_validation_limit_and_clear() {
    let h = harness(RegistryKicker::new).await;
    let path = "/v1/devices/current/push-address";
    let auth = Some(h.caller.access_token.as_str());
    let clear = r#"{"provider":null,"type":null,"address":null}"#;
    let mut clear_8192 = clear.to_owned();
    clear_8192.push_str(&" ".repeat(8192 - clear_8192.len()));
    assert_eq!(clear_8192.len(), 8192);
    let clear_8193 = format!("{clear_8192} ");
    assert_eq!(clear_8193.len(), 8193);
    for body in [
        r#"{"provider":"fcm","type":"token","address":""}"#.to_owned(),
        r#"{"provider":"fcm","type":"token","address":"ab\u0000cd"}"#.to_owned(),
        format!(
            r#"{{"provider":"fcm","type":"token","address":"{}"}}"#,
            "x".repeat(4097)
        ),
        r#"{"provider":"fcm","type":"other","address":"x"}"#.to_owned(),
        r#"{"provider":"other","type":"token","address":"x"}"#.to_owned(),
        r#"{"provider":null,"type":null}"#.to_owned(),
        r#"{"provider":"fcm","type":"token","address":"x","device_id":"x"}"#.to_owned(),
        clear_8193,
    ] {
        assert_eq!(
            http_request(h.addr, "PUT", path, auth, Some(&body)).await.0,
            400
        );
    }
    let (status, response) = http_request(h.addr, "PUT", path, auth, Some(&clear_8192)).await;
    assert_eq!(status, 204);
    assert!(response.is_empty());
    for index in 0..10 {
        let address = if index == 1 {
            "x".repeat(4096)
        } else {
            "x".to_owned()
        };
        let body = format!(r#"{{"provider":"fcm","type":"token","address":"{address}"}}"#);
        let (status, response) = http_request(h.addr, "PUT", path, auth, Some(&body)).await;
        assert_eq!(status, 204);
        assert!(response.is_empty());
    }
    let valid = r#"{"provider":"fcm","type":"token","address":"x"}"#;
    assert_eq!(
        http_request(h.addr, "PUT", path, auth, Some(valid)).await.0,
        429
    );
    assert_eq!(
        http_request(h.addr, "PUT", path, auth, Some(clear)).await.0,
        204
    );
    let stored: Option<String> = sqlx::query_scalar("SELECT push_token FROM devices WHERE id = $1")
        .bind(h.caller.device_id.0)
        .fetch_one(&h.pool)
        .await
        .unwrap();
    assert!(stored.is_none());
    assert_eq!(
        http_request(h.addr, "POST", "/v1/auth/logout", auth, None)
            .await
            .0,
        204
    );
    assert_eq!(
        http_request(h.addr, "PUT", path, auth, Some(valid)).await.0,
        401
    );
}

#[tokio::test]
async fn replaced_access_is_rejected_at_every_entry_point() {
    let h = harness(RegistryKicker::new).await;
    let mut socket = connect(&h.ws_url, &h.target.access_token).await;
    hello(&mut socket).await;
    let (replaced, _) = http_refresh(h.addr, &h.target.refresh_token).await;
    let (current, _) = http_refresh(h.addr, &h.target.refresh_token).await;

    assert_eq!(
        http_request(h.addr, "GET", "/v1/me", Some(&replaced), None)
            .await
            .0,
        401
    );
    assert_eq!(upgrade_status(&h.ws_url, &replaced).await, 401);
    in_band_refresh(&mut socket, &replaced).await;
    assert_eq!(close_code(&mut socket).await, Some(4001));
    assert_eq!(
        http_request(h.addr, "GET", "/v1/me", Some(&current), None)
            .await
            .0,
        200
    );
    h.shutdown.cancel();
}

#[tokio::test]
async fn session_revocation_control_closes_live_connections_and_blocks_tokens() {
    let h = harness(RegistryKicker::new).await;

    let mut socket = connect(&h.ws_url, &h.target.access_token).await;
    hello(&mut socket).await;

    let path = format!("/v1/devices/{}", h.target.device_id);
    let (status, _) =
        http_request(h.addr, "DELETE", &path, Some(&h.caller.access_token), None).await;
    assert_eq!(status, 204);

    // SEC-011: the live connection for the revoked device closes immediately with 4002.
    assert_eq!(close_code(&mut socket).await, Some(4002));

    let revoked_session: bool =
        sqlx::query_scalar("SELECT revoked_at IS NOT NULL FROM sessions WHERE id = $1")
            .bind(h.target.session_id.0)
            .fetch_one(&h.pool)
            .await
            .unwrap();
    assert!(revoked_session);
    let revoked_device: bool =
        sqlx::query_scalar("SELECT revoked_at IS NOT NULL FROM devices WHERE id = $1")
            .bind(h.target.device_id.0)
            .fetch_one(&h.pool)
            .await
            .unwrap();
    assert!(revoked_device);

    // The revoked device cannot present its access token again; the caller still can.
    assert_eq!(upgrade_status(&h.ws_url, &h.target.access_token).await, 401);
    let (status, _) =
        http_request(h.addr, "GET", "/v1/me", Some(&h.target.access_token), None).await;
    assert_eq!(status, 401);
    let (status, _) =
        http_request(h.addr, "GET", "/v1/me", Some(&h.caller.access_token), None).await;
    assert_eq!(status, 200);
    let body = json!({ "refresh_token": h.target.refresh_token }).to_string();
    let (status, _) = http_request(h.addr, "POST", "/v1/auth/refresh", None, Some(&body)).await;
    assert_eq!(status, 401);

    h.shutdown.cancel();
    let _: UserId = h.alice;
}

#[tokio::test]
async fn revocation_during_redis_outage_takes_effect_at_the_next_refresh() {
    let h = harness(|_| DroppingKicker).await;

    let mut socket = connect(&h.ws_url, &h.target.access_token).await;
    hello(&mut socket).await;

    // The revocation is recorded, but its control message is lost, as with Redis down.
    h.auth
        .logout(AuthenticatedCaller {
            user_id: h.alice,
            device_id: h.target.device_id,
            session_id: h.target.session_id,
        })
        .await
        .unwrap();

    // The already-open socket keeps working until the access token itself expires.
    assert!(stays_open(&mut socket, std::time::Duration::from_secs(2)).await);
    assert_eq!(ACCESS_TOKEN_LIFETIME, time::Duration::minutes(15));

    // The next refresh is refused, so the client cannot obtain a newer token.
    let body = json!({ "refresh_token": h.target.refresh_token }).to_string();
    let (status, _) = http_request(h.addr, "POST", "/v1/auth/refresh", None, Some(&body)).await;
    assert_eq!(status, 401);

    // Any new connection is refused too, because the session is no longer active.
    assert_eq!(upgrade_status(&h.ws_url, &h.target.access_token).await, 401);

    // Control: the same request for a session that was not revoked still refreshes.
    let body = json!({ "refresh_token": h.caller.refresh_token }).to_string();
    let (status, _) = http_request(h.addr, "POST", "/v1/auth/refresh", None, Some(&body)).await;
    assert_eq!(status, 200);

    socket.close(None).await.unwrap();
    h.shutdown.cancel();
}

/// ADR-017, PRO-032: a refresh over HTTP rotates into a new session of the same
/// family; the live socket accepts that session's access token in-band and stays
/// open. PRO-033, SEC-011: logging out with the new token still closes it with 4002.
#[tokio::test]
async fn in_band_refresh_after_rotation_keeps_socket_open_until_logout() {
    let h = harness(RegistryKicker::new).await;

    let (mut socket, access_token, _) =
        connect_and_rotate_in_band(h.addr, &h.ws_url, &h.target).await;
    assert!(stays_open(&mut socket, std::time::Duration::from_secs(2)).await);
    hello(&mut socket).await;

    let (status, _) =
        http_request(h.addr, "POST", "/v1/auth/logout", Some(&access_token), None).await;
    assert_eq!(status, 204);
    assert_eq!(close_code(&mut socket).await, Some(4002));

    h.shutdown.cancel();
}

/// SEC-011, PRO-033: after an in-band refresh, revoking the original session, the
/// family (refresh-token reuse) or the device still closes the socket with 4002.
#[tokio::test]
async fn revocation_closes_socket_after_in_band_refresh() {
    let h = harness(RegistryKicker::new).await;

    // Logout with the original session's still-valid access token revokes the family.
    let (mut socket, _, _) = connect_and_rotate_in_band(h.addr, &h.ws_url, &h.target).await;
    let (status, _) = http_request(
        h.addr,
        "POST",
        "/v1/auth/logout",
        Some(&h.target.access_token),
        None,
    )
    .await;
    assert_eq!(status, 204);
    assert_eq!(close_code(&mut socket).await, Some(4002));

    // Reusing the rotated refresh token revokes the whole family.
    let reused = issue_credentials(&h.pool, &h.issuer, h.alice).await;
    let (mut socket, _, _) = connect_and_rotate_in_band(h.addr, &h.ws_url, &reused).await;
    let body = json!({ "refresh_token": reused.refresh_token }).to_string();
    let (status, body) = http_request(h.addr, "POST", "/v1/auth/refresh", None, Some(&body)).await;
    assert_eq!(status, 401);
    assert!(body.contains("token_reused"));
    assert_eq!(close_code(&mut socket).await, Some(4002));

    // Revoking the device closes it as well.
    let removed = issue_credentials(&h.pool, &h.issuer, h.alice).await;
    let (mut socket, _, _) = connect_and_rotate_in_band(h.addr, &h.ws_url, &removed).await;
    let path = format!("/v1/devices/{}", removed.device_id);
    let (status, _) =
        http_request(h.addr, "DELETE", &path, Some(&h.caller.access_token), None).await;
    assert_eq!(status, 204);
    assert_eq!(close_code(&mut socket).await, Some(4002));

    h.shutdown.cancel();
}

/// PRO-032, SEC-010: an in-band token must belong to the socket's user, device and
/// session family; anything else closes with 4001.
#[tokio::test]
async fn in_band_refresh_rejects_other_family_device_and_user_tokens() {
    let h = harness(RegistryKicker::new).await;
    let same_device_other_family =
        issue_session(&h.pool, &h.issuer, h.alice, h.target.device_id).await;
    let bob = insert_user(&h.pool, "revocation_bob").await;
    let other_user = issue_credentials(&h.pool, &h.issuer, bob).await;

    for (case, token) in [
        ("other family", &same_device_other_family.access_token),
        ("other device", &h.caller.access_token),
        ("other user", &other_user.access_token),
    ] {
        let mut socket = connect(&h.ws_url, &h.target.access_token).await;
        hello(&mut socket).await;
        in_band_refresh(&mut socket, token).await;
        assert_eq!(close_code(&mut socket).await, Some(4001), "{case}");
    }

    h.shutdown.cancel();
}

/// Holds the next upgrade that reaches an armed [`UpgradeStage`] until the test
/// releases it, so a revocation lands deterministically inside the upgrade.
#[derive(Clone, Default)]
struct UpgradeBarrier {
    armed: Arc<std::sync::Mutex<Option<ArmedStage>>>,
}

struct ArmedStage {
    stage: UpgradeStage,
    reached: tokio::sync::oneshot::Sender<()>,
    release: tokio::sync::oneshot::Receiver<()>,
}

impl UpgradeBarrier {
    fn hook(&self) -> UpgradeHook {
        let armed = Arc::clone(&self.armed);
        Arc::new(move |stage| {
            let held = {
                let mut armed = armed.lock().unwrap();
                if armed.as_ref().is_some_and(|armed| armed.stage == stage) {
                    armed.take()
                } else {
                    None
                }
            };
            Box::pin(async move {
                if let Some(held) = held {
                    held.reached.send(()).unwrap();
                    held.release.await.unwrap();
                }
            })
        })
    }

    /// Arms `stage`; returns the "upgrade reached it" signal and the release switch.
    fn arm(
        &self,
        stage: UpgradeStage,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (reached, reached_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release) = tokio::sync::oneshot::channel();
        *self.armed.lock().unwrap() = Some(ArmedStage {
            stage,
            reached,
            release,
        });
        (reached_rx, release_tx)
    }
}

/// Both points at which a revocation can slip between authentication and the
/// connection becoming live: before the registry knows the connection, and after
/// the HTTP upgrade but before the connection is admitted.
const RACE_STAGES: [UpgradeStage; 2] = [UpgradeStage::Authenticated, UpgradeStage::Upgraded];

/// Upgrades with `bearer`, runs `revoke` while the upgrade is held at `stage`, then
/// asserts the late connection never serves an application frame: it is refused with
/// 401 before the upgrade, or closed with 4002 before its first frame is handled.
async fn assert_revoked_mid_upgrade<F: std::future::Future<Output = ()>>(
    ws_url: &str,
    barrier: &UpgradeBarrier,
    stage: UpgradeStage,
    bearer: &str,
    revoke: F,
) {
    let (reached, release) = barrier.arm(stage);
    let mut request = ws_url.into_client_request().unwrap();
    request.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {bearer}")).unwrap(),
    );
    let upgrade = tokio::spawn(connect_async(request));
    reached.await.unwrap();
    revoke.await;
    release.send(()).unwrap();
    let outcome = upgrade.await.unwrap();

    match stage {
        // The revocation committed before the connection was known to the registry,
        // so the revalidation after registering must see it and refuse the upgrade.
        UpgradeStage::Authenticated => match outcome {
            Err(WsError::Http(response)) => assert_eq!(response.status().as_u16(), 401),
            Err(other) => panic!("expected a 401 refusal, got {other:?}"),
            Ok(_) => panic!("a session revoked before registration was upgraded"),
        },
        // The kick ran while the connection was reserved but not yet live.
        _ => {
            let (mut socket, _) = outcome.expect("the upgrade had already completed");
            assert_eq!(close_before_any_frame(&mut socket).await, 4002, "{stage:?}");
        }
    }
}

/// Sends `sync.hello` and returns the close code, failing if the server answered any
/// application frame first.
async fn close_before_any_frame(socket: &mut Socket) -> u16 {
    // The send may race the server's close; the close frame is what matters.
    let _ = socket
        .send(Message::Text(
            json!({
                "version": 1,
                "type": "sync.hello",
                "request_id": Uuid::now_v7(),
                "payload": { "cursor": 0 }
            })
            .to_string()
            .into(),
        ))
        .await;
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Close(Some(frame)))) => break u16::from(frame.code),
                Some(Ok(Message::Text(text))) => {
                    panic!("a revoked connection served an application frame: {text}")
                }
                Some(Ok(_)) => continue,
                other => panic!("connection ended without a close code: {other:?}"),
            }
        }
    })
    .await
    .expect("the server never closed the revoked connection")
}

/// SEC-011, PRO-033: a logout that lands between the upgrade's authentication and
/// its registration still keeps the revoked socket from going live.
#[tokio::test]
async fn upgrade_racing_session_revocation_never_goes_live() {
    let barrier = UpgradeBarrier::default();
    let h = harness_with_hook(RegistryKicker::new, Some(barrier.hook())).await;

    for stage in RACE_STAGES {
        let late = issue_credentials(&h.pool, &h.issuer, h.alice).await;
        let addr = h.addr;
        let token = late.access_token.clone();
        assert_revoked_mid_upgrade(&h.ws_url, &barrier, stage, &late.access_token, async move {
            let (status, _) =
                http_request(addr, "POST", "/v1/auth/logout", Some(&token), None).await;
            assert_eq!(status, 204);
        })
        .await;
    }

    h.shutdown.cancel();
}

/// SEC-011, PRO-033: after an in-band refresh, a reconnect with the rotated session
/// races refresh-token reuse; the family revocation closes the live socket and keeps
/// the late one from going live.
#[tokio::test]
async fn upgrade_racing_family_revocation_after_in_band_refresh_never_goes_live() {
    let barrier = UpgradeBarrier::default();
    let h = harness_with_hook(RegistryKicker::new, Some(barrier.hook())).await;

    for stage in RACE_STAGES {
        let original = issue_credentials(&h.pool, &h.issuer, h.alice).await;
        let (mut live, rotated_access, _) =
            connect_and_rotate_in_band(h.addr, &h.ws_url, &original).await;
        let addr = h.addr;
        let reused = original.refresh_token.clone();
        assert_revoked_mid_upgrade(&h.ws_url, &barrier, stage, &rotated_access, async move {
            let body = json!({ "refresh_token": reused }).to_string();
            let (status, body) =
                http_request(addr, "POST", "/v1/auth/refresh", None, Some(&body)).await;
            assert_eq!(status, 401);
            assert!(body.contains("token_reused"));
        })
        .await;
        assert_eq!(close_code(&mut live).await, Some(4002), "{stage:?}");
    }

    h.shutdown.cancel();
}

/// SEC-011, SEC-013: removing a device between the upgrade's authentication and its
/// registration keeps the removed device's socket from going live.
#[tokio::test]
async fn upgrade_racing_device_revocation_never_goes_live() {
    let barrier = UpgradeBarrier::default();
    let h = harness_with_hook(RegistryKicker::new, Some(barrier.hook())).await;

    for stage in RACE_STAGES {
        let removed = issue_credentials(&h.pool, &h.issuer, h.alice).await;
        let addr = h.addr;
        let path = format!("/v1/devices/{}", removed.device_id);
        let caller = h.caller.access_token.clone();
        assert_revoked_mid_upgrade(
            &h.ws_url,
            &barrier,
            stage,
            &removed.access_token,
            async move {
                let (status, _) = http_request(addr, "DELETE", &path, Some(&caller), None).await;
                assert_eq!(status, 204);
            },
        )
        .await;
    }

    h.shutdown.cancel();
}

/// A late upgrade of a revoked session must not displace the device's legitimate
/// successor connection: the successor stays open and keeps serving frames.
#[tokio::test]
async fn revoked_late_upgrade_does_not_displace_live_successor() {
    let barrier = UpgradeBarrier::default();
    let h = harness_with_hook(RegistryKicker::new, Some(barrier.hook())).await;

    for stage in RACE_STAGES {
        let stale = issue_credentials(&h.pool, &h.issuer, h.alice).await;
        let successor = issue_session(&h.pool, &h.issuer, h.alice, stale.device_id).await;
        let mut live = connect(&h.ws_url, &successor.access_token).await;
        hello(&mut live).await;

        let addr = h.addr;
        let token = stale.access_token.clone();
        assert_revoked_mid_upgrade(
            &h.ws_url,
            &barrier,
            stage,
            &stale.access_token,
            async move {
                let (status, _) =
                    http_request(addr, "POST", "/v1/auth/logout", Some(&token), None).await;
                assert_eq!(status, 204);
            },
        )
        .await;

        // The revoked socket has been refused or closed; the successor is untouched.
        hello(&mut live).await;
        live.close(None).await.unwrap();
    }

    h.shutdown.cancel();
}

async fn assert_revoked_in_db(h: &Harness<RegistryKicker>, creds: &Credentials) {
    assert_eq!(upgrade_status(&h.ws_url, &creds.access_token).await, 401);
    let (status, _) = http_request(h.addr, "GET", "/v1/me", Some(&creds.access_token), None).await;
    assert_eq!(status, 401);
    let body = json!({ "refresh_token": creds.refresh_token }).to_string();
    let (status, _) = http_request(h.addr, "POST", "/v1/auth/refresh", None, Some(&body)).await;
    assert_eq!(status, 401);
}

/// ADR-040: displacing a same-device connection without revocation closes the old
/// socket with 4012 and keeps the successor live.
#[tokio::test]
async fn same_device_replacement_emits_4012_and_keeps_successor_live() {
    let h = harness(RegistryKicker::new).await;
    let first = issue_credentials(&h.pool, &h.issuer, h.alice).await;
    let second = issue_session(&h.pool, &h.issuer, h.alice, first.device_id).await;

    let mut sock_a = connect(&h.ws_url, &first.access_token).await;
    hello(&mut sock_a).await;

    let mut sock_b = connect(&h.ws_url, &second.access_token).await;
    hello(&mut sock_b).await;

    assert_eq!(close_code(&mut sock_a).await, Some(4012));
    // Credentials of the replaced session remain valid (not revoked).
    let (status, _) = http_request(h.addr, "GET", "/v1/me", Some(&first.access_token), None).await;
    assert_eq!(status, 200);
    hello(&mut sock_b).await;

    sock_b.close(None).await.unwrap();
    h.shutdown.cancel();
}

/// ADR-040: revocation before or after same-device replacement against real PostgreSQL.
/// Hook-driven commit/send race barriers run in `transport::ws::upgrade::tests`.
#[tokio::test]
async fn m3_replacement_and_revocation_races() {
    let h = harness(RegistryKicker::new).await;

    // Revoke then replace -> 4002 for displaced; unrevoked successor stays live.
    {
        let s1 = issue_credentials(&h.pool, &h.issuer, h.alice).await;
        let s2 = issue_session(&h.pool, &h.issuer, h.alice, s1.device_id).await;
        let mut sock_a = connect(&h.ws_url, &s1.access_token).await;
        hello(&mut sock_a).await;

        let (status, _) = http_request(
            h.addr,
            "POST",
            "/v1/auth/logout",
            Some(&s1.access_token),
            None,
        )
        .await;
        assert_eq!(status, 204);

        let mut sock_b = connect(&h.ws_url, &s2.access_token).await;
        assert_eq!(close_code(&mut sock_a).await, Some(4002));
        assert_revoked_in_db(&h, &s1).await;
        hello(&mut sock_b).await;
        sock_b.close(None).await.unwrap();
    }

    // Revoke after 4012 is sent -> 4012 already sent; DB enforcement holds and successor stays live.
    {
        let s1 = issue_credentials(&h.pool, &h.issuer, h.alice).await;
        let s2 = issue_session(&h.pool, &h.issuer, h.alice, s1.device_id).await;
        let mut sock_a = connect(&h.ws_url, &s1.access_token).await;
        hello(&mut sock_a).await;

        let mut sock_b = connect(&h.ws_url, &s2.access_token).await;
        assert_eq!(close_code(&mut sock_a).await, Some(4012));

        let (status, _) = http_request(
            h.addr,
            "POST",
            "/v1/auth/logout",
            Some(&s1.access_token),
            None,
        )
        .await;
        assert_eq!(status, 204);

        assert_revoked_in_db(&h, &s1).await;
        hello(&mut sock_b).await;
        sock_b.close(None).await.unwrap();
    }

    h.shutdown.cancel();
}

/// ADR-040: chained replacement (A -> B -> C) followed by device revocation against real PostgreSQL.
#[tokio::test]
async fn m3_chained_replacement_revocation_closes_every_displaced_socket() {
    let h = harness(RegistryKicker::new).await;

    let s1 = issue_credentials(&h.pool, &h.issuer, h.alice).await;
    let s2 = issue_session(&h.pool, &h.issuer, h.alice, s1.device_id).await;
    let s3 = issue_session(&h.pool, &h.issuer, h.alice, s1.device_id).await;

    let mut sock_a = connect(&h.ws_url, &s1.access_token).await;
    hello(&mut sock_a).await;

    let mut sock_b = connect(&h.ws_url, &s2.access_token).await;
    assert_eq!(close_code(&mut sock_a).await, Some(4012));
    hello(&mut sock_b).await;

    let mut sock_c = connect(&h.ws_url, &s3.access_token).await;
    assert_eq!(close_code(&mut sock_b).await, Some(4012));
    hello(&mut sock_c).await;

    let path = format!("/v1/devices/{}", s1.device_id);
    let (status, _) =
        http_request(h.addr, "DELETE", &path, Some(&h.caller.access_token), None).await;
    assert_eq!(status, 204);

    assert_eq!(close_code(&mut sock_c).await, Some(4002));
    assert_revoked_in_db(&h, &s1).await;
    assert_revoked_in_db(&h, &s2).await;
    assert_revoked_in_db(&h, &s3).await;

    h.shutdown.cancel();
}

type PushDeviceSessionRow = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<Vec<u8>>,
    Option<OffsetDateTime>,
    i64,
    Option<OffsetDateTime>,
    Option<OffsetDateTime>,
);

#[tokio::test]
async fn registration_holding_device_lock_finishes_before_device_revocation() {
    let h = harness(RegistryKicker::new).await;
    let target = AuthenticatedCaller {
        user_id: h.alice,
        device_id: h.target.device_id,
        session_id: h.target.session_id,
    };
    let owner = AuthenticatedCaller {
        user_id: h.alice,
        device_id: h.caller.device_id,
        session_id: h.caller.session_id,
    };
    let store = postgres::devices::PgDeviceRepository::new(h.pool.clone());
    let now = OffsetDateTime::now_utc();
    let mut session_lock = h.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM sessions WHERE id = $1 FOR UPDATE")
        .bind(target.session_id.0)
        .fetch_one(&mut *session_lock)
        .await
        .unwrap();
    let register = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .register_push_address(target, Some(("fcm", "token", "before-revocation")), now)
                .await
        }
    });
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        loop {
            if sqlx::query("SELECT id FROM devices WHERE id = $1 FOR UPDATE NOWAIT")
                .bind(target.device_id.0)
                .fetch_one(&h.pool)
                .await
                .is_err()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    races::wait_for_wait_event_count(&h.pool, "transactionid", 1).await;
    let revoke = tokio::spawn({
        let auth = Arc::clone(&h.auth);
        async move { auth.revoke_device(owner, target.device_id).await }
    });
    races::wait_for_wait_event_count(&h.pool, "transactionid", 2).await;
    session_lock.commit().await.unwrap();
    register.await.unwrap().unwrap();
    revoke.await.unwrap().unwrap();

    let row: PushDeviceSessionRow = sqlx::query_as(
        "SELECT d.push_provider, d.push_address_type, d.push_token, d.push_address_digest,
                d.push_registered_at, d.push_generation, d.revoked_at, s.revoked_at
         FROM devices d JOIN sessions s ON s.device_id = d.id WHERE s.id = $1",
    )
    .bind(target.session_id.0)
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert!(
        row.0.is_none() && row.1.is_none() && row.2.is_none() && row.3.is_none() && row.4.is_none()
    );
    assert_eq!(row.5, 2);
    assert!(row.6.is_some() && row.7.is_some());

    assert_eq!(
        http_request(
            h.addr,
            "PUT",
            "/v1/devices/current/push-address",
            Some(&h.target.access_token),
            Some(r#"{"provider":"fcm","type":"token","address":"after-revocation"}"#),
        )
        .await
        .0,
        401
    );
    assert_eq!(
        http_request(h.addr, "GET", "/v1/me", Some(&h.target.access_token), None)
            .await
            .0,
        401
    );
    let refresh_body = json!({ "refresh_token": h.target.refresh_token }).to_string();
    assert_eq!(
        http_request(
            h.addr,
            "POST",
            "/v1/auth/refresh",
            None,
            Some(&refresh_body)
        )
        .await
        .0,
        401
    );
    assert!(matches!(
        store
            .register_push_address(target, Some(("fcm", "token", "after-revocation")), now)
            .await,
        Err(postgres::devices::PushRegistrationError::Inactive)
    ));
    h.shutdown.cancel();
}

#[tokio::test]
async fn device_revocation_rolls_back_push_state_and_can_retry() {
    let h = harness(RegistryKicker::new).await;
    let target = AuthenticatedCaller {
        user_id: h.alice,
        device_id: h.target.device_id,
        session_id: h.target.session_id,
    };
    let owner = AuthenticatedCaller {
        user_id: h.alice,
        device_id: h.caller.device_id,
        session_id: h.caller.session_id,
    };
    let store = postgres::devices::PgDeviceRepository::new(h.pool.clone());
    store
        .register_push_address(
            target,
            Some(("fcm", "token", "rollback-revoke")),
            OffsetDateTime::now_utc(),
        )
        .await
        .unwrap();
    let snapshot = || async {
        sqlx::query_as::<_, PushDeviceSessionRow>(
            "SELECT d.push_provider, d.push_address_type, d.push_token, d.push_address_digest,
                    d.push_registered_at, d.push_generation, d.revoked_at, s.revoked_at
             FROM devices d JOIN sessions s ON s.device_id = d.id WHERE s.id = $1",
        )
        .bind(target.session_id.0)
        .fetch_one(&h.pool)
        .await
        .unwrap()
    };
    assert!(
        h.auth
            .authenticate_bearer(&h.target.access_token)
            .await
            .is_ok()
    );
    let before = snapshot().await;
    sqlx::raw_sql(
        "CREATE FUNCTION fail_revoke_session() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'injected failure'; END $$;
         CREATE TRIGGER fail_revoke_session BEFORE UPDATE ON sessions
         FOR EACH ROW EXECUTE FUNCTION fail_revoke_session()",
    )
    .execute(&h.pool)
    .await
    .unwrap();
    assert!(h.auth.revoke_device(owner, target.device_id).await.is_err());
    assert_eq!(snapshot().await, before);
    assert!(
        h.auth
            .authenticate_bearer(&h.target.access_token)
            .await
            .is_ok()
    );
    sqlx::raw_sql(
        "DROP TRIGGER fail_revoke_session ON sessions; DROP FUNCTION fail_revoke_session()",
    )
    .execute(&h.pool)
    .await
    .unwrap();
    h.auth.revoke_device(owner, target.device_id).await.unwrap();
    let after = snapshot().await;
    assert!(
        after.0.is_none()
            && after.1.is_none()
            && after.2.is_none()
            && after.3.is_none()
            && after.4.is_none()
            && after.6.is_some()
            && after.7.is_some()
    );
    assert_eq!(after.5, before.5 + 1);
    assert!(
        h.auth
            .authenticate_bearer(&h.target.access_token)
            .await
            .is_err()
    );
    assert!(matches!(
        store
            .register_push_address(
                target,
                Some(("fcm", "token", "rollback-revoke")),
                OffsetDateTime::now_utc(),
            )
            .await,
        Err(postgres::devices::PushRegistrationError::Inactive)
    ));
    h.shutdown.cancel();
}

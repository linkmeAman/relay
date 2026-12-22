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

use std::{collections::VecDeque, net::SocketAddr, sync::Arc};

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
            ports::{PgAuthPorts, PgMessagingPorts},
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
        sync::SyncService,
        users::UserService,
    },
    transport::{
        http::{self, state::AppState},
        ws::{
            ConnectionRegistry, ReplaceHook, ReplaceStage, UpgradeHook, UpgradeStage, WsState,
            kicker::RegistryKicker,
        },
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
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
    container: ContainerAsync<Postgres>,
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
    harness_with_hooks(kicker, hook, None).await
}

/// As [`harness`], with optional upgrade and replacement close-commit hooks.
async fn harness_with_hooks<K: SessionKicker + Clone + 'static>(
    kicker: impl FnOnce(ConnectionRegistry) -> K,
    hook: Option<UpgradeHook>,
    replace_hook: Option<ReplaceHook>,
) -> Harness<K> {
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
    let shutdown = CancellationToken::new();
    let mut ws_state = WsState::new(
        messaging,
        sync,
        Arc::new(InProcessWakeBus::default()),
        registry,
        shutdown.clone(),
    );
    if let Some(hook) = hook {
        ws_state = ws_state.with_upgrade_hook(hook);
    }
    if let Some(replace_hook) = replace_hook {
        ws_state = ws_state.with_replace_hook(replace_hook);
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

/// Holds each displaced connection that reaches an armed [`ReplaceStage`] in FIFO order.
#[derive(Clone, Default)]
struct ReplaceBarrier {
    armed: Arc<std::sync::Mutex<VecDeque<ArmedReplace>>>,
}

struct ArmedReplace {
    stage: ReplaceStage,
    reached: tokio::sync::oneshot::Sender<()>,
    release: tokio::sync::oneshot::Receiver<()>,
}

impl ReplaceBarrier {
    fn hook(&self) -> ReplaceHook {
        let armed = Arc::clone(&self.armed);
        Arc::new(move |stage| {
            let held = {
                let mut queue = armed.lock().unwrap();
                let idx = queue.iter().position(|item| item.stage == stage);
                idx.and_then(|i| queue.remove(i))
            };
            Box::pin(async move {
                if let Some(held) = held {
                    let _ = held.reached.send(());
                    let _ = held.release.await;
                }
            })
        })
    }

    fn arm(
        &self,
        stage: ReplaceStage,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (reached, reached_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release) = tokio::sync::oneshot::channel();
        self.armed.lock().unwrap().push_back(ArmedReplace {
            stage,
            reached,
            release,
        });
        (reached_rx, release_tx)
    }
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

/// ADR-040 / M3 barrier-controlled cases 1, 2, 3, 5, 6 against real PostgreSQL.
#[tokio::test]
async fn m3_replacement_and_revocation_races() {
    let barrier = ReplaceBarrier::default();
    let h = harness_with_hooks(RegistryKicker::new, None, Some(barrier.hook())).await;

    // Case 1: replace then revoke before commit -> 4002; DB revokes old session; successor stays live.
    {
        let s1 = issue_credentials(&h.pool, &h.issuer, h.alice).await;
        let s2 = issue_session(&h.pool, &h.issuer, h.alice, s1.device_id).await;
        let mut sock_a = connect(&h.ws_url, &s1.access_token).await;
        hello(&mut sock_a).await;

        let (reached, release) = barrier.arm(ReplaceStage::BeforeCommit);
        let mut sock_b = connect(&h.ws_url, &s2.access_token).await;
        reached.await.unwrap();

        let (status, _) = http_request(
            h.addr,
            "POST",
            "/v1/auth/logout",
            Some(&s1.access_token),
            None,
        )
        .await;
        assert_eq!(status, 204);
        release.send(()).unwrap();

        assert_eq!(close_code(&mut sock_a).await, Some(4002));
        assert_revoked_in_db(&h, &s1).await;
        hello(&mut sock_b).await;
        sock_b.close(None).await.unwrap();
    }

    // Case 2: revoke then replace -> 4002 for displaced; unrevoked successor stays live.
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
        hello(&mut sock_b).await;
        sock_b.close(None).await.unwrap();
    }

    // Case 3: both signalled (replace paused before commit, device revoked) -> both A and B close 4002.
    {
        let s1 = issue_credentials(&h.pool, &h.issuer, h.alice).await;
        let s2 = issue_session(&h.pool, &h.issuer, h.alice, s1.device_id).await;
        let mut sock_a = connect(&h.ws_url, &s1.access_token).await;
        hello(&mut sock_a).await;

        let (reached, release) = barrier.arm(ReplaceStage::BeforeCommit);
        let mut sock_b = connect(&h.ws_url, &s2.access_token).await;
        hello(&mut sock_b).await;
        reached.await.unwrap();

        let path = format!("/v1/devices/{}", s1.device_id);
        let (status, _) =
            http_request(h.addr, "DELETE", &path, Some(&h.caller.access_token), None).await;
        assert_eq!(status, 204);
        release.send(()).unwrap();

        assert_eq!(close_code(&mut sock_a).await, Some(4002));
        assert_eq!(close_code(&mut sock_b).await, Some(4002));
        assert_revoked_in_db(&h, &s1).await;
        assert_revoked_in_db(&h, &s2).await;
    }

    // Case 5: revoke after commit, before frame is sent -> 4012 sent; DB enforcement holds.
    {
        let s1 = issue_credentials(&h.pool, &h.issuer, h.alice).await;
        let s2 = issue_session(&h.pool, &h.issuer, h.alice, s1.device_id).await;
        let mut sock_a = connect(&h.ws_url, &s1.access_token).await;
        hello(&mut sock_a).await;

        let (reached, release) = barrier.arm(ReplaceStage::BeforeSend);
        let mut sock_b = connect(&h.ws_url, &s2.access_token).await;
        reached.await.unwrap();

        let (status, _) = http_request(
            h.addr,
            "POST",
            "/v1/auth/logout",
            Some(&s1.access_token),
            None,
        )
        .await;
        assert_eq!(status, 204);
        release.send(()).unwrap();

        assert_eq!(close_code(&mut sock_a).await, Some(4012));
        assert_revoked_in_db(&h, &s1).await;
        hello(&mut sock_b).await;
        sock_b.close(None).await.unwrap();
    }

    // Case 6: revoke after frame is sent -> 4012 already sent; DB enforcement holds.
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

/// ADR-040 / M3 case 4: chained replacement (A -> B -> C) holds all displaced
/// connections in `closing` so a device revocation closes A, B, and C with 4002.
#[tokio::test]
async fn m3_chained_replacement_revocation_closes_every_displaced_socket() {
    let barrier = ReplaceBarrier::default();
    let h = harness_with_hooks(RegistryKicker::new, None, Some(barrier.hook())).await;

    let s1 = issue_credentials(&h.pool, &h.issuer, h.alice).await;
    let s2 = issue_session(&h.pool, &h.issuer, h.alice, s1.device_id).await;
    let s3 = issue_session(&h.pool, &h.issuer, h.alice, s1.device_id).await;

    let mut sock_a = connect(&h.ws_url, &s1.access_token).await;
    hello(&mut sock_a).await;

    let (reached_a, release_a) = barrier.arm(ReplaceStage::BeforeCommit);
    let mut sock_b = connect(&h.ws_url, &s2.access_token).await;
    hello(&mut sock_b).await;
    reached_a.await.unwrap();

    let (reached_b, release_b) = barrier.arm(ReplaceStage::BeforeCommit);
    let mut sock_c = connect(&h.ws_url, &s3.access_token).await;
    hello(&mut sock_c).await;
    reached_b.await.unwrap();

    let path = format!("/v1/devices/{}", s1.device_id);
    let (status, _) =
        http_request(h.addr, "DELETE", &path, Some(&h.caller.access_token), None).await;
    assert_eq!(status, 204);

    release_a.send(()).unwrap();
    release_b.send(()).unwrap();

    assert_eq!(close_code(&mut sock_a).await, Some(4002));
    assert_eq!(close_code(&mut sock_b).await, Some(4002));
    assert_eq!(close_code(&mut sock_c).await, Some(4002));
    assert_revoked_in_db(&h, &s1).await;
    assert_revoked_in_db(&h, &s2).await;
    assert_revoked_in_db(&h, &s3).await;

    h.shutdown.cancel();
}

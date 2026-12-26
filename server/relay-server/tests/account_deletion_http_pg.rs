#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;
#[allow(dead_code)]
#[path = "common/contact_stops.rs"]
mod common_stops;
#[path = "common/database.rs"]
mod database;

use common_stops::Fixture;
use futures_util::{SinkExt, StreamExt};
use relay_server::{
    infrastructure::postgres::{
        PgUnitOfWork, deletion_jobs::PgDeletionJobs, users::PgUserRepository,
    },
    modules::{auth::PasswordHasherPool, deletion::AccountDeletionService, users::Password},
    transport::{
        http,
        ws::{ConnectionRegistry, kicker::RegistryKicker},
    },
};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};

async fn request_path(
    path: &str,
    address: std::net::SocketAddr,
    token: Option<&str>,
    body: &str,
) -> (u16, String, serde_json::Value) {
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let auth = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    let wire = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(wire.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    let headers = headers.to_ascii_lowercase();
    if path == "/v1/me/deletion" {
        assert!(headers.contains("cache-control: no-store"));
    }
    (
        headers.split_whitespace().nth(1).unwrap().parse().unwrap(),
        headers.clone(),
        serde_json::from_str(body).unwrap_or(serde_json::Value::Null),
    )
}

async fn request(
    address: std::net::SocketAddr,
    token: Option<&str>,
    body: &str,
) -> (u16, String, serde_json::Value) {
    request_path("/v1/me/deletion", address, token, body).await
}

struct Metrics(Option<Arc<tokio::sync::Notify>>);
impl relay_server::modules::deletion::DeletionMetrics for Metrics {
    fn set_open(&self, _: u64, _: u64) {
        if let Some(started) = &self.0 {
            started.notify_one();
        }
    }
    fn batch_failed(&self) {}
}

async fn signed_in(
    fx: &Fixture,
    handle: &str,
) -> (
    relay_domain::UserId,
    relay_server::modules::auth::LoginResult,
) {
    let user = fx.user(handle).await;
    let hash = PasswordHasherPool::new(2)
        .hash(Password::parse("correct-password").unwrap())
        .await
        .unwrap();
    sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2")
        .bind(hash)
        .bind(user.0)
        .execute(&fx.pool)
        .await
        .unwrap();
    let login = fx
        .state(false)
        .auth
        .login(
            relay_server::modules::users::Handle::parse(handle).unwrap(),
            Password::parse("correct-password").unwrap(),
            relay_server::modules::devices::Platform::Ios,
            None,
        )
        .await
        .unwrap();
    (user, login)
}

async fn server(fx: &Fixture, enabled: bool, gate: bool) -> common_stops::ServerHandle {
    server_with_wake(fx, enabled, gate, Arc::new(tokio::sync::Notify::new())).await
}

async fn server_with_wake(
    fx: &Fixture,
    enabled: bool,
    gate: bool,
    wake: Arc<tokio::sync::Notify>,
) -> common_stops::ServerHandle {
    let state = fx.state(false);
    let registry = ConnectionRegistry::default();
    let service = Arc::new(AccountDeletionService {
        auth: state.auth.clone(),
        uow: PgUnitOfWork::new(fx.pool.clone()),
        users: PgUserRepository::new(fx.pool.clone()),
        jobs: PgDeletionJobs(fx.pool.clone()),
        kicker: RegistryKicker::new(registry.clone()),
        wake,
    });
    let ws_state = relay_server::transport::ws::WsState::new(
        Arc::new(relay_server::modules::messaging::MessagingService::new(
            relay_server::infrastructure::postgres::ports::PgMessagingPorts::new(fx.pool.clone()),
        )),
        Arc::new(relay_server::modules::sync::SyncService::new(
            PgUnitOfWork::new(fx.pool.clone()),
            relay_server::infrastructure::postgres::sync::PgSyncRepository,
        )),
        Arc::new(relay_server::modules::receipts::ReceiptsService::new(
            relay_server::infrastructure::postgres::ports::PgReceiptsPorts::new(fx.pool.clone()),
        )),
        Arc::new(relay_server::infrastructure::outbox::InProcessWakeBus::default()),
        registry,
        tokio_util::sync::CancellationToken::new(),
    )
    .with_deletion_gate(gate);
    fx.spawn_router(
        http::account_deletion_router(state.clone(), service, enabled)
            .merge(http::router(state.clone()))
            .merge(relay_server::transport::ws::router(state, ws_state)),
    )
    .await
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
async fn socket(address: std::net::SocketAddr, token: &str, hello: bool) -> Socket {
    let mut req = format!("ws://{address}/v1/ws")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    let (mut socket, _) = connect_async(req).await.unwrap();
    let mut payload = serde_json::json!({"cursor": 0});
    if hello {
        payload["whole_author_parked"] = true.into();
    }
    socket.send(Message::Text(serde_json::json!({"version":1,"type":"sync.hello","request_id":uuid::Uuid::now_v7(),"payload":payload}).to_string().into())).await.unwrap();
    if hello {
        loop {
            if let Message::Text(text) = frame(&mut socket).await {
                let value: serde_json::Value = serde_json::from_str(&text).unwrap();
                if value["type"] == "sync.caught_up" {
                    break;
                }
            }
        }
    }
    socket
}

async fn frame(socket: &mut Socket) -> Message {
    tokio::time::timeout(std::time::Duration::from_secs(30), socket.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

async fn chat(fx: &Fixture, peer_token: &str) -> (common_stops::ServerHandle, uuid::Uuid) {
    let chats = fx.spawn_http(false).await;
    let (status, opened) = common_stops::request(
        chats.address,
        Some(peer_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"deletion_user"}"#,
    )
    .await;
    assert_eq!(status, 201);
    let id = opened["conversation"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    (chats, id)
}

macro_rules! worker {
    ($fx:expr, $metrics:expr) => {
        relay_server::modules::deletion::DeletionWorker {
            uow: PgUnitOfWork::new(($fx).pool.clone()),
            chats: relay_server::infrastructure::postgres::conversations::PgConversationRepository,
            messages: relay_server::infrastructure::postgres::messaging::PgMessageRepository,
            users: PgUserRepository::new(($fx).pool.clone()),
            sync: relay_server::infrastructure::postgres::sync::PgSyncRepository,
            outbox: relay_server::infrastructure::postgres::outbox::PgOutboxWriter,
            devices: relay_server::infrastructure::postgres::devices::PgDeviceRepository::new(
                ($fx).pool.clone(),
            ),
            sessions: relay_server::infrastructure::postgres::auth::PgSessionRepository::new(
                ($fx).pool.clone(),
            ),
            credentials:
                relay_server::infrastructure::postgres::email_codes::PgEmailCodeRepository::new(
                    ($fx).pool.clone(),
                ),
            push: relay_server::infrastructure::postgres::push_attempts::PgRemovalPushAttempts,
            matching:
                relay_server::infrastructure::postgres::deletion_matching::PgRemovalMatching::new(
                    ($fx).pool.clone(),
                ),
            jobs: PgDeletionJobs(($fx).pool.clone()),
            metrics: $metrics,
        }
    };
}

async fn cleanup(fx: &Fixture) {
    let worker = worker!(fx, Arc::new(Metrics(None)));
    worker.run_once(50).await.unwrap();
}

async fn unchanged(fx: &Fixture, user: relay_domain::UserId) {
    let deleted: bool = sqlx::query_scalar("SELECT deleted_at IS NOT NULL FROM users WHERE id=$1")
        .bind(user.0)
        .fetch_one(&fx.pool)
        .await
        .unwrap();
    assert!(!deleted);
    let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM deletion_jobs WHERE user_id=$1")
        .bind(user.0)
        .fetch_one(&fx.pool)
        .await
        .unwrap();
    assert_eq!(jobs, 0);
}

const PASSWORD: &str = r#"{"password":"correct-password"}"#;

#[tokio::test]
async fn a_deletion_wakes_the_running_worker() {
    let fx = Fixture::start().await;
    let (user, login) = signed_in(&fx, "deletion_user").await;
    let wake = Arc::new(tokio::sync::Notify::new());
    let started = Arc::new(tokio::sync::Notify::new());
    let on = server_with_wake(&fx, true, true, wake.clone()).await;
    let cancel = tokio_util::sync::CancellationToken::new();
    let worker = worker!(&fx, Arc::new(Metrics(Some(started.clone()))));
    let task = tokio::spawn(worker.run_with_wake(cancel.clone(), wake));
    tokio::time::timeout(std::time::Duration::from_secs(30), started.notified())
        .await
        .expect("worker startup pass must finish");
    assert_eq!(
        request(on.address, Some(&login.access_token), PASSWORD)
            .await
            .0,
        200
    );
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            let finished = sqlx::query(
                "SELECT 1 FROM deletion_jobs WHERE user_id=$1 AND finished_at IS NOT NULL",
            )
            .bind(user.0)
            .fetch_optional(&fx.pool)
            .await
            .unwrap();
            if finished.is_some() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("worker must finish the deletion job after being notified");
    cancel.cancel();
    task.await.unwrap();
    on.stop().await;
}

#[tokio::test]
async fn disabled_deletion_is_unavailable() {
    let fx = Fixture::start().await;
    let (user, login) = signed_in(&fx, "deletion_user").await;
    let jobs = PgDeletionJobs(fx.pool.clone());
    assert!(
        !relay_server::bootstrap::deletion_gate_at_start(&jobs, false)
            .await
            .unwrap()
    );
    assert!(
        relay_server::bootstrap::deletion_gate_at_start(&jobs, true)
            .await
            .unwrap()
    );
    let off = server(&fx, false, false).await;
    let unavailable = request(off.address, Some(&login.access_token), "{").await;
    assert_eq!(unavailable.0, 403);
    assert_eq!(unavailable.2["code"], "deletion_unavailable");
    unchanged(&fx, user).await;
    off.stop().await;
}

#[tokio::test]
async fn refusals_leave_account_and_jobs_unchanged() {
    let fx = Fixture::start().await;
    let (user, login) = signed_in(&fx, "deletion_user").await;
    let limited = fx.user("limited_user").await;
    let (limited_token, _) = fx.bearer(limited).await;
    let on = server(&fx, true, true).await;
    assert_eq!(request(on.address, None, "{}").await.0, 401);
    for _ in 0..5 {
        assert_eq!(request(on.address, Some(&limited_token), "{").await.0, 400);
    }
    let limited_reply = request(on.address, Some(&limited_token), "{").await;
    assert_eq!(limited_reply.0, 429);
    assert!(limited_reply.1.contains("retry-after:"));
    assert_eq!(limited_reply.2["code"], "rate_limited");
    assert_eq!(
        request(on.address, Some(&login.access_token), "{").await.0,
        400
    );
    let wrong = request(
        on.address,
        Some(&login.access_token),
        r#"{"password":"wrong-password"}"#,
    )
    .await;
    assert_eq!(
        (wrong.0, wrong.2["code"].as_str()),
        (401, Some("invalid_credentials"))
    );
    unchanged(&fx, user).await;
    unchanged(&fx, limited).await;
    on.stop().await;
}

#[tokio::test]
async fn deletion_locks_account_and_frees_identity() {
    let fx = Fixture::start().await;
    let (user, login) = signed_in(&fx, "deletion_user").await;
    let token = login.access_token.clone();
    let auth = fx.state(false).auth;
    let on = server(&fx, true, true).await;
    let reply = request(on.address, Some(&token), PASSWORD).await;
    assert_eq!(reply.0, 200);
    assert_eq!(
        reply.2,
        serde_json::from_str::<serde_json::Value>(include_str!(
            "../../../docs/protocol/fixtures/http/account_deletion_deleted.json"
        ))
        .unwrap()
    );
    assert_eq!(request(on.address, Some(&token), "{}").await.0, 401);
    assert!(auth.refresh(&login.refresh_token).await.is_err());
    assert!(
        auth.login(
            relay_server::modules::users::Handle::parse("deletion_user").unwrap(),
            Password::parse("correct-password").unwrap(),
            relay_server::modules::devices::Platform::Ios,
            None,
        )
        .await
        .is_err()
    );
    auth.register(
        relay_server::modules::users::Handle::parse("deletion_user").unwrap(),
        relay_server::modules::users::Email::parse("deletion_user@example.com").unwrap(),
        Password::parse("correct-password").unwrap(),
    )
    .await
    .unwrap();
    let new_user: uuid::Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind("deletion_user@example.com")
        .fetch_one(&fx.pool)
        .await
        .unwrap();
    assert_ne!(new_user, user.0);
    let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM deletion_jobs WHERE user_id = $1")
        .bind(user.0)
        .fetch_one(&fx.pool)
        .await
        .unwrap();
    assert_eq!(jobs, 1);
    on.stop().await;
}

#[tokio::test]
async fn simultaneous_deletions_create_one_job() {
    let fx = Fixture::start().await;
    let (racer, login) = signed_in(&fx, "race_user").await;
    let race_token = login.access_token;
    let on = server(&fx, true, true).await;
    let (a, b) = tokio::join!(
        request(on.address, Some(&race_token), PASSWORD),
        request(on.address, Some(&race_token), PASSWORD),
    );
    let mut statuses = [a.0, b.0];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 401]);
    let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM deletion_jobs WHERE user_id = $1")
        .bind(racer.0)
        .fetch_one(&fx.pool)
        .await
        .unwrap();
    assert_eq!(jobs, 1);
    on.stop().await;
}

#[tokio::test]
async fn password_reset_racing_deletion_has_one_winner() {
    let fx = Fixture::start().await;
    let (reset_user, login) = signed_in(&fx, "reset_racer").await;
    let reset_token = login.access_token;
    let on = server(&fx, true, true).await;
    let code = relay_server::modules::auth::EmailCode::parse("123456").unwrap();
    let code_hash = PasswordHasherPool::new(2).hash_code(&code).await.unwrap();
    sqlx::query("INSERT INTO email_codes (id,user_id,purpose,code_hash,expires_at) VALUES ($1,$2,'reset_password',$3,now()+interval '15 minutes')")
        .bind(uuid::Uuid::now_v7()).bind(reset_user.0).bind(code_hash).execute(&fx.pool).await.unwrap();
    let (reset_delete, reset_result) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(request(on.address, Some(&reset_token), r#"{"password":"correct-password"}"#),
            request_path("/v1/auth/password-reset/confirm", on.address, None, r#"{"email":"reset_racer@example.com","code":"123456","new_password":"replacement-password"}"#))
    }).await.unwrap();
    assert!(matches!(
        (reset_delete.0, reset_result.0),
        (200, 400 | 401) | (401, 204)
    ));
    on.stop().await;
}

#[tokio::test]
async fn deletion_closes_owner_socket_and_peer_cannot_send() {
    let fx = Fixture::start().await;
    let (_, login) = signed_in(&fx, "deletion_user").await;
    let peer = fx.user("deletion_peer").await;
    let (peer_token, _) = fx.bearer(peer).await;
    let (chats, chat) = chat(&fx, &peer_token).await;
    let on = server(&fx, true, true).await;
    let mut owner_socket = socket(on.address, &login.access_token, true).await;
    let mut peer_socket = socket(on.address, &peer_token, true).await;
    assert_eq!(
        request(on.address, Some(&login.access_token), PASSWORD)
            .await
            .0,
        200
    );
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while let Some(Ok(frame)) = owner_socket.next().await {
            if matches!(frame, Message::Close(_)) {
                return;
            }
        }
        panic!("owner socket ended without a close frame");
    })
    .await
    .unwrap();
    let after_id = uuid::Uuid::now_v7();
    let after_client_id = uuid::Uuid::now_v7();
    peer_socket
        .send(Message::Text(
            serde_json::json!({
                "version": 1, "type": "message.send", "request_id": after_id,
                "payload": {"client_message_id": after_client_id, "conversation_id": chat,
                            "content_type": "text/plain", "body": "after deletion"}
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            match peer_socket.next().await.unwrap().unwrap() {
                Message::Text(text) => {
                    let frame: serde_json::Value = serde_json::from_str(&text).unwrap();
                    if frame["request_id"] == after_id.to_string() {
                        assert_eq!(frame["type"], "error");
                        break;
                    }
                }
                Message::Close(_) => panic!("peer socket closed"),
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    let accepted: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE client_message_id = $1")
            .bind(after_client_id)
            .fetch_one(&fx.pool)
            .await
            .unwrap();
    assert_eq!(accepted, 0);
    peer_socket
        .send(Message::Ping(vec![7].into()))
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            match peer_socket.next().await.unwrap().unwrap() {
                Message::Pong(payload) if payload.as_ref() == [7] => break,
                Message::Close(_) => panic!("peer socket closed"),
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    chats.stop().await;
    on.stop().await;
}

#[tokio::test]
async fn send_racing_deletion_is_refused_or_parked_and_never_readable() {
    let fx = Fixture::start().await;
    let (_, login) = signed_in(&fx, "deletion_user").await;
    let peer = fx.user("deletion_peer").await;
    let (peer_token, _) = fx.bearer(peer).await;
    let (chats, chat) = chat(&fx, &peer_token).await;
    let on = server(&fx, true, true).await;
    let mut owner_socket = socket(on.address, &login.access_token, true).await;
    let client_id = uuid::Uuid::now_v7();
    let request_id = uuid::Uuid::now_v7();
    let message = serde_json::json!({"version":1,"type":"message.send","request_id":request_id,"payload":{"client_message_id":client_id,"conversation_id":chat,"content_type":"text/plain","body":"concurrent send"}});
    // The peer's connection stays open, so its message always gets an answer.
    let mut peer_socket = socket(on.address, &peer_token, true).await;
    let peer_client_id = uuid::Uuid::now_v7();
    let peer_request_id = uuid::Uuid::now_v7();
    let peer_message = serde_json::json!({"version":1,"type":"message.send","request_id":peer_request_id,"payload":{"client_message_id":peer_client_id,"conversation_id":chat,"content_type":"text/plain","body":"peer send"}});
    let (reply, sent, peer_sent) =
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            tokio::join!(
                request(on.address, Some(&login.access_token), PASSWORD),
                owner_socket.send(Message::Text(message.to_string().into())),
                peer_socket.send(Message::Text(peer_message.to_string().into()))
            )
        })
        .await
        .unwrap();
    sent.unwrap();
    peer_sent.unwrap();
    let peer_answer = loop {
        let Message::Text(text) = frame(&mut peer_socket).await else {
            continue;
        };
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        if value["request_id"] == peer_request_id.to_string() {
            break value["type"].as_str().unwrap().to_owned();
        }
    };
    let peer_stored: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE client_message_id=$1")
            .bind(peer_client_id)
            .fetch_one(&fx.pool)
            .await
            .unwrap();
    match peer_answer.as_str() {
        "message.accepted" => assert_eq!(peer_stored, 1),
        "error" => assert_eq!(peer_stored, 0),
        other => panic!("unexpected send response: {other}"),
    }
    assert_eq!(reply.0, 200);
    let mut answer = None;
    loop {
        match frame(&mut owner_socket).await {
            Message::Close(_) => break,
            Message::Text(text) => {
                let value: serde_json::Value = serde_json::from_str(&text).unwrap();
                if value["request_id"] == request_id.to_string() {
                    assert!(answer.is_none());
                    answer = Some(value["type"].as_str().unwrap().to_owned());
                }
            }
            _ => {}
        }
    }
    let stored: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE client_message_id=$1")
            .bind(client_id)
            .fetch_one(&fx.pool)
            .await
            .unwrap();
    // The exact orders are proved with locks in account_deletion_pg.rs.
    match answer.as_deref() {
        Some("message.accepted") => assert_eq!(stored, 1),
        Some("error") => assert_eq!(stored, 0),
        None => assert!(stored <= 1),
        Some(other) => panic!("unexpected send response: {other}"),
    }
    let (status, history) = common_stops::request(
        chats.address,
        Some(&peer_token),
        "GET",
        &format!("/v1/conversations/{chat}/messages"),
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert!(!history.to_string().contains("concurrent send"));
    cleanup(&fx).await;
    let parked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages WHERE client_message_id=$1 AND parked_at IS NOT NULL",
    )
    .bind(client_id)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    assert_eq!(parked, stored);
    let (status, history) = common_stops::request(
        chats.address,
        Some(&peer_token),
        "GET",
        &format!("/v1/conversations/{chat}/messages"),
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert!(!history.to_string().contains("concurrent send"));
    chats.stop().await;
    on.stop().await;
}

#[tokio::test]
async fn cleanup_parks_history_and_notifies_peer_once() {
    let fx = Fixture::start().await;
    let (user, login) = signed_in(&fx, "deletion_user").await;
    let peer = fx.user("deletion_peer").await;
    let (peer_token, _) = fx.bearer(peer).await;
    let (chats, chat) = chat(&fx, &peer_token).await;
    let messaging = relay_server::modules::messaging::MessagingService::new(
        relay_server::infrastructure::postgres::ports::PgMessagingPorts::new(fx.pool.clone()),
    );
    messaging
        .send(
            user,
            login.device_id,
            relay_server::modules::messaging::SendCommand {
                conversation_id: relay_domain::ConversationId(chat),
                client_message_id: relay_domain::ClientMessageId(uuid::Uuid::now_v7()),
                content_type: relay_server::modules::messaging::ContentType::TextPlain,
                body: relay_server::modules::messaging::MessageBody::new(
                    "secret before deletion".into(),
                )
                .unwrap(),
            },
        )
        .await
        .unwrap();
    let on = server(&fx, true, true).await;
    assert_eq!(
        request(on.address, Some(&login.access_token), PASSWORD)
            .await
            .0,
        200
    );
    cleanup(&fx).await;
    let unfinished: i64 =
        sqlx::query_scalar("SELECT count(*) FROM deletion_jobs WHERE finished_at IS NULL")
            .fetch_one(&fx.pool)
            .await
            .unwrap();
    assert_eq!(unfinished, 0);
    let (status, list) = common_stops::request(
        chats.address,
        Some(&peer_token),
        "GET",
        "/v1/conversations",
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(list["conversations"][0]["peer"]["deleted"], true);
    let (status, history) = common_stops::request(
        chats.address,
        Some(&peer_token),
        "GET",
        &format!("/v1/conversations/{chat}/messages"),
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert!(!history.to_string().contains("secret before deletion"));
    assert_eq!(history["messages"][0]["parked"], true);
    let notices: i64 = sqlx::query_scalar("SELECT count(*) FROM user_events WHERE user_id=$1 AND actor_id=$2 AND conversation_id=$3 AND event_type='message.parked' AND message_id IS NULL")
        .bind(peer.0).bind(user.0).bind(chat).fetch_one(&fx.pool).await.unwrap();
    assert_eq!(notices, 1);
    chats.stop().await;
    on.stop().await;
}

#[tokio::test]
async fn restart_with_deletion_disabled_still_requires_capability() {
    let fx = Fixture::start().await;
    let (_, login) = signed_in(&fx, "deletion_user").await;
    let peer = fx.user("deletion_peer").await;
    let (peer_token, _) = fx.bearer(peer).await;
    let on = server(&fx, true, true).await;
    assert_eq!(
        request(on.address, Some(&login.access_token), PASSWORD)
            .await
            .0,
        200
    );
    on.stop().await;
    let jobs = PgDeletionJobs(fx.pool.clone());
    let gate = relay_server::bootstrap::deletion_gate_at_start(&jobs, false)
        .await
        .unwrap();
    assert!(gate);
    let restart = server(&fx, false, gate).await;
    let mut old_socket = socket(restart.address, &peer_token, false).await;
    let Message::Text(text) = frame(&mut old_socket).await else {
        panic!("expected unsupported version error");
    };
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["payload"]["code"],
        "unsupported_version"
    );
    let close = frame(&mut old_socket).await;
    assert!(matches!(close, Message::Close(Some(frame)) if u16::from(frame.code) == 4003));
    restart.stop().await;
}

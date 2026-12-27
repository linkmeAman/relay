#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Table-driven per-operation authorization matrix for SEC-014, SEC-015, SEC-016 and TST-018.
//!
//! Every conversation-scoped HTTP route and both WebSocket operations are exercised with a
//! member, a non-member, a revoked device and a deleted user. The non-member rows also cover
//! requests a client UI would never send (a known conversation id, another user's device id).
//! The Memes routes are exercised with every kind of caller of ADR-069.

#[path = "common/database.rs"]
mod database;

mod common;
#[path = "common/taste_meeting.rs"]
mod taste_meeting;

use std::{sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{ConversationId, DeviceId, SessionId, UserId, UuidV7Generator};
use relay_server::{
    config::{DatabaseConfig, MatchingAccess},
    infrastructure::{
        outbox::InProcessWakeBus,
        postgres::{
            self, PgUnitOfWork,
            conversations::PgConversationRepository,
            messaging::PgMessageRepository,
            outbox::PgOutboxWriter,
            ports::{PgAuthPorts, PgMessagingPorts, PgReceiptsPorts},
            sync::PgSyncRepository,
            taste::PgTasteRepository,
            users::PgUserRepository,
        },
    },
    modules::{
        auth::{
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, PasswordHasherPool, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
            hash_token,
        },
        conversations::{
            ContactStopsService, ConversationApi, ConversationHttpService, ConversationsService,
        },
        messaging::{ContentType, MessageBody, MessagingService, SendCommand},
        receipts::ReceiptsService,
        sync::SyncService,
        taste::{AdultAnswer, JoinOutcome, PictureService, Profile as TasteProfile, TasteService},
        users::{Handle, UserService},
    },
    transport::{
        http::{self, state::AppState},
        ws::{ConnectionRegistry, WsState, kicker::RegistryKicker},
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;

use time::OffsetDateTime;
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

async fn issue_token(pool: &PgPool, keys: &TokenKeyring, user: UserId) -> (String, DeviceId) {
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
    (access, device)
}

fn json_code(body: &str) -> String {
    serde_json::from_str::<Value>(body).unwrap()["code"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn http_request(
    address: std::net::SocketAddr,
    token: Option<&str>,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, String) {
    let authorization = token
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let wire = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{authorization}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(60)))
            .unwrap();
        stream.write_all(wire.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        let status = headers.split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, body.to_owned())
    })
    .await
    .unwrap()
}

async fn connect_ws(
    url: &str,
    bearer: Option<&str>,
) -> Result<WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>, WsError> {
    let mut req = url.into_client_request().unwrap();
    if let Some(token) = bearer {
        req.headers_mut().insert(
            "Authorization",
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );
    }
    connect_async(req).await.map(|(stream, _)| stream)
}

async fn upgrade_status(url: &str, token: &str) -> u16 {
    match connect_ws(url, Some(token)).await {
        Err(WsError::Http(response)) => response.status().as_u16(),
        Ok(_) | Err(_) => 0,
    }
}

async fn send_frame(ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>, frame: Value) {
    ws.send(Message::Text(frame.to_string().into()))
        .await
        .unwrap();
}

async fn recv_json(ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>) -> Value {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match ws.next().await.unwrap().unwrap() {
                Message::Text(text) => return serde_json::from_str(&text).unwrap(),
                Message::Ping(_) | Message::Pong(_) => continue,
                other => {
                    assert_eq!(other, Message::Text(Default::default()));
                    continue;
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

async fn send_message(
    ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
    conversation: ConversationId,
    body: &str,
) -> Value {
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
                "body": body
            }
        }),
    )
    .await;
    recv_of_type(ws, "message.accepted").await
}

#[tokio::test]
async fn authz_matrix_conversation_membership_per_operation_authorization_per_operation_server_authorization()
 {
    let (_container, db_url) = database::start().await;
    let db_config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();

    let alice = insert_user(&pool, "alice").await;
    let _bob = insert_user(&pool, "bob").await;
    let _report_peer = insert_user(&pool, "report_matrix_peer").await;
    let reporter = insert_user(&pool, "report_matrix_owner").await;
    let outsider = insert_user(&pool, "outsider").await;
    let revoked_user = insert_user(&pool, "revoked_user").await;
    let deleted_user = insert_user(&pool, "deleted_user").await;

    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new(
        "authz-test".into(),
        vec![("authz-test".into(), pair.secret.clone())],
    )
    .unwrap();
    let auth_keys = TokenKeyring::new(
        "authz-test".into(),
        vec![("authz-test".into(), pair.secret)],
    )
    .unwrap();
    let (alice_token, alice_device) = issue_token(&pool, &keys, alice).await;
    let (reporter_token, _) = issue_token(&pool, &keys, reporter).await;
    let (alice_spare_token, alice_spare) = issue_token(&pool, &keys, alice).await;
    let (outsider_token, _) = issue_token(&pool, &keys, outsider).await;
    let (revoked_token, revoked_device) = issue_token(&pool, &keys, revoked_user).await;
    let (deleted_token, _) = issue_token(&pool, &keys, deleted_user).await;
    sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
        .bind(revoked_device.0)
        .execute(&pool)
        .await
        .unwrap();
    common::delete_user(&pool, deleted_user).await.unwrap();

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
    let (conversation, created) = conversations
        .open_direct_by_handle(alice, Handle::parse("bob").unwrap())
        .await
        .unwrap();
    assert!(created);
    assert_eq!(
        conversations
            .open_direct_by_handle(alice, Handle::parse("bob").unwrap())
            .await
            .unwrap()
            .0
            .id,
        conversation.id
    );
    let (report_chat, _) = conversations
        .open_direct_by_handle(reporter, Handle::parse("report_matrix_peer").unwrap())
        .await
        .unwrap();
    let stops = Arc::new(ContactStopsService::new(
        uow.clone(),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow.clone(), PgSyncRepository),
        PgOutboxWriter,
    ));
    let messaging = Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone())));
    messaging
        .send(
            alice,
            alice_device,
            SendCommand {
                conversation_id: conversation.id,
                client_message_id: relay_domain::ClientMessageId(Uuid::now_v7()),
                content_type: ContentType::TextPlain,
                body: MessageBody::new("members only".into()).unwrap(),
            },
        )
        .await
        .unwrap();

    let wake_bus = Arc::new(InProcessWakeBus::default());
    let cancel = CancellationToken::new();
    let ws_state = WsState::new(
        messaging.clone(),
        Arc::new(SyncService::new(uow, PgSyncRepository)),
        Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone()))),
        Arc::clone(&wake_bus),
        registry.clone(),
        cancel.clone(),
    );
    let mut state = AppState::new(Arc::clone(&auth));
    state.contact_stops_enabled = true;
    let deletion = Arc::new(relay_server::modules::deletion::AccountDeletionService {
        auth: auth.clone(),
        uow: PgUnitOfWork::new(pool.clone()),
        users: PgUserRepository::new(pool.clone()),
        jobs: postgres::deletion_jobs::PgDeletionJobs(pool.clone()),
        kicker: RegistryKicker::new(registry),
        wake: Arc::new(tokio::sync::Notify::new()),
    });
    let router = http::apply_matching_gate(
        http::router_with_chat(state.clone(), Arc::clone(&conversations), ws_state.clone())
            .merge(http::account_deletion_router(
                state.clone(),
                deletion,
                false,
            ))
            .merge(http::contact_stops_router(state.clone(), stops)),
        state,
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(http::serve(listener, router, cancel.clone()));

    // Member rows: every conversation-scoped operation succeeds for a participant.
    let history_path = format!("/v1/conversations/{}/messages", conversation.id);
    let single_path = format!("/v1/conversations/{}", conversation.id);
    let report_path = format!("/v1/conversations/{}/report", report_chat.id);
    for (method, path, body, status) in [
        (
            "POST",
            "/v1/conversations/direct",
            r#"{"handle":"bob"}"#,
            200,
        ),
        ("GET", "/v1/conversations", "", 200),
        ("GET", history_path.as_str(), "", 200),
        ("GET", single_path.as_str(), "", 200),
        ("GET", "/v1/devices", "", 200),
    ] {
        let (actual, response) =
            http_request(address, Some(&alice_token), method, path, body).await;
        assert_eq!(actual, status, "member {method} {path}: {response}");
    }
    let (_, list) = http_request(address, Some(&alice_token), "GET", "/v1/conversations", "").await;
    assert!(list.contains(&conversation.id.0.to_string()));
    let (_, history) = http_request(address, Some(&alice_token), "GET", &history_path, "").await;
    assert!(history.contains("members only"));

    let (unknown_status, unknown_body) = http_request(
        address,
        Some(&alice_token),
        "GET",
        &format!("/v1/conversations/{}", Uuid::nil()),
        "",
    )
    .await;
    let (outsider_status, outsider_body) =
        http_request(address, Some(&outsider_token), "GET", &single_path, "").await;
    assert_eq!((unknown_status, outsider_status), (404, 404));
    assert_eq!(unknown_body, outsider_body);

    let (status, body) = http_request(
        address,
        Some(&reporter_token),
        "POST",
        &report_path,
        r#"{"reason":"spam"}"#,
    )
    .await;
    assert_eq!(status, 200, "member report: {body}");

    // Non-member rows: membership is re-checked even for ids a hidden UI would never send.
    let (status, body) = http_request(
        address,
        Some(&outsider_token),
        "POST",
        &report_path,
        r#"{"reason":"spam"}"#,
    )
    .await;
    assert_eq!(status, 404);
    assert_eq!(json_code(&body), "not_found");
    let (status, body) =
        http_request(address, Some(&outsider_token), "GET", &history_path, "").await;
    assert_eq!(status, 404, "outsider history: {body}");
    assert_eq!(json_code(&body), "not_found");
    let (status, body) = http_request(
        address,
        Some(&outsider_token),
        "GET",
        "/v1/conversations",
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert!(
        !body.contains(&conversation.id.0.to_string()),
        "outsider list: {body}"
    );
    let (status, body) = http_request(
        address,
        Some(&outsider_token),
        "DELETE",
        &format!("/v1/devices/{}", alice_spare.0),
        "",
    )
    .await;
    assert_eq!(status, 404, "outsider revoke: {body}");
    assert_eq!(json_code(&body), "not_found");
    let (status, body) =
        http_request(address, Some(&outsider_token), "GET", "/v1/devices", "").await;
    assert_eq!(status, 200);
    assert!(
        !body.contains(&alice_device.0.to_string()),
        "outsider devices: {body}"
    );
    let (status, body) = http_request(
        address,
        Some(&outsider_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"bob"}"#,
    )
    .await;
    // Opening is scoped to the caller: it creates the caller's own pair, never reveals another.
    assert_eq!(status, 201);
    assert_ne!(
        serde_json::from_str::<Value>(&body).unwrap()["conversation"]["id"],
        json!(conversation.id)
    );

    // Revoked-device and deleted-user rows: session authorization rejects every operation.
    let operations = [
        ("GET", "/v1/matching/status", ""),
        ("GET", "/v1/matching/not-yet", ""),
        ("POST", "/v1/conversations/direct", r#"{"handle":"bob"}"#),
        ("GET", "/v1/conversations", ""),
        ("GET", history_path.as_str(), ""),
        ("GET", single_path.as_str(), ""),
        ("POST", report_path.as_str(), r#"{"reason":"spam"}"#),
        ("GET", "/v1/devices", ""),
        ("POST", "/v1/me/deletion", "{}"),
        ("DELETE", &format!("/v1/devices/{}", alice_spare.0), ""),
    ];
    for (case, token) in [
        ("revoked_device", revoked_token.as_str()),
        ("deleted_user", deleted_token.as_str()),
    ] {
        for (method, path, body) in operations {
            let (status, response) = http_request(address, Some(token), method, path, body).await;
            assert_eq!(status, 401, "{case} {method} {path}: {response}");
            assert_eq!(json_code(&response), "unauthorized");
        }
    }

    // WebSocket rows: revoked and deleted sessions cannot upgrade.
    let ws_url = format!("ws://{address}/v1/ws");
    for (case, token) in [
        ("revoked_device", revoked_token.as_str()),
        ("deleted_user", deleted_token.as_str()),
    ] {
        assert_eq!(upgrade_status(&ws_url, token).await, 401, "{case}");
    }

    // A non-member can open a socket, but sync and send stay scoped to their own membership.
    let mut outsider_ws = connect_ws(&ws_url, Some(&outsider_token)).await.unwrap();
    send_frame(
        &mut outsider_ws,
        json!({
            "version": 1,
            "type": "sync.hello",
            "request_id": Uuid::now_v7(),
            "payload": { "cursor": 0 }
        }),
    )
    .await;
    // The outsider's own direct open above produced one event; sync must never page the
    // conversation they are not a member of.
    let mut saw_own_event = false;
    let caught_up = loop {
        let frame = recv_json(&mut outsider_ws).await;
        if frame["type"] == "event" {
            saw_own_event = true;
            assert_ne!(frame["payload"]["conversation_id"], json!(conversation.id));
            continue;
        }
        assert_eq!(frame["type"], "sync.caught_up");
        break frame;
    };
    assert!(
        saw_own_event,
        "the outsider's own conversation event is visible"
    );
    assert_eq!(caught_up["payload"]["head"], 1);
    let forbidden = send_frame_expecting_error(&mut outsider_ws, conversation.id).await;
    assert_eq!(forbidden["payload"]["code"], "forbidden");
    // SEC-014, SEC-015: non-member conversation.read is also forbidden without updating state.
    let read_req = Uuid::now_v7();
    send_frame(
        &mut outsider_ws,
        json!({
            "version": 1,
            "type": "conversation.read",
            "request_id": read_req,
            "payload": { "conversation_id": conversation.id, "last_read_sequence": 1 }
        }),
    )
    .await;
    let read_forbidden = recv_of_type(&mut outsider_ws, "error").await;
    assert_eq!(read_forbidden["request_id"], read_req.to_string());
    assert_eq!(read_forbidden["payload"]["code"], "forbidden");
    let stored: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE conversation_id = $1")
            .bind(conversation.id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored, 1, "forbidden send must not persist a message");

    // Member rows over the same operations succeed, including sync.ack and conversation.read.
    let mut alice_ws = connect_ws(&ws_url, Some(&alice_token)).await.unwrap();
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
    let alice_caught_up = recv_of_type(&mut alice_ws, "sync.caught_up").await;
    assert_eq!(alice_caught_up["payload"]["head"], 2);
    let accepted = send_message(&mut alice_ws, conversation.id, "second").await;
    assert_eq!(
        accepted["payload"]["conversation_id"],
        conversation.id.0.to_string()
    );
    assert_eq!(accepted["payload"]["sequence_number"], 2);
    send_frame(
        &mut alice_ws,
        json!({
            "version": 1,
            "type": "sync.ack",
            "request_id": Uuid::now_v7(),
            "payload": { "cursor": 2 }
        }),
    )
    .await;
    send_frame(
        &mut alice_ws,
        json!({
            "version": 1,
            "type": "conversation.read",
            "request_id": Uuid::now_v7(),
            "payload": { "conversation_id": conversation.id, "last_read_sequence": 2 }
        }),
    )
    .await;
    let third = send_message(&mut alice_ws, conversation.id, "third").await;
    assert_eq!(third["payload"]["sequence_number"], 3);

    // Live-socket receipt operations refuse a revoked device and a deleted user with 4002 (SEC-015).
    let live_revoked_user = insert_user(&pool, "live_revoked_authz").await;
    let live_deleted_user = insert_user(&pool, "live_deleted_authz").await;
    let (live_revoked_token, live_revoked_dev) = issue_token(&pool, &keys, live_revoked_user).await;
    let (live_deleted_token, _) = issue_token(&pool, &keys, live_deleted_user).await;
    for (op, token, revoke_dev_id, delete_user_id) in [
        (
            "sync.ack",
            live_revoked_token.as_str(),
            Some(live_revoked_dev),
            None,
        ),
        (
            "conversation.read",
            live_deleted_token.as_str(),
            None,
            Some(live_deleted_user),
        ),
    ] {
        let mut ws = connect_ws(&ws_url, Some(token)).await.unwrap();
        if let Some(dev_id) = revoke_dev_id {
            sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
                .bind(dev_id.0)
                .execute(&pool)
                .await
                .unwrap();
        }
        if let Some(user_id) = delete_user_id {
            common::delete_user(&pool, user_id).await.unwrap();
        }
        let payload = if op == "sync.ack" {
            json!({ "cursor": 0 })
        } else {
            json!({ "conversation_id": conversation.id, "last_read_sequence": 1 })
        };
        send_frame(
            &mut ws,
            json!({
                "version": 1,
                "type": op,
                "request_id": Uuid::now_v7(),
                "payload": payload
            }),
        )
        .await;
        let close = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(Some(frame)))) => break Some(u16::from(frame.code)),
                    Some(Ok(_)) => continue,
                    _ => break None,
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(close, Some(4002), "{op}");
    }

    // A member can revoke their own device; the foreign-device row above proved nobody else can.
    let (status, _) = http_request(
        address,
        Some(&alice_spare_token),
        "DELETE",
        &format!("/v1/devices/{}", alice_spare.0),
        "",
    )
    .await;
    assert_eq!(status, 204);

    outsider_ws.close(None).await.unwrap();
    alice_ws.close(None).await.unwrap();
    cancel.cancel();
    ws_state.shutdown().await;
    server.await.unwrap().unwrap();
    pool.close().await;
}

async fn send_frame_expecting_error(
    ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
    conversation: ConversationId,
) -> Value {
    send_frame(
        ws,
        json!({
            "version": 1,
            "type": "message.send",
            "request_id": Uuid::now_v7(),
            "payload": {
                "client_message_id": Uuid::now_v7(),
                "conversation_id": conversation,
                "content_type": "text/plain",
                "body": "not a member"
            }
        }),
    )
    .await;
    recv_of_type(ws, "error").await
}

#[tokio::test]
async fn authz_matrix_matching_routes_per_operation() {
    let (_container, db_url) = database::start().await;
    let db_config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let matching_pool = postgres::connect_matching_pool(&db_config).await.unwrap();

    let listed = insert_user(&pool, "taste_listed").await;
    let unlisted = insert_user(&pool, "taste_unlisted").await;
    let removed = insert_user(&pool, "taste_removed").await;
    let revoked = insert_user(&pool, "taste_revoked").await;
    let deleted = insert_user(&pool, "taste_deleted").await;
    let third = insert_user(&pool, "taste_third").await;
    let fourth = insert_user(&pool, "taste_fourth").await;

    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new(
        "authz-matching".into(),
        vec![("authz-matching".into(), pair.secret.clone())],
    )
    .unwrap();
    let auth_keys = TokenKeyring::new(
        "authz-matching".into(),
        vec![("authz-matching".into(), pair.secret)],
    )
    .unwrap();
    let (listed_token, _) = issue_token(&pool, &keys, listed).await;
    let (unlisted_token, _) = issue_token(&pool, &keys, unlisted).await;
    let (removed_token, _) = issue_token(&pool, &keys, removed).await;
    let (revoked_token, revoked_device) = issue_token(&pool, &keys, revoked).await;
    let (deleted_token, _) = issue_token(&pool, &keys, deleted).await;
    sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
        .bind(revoked_device.0)
        .execute(&pool)
        .await
        .unwrap();
    common::delete_user(&pool, deleted).await.unwrap();

    let taste = Arc::new(TasteService::new(
        PgUnitOfWork::new(matching_pool.clone()),
        PgTasteRepository,
        PgConversationRepository,
        UserService::new(PgUserRepository::new(matching_pool.clone())),
        UuidV7Generator,
    ));
    let sample_profile = TasteProfile {
        nickname: "member".into(),
        city: "berlin".into(),
        language: "en".into(),
        intent: "open".into(),
        humour_tags: vec!["dry".into()],
    };
    let JoinOutcome::Joined(listed_member) = taste
        .join(
            listed,
            None,
            AdultAnswer::Confirmed,
            "1",
            true,
            sample_profile.clone(),
        )
        .await
        .unwrap()
    else {
        panic!("expected listed user to join");
    };
    let JoinOutcome::Joined(removed_member) = taste
        .join(
            removed,
            None,
            AdultAnswer::Confirmed,
            "1",
            false,
            sample_profile,
        )
        .await
        .unwrap()
    else {
        panic!("expected removed user to join");
    };

    let card_id = taste_meeting::card(&pool, 1, 7, "image/webp", b"picture", false).await;
    let introduction = taste_meeting::introduce(
        &pool,
        1,
        [(listed, listed_member.id), (removed, removed_member.id)].map(|(user, id)| {
            taste_meeting::Member {
                user,
                id,
                nickname: "member",
            }
        }),
        &[card_id],
    )
    .await;
    let foreign_introduction = taste_meeting::introduce(
        &pool,
        2,
        [
            taste_meeting::member(&pool, third, "third").await,
            taste_meeting::member(&pool, fourth, "fourth").await,
        ],
        &[card_id],
    )
    .await;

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
    let cancel = CancellationToken::new();

    let spawn_with_matching = |enabled: bool, own: &str| {
        let mut state = AppState::new(Arc::clone(&auth)).with_taste(taste.clone());
        state.matching = MatchingAccess::from_env(|key| match key {
            "RELAY_MATCHING" => Some(enabled.to_string()),
            "RELAY_MATCHING_OWN_ACCOUNTS" => Some(own.to_owned()),
            _ => None,
        })
        .unwrap();
        let introductions = taste_meeting::introductions(&matching_pool, state.matching.clone());
        state = state.with_introductions(introductions.clone());
        let mut app = http::router(state.clone());
        if enabled {
            app = app
                .merge(http::taste_router(state.clone(), Arc::clone(&taste)))
                .merge(http::picture_router(
                    state.clone(),
                    Arc::new(PictureService::new(
                        PgUnitOfWork::new(matching_pool.clone()),
                        PgTasteRepository,
                    )),
                ))
                .merge(http::meeting_router(
                    state.clone(),
                    introductions,
                    taste_meeting::introductions(&pool, state.matching.clone()),
                    taste_meeting::reports(&pool),
                ));
        }
        let router = http::apply_matching_gate(app, state);
        let cancel = cancel.clone();
        async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let task = tokio::spawn(http::serve(listener, router, cancel));
            (address, task)
        }
    };

    let (active_addr, active_task) = spawn_with_matching(true, &listed.0.to_string()).await;
    let (off_addr, off_task) = spawn_with_matching(false, &listed.0.to_string()).await;

    let profile_json = json!({
        "nickname": "updated",
        "city": "hamburg",
        "language": "en",
        "intent": "friendship",
        "humour_tags": ["puns"]
    });
    let join_confirmed = json!({
        "after": null,
        "adult": true,
        "consent_version": "1",
        "introductions": true,
        "profile": profile_json
    })
    .to_string();
    let join_refused = json!({
        "after": null,
        "adult": false,
        "consent_version": "1",
        "introductions": false,
        "profile": null
    })
    .to_string();
    let put_profile_body = json!({"generation": 0, "profile": profile_json}).to_string();
    let put_paused_body = json!({"generation": 1, "paused": true}).to_string();
    let put_intro_body = json!({"generation": 2, "introductions": false}).to_string();
    let put_answers_body = json!({
        "answers": [{"card_id": card_id, "answer": "like", "tone": "so_me", "revision": 1}]
    })
    .to_string();

    let routes_for = |id: Uuid, introduction: Uuid| {
        [
            ("GET", "/v1/matching/status".to_owned(), String::new()),
            ("GET", "/v1/matching/membership".to_owned(), String::new()),
            (
                "POST",
                "/v1/matching/membership".to_owned(),
                join_confirmed.clone(),
            ),
            (
                "PUT",
                format!("/v1/matching/membership/{id}/profile"),
                put_profile_body.clone(),
            ),
            (
                "PUT",
                format!("/v1/matching/membership/{id}/paused"),
                put_paused_body.clone(),
            ),
            (
                "PUT",
                format!("/v1/matching/membership/{id}/introductions"),
                put_intro_body.clone(),
            ),
            (
                "GET",
                format!("/v1/matching/membership/{id}/cards"),
                String::new(),
            ),
            (
                "GET",
                format!("/v1/matching/membership/{id}/answers"),
                String::new(),
            ),
            (
                "PUT",
                format!("/v1/matching/membership/{id}/answers"),
                put_answers_body.clone(),
            ),
            (
                "GET",
                format!("/v1/matching/pictures/{}", "07".repeat(32)),
                String::new(),
            ),
            ("GET", "/v1/matching/introduction".to_owned(), String::new()),
            (
                "PUT",
                format!("/v1/matching/introductions/{introduction}/reply"),
                json!({"reply": "not_now"}).to_string(),
            ),
            (
                "POST",
                format!("/v1/matching/introductions/{introduction}/report"),
                json!({"reason": "spam"}).to_string(),
            ),
            (
                "DELETE",
                format!("/v1/matching/membership/{id}"),
                String::new(),
            ),
        ]
    };
    // Leaving and reporting work without being on the list (ADR-069).
    let taste_data = |method: &str, path: &str| method == "DELETE" || path.ends_with("/report");

    // 1. No token, invalid token, revoked device, deleted account -> 401 on every route.
    for (label, token) in [
        ("no_token", None),
        ("invalid_token", Some("not-a-valid-token")),
        ("revoked_device", Some(revoked_token.as_str())),
        ("deleted_user", Some(deleted_token.as_str())),
    ] {
        for (method, path, body) in routes_for(listed_member.id, introduction) {
            let (status, resp) = http_request(active_addr, token, method, &path, &body).await;
            assert_eq!(status, 401, "{label} {method} {path}: {resp}");
            assert_eq!(json_code(&resp), "unauthorized");
        }
    }

    // 2. Switch off -> status returns available:false and no ID; all other routes 403.
    let (status, resp) = http_request(
        off_addr,
        Some(&listed_token),
        "GET",
        "/v1/matching/status",
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&resp).unwrap(),
        json!({"available": false})
    );
    for (method, path, body) in routes_for(listed_member.id, introduction)
        .into_iter()
        .skip(1)
        .chain([(
            "POST",
            "/v1/matching/membership".to_owned(),
            join_refused.clone(),
        )])
    {
        let (status, resp) =
            http_request(off_addr, Some(&listed_token), method, &path, &body).await;
        assert_eq!(status, 403, "switch_off {method} {path}: {resp}");
        assert_eq!(json_code(&resp), "matching_unavailable");
    }

    // 3. Unlisted account -> status available:false, leaving and reporting are taste-data routes
    //    (404 for foreign ids),
    //    every other route (including POST with adult:false) is 403 matching_unavailable.
    let (status, resp) = http_request(
        active_addr,
        Some(&unlisted_token),
        "GET",
        "/v1/matching/status",
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&resp).unwrap(),
        json!({"available": false})
    );
    for (method, path, body) in routes_for(listed_member.id, introduction)
        .into_iter()
        .filter(|(m, p, _)| taste_data(m, p))
    {
        let (status, resp) =
            http_request(active_addr, Some(&unlisted_token), method, &path, &body).await;
        assert_eq!(status, 404, "unlisted foreign {method} {path}: {resp}");
        assert_eq!(json_code(&resp), "not_found");
    }
    for (method, path, body) in routes_for(listed_member.id, introduction)
        .into_iter()
        .filter(|(m, p, _)| !taste_data(m, p) && p != "/v1/matching/status")
        .chain([(
            "POST",
            "/v1/matching/membership".to_owned(),
            join_refused.clone(),
        )])
    {
        let (status, resp) =
            http_request(active_addr, Some(&unlisted_token), method, &path, &body).await;
        assert_eq!(status, 403, "unlisted {method} {path}: {resp}");
        assert_eq!(json_code(&resp), "matching_unavailable");
    }

    // 4. Removed-with-data account -> status reveals the open membership and introduction while
    //    available:false; every route but leaving and reporting (incl. POST adult:false) is 403;
    //    both succeed (204), and leaving clears the status.
    let (status, resp) = http_request(
        active_addr,
        Some(&removed_token),
        "GET",
        "/v1/matching/status",
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&resp).unwrap(),
        json!({"available": false, "membership_id": removed_member.id,
            "introduction_id": introduction})
    );
    for (method, path, body) in routes_for(removed_member.id, introduction)
        .into_iter()
        .filter(|(m, p, _)| !taste_data(m, p) && p != "/v1/matching/status")
        .chain([("POST", "/v1/matching/membership".to_owned(), join_refused)])
    {
        let (status, resp) =
            http_request(active_addr, Some(&removed_token), method, &path, &body).await;
        assert_eq!(status, 403, "removed {method} {path}: {resp}");
        assert_eq!(json_code(&resp), "matching_unavailable");
    }
    for (method, path, body) in routes_for(removed_member.id, introduction)
        .into_iter()
        .filter(|(m, p, _)| taste_data(m, p))
    {
        let (status, resp) =
            http_request(active_addr, Some(&removed_token), method, &path, &body).await;
        assert_eq!(status, 204, "removed {method} {path}: {resp}");
    }
    let (status, resp) = http_request(
        active_addr,
        Some(&removed_token),
        "GET",
        "/v1/matching/status",
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<Value>(&resp).unwrap(),
        json!({"available": false})
    );

    // 5. Listed account -> routes without an ID answer for the caller, foreign IDs return 404,
    //    and every route succeeds in order with the caller's own IDs.
    let foreign_ids = [removed_member.id, foreign_introduction].map(|id| id.to_string());
    for (method, path, body) in routes_for(removed_member.id, foreign_introduction) {
        let (status, resp) =
            http_request(active_addr, Some(&listed_token), method, &path, &body).await;
        if foreign_ids.iter().any(|id| path.contains(id)) {
            assert_eq!(status, 404, "listed foreign/closed {method} {path}: {resp}");
            assert_eq!(json_code(&resp), "not_found");
            continue;
        }
        assert_eq!(status, 200, "listed own {method} {path}: {resp}");
        if path.starts_with("/v1/matching/pictures/") {
            assert_eq!(resp, "picture");
            continue;
        }
        let body: Value = serde_json::from_str(&resp).unwrap();
        match (method, path.as_str()) {
            ("GET", "/v1/matching/status") => assert_eq!(
                body,
                json!({"available": true, "membership_id": listed_member.id,
                    "introduction_id": introduction})
            ),
            ("GET", "/v1/matching/membership") => {
                assert_eq!(body["membership"]["id"], listed_member.id.to_string());
                assert_eq!(body["newest"], listed_member.id.to_string());
            }
            ("POST", "/v1/matching/membership") => {
                assert_eq!(body["outcome"], "joined");
                assert_eq!(body["membership"]["id"], listed_member.id.to_string());
            }
            ("GET", "/v1/matching/introduction") => {
                assert_eq!(body["introduction"]["id"], introduction.to_string());
            }
            _ => panic!("route without an expected answer: {method} {path}"),
        }
    }
    for (method, path, body) in routes_for(listed_member.id, introduction) {
        let (status, resp) =
            http_request(active_addr, Some(&listed_token), method, &path, &body).await;
        let expected = if taste_data(method, &path) { 204 } else { 200 };
        assert_eq!(status, expected, "listed {method} {path}: {resp}");
    }

    cancel.cancel();
    active_task.await.unwrap().unwrap();
    off_task.await.unwrap().unwrap();
    matching_pool.close().await;
    pool.close().await;
}

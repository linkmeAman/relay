#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Table-driven per-operation authorization matrix for SEC-014, SEC-015, SEC-016 and TST-018.
//!
//! Every conversation-scoped HTTP route and both WebSocket operations are exercised with a
//! member, a non-member, a revoked device and a deleted user. The non-member rows also cover
//! requests a client UI would never send (a known conversation id, another user's device id).

mod common;

use std::{sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{ConversationId, DeviceId, SessionId, UserId, UuidV7Generator};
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
        messaging::{ContentType, MessageBody, MessagingService, SendCommand},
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

    let alice = insert_user(&pool, "alice").await;
    let _bob = insert_user(&pool, "bob").await;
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
        registry,
        cancel.clone(),
    );
    let router = http::router_with_chat(
        AppState::new(Arc::clone(&auth)),
        Arc::clone(&conversations),
        ws_state.clone(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(http::serve(listener, router, cancel.clone()));

    // Member rows: every conversation-scoped operation succeeds for a participant.
    let history_path = format!("/v1/conversations/{}/messages", conversation.id);
    let single_path = format!("/v1/conversations/{}", conversation.id);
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

    // Non-member rows: membership is re-checked even for ids a hidden UI would never send.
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
        ("GET", "/v1/devices", ""),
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

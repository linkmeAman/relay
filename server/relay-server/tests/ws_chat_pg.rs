#![allow(clippy::unwrap_used, clippy::expect_used)]
//! REL-016 server integration test: two authenticated clients use a Bearer-header
//! upgrade, live/backlog message exchange, and logout `4002` revocation on real
//! PostgreSQL via testcontainers (TST-009). In-band `auth.refresh` is covered in
//! `session_revocation_control_pg.rs` and `ws/upgrade/tests/refresh_tests.rs`.
//! The server has no Redis code yet to cover.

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
            outbox::PgOutboxStore,
            outbox::PgOutboxWriter,
            ports::{PgAuthPorts, PgMessagingPorts},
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
        conversations::{ConversationApi, ConversationHttpService, ConversationsService},
        messaging::MessagingService,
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

async fn issue_token(
    pool: &PgPool,
    keys: &TokenKeyring,
    user: UserId,
) -> (String, DeviceId, SessionId) {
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
        Arc::clone(&wake_bus),
        registry,
        cancel.clone(),
    );
    let router = http::router_with_chat(
        AppState {
            auth: Arc::clone(&auth),
        },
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

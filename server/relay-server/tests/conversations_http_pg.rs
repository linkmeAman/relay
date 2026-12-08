#![allow(clippy::unwrap_used, clippy::expect_used)]
//! ADR-027 persistence checks; captain runs these with PostgreSQL and refreshed SQLx metadata.
use relay_domain::{ConversationId, DeviceId, SequenceNumber, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::{
        outbox::{OutboxError, OutboxRow, OutboxWriter},
        postgres::{
            self, PgTx, PgUnitOfWork, conversations::PgConversationRepository,
            messaging::PgMessageRepository, outbox::PgOutboxWriter, sync::PgSyncRepository,
            users::PgUserRepository,
        },
    },
    modules::{
        conversations::{
            ConversationApi, ConversationHttpService, ConversationsError, ConversationsService,
        },
        sync::SyncService,
        uow::StorageError,
        users::{Handle, UserService},
    },
};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

type EventRow = (Uuid, i64, String, Option<Uuid>, Option<Uuid>, Option<i64>);

fn service(pool: &PgPool) -> impl ConversationApi {
    let uow = PgUnitOfWork::new(pool.clone());
    ConversationHttpService::new(
        ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow, PgSyncRepository),
        PgOutboxWriter,
        PgMessageRepository,
    )
}
async fn user(pool: &PgPool, handle: &str) -> UserId {
    let id = UserId(Uuid::now_v7());
    sqlx::query("INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1, $2, $3, 'test hash', now())")
        .bind(id.0).bind(handle).bind(format!("{handle}@example.com")).execute(pool).await.unwrap();
    id
}
struct FailingOutbox;
impl OutboxWriter<PgTx> for FailingOutbox {
    async fn insert_rows(&self, _: &mut PgTx, _: &[OutboxRow]) -> Result<(), OutboxError> {
        Err(StorageError.into())
    }
}

#[tokio::test]
async fn create_reverse_open_history_and_activity_cursor_pages() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.unwrap(),
        container.get_host_port_ipv4(5432).await.unwrap()
    );
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let alice = user(&pool, "alice").await;
    let bob = user(&pool, "bob").await;
    let outsider = user(&pool, "outsider").await;
    let hidden = user(&pool, "unverified").await;
    let deleted = user(&pool, "deleted").await;
    sqlx::query("UPDATE users SET email_verified_at = NULL WHERE id = $1")
        .bind(hidden.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET deleted_at = now() WHERE id = $1")
        .bind(deleted.0)
        .execute(&pool)
        .await
        .unwrap();
    let svc = service(&pool);
    for handle in ["nobody", "unverified", "deleted"] {
        assert_eq!(
            svc.open_direct_by_handle(alice, Handle::parse(handle).unwrap())
                .await,
            Err(ConversationsError::NotFound)
        );
    }
    assert_eq!(
        svc.open_direct_by_handle(alice, Handle::parse("alice").unwrap())
            .await,
        Err(ConversationsError::SelfPair)
    );
    let (first, created) = svc
        .open_direct_by_handle(alice, Handle::parse("bob").unwrap())
        .await
        .unwrap();
    assert!(created);
    assert_eq!(first.peer_user_id, bob);
    assert_eq!(first.peer_handle, "bob");
    let (reverse, created) = svc
        .open_direct_by_handle(bob, Handle::parse("alice").unwrap())
        .await
        .unwrap();
    assert!(!created);
    assert_eq!(first.id, reverse.id);
    assert_eq!(reverse.peer_user_id, alice);
    let events: Vec<EventRow> = sqlx::query_as("SELECT user_id, event_seq, event_type, conversation_id, message_id, sequence_number FROM user_events ORDER BY user_id")
        .fetch_all(&pool).await.unwrap();
    let mut members = [alice.0, bob.0];
    members.sort();
    assert_eq!(events.len(), 2);
    for (event, member) in events.iter().zip(members) {
        assert_eq!(
            event,
            &(
                member,
                1,
                "conversation.created".into(),
                Some(first.id.0),
                None,
                None
            )
        );
    }
    let wakes: Vec<(Uuid, String, serde_json::Value)> =
        sqlx::query_as("SELECT user_id, topic, payload FROM outbox_events ORDER BY user_id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(wakes.len(), 3);
    for member in members {
        assert!(wakes.contains(&(member, "wake".into(), serde_json::json!({"event_head": 1}))));
    }
    assert!(wakes.contains(&(bob.0, "push".into(), serde_json::json!({"event_head": 1}))));
    assert_eq!(
        svc.history(outsider, first.id, None, 50).await,
        Err(ConversationsError::NotFound)
    );
    assert_eq!(
        svc.history(alice, ConversationId(Uuid::now_v7()), None, 50)
            .await,
        Err(ConversationsError::NotFound)
    );
    assert!(
        svc.page(outsider, 50, None)
            .await
            .unwrap()
            .conversations
            .is_empty()
    );

    let device = DeviceId(Uuid::now_v7());
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(device.0)
        .bind(bob.0)
        .execute(&pool)
        .await
        .unwrap();
    for sequence in 1_i64..=3 {
        sqlx::query("INSERT INTO messages (id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, body, created_at, parked_at) VALUES ($1,$2,$3,$4,$5,$6,'text/plain',$7,'2026-12-08T12:00:00Z',CASE WHEN $3 = 2 THEN now() ELSE NULL END)")
            .bind(Uuid::now_v7()).bind(first.id.0).bind(sequence).bind(bob.0).bind(device.0).bind(Uuid::now_v7()).bind(b"retained text".as_slice()).execute(&pool).await.unwrap();
    }
    sqlx::query("UPDATE conversation_counters SET last_sequence = 3 WHERE conversation_id = $1")
        .bind(first.id.0)
        .execute(&pool)
        .await
        .unwrap();
    let history = svc.history(alice, first.id, None, 2).await.unwrap();
    assert_eq!(
        history
            .messages
            .iter()
            .map(|m| m.sequence_number.0)
            .collect::<Vec<_>>(),
        vec![3, 2]
    );
    assert!(history.messages[1].parked_at.is_some());
    assert_eq!(history.next_before, Some(SequenceNumber(2)));
    let older = svc
        .history(alice, first.id, history.next_before, 2)
        .await
        .unwrap();
    assert_eq!(
        older
            .messages
            .iter()
            .map(|m| m.sequence_number.0)
            .collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(older.next_before, None);
    assert!(
        svc.history(alice, first.id, Some(SequenceNumber(1)), 100)
            .await
            .unwrap()
            .messages
            .is_empty()
    );
    assert_eq!(
        svc.history(alice, first.id, Some(SequenceNumber(0)), 50)
            .await,
        Err(ConversationsError::InvalidRequest)
    );
    for limit in [0, 101] {
        assert_eq!(
            svc.page(alice, limit, None).await,
            Err(ConversationsError::InvalidRequest)
        );
        assert_eq!(
            svc.history(alice, first.id, None, limit).await,
            Err(ConversationsError::InvalidRequest)
        );
    }
    // A fixed tie across >100 conversations exercises both the UUID key and inclusive extra-row cursor.
    for n in 0..101 {
        let handle = format!("peer_{n:03}");
        user(&pool, &handle).await;
        assert!(
            svc.open_direct_by_handle(alice, Handle::parse(&handle).unwrap())
                .await
                .unwrap()
                .1
        );
    }
    sqlx::query("UPDATE conversations SET created_at = '2026-12-01T00:00:00Z'")
        .execute(&pool)
        .await
        .unwrap();
    let first_page = svc.page(alice, 100, None).await.unwrap();
    assert_eq!(first_page.conversations.len(), 100);
    assert_eq!(first_page.conversations[0].id, first.id);
    assert_eq!(first_page.conversations[0].last_sequence, 3);
    assert!(
        first_page.conversations[1..]
            .windows(2)
            .all(|pair| pair[0].id.0 > pair[1].id.0)
    );
    let cursor = first_page.next_cursor.unwrap();
    let last_page = svc.page(alice, 100, Some(cursor)).await.unwrap();
    assert_eq!(last_page.conversations.len(), 2);
    assert_eq!(last_page.conversations[0].id, cursor.conversation_id);
    assert_eq!(last_page.next_cursor, None);
    let mut ids = first_page
        .conversations
        .iter()
        .chain(&last_page.conversations)
        .map(|r| r.id.0)
        .collect::<Vec<_>>();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 102);

    // A failing wake write rolls back the new conversation, counter, members and both event streams.
    let failed_peer = user(&pool, "failed_peer").await;
    let uow = PgUnitOfWork::new(pool.clone());
    let failing = ConversationHttpService::new(
        ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow, PgSyncRepository),
        FailingOutbox,
        PgMessageRepository,
    );
    assert_eq!(
        failing
            .open_direct_by_handle(alice, Handle::parse("failed_peer").unwrap())
            .await,
        Err(ConversationsError::Storage(StorageError))
    );
    // A fresh create must still report created after the dropped transaction's rollback.
    assert!(
        svc.open_direct_by_handle(alice, Handle::parse("failed_peer").unwrap())
            .await
            .unwrap()
            .1
    );
    let count: (i64,) = sqlx::query_as("SELECT count(*) FROM user_events WHERE user_id = $1")
        .bind(failed_peer.0)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count.0, 1);
    let (left, right) = tokio::join!(
        svc.open_direct_by_handle(bob, Handle::parse("outsider").unwrap()),
        svc.open_direct_by_handle(outsider, Handle::parse("bob").unwrap()),
    );
    let (left, left_created) = left.unwrap();
    let (right, right_created) = right.unwrap();
    assert_eq!(left.id, right.id);
    assert_ne!(left_created, right_created);
    let count: (i64,) =
        sqlx::query_as("SELECT count(*) FROM user_events WHERE conversation_id = $1")
            .bind(left.id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count.0, 2);
    full_http_checks(&pool, alice, outsider, first.id).await;
    pool.close().await;
}

async fn full_http_checks(
    pool: &PgPool,
    alice: UserId,
    outsider: UserId,
    conversation: ConversationId,
) {
    use pasetors::{
        keys::{AsymmetricKeyPair, Generate},
        version4::V4,
    };
    use relay_domain::SessionId;
    use relay_server::{
        infrastructure::postgres::ports::PgAuthPorts,
        modules::auth::{
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, PasswordHasherPool, TokenKeyring,
        },
        transport::{
            http::{self, state::AppState},
            ws::{ConnectionRegistry, kicker::RegistryKicker},
        },
    };
    use std::sync::Arc;
    use time::OffsetDateTime;
    use tokio_util::sync::CancellationToken;
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys =
        TokenKeyring::new("http-test".into(), vec![("http-test".into(), pair.secret)]).unwrap();
    async fn token(pool: &PgPool, keys: &TokenKeyring, user: UserId) -> (String, DeviceId) {
        let device = DeviceId(Uuid::now_v7());
        let session = SessionId(Uuid::now_v7());
        let now = OffsetDateTime::now_utc();
        sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
            .bind(device.0)
            .bind(user.0)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at) VALUES ($1,$2,$3,$4,$5)")
            .bind(session.0).bind(device.0).bind(Uuid::now_v7()).bind(relay_server::modules::auth::hash_token(&session.to_string()).as_slice()).bind(now + time::Duration::days(1)).execute(pool).await.unwrap();
        (
            keys.issue(&AccessClaims {
                user_id: user,
                device_id: device,
                session_id: session,
                issued_at: now,
                expires_at: now + ACCESS_TOKEN_LIFETIME,
            })
            .unwrap(),
            device,
        )
    }
    let (alice_token, alice_device) = token(pool, &keys, alice).await;
    let (outsider_token, _) = token(pool, &keys, outsider).await;
    let rpc_a = user(pool, "http_alice").await;
    let rpc_b = user(pool, "http_bob").await;
    let (rpc_a_token, _) = token(pool, &keys, rpc_a).await;
    let (rpc_b_token, _) = token(pool, &keys, rpc_b).await;
    struct UnusedEmail;
    impl relay_server::modules::auth::email::EmailSender for UnusedEmail {
        async fn send(
            &self,
            _: relay_server::modules::auth::email::OutgoingEmail,
        ) -> Result<(), relay_server::modules::auth::email::EmailError> {
            Err(relay_server::modules::auth::email::EmailError::Delivery)
        }
    }
    // These routes never send email; keep the production auth wiring offline.
    let email = UnusedEmail;
    let auth = AuthService::new(
        PgAuthPorts::new(
            pool.clone(),
            email,
            RegistryKicker::new(ConnectionRegistry::default()),
        ),
        PasswordHasherPool::new(2),
        keys,
        "http://127.0.0.1".into(),
    );
    let state = AppState {
        auth: Arc::new(auth),
    };
    let router = http::router_with_conversations(state, Arc::new(service(pool)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let cancel = CancellationToken::new();
    let server = tokio::spawn(http::serve(listener, router, cancel.clone()));
    let (status, created) = request(
        address,
        Some(&rpc_a_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"http_bob"}"#,
    )
    .await;
    assert_eq!(status, 201);
    let (status, reverse) = request(
        address,
        Some(&rpc_b_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"http_alice"}"#,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(created["conversation"]["id"], reverse["conversation"]["id"]);
    let history_path = format!("/v1/conversations/{conversation}/messages?limit=2");
    let (status, history) = request(address, Some(&alice_token), "GET", &history_path, "").await;
    assert_eq!(status, 200);
    assert_eq!(history["messages"][0]["sequence_number"], 3);
    assert_eq!(history["messages"][1]["parked"], true);
    assert!(history["messages"][1].get("body").is_none());
    assert_eq!(
        request(address, Some(&outsider_token), "GET", &history_path, "")
            .await
            .0,
        404
    );
    let operations = [
        ("POST", "/v1/conversations/direct", r#"{"handle":"bob"}"#),
        ("GET", "/v1/conversations", ""),
        ("GET", history_path.as_str(), ""),
    ];
    for (method, path, body) in operations {
        assert_eq!(
            request(address, Some(&alice_token), method, path, body)
                .await
                .0,
            200
        );
    }
    for case in ["missing", "invalid", "revoked", "deleted"] {
        if case == "revoked" {
            sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
                .bind(alice_device.0)
                .execute(pool)
                .await
                .unwrap();
        }
        if case == "deleted" {
            sqlx::query("UPDATE devices SET revoked_at = NULL WHERE id = $1")
                .bind(alice_device.0)
                .execute(pool)
                .await
                .unwrap();
            sqlx::query("UPDATE users SET deleted_at = now() WHERE id = $1")
                .bind(alice.0)
                .execute(pool)
                .await
                .unwrap();
        }
        let token = match case {
            "missing" => None,
            "invalid" => Some("invalid"),
            _ => Some(alice_token.as_str()),
        };
        for (method, path, body) in operations {
            let (status, error) = request(address, token, method, path, body).await;
            assert_eq!(status, 401, "{case}: {method} {path}");
            assert_eq!(
                error,
                serde_json::json!({"code":"unauthorized", "message":"unauthorized"})
            );
        }
    }
    cancel.cancel();
    server.await.unwrap().unwrap();
}

async fn request(
    address: std::net::SocketAddr,
    token: Option<&str>,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, serde_json::Value) {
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
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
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

#![allow(clippy::unwrap_used, clippy::expect_used)]
//! ADR-027 persistence checks; captain runs these with PostgreSQL and refreshed SQLx metadata.

mod common;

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
    common::delete_user(&pool, deleted).await.unwrap();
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
    // Opening an existing chat reports when it was created, not when it was opened again.
    for (user, peer) in [(alice, "bob"), (bob, "alice")] {
        let (opened, created) = svc
            .open_direct_by_handle(user, Handle::parse(peer).unwrap())
            .await
            .unwrap();
        assert!(!created);
        assert_eq!(opened.id, first.id);
        assert_eq!(opened.created_at.unix_timestamp(), 1_796_083_200);
    }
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
    let state = AppState::new(Arc::new(auth));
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
    let single_path = format!("/v1/conversations/{conversation}");
    let operations = [
        ("POST", "/v1/conversations/direct", r#"{"handle":"bob"}"#),
        ("GET", "/v1/conversations", ""),
        ("GET", history_path.as_str(), ""),
        ("GET", single_path.as_str(), ""),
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
            common::delete_user(pool, alice).await.unwrap();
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
            .set_read_timeout(Some(std::time::Duration::from_secs(60)))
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

async fn setup_cursor_test_server(
    pool: &PgPool,
    users: &[UserId],
) -> (
    std::net::SocketAddr,
    Vec<String>,
    tokio_util::sync::CancellationToken,
    tokio::task::JoinHandle<std::io::Result<()>>,
) {
    use pasetors::{
        keys::{AsymmetricKeyPair, Generate},
        version4::V4,
    };
    use relay_server::{
        infrastructure::postgres::ports::PgAuthPorts,
        modules::auth::{AuthService, PasswordHasherPool, TokenKeyring},
        transport::{
            http::{self, state::AppState},
            ws::{ConnectionRegistry, kicker::RegistryKicker},
        },
    };
    use std::sync::Arc;
    use tokio_util::sync::CancellationToken;

    struct UnusedEmail;
    impl relay_server::modules::auth::email::EmailSender for UnusedEmail {
        async fn send(
            &self,
            _: relay_server::modules::auth::email::OutgoingEmail,
        ) -> Result<(), relay_server::modules::auth::email::EmailError> {
            Err(relay_server::modules::auth::email::EmailError::Delivery)
        }
    }

    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys =
        TokenKeyring::new("http-test".into(), vec![("http-test".into(), pair.secret)]).unwrap();
    let mut tokens = Vec::with_capacity(users.len());
    for &user_id in users {
        tokens.push(mint_bearer(pool, &keys, user_id).await);
    }
    let auth = AuthService::new(
        PgAuthPorts::new(
            pool.clone(),
            UnusedEmail,
            RegistryKicker::new(ConnectionRegistry::default()),
        ),
        PasswordHasherPool::new(2),
        keys,
        "http://127.0.0.1".into(),
    );
    let router =
        http::router_with_conversations(AppState::new(Arc::new(auth)), Arc::new(service(pool)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let cancel = CancellationToken::new();
    let server = tokio::spawn(http::serve(listener, router, cancel.clone()));
    (address, tokens, cancel, server)
}

async fn mint_bearer(
    pool: &PgPool,
    keys: &relay_server::modules::auth::TokenKeyring,
    user_id: UserId,
) -> String {
    use relay_domain::SessionId;
    use relay_server::modules::auth::{ACCESS_TOKEN_LIFETIME, AccessClaims, hash_token};
    use time::OffsetDateTime;

    let device_id = DeviceId(Uuid::now_v7());
    let session_id = SessionId(Uuid::now_v7());
    let now = OffsetDateTime::now_utc();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(device_id.0)
        .bind(user_id.0)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(session_id.0)
    .bind(device_id.0)
    .bind(Uuid::now_v7())
    .bind(hash_token(&session_id.to_string()).as_slice())
    .bind(now + time::Duration::days(1))
    .execute(pool)
    .await
    .unwrap();
    keys.issue(&AccessClaims {
        user_id,
        device_id,
        session_id,
        issued_at: now,
        expires_at: now + ACCESS_TOKEN_LIFETIME,
    })
    .unwrap()
}

async fn set_member_cursors(
    pool: &PgPool,
    conv_id: &str,
    user_id: UserId,
    read_seq: i64,
    delivered_seq: i64,
) {
    let conv_uuid: Uuid = conv_id.parse().unwrap();
    sqlx::query(
        "UPDATE conversation_members
            SET last_read_sequence = $3, last_delivered_sequence = $4
          WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv_uuid)
    .bind(user_id.0)
    .bind(read_seq)
    .bind(delivered_seq)
    .execute(pool)
    .await
    .unwrap();
}

fn assert_summary_cursors(
    summary: &serde_json::Value,
    read_seq: u64,
    peer_delivered_seq: u64,
    peer_read_seq: u64,
) {
    assert_eq!(summary["last_read_sequence"], read_seq);
    assert_eq!(summary["peer_delivered_sequence"], peer_delivered_seq);
    assert_eq!(summary["peer_read_sequence"], peer_read_seq);
}

#[tokio::test]
async fn summary_reports_deleted_peer() {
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
    let alice = user(&pool, "summary_alice").await;
    let bob = user(&pool, "summary_bob").await;
    let (address, tokens, cancel, server) = setup_cursor_test_server(&pool, &[alice]).await;
    let token = &tokens[0];
    let (status, opened) = request(
        address,
        Some(token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"summary_bob"}"#,
    )
    .await;
    assert_eq!(status, 201);
    assert!(opened["conversation"]["peer"].get("deleted").is_none());
    let id = opened["conversation"]["id"].as_str().unwrap();
    assert_eq!(opened["conversation"]["last_sequence"], 0);
    common::delete_user(&pool, bob).await.unwrap();
    let (status, list) = request(address, Some(token), "GET", "/v1/conversations", "").await;
    assert_eq!(status, 200);
    let (status, single) = request(
        address,
        Some(token),
        "GET",
        &format!("/v1/conversations/{id}"),
        "",
    )
    .await;
    assert_eq!(status, 200);
    let summary = &single["conversation"];
    assert_eq!(&list["conversations"][0], summary);
    assert_eq!(summary["id"], id);
    assert_eq!(summary["last_sequence"], 0);
    assert_eq!(summary["peer"]["user_id"], bob.0.to_string());
    assert_eq!(summary["peer"]["handle"], bob.0.simple().to_string());
    assert_eq!(summary["peer"]["deleted"], true);
    let (status, _) = request(
        address,
        Some(token),
        "GET",
        &format!("/v1/users/by-handle/{}", bob.0.simple()),
        "",
    )
    .await;
    assert_eq!(status, 404);
    let replacement = user(&pool, "summary_bob").await;
    let (status, lookup) = request(
        address,
        Some(token),
        "GET",
        "/v1/users/by-handle/summary_bob",
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(lookup["user_id"], replacement.0.to_string());
    assert_ne!(replacement, bob);
    cancel.cancel();
    server.await.unwrap().unwrap();
    pool.close().await;
}

#[tokio::test]
async fn summary_receipt_cursors_on_open_and_list() {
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

    let alice = user(&pool, "cur_alice").await;
    let bob = user(&pool, "cur_bob").await;
    let carol = user(&pool, "cur_carol").await;
    let dave = user(&pool, "cur_dave").await;
    let outsider = user(&pool, "cur_outsider").await;

    let (address, tokens, cancel, server) =
        setup_cursor_test_server(&pool, &[alice, bob, outsider]).await;
    let alice_tok = tokens[0].clone();
    let bob_tok = tokens[1].clone();
    let outsider_tok = tokens[2].clone();

    // 1. Fresh chat reports zero cursors (not omitted) on open (201/200) and list.
    let (status, open_ab) = request(
        address,
        Some(&alice_tok),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"cur_bob"}"#,
    )
    .await;
    assert_eq!(status, 201);
    assert_summary_cursors(&open_ab["conversation"], 0, 0, 0);
    let conv_ab = open_ab["conversation"]["id"].as_str().unwrap().to_owned();

    let (status, open_ba) = request(
        address,
        Some(&bob_tok),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"cur_alice"}"#,
    )
    .await;
    assert_eq!(status, 200);
    assert_summary_cursors(&open_ba["conversation"], 0, 0, 0);

    let (status, list_a0) =
        request(address, Some(&alice_tok), "GET", "/v1/conversations", "").await;
    assert_eq!(status, 200);
    assert_eq!(list_a0["conversations"].as_array().unwrap().len(), 1);
    assert_summary_cursors(&list_a0["conversations"][0], 0, 0, 0);

    // 2. Distinct caller and peer cursors are never swapped from either side.
    set_member_cursors(&pool, &conv_ab, alice, 3, 5).await;
    set_member_cursors(&pool, &conv_ab, bob, 2, 4).await;

    let (status, reopen_ab) = request(
        address,
        Some(&alice_tok),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"cur_bob"}"#,
    )
    .await;
    assert_eq!(status, 200);
    assert_summary_cursors(&reopen_ab["conversation"], 3, 4, 2);

    let (status, list_ab) =
        request(address, Some(&alice_tok), "GET", "/v1/conversations", "").await;
    assert_eq!(status, 200);
    assert_summary_cursors(&list_ab["conversations"][0], 3, 4, 2);

    let (status, reopen_ba) = request(
        address,
        Some(&bob_tok),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"cur_alice"}"#,
    )
    .await;
    assert_eq!(status, 200);
    assert_summary_cursors(&reopen_ba["conversation"], 2, 5, 3);

    let (status, list_ba) = request(address, Some(&bob_tok), "GET", "/v1/conversations", "").await;
    assert_eq!(status, 200);
    assert_summary_cursors(&list_ba["conversations"][0], 2, 5, 3);

    // 3. Several chats preserve paging/ordering and hide other users' chats.
    let (_, open_ac) = request(
        address,
        Some(&alice_tok),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"cur_carol"}"#,
    )
    .await;
    let conv_ac = open_ac["conversation"]["id"].as_str().unwrap().to_owned();
    set_member_cursors(&pool, &conv_ac, alice, 0, 0).await;
    set_member_cursors(&pool, &conv_ac, carol, 1, 7).await;

    let (_, open_ad) = request(
        address,
        Some(&alice_tok),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"cur_dave"}"#,
    )
    .await;
    let conv_ad = open_ad["conversation"]["id"].as_str().unwrap().to_owned();
    set_member_cursors(&pool, &conv_ad, alice, 9, 0).await;
    set_member_cursors(&pool, &conv_ad, dave, 0, 0).await;

    let (_, open_oc) = request(
        address,
        Some(&outsider_tok),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"cur_carol"}"#,
    )
    .await;
    let conv_oc = open_oc["conversation"]["id"].as_str().unwrap().to_owned();
    set_member_cursors(&pool, &conv_oc, outsider, 11, 0).await;
    set_member_cursors(&pool, &conv_oc, carol, 10, 12).await;

    // Force deterministic activity timestamps so ordering is pinned across pages.
    for (conv_id, ts) in [
        (&conv_ad, "2026-12-08T12:03:00Z"),
        (&conv_ac, "2026-12-08T12:02:00Z"),
        (&conv_ab, "2026-12-08T12:01:00Z"),
    ] {
        let uuid: Uuid = conv_id.parse().unwrap();
        sqlx::query("UPDATE conversations SET created_at = $2::timestamptz WHERE id = $1")
            .bind(uuid)
            .bind(ts)
            .execute(&pool)
            .await
            .unwrap();
    }

    let (status, page1) = request(
        address,
        Some(&alice_tok),
        "GET",
        "/v1/conversations?limit=2",
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(page1["conversations"].as_array().unwrap().len(), 2);
    assert_eq!(page1["conversations"][0]["id"], conv_ad);
    assert_summary_cursors(&page1["conversations"][0], 9, 0, 0);
    assert_eq!(page1["conversations"][1]["id"], conv_ac);
    assert_summary_cursors(&page1["conversations"][1], 0, 7, 1);
    let next_cursor = page1["next_cursor"].as_str().unwrap();

    let (status, page2) = request(
        address,
        Some(&alice_tok),
        "GET",
        &format!("/v1/conversations?limit=2&cursor={next_cursor}"),
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(page2["conversations"].as_array().unwrap().len(), 1);
    assert!(page2.get("next_cursor").is_none());
    assert_eq!(page2["conversations"][0]["id"], conv_ab);
    assert_summary_cursors(&page2["conversations"][0], 3, 4, 2);

    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    for raw in [
        "-377705116800000000000:019b0000-0000-7000-8000-000000000001",
        "-1:019b0000-0000-7000-8000-000000000001",
    ] {
        let bad = URL_SAFE_NO_PAD.encode(raw);
        let (status, body) = request(
            address,
            Some(&alice_tok),
            "GET",
            &format!("/v1/conversations?cursor={bad}"),
            "",
        )
        .await;
        assert_eq!(status, 400, "{raw}");
        assert_eq!(body["code"], "invalid_request", "{raw}");
    }

    let (status, outsider_list) =
        request(address, Some(&outsider_tok), "GET", "/v1/conversations", "").await;
    assert_eq!(status, 200);
    assert_eq!(outsider_list["conversations"].as_array().unwrap().len(), 1);
    assert_eq!(outsider_list["conversations"][0]["id"], conv_oc);
    assert_summary_cursors(&outsider_list["conversations"][0], 11, 12, 10);

    // 4. Deleted peer: list retains the chat and reports stored cursors; open_direct returns 404.
    common::delete_user(&pool, carol).await.unwrap();

    let (status, after_delete_list) =
        request(address, Some(&alice_tok), "GET", "/v1/conversations", "").await;
    assert_eq!(status, 200);
    let carol_summary = after_delete_list["conversations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == conv_ac)
        .expect("chat with deleted peer remains listed");
    assert_summary_cursors(carol_summary, 0, 7, 1);

    let (status, open_deleted) = request(
        address,
        Some(&alice_tok),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"cur_carol"}"#,
    )
    .await;
    assert_eq!(status, 404);
    assert_eq!(open_deleted["code"], "not_found");

    cancel.cancel();
    server.await.unwrap().unwrap();
    pool.close().await;
}

#[tokio::test]
async fn contact_state_is_scoped_to_the_caller_and_chat() {
    use relay_server::modules::conversations::{
        ContactStopReason::{Block, Ended},
        ContactStopsService,
    };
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
    let a = user(&pool, "state_a").await;
    let b = user(&pool, "state_b").await;
    let c = user(&pool, "state_c").await;
    let (address, tokens, cancel, server) = setup_cursor_test_server(&pool, &[a, b]).await;
    let stops = ContactStopsService::new(
        PgUnitOfWork::new(pool.clone()),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        relay_server::modules::sync::SyncService::new(
            PgUnitOfWork::new(pool.clone()),
            postgres::sync::PgSyncRepository,
        ),
        postgres::outbox::PgOutboxWriter,
    );
    let (_, ab) = request(
        address,
        Some(&tokens[0]),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"state_b"}"#,
    )
    .await;
    let (_, ac) = request(
        address,
        Some(&tokens[0]),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"state_c"}"#,
    )
    .await;
    let ab_id = ab["conversation"]["id"].as_str().unwrap();
    let ac_id = ac["conversation"]["id"].as_str().unwrap();
    let empty = serde_json::json!({"blocked_by_me":false,"ended_by_me":false,"can_block":false});
    assert_eq!(ab["conversation"]["contact_state"], empty);
    let path = format!("/v1/conversations/{ab_id}");
    assert_eq!(
        request(address, Some(&tokens[0]), "GET", &path, "").await.1["conversation"]["contact_state"],
        empty
    );
    let (_, initial) = request(address, Some(&tokens[0]), "GET", "/v1/conversations", "").await;
    assert!(
        initial["conversations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["contact_state"] == empty)
    );
    for (reason, expected) in [(Block, (true, false)), (Ended, (true, true))] {
        assert!(stops.create(a, b, reason).await.unwrap());
        let (_, single) = request(address, Some(&tokens[0]), "GET", &path, "").await;
        assert_eq!(
            single["conversation"]["contact_state"],
            serde_json::json!({"blocked_by_me":expected.0,"ended_by_me":expected.1,"can_block":false})
        );
    }
    assert!(stops.remove(a, b, Block).await.unwrap());
    let (_, ended) = request(
        address,
        Some(&tokens[0]),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"state_b"}"#,
    )
    .await;
    assert_eq!(
        ended["conversation"]["contact_state"],
        serde_json::json!({"blocked_by_me":false,"ended_by_me":true,"can_block":false})
    );
    assert!(stops.create(b, a, Block).await.unwrap());
    assert!(stops.create(a, c, Block).await.unwrap());
    let (_, list) = request(address, Some(&tokens[0]), "GET", "/v1/conversations", "").await;
    let rows = list["conversations"].as_array().unwrap();
    assert_eq!(
        rows.iter().find(|r| r["id"] == ab_id).unwrap()["contact_state"],
        serde_json::json!({"blocked_by_me":false,"ended_by_me":true,"can_block":false})
    );
    assert_eq!(
        rows.iter().find(|r| r["id"] == ac_id).unwrap()["contact_state"],
        serde_json::json!({"blocked_by_me":true,"ended_by_me":false,"can_block":false})
    );
    let (_, other) = request(address, Some(&tokens[1]), "GET", &path, "").await;
    assert_eq!(
        other["conversation"]["contact_state"],
        serde_json::json!({"blocked_by_me":true,"ended_by_me":false,"can_block":false})
    );
    assert!(stops.remove(b, a, Block).await.unwrap());
    assert_eq!(
        request(address, Some(&tokens[1]), "GET", &path, "").await.1["conversation"]["contact_state"],
        empty
    );
    assert!(stops.remove(a, b, Ended).await.unwrap());
    assert_eq!(
        request(address, Some(&tokens[0]), "GET", &path, "").await.1["conversation"]["contact_state"],
        empty
    );
    cancel.cancel();
    server.await.unwrap().unwrap();
    pool.close().await;
}

#[tokio::test]
async fn history_hides_deleted_author_text_without_parking_across_page_border() {
    use relay_domain::ClientMessageId;
    use relay_server::{
        infrastructure::postgres::ports::PgMessagingPorts,
        modules::messaging::{ContentType, MessageBody, MessagingService, SendCommand},
    };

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

    let alice = user(&pool, "hist_alice").await;
    let bob = user(&pool, "hist_bob").await;
    let (address, tokens, cancel, server) = setup_cursor_test_server(&pool, &[alice, bob]).await;
    let alice_tok = &tokens[0];

    let (status, opened) = request(
        address,
        Some(alice_tok),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"hist_bob"}"#,
    )
    .await;
    assert_eq!(status, 201);
    let conv_id = ConversationId(
        opened["conversation"]["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap(),
    );

    let alice_device = DeviceId(
        sqlx::query_scalar("SELECT id FROM devices WHERE user_id = $1")
            .bind(alice.0)
            .fetch_one(&pool)
            .await
            .unwrap(),
    );
    let bob_device = DeviceId(
        sqlx::query_scalar("SELECT id FROM devices WHERE user_id = $1")
            .bind(bob.0)
            .fetch_one(&pool)
            .await
            .unwrap(),
    );

    let messaging = MessagingService::new(PgMessagingPorts::new(pool.clone()));
    for (sender, device, text) in [
        (bob, bob_device, "bob-secret-1"),
        (alice, alice_device, "alice-live-2"),
        (bob, bob_device, "bob-secret-3"),
        (alice, alice_device, "alice-live-4"),
        (bob, bob_device, "bob-secret-5"),
    ] {
        messaging
            .send(
                sender,
                device,
                SendCommand {
                    conversation_id: conv_id,
                    client_message_id: ClientMessageId(Uuid::now_v7()),
                    content_type: ContentType::TextPlain,
                    body: MessageBody::new(text.into()).unwrap(),
                },
            )
            .await
            .unwrap();
    }

    let (status, before_delete) = request(
        address,
        Some(alice_tok),
        "GET",
        &format!("/v1/conversations/{conv_id}/messages?limit=2"),
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(before_delete["messages"][0]["parked"], false);
    assert_eq!(before_delete["messages"][0]["body"], "bob-secret-5");
    assert_eq!(before_delete["messages"][1]["parked"], false);
    assert_eq!(before_delete["messages"][1]["body"], "alice-live-4");

    common::delete_user(&pool, bob).await.unwrap();
    let parked_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE parked_at IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(parked_count, 0);

    // Paging at limit=3 splits right between bob (seq 3) and alice (seq 2).
    let (status, page1) = request(
        address,
        Some(alice_tok),
        "GET",
        &format!("/v1/conversations/{conv_id}/messages?limit=3"),
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(page1["next_before"], 3);
    assert_eq!(page1["messages"].as_array().unwrap().len(), 3);
    assert_eq!(page1["messages"][0]["sequence_number"], 5);
    assert_eq!(page1["messages"][0]["sender_id"], bob.0.to_string());
    assert_eq!(
        page1["messages"][0]["sender_device_id"],
        bob_device.0.to_string()
    );
    assert_eq!(page1["messages"][0]["parked"], true);
    assert!(page1["messages"][0].get("body").is_none());
    assert_eq!(page1["messages"][1]["sequence_number"], 4);
    assert_eq!(page1["messages"][1]["sender_id"], alice.0.to_string());
    assert_eq!(page1["messages"][1]["parked"], false);
    assert_eq!(page1["messages"][1]["body"], "alice-live-4");
    assert_eq!(page1["messages"][2]["sequence_number"], 3);
    assert_eq!(page1["messages"][2]["sender_id"], bob.0.to_string());
    assert_eq!(page1["messages"][2]["parked"], true);
    assert!(page1["messages"][2].get("body").is_none());

    let (status, page2) = request(
        address,
        Some(alice_tok),
        "GET",
        &format!("/v1/conversations/{conv_id}/messages?before=3&limit=3"),
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert!(page2["next_before"].is_null());
    assert_eq!(page2["messages"].as_array().unwrap().len(), 2);
    assert_eq!(page2["messages"][0]["sequence_number"], 2);
    assert_eq!(page2["messages"][0]["sender_id"], alice.0.to_string());
    assert_eq!(page2["messages"][0]["parked"], false);
    assert_eq!(page2["messages"][0]["body"], "alice-live-2");
    assert_eq!(page2["messages"][1]["sequence_number"], 1);
    assert_eq!(page2["messages"][1]["sender_id"], bob.0.to_string());
    assert_eq!(page2["messages"][1]["parked"], true);
    assert!(page2["messages"][1].get("body").is_none());

    for page in [&page1, &page2] {
        assert!(!page.to_string().contains("bob-secret-"));
        let parsed: relay_protocol::http::ConversationMessagesResponse =
            serde_json::from_value(page.clone()).unwrap();
        assert!(!parsed.messages.is_empty());
    }

    cancel.cancel();
    server.await.unwrap().unwrap();
    pool.close().await;
}

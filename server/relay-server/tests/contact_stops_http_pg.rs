#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Transactional contact-change notification checks (ADR-063).
use relay_domain::{DeviceId, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::{
        outbox::{OutboxError, OutboxRow, OutboxWriter},
        postgres::{
            self, PgTx, PgUnitOfWork, conversations::PgConversationRepository,
            outbox::PgOutboxWriter, sync::PgSyncRepository, users::PgUserRepository,
        },
    },
    modules::{
        conversations::{
            ContactStopReason::{Block, Ended},
            ContactStopsService, ConversationHttpService, ConversationsService,
        },
        sync::SyncService,
        uow::StorageError,
        users::UserService,
    },
};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

type ContactEventRow = (Uuid, Option<Uuid>, Option<Uuid>, Option<i64>, Option<Uuid>);

struct FailOutbox;
impl OutboxWriter<PgTx> for FailOutbox {
    async fn insert_rows(&self, _: &mut PgTx, _: &[OutboxRow]) -> Result<(), OutboxError> {
        Err(StorageError.into())
    }
}

struct MissingStops;
impl relay_server::transport::http::ContactStopsApi for MissingStops {
    async fn change(
        &self,
        _: UserId,
        _: UserId,
        _: bool,
    ) -> Result<bool, relay_server::modules::conversations::ConversationsError> {
        Err(relay_server::modules::conversations::ConversationsError::NotFound)
    }
}

async fn person(pool: &PgPool, handle: &str) -> UserId {
    let id = UserId(Uuid::now_v7());
    sqlx::query("INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1, $2, $3, 'hash', now())")
        .bind(id.0).bind(handle).bind(format!("{handle}@example.com")).execute(pool).await.unwrap();
    id
}

#[tokio::test]
async fn owner_event_and_stop_commit_or_roll_back_together() {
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
    let owner = person(&pool, "owner_1").await;
    let peer = person(&pool, "peer_1").await;
    let chatless = person(&pool, "peer_2").await;
    let uow = PgUnitOfWork::new(pool.clone());
    let conversations =
        ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator);
    let users = UserService::new(PgUserRepository::new(pool.clone()));
    let (chat, _) = conversations
        .open_direct(owner, peer, &users)
        .await
        .unwrap();
    let stops = ContactStopsService::new(
        uow.clone(),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow.clone(), PgSyncRepository),
        PgOutboxWriter,
    );
    assert!(stops.create(owner, peer, Block).await.unwrap());
    assert!(!stops.create(owner, peer, Block).await.unwrap());
    assert!(stops.create(owner, chatless, Block).await.unwrap());
    assert!(
        stops
            .create(owner, UserId(Uuid::now_v7()), Block)
            .await
            .is_err()
    );
    let events: Vec<ContactEventRow> = sqlx::query_as("SELECT user_id, conversation_id, message_id, sequence_number, actor_id FROM user_events WHERE event_type = 'contact.changed'")
        .fetch_all(&pool).await.unwrap();
    assert_eq!(events, vec![(owner.0, Some(chat.id.0), None, None, None)]);
    let wakes: Vec<(Uuid,)> =
        sqlx::query_as("SELECT user_id FROM outbox_events WHERE topic = 'wake'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(wakes, vec![(owner.0,)]);
    assert!(stops.remove(owner, peer, Block).await.unwrap());
    assert!(!stops.remove(owner, peer, Block).await.unwrap());
    let events: Vec<(Uuid,)> =
        sqlx::query_as("SELECT user_id FROM user_events WHERE event_type = 'contact.changed'")
            .fetch_all(&pool)
            .await
            .unwrap();
    let wakes: Vec<(Uuid,)> =
        sqlx::query_as("SELECT user_id FROM outbox_events WHERE topic = 'wake'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(events, vec![(owner.0,), (owner.0,)]);
    assert_eq!(wakes, vec![(owner.0,), (owner.0,)]);
    assert!(stops.create(owner, peer, Block).await.unwrap());
    let failing = ContactStopsService::new(
        uow.clone(),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow, PgSyncRepository),
        FailOutbox,
    );
    assert!(failing.remove(owner, peer, Block).await.is_err());
    let count: (i64,) = sqlx::query_as("SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2 AND reason = 'block'").bind(owner.0).bind(peer.0).fetch_one(&pool).await.unwrap();
    assert_eq!(count.0, 1);
    let count: (i64,) =
        sqlx::query_as("SELECT count(*) FROM user_events WHERE event_type = 'contact.changed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count.0, 3);
    assert!(stops.create(owner, peer, Ended).await.unwrap());
    assert!(stops.create(peer, owner, Block).await.unwrap());
    assert!(stops.remove(owner, peer, Block).await.unwrap());
    let remaining: Vec<(Uuid, Uuid, String)> = sqlx::query_as("SELECT from_user, to_user, reason FROM contact_stops WHERE (from_user = $1 AND to_user = $2) OR (from_user = $2 AND to_user = $1)")
        .bind(owner.0).bind(peer.0).fetch_all(&pool).await.unwrap();
    assert_eq!(remaining.len(), 2);
    assert!(remaining.contains(&(owner.0, peer.0, "ended".into())));
    assert!(remaining.contains(&(peer.0, owner.0, "block".into())));
}

async fn request(
    address: std::net::SocketAddr,
    token: Option<&str>,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, serde_json::Value) {
    request_body(address, token, method, path, body, false, false).await
}

async fn request_body(
    address: std::net::SocketAddr,
    token: Option<&str>,
    method: &str,
    path: &str,
    body: &str,
    chunked: bool,
    oversized: bool,
) -> (u16, serde_json::Value) {
    let id = path
        .strip_prefix("/v1/contacts/")
        .and_then(|p| p.strip_suffix("/block"))
        .map(str::to_owned);
    let authorization = token
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let framing = if chunked {
        format!(
            "Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
            body.len()
        )
    } else {
        format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            if oversized { 2_097_153 } else { body.len() }
        )
    };
    let wire = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{authorization}Content-Type: application/json\r\n{framing}"
    );
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(if oversized {
                10
            } else {
                60
            })))
            .unwrap();
        stream.write_all(wire.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        let status = headers.split_whitespace().nth(1).unwrap().parse().unwrap();
        if status == 429 {
            assert!(
                headers
                    .lines()
                    .any(|line| line.to_ascii_lowercase().starts_with("retry-after: "))
            );
        }
        if let Some(id) = id.filter(|id| Uuid::parse_str(id).is_ok()) {
            assert!(!body.contains(&id));
        }
        let body: serde_json::Value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
        let code = match status {
            400 => Some("invalid_request"),
            401 => Some("unauthorized"),
            404 => Some("not_found"),
            429 => Some("rate_limited"),
            _ => None,
        };
        if let Some(code) = code {
            assert_eq!(body["code"], code);
        }
        (status, body)
    })
    .await
    .unwrap()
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

#[tokio::test]
async fn http_block_unblock_and_limit() {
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
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::fmt::MakeWriter;
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);
    struct LogWriter(Arc<Mutex<Vec<u8>>>);
    impl<'a> MakeWriter<'a> for Log {
        type Writer = LogWriter;
        fn make_writer(&'a self) -> LogWriter {
            LogWriter(self.0.clone())
        }
    }
    impl std::io::Write for LogWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let logs = Log::default();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(logs.clone())
            .finish(),
    )
    .unwrap();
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
    let owner = person(&pool, "owner_1").await;
    let peer = person(&pool, "peer_1").await;
    let untouched = person(&pool, "peer_4").await;
    let unverified = person(&pool, "peer_2").await;
    let deleted = person(&pool, "peer_3").await;
    let tester = person(&pool, "tester_1").await;
    let racer = person(&pool, "racer_1").await;
    let limited = person(&pool, "limited_1").await;
    let disabled_user = person(&pool, "disabled_1").await;
    sqlx::query("UPDATE users SET email_verified_at = NULL WHERE id = $1")
        .bind(unverified.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET deleted_at = now() WHERE id = $1")
        .bind(deleted.0)
        .execute(&pool)
        .await
        .unwrap();
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("test".into(), vec![("test".into(), pair.secret)]).unwrap();
    let owner_token = mint_bearer(&pool, &keys, owner).await;
    let peer_token = mint_bearer(&pool, &keys, peer).await;
    let tester_token = mint_bearer(&pool, &keys, tester).await;
    let racer_token = mint_bearer(&pool, &keys, racer).await;
    let limited_token = mint_bearer(&pool, &keys, limited).await;
    let disabled_token = mint_bearer(&pool, &keys, disabled_user).await;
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
    let mut state = AppState::new(Arc::new(auth));
    state.contact_stops_enabled = true;
    let uow = PgUnitOfWork::new(pool.clone());
    let stops = Arc::new(ContactStopsService::new(
        uow.clone(),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow, PgSyncRepository),
        PgOutboxWriter,
    ));
    let failing_state = state.clone().with_rate_limits(Default::default());
    let fake_state = state.clone().with_rate_limits(Default::default());
    let mut disabled = state.clone().with_rate_limits(Default::default());
    disabled.contact_stops_enabled = false;
    let chats = Arc::new(ConversationHttpService::new(
        ConversationsService::new(
            PgUnitOfWork::new(pool.clone()),
            PgConversationRepository,
            UuidV7Generator,
        ),
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(PgUnitOfWork::new(pool.clone()), PgSyncRepository),
        PgOutboxWriter,
        postgres::messaging::PgMessageRepository,
    ));
    let disabled_app = http::router_with_conversations(disabled.clone(), chats.clone())
        .merge(http::contact_stops_router(disabled, stops.clone()));
    let disabled_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let disabled_address = disabled_listener.local_addr().unwrap();
    let disabled_cancel = CancellationToken::new();
    let disabled_server = tokio::spawn(http::serve(
        disabled_listener,
        disabled_app,
        disabled_cancel.clone(),
    ));
    let app = http::router_with_conversations(state.clone(), chats)
        .merge(http::contact_stops_router(state, stops.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let cancel = CancellationToken::new();
    let server = tokio::spawn(http::serve(listener, app, cancel.clone()));
    let (status, opened) = request(
        address,
        Some(&owner_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"peer_1"}"#,
    )
    .await;
    assert_eq!(status, 201);
    let chat_id = opened["conversation"]["id"].as_str().unwrap();
    assert_eq!(opened["conversation"]["contact_state"]["can_block"], true);
    let single = format!("/v1/conversations/{chat_id}");
    for (server, expected) in [(address, true), (disabled_address, false)] {
        let (_, opened) = request(
            server,
            Some(&owner_token),
            "POST",
            "/v1/conversations/direct",
            r#"{"handle":"peer_1"}"#,
        )
        .await;
        assert_eq!(
            opened["conversation"]["contact_state"]["can_block"],
            expected
        );
        let (_, listed) = request(server, Some(&owner_token), "GET", "/v1/conversations", "").await;
        assert_eq!(
            listed["conversations"][0]["contact_state"]["can_block"],
            expected
        );
        let (_, read) = request(server, Some(&owner_token), "GET", &single, "").await;
        assert_eq!(read["conversation"]["contact_state"]["can_block"], expected);
    }
    let peer_path = format!("/v1/contacts/{peer}/block");
    let own_path = format!("/v1/contacts/{owner}/block");
    assert_eq!(request(address, None, "PUT", &peer_path, "").await.0, 401);
    assert_eq!(
        request(address, None, "DELETE", &peer_path, "").await.0,
        401
    );
    assert_eq!(
        request(address, Some(&owner_token), "PUT", &own_path, "")
            .await
            .0,
        400
    );
    assert_eq!(
        request(
            address,
            Some(&owner_token),
            "PUT",
            "/v1/contacts/invalid/block",
            ""
        )
        .await
        .0,
        400
    );
    assert_eq!(
        request(address, Some(&owner_token), "DELETE", &own_path, "")
            .await
            .0,
        400
    );
    assert_eq!(
        request(
            address,
            Some(&owner_token),
            "DELETE",
            "/v1/contacts/invalid/block",
            ""
        )
        .await
        .0,
        400
    );
    let missing = format!("/v1/contacts/{}/block", Uuid::now_v7());
    assert_eq!(
        request(address, Some(&owner_token), "PUT", &missing, "")
            .await
            .0,
        404
    );
    for id in [unverified, deleted] {
        let path = format!("/v1/contacts/{id}/block");
        let (status, body) = request(address, Some(&owner_token), "PUT", &path, "").await;
        assert_eq!(status, 404);
        assert!(!body.to_string().contains(&id.to_string()));
    }
    assert_eq!(
        request(address, Some(&owner_token), "DELETE", &missing, "")
            .await
            .0,
        204
    );
    for _ in 0..22 {
        assert_eq!(
            request(address, Some(&owner_token), "PUT", &peer_path, "")
                .await
                .0,
            204
        );
    }
    assert_eq!(
        request(address, Some(&owner_token), "DELETE", &peer_path, "")
            .await
            .0,
        429
    );
    assert_eq!(
        request(address, Some(&peer_token), "PUT", &own_path, "")
            .await
            .0,
        204
    );
    assert!(stops.create(owner, peer, Ended).await.unwrap());
    let untouched_path = format!("/v1/contacts/{untouched}/block");
    assert_eq!(
        request(
            disabled_address,
            Some(&owner_token),
            "PUT",
            &untouched_path,
            ""
        )
        .await
        .0,
        404
    );
    let absent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2",
    )
    .bind(owner.0)
    .bind(untouched.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(absent, 0);
    assert_eq!(
        request(disabled_address, Some(&owner_token), "PUT", &peer_path, "")
            .await
            .0,
        404
    );
    assert_eq!(
        request(
            disabled_address,
            Some(&owner_token),
            "DELETE",
            &peer_path,
            ""
        )
        .await
        .0,
        204
    );
    assert_eq!(
        request(
            disabled_address,
            Some(&owner_token),
            "DELETE",
            &peer_path,
            ""
        )
        .await
        .0,
        204
    );
    let remaining: Vec<(Uuid, Uuid, String)> = sqlx::query_as("SELECT from_user, to_user, reason FROM contact_stops WHERE (from_user = $1 AND to_user = $2) OR (from_user = $2 AND to_user = $1)")
        .bind(owner.0).bind(peer.0).fetch_all(&pool).await.unwrap();
    assert_eq!(remaining.len(), 2);
    assert!(remaining.contains(&(owner.0, peer.0, "ended".into())));
    assert!(remaining.contains(&(peer.0, owner.0, "block".into())));
    let tester_path = format!("/v1/contacts/{peer}/block");
    assert!(stops.create(tester, peer, Block).await.unwrap());
    for method in ["PUT", "DELETE"] {
        for (body, chunked, oversized) in
            [("x", false, false), ("x", true, false), ("x", false, true)]
        {
            let (status, response) = request_body(
                address,
                Some(&tester_token),
                method,
                &tester_path,
                body,
                chunked,
                oversized,
            )
            .await;
            assert_eq!(status, 400);
            assert_eq!(response["code"], "invalid_request");
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2 AND reason = 'block'")
                .bind(tester.0).bind(peer.0).fetch_one(&pool).await.unwrap();
            assert_eq!(count, 1);
        }
        let (status, response) = request(
            address,
            Some(&tester_token),
            method,
            "/v1/contacts/%FF/block",
            "",
        )
        .await;
        assert_eq!(status, 400);
        assert_eq!(response["code"], "invalid_request");
    }
    for id in [unverified, deleted] {
        sqlx::query(
            "INSERT INTO contact_stops (from_user, to_user, reason) VALUES ($1, $2, 'block')",
        )
        .bind(tester.0)
        .bind(id.0)
        .execute(&pool)
        .await
        .unwrap();
        let path = format!("/v1/contacts/{id}/block");
        assert_eq!(
            request(address, Some(&tester_token), "DELETE", &path, "")
                .await
                .0,
            204
        );
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2",
        )
        .bind(tester.0)
        .bind(id.0)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 0);
    }
    assert!(stops.create(limited, peer, Block).await.unwrap());
    for _ in 0..30 {
        assert_eq!(
            request(
                address,
                Some(&limited_token),
                "PUT",
                "/v1/contacts/invalid/block",
                ""
            )
            .await
            .0,
            400
        );
    }
    for method in ["PUT", "DELETE"] {
        for (body, oversized) in [("", false), ("x", true)] {
            let (status, response) = request_body(
                address,
                Some(&limited_token),
                method,
                &tester_path,
                body,
                false,
                oversized,
            )
            .await;
            assert_eq!(status, 429);
            assert_eq!(response["code"], "rate_limited");
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2 AND reason = 'block'")
                .bind(limited.0).bind(peer.0).fetch_one(&pool).await.unwrap();
            assert_eq!(count, 1);
        }
    }
    for _ in 0..30 {
        assert_eq!(
            request(
                disabled_address,
                Some(&disabled_token),
                "PUT",
                &tester_path,
                ""
            )
            .await
            .0,
            404
        );
    }
    let (status, response) = request(
        disabled_address,
        Some(&disabled_token),
        "PUT",
        &tester_path,
        "",
    )
    .await;
    assert_eq!(status, 429);
    assert_eq!(response["code"], "rate_limited");

    let fake_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fake_address = fake_listener.local_addr().unwrap();
    let fake_cancel = CancellationToken::new();
    let fake_server = tokio::spawn(http::serve(
        fake_listener,
        http::contact_stops_router(fake_state, Arc::new(MissingStops)),
        fake_cancel.clone(),
    ));
    for (method, expected, code) in [("PUT", 404, "not_found"), ("DELETE", 401, "unauthorized")] {
        let (status, response) =
            request(fake_address, Some(&tester_token), method, &tester_path, "").await;
        assert_eq!(status, expected);
        assert_eq!(response["code"], code);
    }
    fake_cancel.cancel();
    fake_server.await.unwrap().unwrap();

    let (status, _) = request(
        address,
        Some(&racer_token),
        "POST",
        "/v1/conversations/direct",
        r#"{"handle":"peer_1"}"#,
    )
    .await;
    assert_eq!(status, 201);
    let mut previous = 0_i64;
    for _ in 0..8 {
        let before_events: i64 = sqlx::query_scalar("SELECT count(*) FROM user_events WHERE user_id = $1 AND event_type = 'contact.changed'").bind(racer.0).fetch_one(&pool).await.unwrap();
        let before_wakes: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM outbox_events WHERE user_id = $1 AND topic = 'wake'",
        )
        .bind(racer.0)
        .fetch_one(&pool)
        .await
        .unwrap();
        let (put, delete) = tokio::join!(
            request(address, Some(&racer_token), "PUT", &tester_path, ""),
            request(address, Some(&racer_token), "DELETE", &tester_path, "")
        );
        assert_eq!(put.0, 204);
        assert_eq!(delete.0, 204);
        let current: i64 = sqlx::query_scalar("SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2 AND reason = 'block'").bind(racer.0).bind(peer.0).fetch_one(&pool).await.unwrap();
        let events: i64 = sqlx::query_scalar("SELECT count(*) FROM user_events WHERE user_id = $1 AND event_type = 'contact.changed'").bind(racer.0).fetch_one(&pool).await.unwrap();
        let wakes: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM outbox_events WHERE user_id = $1 AND topic = 'wake'",
        )
        .bind(racer.0)
        .fetch_one(&pool)
        .await
        .unwrap();
        let changes = if current == previous { 2 } else { 1 };
        assert_eq!(events - before_events, changes);
        assert_eq!(wakes - before_wakes, changes);
        previous = current;
    }
    let fail_uow = PgUnitOfWork::new(pool.clone());
    let failing_stops = Arc::new(ContactStopsService::new(
        fail_uow.clone(),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(fail_uow, PgSyncRepository),
        FailOutbox,
    ));
    let fail_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fail_address = fail_listener.local_addr().unwrap();
    let fail_cancel = CancellationToken::new();
    let fail_server = tokio::spawn(http::serve(
        fail_listener,
        http::contact_stops_router(failing_state, failing_stops),
        fail_cancel.clone(),
    ));
    let before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_events WHERE event_type = 'contact.changed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let (status, body) = request(fail_address, Some(&owner_token), "PUT", &peer_path, "").await;
    assert_eq!(status, 500);
    assert_eq!(body["code"], "internal");
    let after: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_events WHERE event_type = 'contact.changed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(before, after);
    let blocks: i64 = sqlx::query_scalar("SELECT count(*) FROM contact_stops WHERE from_user = $1 AND to_user = $2 AND reason = 'block'").bind(owner.0).bind(peer.0).fetch_one(&pool).await.unwrap();
    assert_eq!(blocks, 0);
    fail_cancel.cancel();
    fail_server.await.unwrap().unwrap();
    let captured = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(captured.contains("/v1/contacts/{user_id}/block"));
    for id in [owner, peer, untouched, unverified, deleted] {
        assert!(!captured.contains(&id.to_string()));
    }
    disabled_cancel.cancel();
    disabled_server.await.unwrap().unwrap();
    cancel.cancel();
    server.await.unwrap().unwrap();
}

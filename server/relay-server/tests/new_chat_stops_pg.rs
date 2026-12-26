#![allow(clippy::unwrap_used, clippy::expect_used)]
//! New chats and stops serialize at the pair lock (ADR-063, BE-006).
use relay_domain::{ConversationId, DeviceId, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository,
        messaging::PgMessageRepository, outbox::PgOutboxWriter, sync::PgSyncRepository,
        users::PgUserRepository,
    },
    modules::{
        conversations::{
            ContactStopReason::{Block, Ended},
            ContactStopRepository, ContactStopsService, ConversationApi, ConversationHttpService,
            ConversationRepository, ConversationsError, ConversationsService, DirectKey,
        },
        sync::SyncService,
        users::{Handle, UserService},
    },
};
use sqlx::{AssertSqlSafe, PgPool};
use std::time::Duration;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use uuid::Uuid;

async fn setup() -> (ContainerAsync<Postgres>, PgPool, UserId, UserId) {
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
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let a = UserId(Uuid::now_v7());
    let b = UserId(Uuid::now_v7());
    for (id, handle) in [(a, "person_a"), (b, "person_b")] {
        sqlx::query("INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1, $2, $3, 'hash', now())")
            .bind(id.0).bind(handle).bind(format!("{handle}@example.com")).execute(&pool).await.unwrap();
    }
    (container, pool, a, b)
}
fn chats(pool: &PgPool) -> impl ConversationApi {
    let uow = PgUnitOfWork::new(pool.clone());
    ConversationHttpService::new(
        ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow, PgSyncRepository),
        PgOutboxWriter,
        PgMessageRepository,
    )
}
fn stops(
    pool: &PgPool,
) -> ContactStopsService<
    PgUnitOfWork,
    PgConversationRepository,
    PgUserRepository,
    PgSyncRepository,
    PgOutboxWriter,
> {
    ContactStopsService::new(
        PgUnitOfWork::new(pool.clone()),
        PgConversationRepository,
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(PgUnitOfWork::new(pool.clone()), PgSyncRepository),
        PgOutboxWriter,
    )
}
async fn wait(pool: &PgPool, sql: &'static str) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while !sqlx::query_scalar::<_, bool>(sql)
            .fetch_one(pool)
            .await
            .unwrap()
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("transaction must reach barrier");
}
const PAUSED: &str = "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory' AND NOT granted AND classid = 0 AND objid = 811)";
const PAIR_WAIT: &str = "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory' AND NOT granted AND classid::bigint >> 16 = 21068)";

#[tokio::test]
async fn stop_and_open_serialize_in_both_orders() {
    for stop_first in [true, false] {
        for reverse in [true, false] {
            for reason in [Block, Ended] {
                let (_container, pool, a, b) = setup().await;
                let (from, to) = if reverse { (b, a) } else { (a, b) };
                let trigger = if stop_first {
                    "contact_stops"
                } else {
                    "conversations"
                };
                sqlx::raw_sql(AssertSqlSafe(format!("CREATE FUNCTION pause_new_chat() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_advisory_xact_lock_shared(811); RETURN NULL; END $$; CREATE TRIGGER pause_new_chat AFTER INSERT ON {trigger} FOR EACH STATEMENT EXECUTE FUNCTION pause_new_chat()")))
                    .execute(&pool).await.unwrap();
                let mut barrier = pool.begin().await.unwrap();
                sqlx::query("SELECT pg_advisory_xact_lock(811)")
                    .execute(&mut *barrier)
                    .await
                    .unwrap();
                let p = pool.clone();
                let first = tokio::spawn(async move {
                    if stop_first {
                        stops(&p).create(from, to, reason).await.unwrap();
                    } else {
                        chats(&p)
                            .open_direct_by_handle(a, Handle::parse("person_b").unwrap())
                            .await
                            .unwrap();
                    }
                });
                wait(&pool, PAUSED).await;
                let p = pool.clone();
                let second = tokio::spawn(async move {
                    if stop_first {
                        assert_eq!(
                            chats(&p)
                                .open_direct_by_handle(a, Handle::parse("person_b").unwrap())
                                .await,
                            Err(ConversationsError::NotFound)
                        );
                    } else {
                        assert!(stops(&p).create(from, to, reason).await.unwrap());
                    }
                });
                wait(&pool, PAIR_WAIT).await;
                barrier.commit().await.unwrap();
                first.await.unwrap();
                second.await.unwrap();
                let positions: (Option<i64>, Option<i64>) = sqlx::query_as(
                    "SELECT frozen_delivered_sequence, frozen_read_sequence FROM contact_stops",
                )
                .fetch_one(&pool)
                .await
                .unwrap();
                assert_eq!(
                    positions,
                    if stop_first {
                        (None, None)
                    } else {
                        (Some(0), Some(0))
                    }
                );
                if stop_first {
                    for table in [
                        "conversations",
                        "conversation_members",
                        "conversation_counters",
                        "user_events",
                        "user_event_counters",
                        "outbox_events",
                    ] {
                        let count: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
                            "SELECT count(*) FROM {table}"
                        )))
                        .fetch_one(&pool)
                        .await
                        .unwrap();
                        assert_eq!(count, 0, "{table}");
                    }
                    assert!(stops(&pool).remove(from, to, reason).await.unwrap());
                    assert!(
                        chats(&pool)
                            .open_direct_by_handle(a, Handle::parse("person_b").unwrap())
                            .await
                            .unwrap()
                            .1
                    );
                } else {
                    assert!(
                        !chats(&pool)
                            .open_direct_by_handle(a, Handle::parse("person_b").unwrap())
                            .await
                            .unwrap()
                            .1
                    );
                }
            }
        }
    }
}

#[tokio::test]
async fn second_lookup_finds_chat_before_checking_stop() {
    let (_container, pool, a, b) = setup().await;
    let repo = PgConversationRepository;
    let mut tx = pool.begin().await.unwrap();
    repo.lock_pair(&mut tx, a, b).await.unwrap();
    let p = pool.clone();
    let open = tokio::spawn(async move {
        chats(&p)
            .open_direct_by_handle(a, Handle::parse("person_b").unwrap())
            .await
            .unwrap()
    });
    wait(&pool, PAIR_WAIT).await;
    let id = ConversationId(Uuid::now_v7());
    repo.create_direct(&mut tx, id, &DirectKey::new(a, b).unwrap(), a, b)
        .await
        .unwrap();
    sqlx::query("INSERT INTO contact_stops (from_user, to_user, reason) VALUES ($1, $2, 'block')")
        .bind(b.0)
        .bind(a.0)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (chat, created) = open.await.unwrap();
    assert_eq!(chat.id, id);
    assert!(!created);
    for table in ["user_events", "user_event_counters", "outbox_events"] {
        let count: i64 = sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
}

#[tokio::test]
async fn existing_chat_opens_without_pair_or_user_locks() {
    let (_container, pool, a, b) = setup().await;
    let (chat, created) = chats(&pool)
        .open_direct_by_handle(a, Handle::parse("person_b").unwrap())
        .await
        .unwrap();
    assert!(created);
    let mut tx = pool.begin().await.unwrap();
    PgConversationRepository
        .lock_pair(&mut tx, a, b)
        .await
        .unwrap();
    sqlx::query("SELECT id FROM users WHERE id = $1 OR id = $2 ORDER BY id FOR UPDATE")
        .bind(a.0)
        .bind(b.0)
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    let (found, created) = tokio::time::timeout(
        Duration::from_secs(5),
        chats(&pool).open_direct_by_handle(a, Handle::parse("person_b").unwrap()),
    )
    .await
    .expect("existing chat must not wait for locks")
    .unwrap();
    assert_eq!(found.id, chat.id);
    assert!(!created);
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn unverified_peer_is_refused_by_direct_service_without_writes() {
    let (_container, pool, a, b) = setup().await;
    sqlx::query("UPDATE users SET email_verified_at = NULL WHERE id = $1")
        .bind(b.0)
        .execute(&pool)
        .await
        .unwrap();
    let service = ConversationsService::new(
        PgUnitOfWork::new(pool.clone()),
        PgConversationRepository,
        UuidV7Generator,
    );
    let users = UserService::new(PgUserRepository::new(pool.clone()));
    assert_eq!(
        service.open_direct(a, b, &users).await,
        Err(ConversationsError::NotFound)
    );
    for table in [
        "conversations",
        "conversation_members",
        "conversation_counters",
        "user_events",
        "user_event_counters",
        "outbox_events",
    ] {
        let count: i64 = sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
}

#[tokio::test]
async fn new_chat_locks_lower_user_first_for_either_caller() {
    for caller_is_lower in [true, false] {
        let (_container, pool, a, b) = setup().await;
        let (low, high) = if a.0 < b.0 { (a, b) } else { (b, a) };
        let (caller, handle) = if caller_is_lower == (a == low) {
            (a, "person_b")
        } else {
            (b, "person_a")
        };
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")
            .bind(low.0)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        let p = pool.clone();
        let open = tokio::spawn(async move {
            chats(&p)
                .open_direct_by_handle(caller, Handle::parse(handle).unwrap())
                .await
        });
        wait(&pool, "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'transactionid' AND NOT granted)").await;
        let mut probe = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE NOWAIT")
            .bind(high.0)
            .fetch_one(&mut *probe)
            .await
            .unwrap();
        probe.commit().await.unwrap();
        tx.commit().await.unwrap();
        assert!(open.await.unwrap().unwrap().1);
    }
}

#[tokio::test]
async fn concurrent_opens_create_one_chat_and_two_events() {
    let (_container, pool, a, b) = setup().await;
    sqlx::raw_sql("CREATE FUNCTION pause_new_chat() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_advisory_xact_lock_shared(811); RETURN NULL; END $$; CREATE TRIGGER pause_new_chat AFTER INSERT ON conversations FOR EACH STATEMENT EXECUTE FUNCTION pause_new_chat()")
        .execute(&pool).await.unwrap();
    let mut barrier = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(811)")
        .execute(&mut *barrier)
        .await
        .unwrap();
    let p = pool.clone();
    let first = tokio::spawn(async move {
        chats(&p)
            .open_direct_by_handle(a, Handle::parse("person_b").unwrap())
            .await
            .unwrap()
    });
    wait(&pool, PAUSED).await;
    let p = pool.clone();
    let second = tokio::spawn(async move {
        chats(&p)
            .open_direct_by_handle(b, Handle::parse("person_a").unwrap())
            .await
            .unwrap()
    });
    wait(&pool, PAIR_WAIT).await;
    barrier.commit().await.unwrap();
    let (x, y) = (first.await.unwrap(), second.await.unwrap());
    assert_eq!(x.0.id, y.0.id);
    assert_ne!(x.1, y.1);
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_events WHERE event_type = 'conversation.created'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 2);
    let mut members = [a.0, b.0];
    members.sort();
    let events: Vec<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM user_events WHERE event_type = 'conversation.created' ORDER BY user_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(events, members);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM conversations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let wakes: Vec<(Uuid, String, serde_json::Value)> =
        sqlx::query_as("SELECT user_id, topic, payload FROM outbox_events ORDER BY user_id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(wakes.len(), 3);
    for member in members {
        assert!(wakes.contains(&(member, "wake".into(), serde_json::json!({"event_head": 1}))));
    }
    assert!(wakes.contains(&(b.0, "push".into(), serde_json::json!({"event_head": 1}))));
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
        http::router_with_conversations(AppState::new(Arc::new(auth)), Arc::new(chats(pool)));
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

async fn response(
    address: std::net::SocketAddr,
    token: &str,
    handle: &str,
) -> (u16, Vec<String>, Vec<u8>) {
    let body = format!("{{\"handle\":\"{handle}\"}}");
    let request = format!(
        "POST /v1/conversations/direct HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).unwrap();
        let split = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let status = std::str::from_utf8(&bytes[..split])
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let headers = std::str::from_utf8(&bytes[..split])
            .unwrap()
            .split("\r\n")
            .filter(|line| !line.to_ascii_lowercase().starts_with("date:"))
            .map(str::to_owned)
            .collect();
        (status, headers, bytes[split + 4..].to_vec())
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn stopped_http_response_matches_unknown_name() {
    let (_container, pool, a, b) = setup().await;
    stops(&pool).create(b, a, Block).await.unwrap();
    let (address, tokens, cancel, server) = setup_cursor_test_server(&pool, &[a]).await;
    let stopped = response(address, &tokens[0], "person_b").await;
    let unknown = response(address, &tokens[0], "missing_person").await;
    assert_eq!(stopped.0, 404);
    assert_eq!(stopped, unknown);
    cancel.cancel();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn deletion_and_creation_serialize_in_both_orders() {
    for deletion_first in [true, false] {
        for deleted_caller in [true, false] {
            let (_container, pool, a, b) = setup().await;
            let deleted = if deleted_caller { a } else { b };
            if deletion_first {
                let mut tx = pool.begin().await.unwrap();
                sqlx::query("UPDATE users SET deleted_at = now() WHERE id = $1")
                    .bind(deleted.0)
                    .execute(&mut *tx)
                    .await
                    .unwrap();
                let p = pool.clone();
                let open = tokio::spawn(async move {
                    chats(&p)
                        .open_direct_by_handle(a, Handle::parse("person_b").unwrap())
                        .await
                });
                wait(&pool, "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'transactionid' AND NOT granted)").await;
                tx.commit().await.unwrap();
                assert_eq!(open.await.unwrap(), Err(ConversationsError::NotFound));
                let count: i64 = sqlx::query_scalar("SELECT count(*) FROM conversations")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
                assert_eq!(count, 0);
            } else {
                sqlx::raw_sql("CREATE FUNCTION pause_new_chat() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_advisory_xact_lock_shared(811); RETURN NULL; END $$; CREATE TRIGGER pause_new_chat AFTER INSERT ON conversations FOR EACH STATEMENT EXECUTE FUNCTION pause_new_chat()")
                    .execute(&pool).await.unwrap();
                let mut barrier = pool.begin().await.unwrap();
                sqlx::query("SELECT pg_advisory_xact_lock(811)")
                    .execute(&mut *barrier)
                    .await
                    .unwrap();
                let p = pool.clone();
                let open = tokio::spawn(async move {
                    chats(&p)
                        .open_direct_by_handle(a, Handle::parse("person_b").unwrap())
                        .await
                        .unwrap()
                });
                wait(&pool, PAUSED).await;
                let p = pool.clone();
                let deletion = tokio::spawn(async move {
                    sqlx::query("UPDATE users SET deleted_at = now() WHERE id = $1")
                        .bind(deleted.0)
                        .execute(&p)
                        .await
                        .unwrap()
                });
                wait(&pool, "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'transactionid' AND NOT granted)").await;
                barrier.commit().await.unwrap();
                assert!(open.await.unwrap().1);
                deletion.await.unwrap();
            }
        }
    }
}

#[tokio::test]
async fn all_stops_must_be_removed_before_creation() {
    let (_container, pool, a, b) = setup().await;
    let stops = stops(&pool);
    assert!(stops.create(a, b, Block).await.unwrap());
    assert!(stops.create(a, b, Ended).await.unwrap());
    assert!(stops.create(b, a, Block).await.unwrap());
    for (from, to, reason) in [(a, b, Block), (a, b, Ended), (b, a, Block)] {
        assert_eq!(
            chats(&pool)
                .open_direct_by_handle(a, Handle::parse("person_b").unwrap())
                .await,
            Err(ConversationsError::NotFound)
        );
        assert!(stops.remove(from, to, reason).await.unwrap());
    }
    assert!(
        chats(&pool)
            .open_direct_by_handle(a, Handle::parse("person_b").unwrap())
            .await
            .unwrap()
            .1
    );
}

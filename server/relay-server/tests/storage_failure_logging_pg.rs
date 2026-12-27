#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Storage failures log a sanitized, structured cause (OPS-008, SEC-001). PG-backed; needs Docker.
//!
//! A pool held by the test forces the real `PoolTimedOut` path that returned HTTP 500 on
//! `GET /v1/ws` and failed outbox batches under host load. The logs must name the failed
//! stage, storage operation and error kind, without tokens, emails, handles or bound
//! parameter values, and the HTTP status must stay unchanged.

#[path = "common/database.rs"]
mod database;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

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
            publisher::{AtomicOutboxMetrics, OutboxPublisher},
        },
        postgres::{
            self, PgUnitOfWork,
            conversations::PgConversationRepository,
            failure::log_storage_failure,
            messaging::PgMessageRepository,
            outbox::{PgOutboxStore, PgOutboxWriter},
            ports::{PgAuthPorts, PgMessagingPorts, PgReceiptsPorts},
            sync::PgSyncRepository,
            users::PgUserRepository,
        },
    },
    modules::{
        auth::{
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, OpaqueToken, PasswordHasherPool,
            TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        conversations::{ConversationHttpService, ConversationsService},
        messaging::MessagingService,
        receipts::ReceiptsService,
        sync::SyncService,
        users::UserService,
    },
    telemetry::RedactingMakeWriter,
    transport::{
        http::{self, state::AppState},
        ws::{ConnectionRegistry, UpgradeHook, UpgradeStage, WsState, kicker::RegistryKicker},
    },
};
use serde_json::Value;
use sqlx::{PgPool, Postgres, pool::PoolConnection, postgres::PgPoolOptions};
use time::OffsetDateTime;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Error as WsError, client::IntoClientRequest, http::HeaderValue},
};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::fmt::MakeWriter;
use uuid::Uuid;

const HANDLE: &str = "pool_timeout_alice";
const TIGHT_ACQUIRE: Duration = Duration::from_secs(1);

struct UnusedEmail;
impl EmailSender for UnusedEmail {
    async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
        Err(EmailError::Delivery)
    }
}

#[derive(Clone, Default)]
struct Buf(Arc<Mutex<Vec<u8>>>);
impl<'a> MakeWriter<'a> for Buf {
    type Writer = BufWriter;
    fn make_writer(&'a self) -> Self::Writer {
        BufWriter(self.0.clone())
    }
}
struct BufWriter(Arc<Mutex<Vec<u8>>>);
impl std::io::Write for BufWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("lock").extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Buf {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().expect("lock").clone()).unwrap()
    }

    /// Captured JSON events with `target` and `message`.
    fn events(&self, target: &str, message: &str) -> Vec<Value> {
        self.text()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|event| event["target"] == target && event["fields"]["message"] == message)
            .collect()
    }
}

/// Installs the production JSON + redaction subscriber for this test's thread.
fn capture() -> (Buf, tracing::dispatcher::DefaultGuard) {
    let buf = Buf::default();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_writer(RedactingMakeWriter::new(buf.clone()))
        .finish();
    let guard = tracing::dispatcher::set_default(&tracing::Dispatch::new(subscriber));
    (buf, guard)
}

async fn start_pg() -> (database::Guard, String, PgPool) {
    let (container, db_url) = database::start().await;
    let db_config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    (container, db_url, pool)
}

#[tokio::test]
async fn push_registration_storage_failure_redacts_address_and_digest() {
    use relay_server::{
        infrastructure::postgres::devices::PgDeviceRepository,
        modules::auth::{AuthenticatedCaller, hash_token},
    };
    use std::fmt::Write as _;
    let (_container, _, pool) = start_pg().await;
    let (user, device, session) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    let now = OffsetDateTime::now_utc();
    sqlx::query("INSERT INTO users (id, handle, email, password_hash) VALUES ($1, 'push_log_test', 'push-log@example.test', 'hash')")
        .bind(user).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(device)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at) VALUES ($1, $2, $3, $4, $5)")
        .bind(session).bind(device).bind(Uuid::now_v7()).bind(session.as_bytes().as_slice()).bind(now + time::Duration::days(1))
        .execute(&pool).await.unwrap();
    sqlx::query("CREATE FUNCTION reject_push_log() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'address % digest %', NEW.push_token, encode(NEW.push_address_digest, 'hex'); END $$")
        .execute(&pool).await.unwrap();
    sqlx::query("CREATE TRIGGER reject_push_log BEFORE UPDATE ON devices FOR EACH ROW EXECUTE FUNCTION reject_push_log()")
        .execute(&pool).await.unwrap();
    let address = "push-secret-redaction-test";
    let mut digest = String::new();
    for byte in hash_token(address) {
        write!(&mut digest, "{byte:02x}").unwrap();
    }
    let (buf, guard) = capture();
    let result = PgDeviceRepository::new(pool)
        .register_push_address(
            AuthenticatedCaller {
                user_id: UserId(user),
                device_id: DeviceId(device),
                session_id: SessionId(session),
            },
            Some(("fcm", "token", address)),
            now,
        )
        .await;
    assert!(result.is_err());
    drop(guard);
    let logs = buf.text();
    assert!(logs.contains("devices.register_push"));
    assert!(!logs.contains(address));
    assert!(!logs.contains(&digest));
}

/// A one-connection pool whose acquire times out quickly once the test holds it.
/// `connect` opens the single connection under the same short timeout, so a slow host
/// is retried here rather than failing the setup; the opened connection stays idle and
/// later acquires reuse it without connecting again.
async fn tight_pool(db_url: &str) -> PgPool {
    let mut attempts = 0;
    loop {
        match PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(TIGHT_ACQUIRE)
            .connect(db_url)
            .await
        {
            Ok(pool) => return pool,
            Err(_) if attempts < 20 => {
                attempts += 1;
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(err) => panic!("tight pool did not connect: {err}"),
        }
    }
}

/// Inserts a verified user with one device and session and returns its bearer token.
async fn issue_token(pool: &PgPool, keys: &TokenKeyring) -> String {
    let user = UserId(Uuid::now_v7());
    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1, $2, $3, 'hash', now())",
    )
    .bind(user.0)
    .bind(HANDLE)
    .bind(format!("{HANDLE}@example.com"))
    .execute(pool)
    .await
    .unwrap();
    let device = DeviceId(Uuid::now_v7());
    let session = SessionId(Uuid::now_v7());
    let now = OffsetDateTime::now_utc();
    let (_, refresh_token_hash) = OpaqueToken::generate().unwrap();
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
    .bind(refresh_token_hash.as_slice())
    .bind(now + time::Duration::days(1))
    .execute(pool)
    .await
    .unwrap();
    keys.issue(&AccessClaims {
        user_id: user,
        device_id: device,
        session_id: session,
        issued_at: now,
        expires_at: now + ACCESS_TOKEN_LIFETIME,
    })
    .unwrap()
}

/// Status of a refused upgrade.
async fn upgrade_status(url: &str, token: &str) -> u16 {
    let mut request = url.into_client_request().unwrap();
    request.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    match connect_async(request).await {
        Err(WsError::Http(response)) => response.status().as_u16(),
        Err(other) => panic!("expected an HTTP rejection, got {other:?}"),
        Ok(_) => panic!("upgrade unexpectedly succeeded"),
    }
}

fn assert_no_sensitive_values(captured: &str, token: &str) {
    assert!(!captured.contains(token), "access token leaked to logs");
    assert!(!captured.contains(HANDLE), "handle or email leaked to logs");
    assert!(!captured.contains("@example.com"), "email leaked to logs");
    // The raw `sqlx::Error` Display is never logged, only the sanitized kind.
    assert!(
        !captured.contains("pool timed out while waiting"),
        "raw sqlx error text logged"
    );
}

fn assert_storage_cause(buf: &Buf, operation: &str, kind: &str) {
    let events = buf.events("relay::storage", "storage operation failed");
    assert!(
        events
            .iter()
            .any(|e| e["fields"]["operation"] == operation && e["fields"]["kind"] == kind),
        "expected storage cause operation={operation} kind={kind}; captured: {}",
        buf.text()
    );
}

#[tokio::test]
async fn ws_upgrade_pool_timeout_logs_sanitized_cause_and_keeps_500() {
    let (_container, db_url, admin) = start_pg().await;
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("pool".into(), vec![("pool".into(), pair.secret)]).unwrap();
    let token = issue_token(&admin, &keys).await;

    let pool = tight_pool(&db_url).await;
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

    // After the extractor passes, the hook can take the pool's only connection so the
    // upgrade's own session lookup times out.
    let hold_after_auth = Arc::new(Mutex::new(false));
    let stash: Arc<Mutex<Option<PoolConnection<Postgres>>>> = Arc::new(Mutex::new(None));
    let hook: UpgradeHook = {
        let (pool, hold_after_auth, stash) = (pool.clone(), hold_after_auth.clone(), stash.clone());
        Arc::new(move |stage| {
            let (pool, hold_after_auth, stash) =
                (pool.clone(), hold_after_auth.clone(), stash.clone());
            Box::pin(async move {
                if stage == UpgradeStage::Authenticated && *hold_after_auth.lock().unwrap() {
                    let conn = pool.acquire().await.unwrap();
                    *stash.lock().unwrap() = Some(conn);
                }
            })
        })
    };
    let shutdown = CancellationToken::new();
    let ws_state = WsState::new(
        Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone()))),
        Arc::new(SyncService::new(uow, PgSyncRepository)),
        Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone()))),
        Arc::new(InProcessWakeBus::default()),
        registry,
        shutdown.clone(),
    )
    .with_upgrade_hook(hook);
    let router = http::router_with_chat(AppState::new(auth), conversations, ws_state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/v1/ws", listener.local_addr().unwrap());
    tokio::spawn(http::serve(listener, router, shutdown.clone()));

    let (buf, guard) = capture();

    // 1. The bearer extractor's session check cannot get a connection.
    let held = pool.acquire().await.unwrap();
    assert_eq!(upgrade_status(&url, &token).await, 500, "status unchanged");
    drop(held);
    assert_storage_cause(&buf, "session_is_active", "pool_timeout");
    assert!(
        buf.events("relay::auth", "request authentication failed")
            .iter()
            .any(|e| e["fields"]["stage"] == "access_session_check"
                && e["fields"]["error"] == "internal"),
        "extractor stage not logged; captured: {}",
        buf.text()
    );

    // 2. The upgrade's session-family lookup cannot get a connection.
    *hold_after_auth.lock().unwrap() = true;
    assert_eq!(upgrade_status(&url, &token).await, 500, "status unchanged");
    *hold_after_auth.lock().unwrap() = false;
    drop(stash.lock().unwrap().take());
    assert_storage_cause(&buf, "session_family_of", "pool_timeout");
    let upgrade_failures = buf.events(
        "relay_server::transport::ws::upgrade",
        "websocket upgrade failed",
    );
    assert!(
        upgrade_failures
            .iter()
            .any(|e| e["fields"]["stage"] == "session_family" && e["fields"]["error"] == "internal"),
        "upgrade stage not logged; captured: {}",
        buf.text()
    );

    drop(guard);
    shutdown.cancel();
    assert_no_sensitive_values(&buf.text(), &token);
}

#[tokio::test]
async fn outbox_batch_pool_timeout_logs_sanitized_cause() {
    let (_container, db_url, _admin) = start_pg().await;
    let pool = tight_pool(&db_url).await;
    let (buf, guard) = capture();

    let held = pool.acquire().await.unwrap();
    let cancel = CancellationToken::new();
    let publisher = OutboxPublisher::new(
        PgOutboxStore::new(pool.clone()),
        Arc::new(InProcessWakeBus::default()),
        Arc::new(AtomicOutboxMetrics::default()),
    );
    let worker = tokio::spawn(publisher.run(cancel.clone()));
    tokio::time::timeout(Duration::from_secs(30), async {
        while buf
            .events("relay::outbox", "outbox batch failed")
            .is_empty()
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("outbox batch failure was not logged");
    cancel.cancel();
    worker.await.unwrap();
    drop(held);
    drop(guard);

    let batch = buf.events("relay::outbox", "outbox batch failed");
    assert!(
        batch
            .iter()
            .all(|e| e["fields"]["error"] == "storage unavailable"),
        "batch failure lacks its error variant; captured: {}",
        buf.text()
    );
    assert_storage_cause(&buf, "outbox_lag", "pool_timeout");
    assert!(
        !buf.text().contains("pool timed out while waiting"),
        "raw sqlx error text logged"
    );
}

#[tokio::test]
async fn database_error_cause_logs_sqlstate_never_parameter_values() {
    let (_container, _db_url, pool) = start_pg().await;
    let secret = "SECRET-PARAM-VALUE-7f3a";
    let err = sqlx::query("SELECT $1::uuid")
        .bind(secret)
        .execute(&pool)
        .await
        .expect_err("invalid uuid text must fail");
    // Why the Display is never logged: PostgreSQL echoes the bound value.
    assert!(err.to_string().contains(secret));

    let (buf, guard) = capture();
    log_storage_failure("probe", &err);
    drop(guard);

    let events = buf.events("relay::storage", "storage operation failed");
    assert_eq!(events.len(), 1, "captured: {}", buf.text());
    assert_eq!(events[0]["fields"]["operation"], "probe");
    assert_eq!(events[0]["fields"]["kind"], "database");
    assert_eq!(events[0]["fields"]["sqlstate"], "22P02");
    assert!(!buf.text().contains(secret), "bound parameter value leaked");
}

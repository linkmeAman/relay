#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    io,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{DeviceId, SessionId, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{self, ports::PgAuthPorts},
    modules::{
        auth::{
            AuthService, PasswordHasherPool, SessionKicker, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        devices::Platform,
        users::{Email, Handle, Password},
    },
    transport::http::{self, state::AppState},
};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Barrier,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Default)]
struct RecordingEmailSender {
    messages: Arc<Mutex<Vec<OutgoingEmail>>>,
}

impl EmailSender for RecordingEmailSender {
    async fn send(&self, msg: OutgoingEmail) -> Result<(), EmailError> {
        self.messages.lock().unwrap().push(msg);
        Ok(())
    }
}

impl RecordingEmailSender {
    fn last_verify_code(&self) -> String {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m.subject.ends_with("is your Relay code"))
            .unwrap()
            .subject
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    }

    fn last_reset_code(&self) -> String {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m.subject == "Reset your Relay password")
            .unwrap()
            .text_body
            .lines()
            .next()
            .unwrap()
            .to_owned()
    }
}

#[derive(Clone, Default)]
struct NoopKicker;

impl SessionKicker for NoopKicker {
    fn kick_session(&self, _session_id: SessionId) {}
    fn kick_family(&self, _: relay_server::modules::auth::SessionFamily) {}
    fn kick_device(&self, _device_id: DeviceId) {}
    fn kick_user(&self, _user_id: UserId) {}
}

async fn setup_db() -> (ContainerAsync<Postgres>, PgPool) {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let db_url = format!("postgres://postgres:postgres@{host}:{port}/postgres");
    let config = DatabaseConfig::from_env(|key| match key {
        "RELAY_DATABASE_URL" => Some(db_url.clone()),
        _ => None,
    })
    .unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    (container, pool)
}

fn service(
    pool: PgPool,
    sender: &RecordingEmailSender,
) -> Arc<AuthService<PgAuthPorts<RecordingEmailSender, NoopKicker>>> {
    let ports = PgAuthPorts::new(pool, sender.clone(), NoopKicker);
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret)]).unwrap();
    Arc::new(AuthService::new(
        ports,
        PasswordHasherPool::new(2),
        keys,
        "https://relay.example".into(),
    ))
}

fn password(value: &str) -> Password {
    Password::parse(value).unwrap()
}

fn handle(value: &str) -> Handle {
    Handle::parse(value).unwrap()
}

fn email(value: &str) -> Email {
    Email::parse(value).unwrap()
}

async fn seed_verified_alice(
    auth: &AuthService<PgAuthPorts<RecordingEmailSender, NoopKicker>>,
    sender: &RecordingEmailSender,
) {
    auth.register(
        handle("alice"),
        email("alice@example.com"),
        password("valid password"),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    auth.verify_email(
        "alice@example.com",
        &sender.last_verify_code(),
        "valid password",
        None,
    )
    .await
    .unwrap();
}

async fn request(
    address: SocketAddr,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
) -> (u16, String) {
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let mut wire = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    if let Some(token) = token {
        wire.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if let Some(body) = body {
        wire.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ));
    } else {
        wire.push_str("\r\n");
    }
    stream.write_all(wire.as_bytes()).await.unwrap();
    let mut response = String::new();
    // Hang detector only; debug Argon2 and container I/O can be slow under CPU contention.
    tokio::time::timeout(
        Duration::from_secs(60),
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

async fn start(
    auth: Arc<AuthService<PgAuthPorts<RecordingEmailSender, NoopKicker>>>,
) -> (
    SocketAddr,
    CancellationToken,
    tokio::task::JoinHandle<io::Result<()>>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let drain = CancellationToken::new();
    let server = tokio::spawn(http::serve(
        listener,
        http::router(AppState::new(auth)),
        drain.clone(),
    ));
    (address, drain, server)
}

async fn install_rotate_pause_trigger(pool: &PgPool) {
    // Pause refresh immediately after it locks/updates the session row so a
    // concurrent device revoke or password reset can race for the device/session locks.
    sqlx::raw_sql(
        "CREATE FUNCTION pause_session_rotate() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.rotated_at IS NOT NULL AND OLD.rotated_at IS NULL THEN
                PERFORM pg_advisory_xact_lock(732);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_session_rotate AFTER UPDATE ON sessions
        FOR EACH ROW EXECUTE FUNCTION pause_session_rotate();",
    )
    .execute(pool)
    .await
    .unwrap();
}

async fn wait_for_lock(pool: &PgPool, event: &str) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT 1 FROM pg_stat_activity
                    WHERE wait_event = $1 AND datname = current_database()
                )",
            )
            .bind(event)
            .fetch_one(pool)
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("request must reach the lock barrier");
}

async fn deadlock_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT deadlocks FROM pg_stat_database WHERE datname = current_database()")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn barriered_refresh_and_device_revoke_follow_device_then_session_lock_order() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender);
    seed_verified_alice(&auth, &sender).await;
    install_rotate_pause_trigger(&pool).await;

    let (address, drain, server) = start(auth.clone()).await;

    for _ in 0..10 {
        let session = auth
            .login(
                handle("alice"),
                password("valid password"),
                Platform::Android,
                None,
            )
            .await
            .unwrap();

        let refresh_body =
            serde_json::json!({ "refresh_token": session.refresh_token }).to_string();
        let mut blocker = pool.begin().await.unwrap();
        sqlx::query("SELECT pg_advisory_xact_lock(732)")
            .execute(&mut *blocker)
            .await
            .unwrap();

        let refresh = tokio::spawn(async move {
            request(
                address,
                "POST",
                "/v1/auth/refresh",
                None,
                Some(&refresh_body),
            )
            .await
        });
        wait_for_lock(&pool, "advisory").await;

        let access = session.access_token.clone();
        let device_id = session.device_id;
        let revoke = tokio::spawn(async move {
            request(
                address,
                "DELETE",
                &format!("/v1/devices/{device_id}"),
                Some(&access),
                None,
            )
            .await
        });
        wait_for_lock(&pool, "transactionid").await;

        blocker.commit().await.unwrap();

        // Hang detector only: PostgreSQL deadlocks error after deadlock_timeout (1 s), failing results.
        let (refresh_res, revoke_res) = tokio::time::timeout(Duration::from_secs(60), async {
            tokio::join!(refresh, revoke)
        })
        .await
        .expect("refresh and device revoke must not deadlock");

        let (refresh_status, _) = refresh_res.unwrap();
        let (revoke_status, _) = revoke_res.unwrap();
        assert_ne!(refresh_status, 500, "refresh must never 500 on deadlock");
        assert_ne!(
            revoke_status, 500,
            "device revoke must never 500 on deadlock"
        );
        assert!(matches!(refresh_status, 200 | 401));
        assert_eq!(revoke_status, 204);

        let device_revoked: bool =
            sqlx::query_scalar("SELECT revoked_at IS NOT NULL FROM devices WHERE id = $1")
                .bind(session.device_id.0)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(device_revoked, "device must be marked revoked");

        let active_sessions: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sessions WHERE device_id = $1 AND revoked_at IS NULL",
        )
        .bind(session.device_id.0)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            active_sessions, 0,
            "every session on the revoked device (including rotated) must be revoked"
        );
    }

    assert_eq!(deadlock_count(&pool).await, 0);
    drain.cancel();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn barriered_refresh_and_password_reset_follow_device_then_session_lock_order() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender);
    seed_verified_alice(&auth, &sender).await;
    install_rotate_pause_trigger(&pool).await;

    let (address, drain, server) = start(auth.clone()).await;

    for _ in 0..10 {
        let session = auth
            .login(
                handle("alice"),
                password("valid password"),
                Platform::Android,
                None,
            )
            .await
            .unwrap();

        sqlx::query("UPDATE email_codes SET created_at = created_at - interval '1 hour'")
            .execute(&pool)
            .await
            .unwrap();
        auth.request_password_reset("alice@example.com")
            .await
            .unwrap();
        auth.flush_email().await;

        let refresh_body =
            serde_json::json!({ "refresh_token": session.refresh_token }).to_string();
        let reset_body = serde_json::json!({
            "email": "alice@example.com",
            "code": sender.last_reset_code(),
            "new_password": "valid password",
        })
        .to_string();

        let mut blocker = pool.begin().await.unwrap();
        sqlx::query("SELECT pg_advisory_xact_lock(732)")
            .execute(&mut *blocker)
            .await
            .unwrap();

        let refresh = tokio::spawn(async move {
            request(
                address,
                "POST",
                "/v1/auth/refresh",
                None,
                Some(&refresh_body),
            )
            .await
        });
        wait_for_lock(&pool, "advisory").await;

        let reset = tokio::spawn(async move {
            request(
                address,
                "POST",
                "/v1/auth/password-reset/confirm",
                None,
                Some(&reset_body),
            )
            .await
        });
        wait_for_lock(&pool, "transactionid").await;

        blocker.commit().await.unwrap();

        let (refresh_res, reset_res) = tokio::time::timeout(Duration::from_secs(60), async {
            tokio::join!(refresh, reset)
        })
        .await
        .expect("refresh and password reset must not deadlock");

        let (refresh_status, _) = refresh_res.unwrap();
        let (reset_status, _) = reset_res.unwrap();
        assert_ne!(refresh_status, 500, "refresh must never 500 on deadlock");
        assert_ne!(
            reset_status, 500,
            "password reset must never 500 on deadlock"
        );
        assert!(matches!(refresh_status, 200 | 401));
        assert_eq!(reset_status, 204);

        let active_devices: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM devices WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(session.user_id.0)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(active_devices, 0, "reset must revoke all user devices");

        let active_sessions: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sessions s
             JOIN devices d ON d.id = s.device_id
             WHERE d.user_id = $1 AND s.revoked_at IS NULL",
        )
        .bind(session.user_id.0)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            active_sessions, 0,
            "no active session may remain after password reset"
        );
    }

    assert_eq!(deadlock_count(&pool).await, 0);
    drain.cancel();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn concurrent_refresh_against_device_revoke_and_reset_stay_consistent() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender);
    seed_verified_alice(&auth, &sender).await;

    let (address, drain, server) = start(auth.clone()).await;

    // Repeatedly race refresh against device revoke on the same device.
    for _ in 0..20 {
        let session = auth
            .login(
                handle("alice"),
                password("valid password"),
                Platform::Android,
                None,
            )
            .await
            .unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let b1 = Arc::clone(&barrier);
        let b2 = Arc::clone(&barrier);
        let refresh_body =
            serde_json::json!({ "refresh_token": session.refresh_token }).to_string();
        let access = session.access_token.clone();
        let device_id = session.device_id;

        let refresh = tokio::spawn(async move {
            b1.wait().await;
            request(
                address,
                "POST",
                "/v1/auth/refresh",
                None,
                Some(&refresh_body),
            )
            .await
        });
        let revoke = tokio::spawn(async move {
            b2.wait().await;
            request(
                address,
                "DELETE",
                &format!("/v1/devices/{device_id}"),
                Some(&access),
                None,
            )
            .await
        });

        let (refresh_res, revoke_res) = tokio::time::timeout(Duration::from_secs(60), async {
            tokio::join!(refresh, revoke)
        })
        .await
        .expect("concurrent refresh and device revoke must finish");
        let (refresh_status, _) = refresh_res.unwrap();
        let (revoke_status, _) = revoke_res.unwrap();
        assert!(matches!(refresh_status, 200 | 401));
        assert_eq!(revoke_status, 204);

        let active_sessions: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sessions WHERE device_id = $1 AND revoked_at IS NULL",
        )
        .bind(session.device_id.0)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(active_sessions, 0);
    }

    // Repeatedly race refresh against password reset on the same device.
    for _ in 0..20 {
        let session = auth
            .login(
                handle("alice"),
                password("valid password"),
                Platform::Ios,
                None,
            )
            .await
            .unwrap();

        sqlx::query("UPDATE email_codes SET created_at = created_at - interval '1 hour'")
            .execute(&pool)
            .await
            .unwrap();
        auth.request_password_reset("alice@example.com")
            .await
            .unwrap();
        auth.flush_email().await;

        let barrier = Arc::new(Barrier::new(2));
        let b1 = Arc::clone(&barrier);
        let b2 = Arc::clone(&barrier);
        let refresh_body =
            serde_json::json!({ "refresh_token": session.refresh_token }).to_string();
        let reset_body = serde_json::json!({
            "email": "alice@example.com",
            "code": sender.last_reset_code(),
            "new_password": "valid password",
        })
        .to_string();

        let refresh = tokio::spawn(async move {
            b1.wait().await;
            request(
                address,
                "POST",
                "/v1/auth/refresh",
                None,
                Some(&refresh_body),
            )
            .await
        });
        let reset = tokio::spawn(async move {
            b2.wait().await;
            request(
                address,
                "POST",
                "/v1/auth/password-reset/confirm",
                None,
                Some(&reset_body),
            )
            .await
        });

        let (refresh_res, reset_res) = tokio::time::timeout(Duration::from_secs(60), async {
            tokio::join!(refresh, reset)
        })
        .await
        .expect("concurrent refresh and password reset must finish");
        let (refresh_status, _) = refresh_res.unwrap();
        let (reset_status, _) = reset_res.unwrap();
        assert!(matches!(refresh_status, 200 | 401));
        assert_eq!(reset_status, 204);

        let active_sessions: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sessions s
             JOIN devices d ON d.id = s.device_id
             WHERE d.user_id = $1 AND s.revoked_at IS NULL",
        )
        .bind(session.user_id.0)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(active_sessions, 0);
    }

    assert_eq!(deadlock_count(&pool).await, 0);
    drain.cancel();
    server.await.unwrap().unwrap();
}

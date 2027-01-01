#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "common/database.rs"]
mod database;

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
            AuthService, AuthServiceError, PasswordHasherPool, SessionKicker, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        devices::Platform,
        users::{Email, Handle, Password},
    },
    transport::http::{self, state::AppState},
};
use sqlx::PgPool;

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

async fn setup_db() -> (database::Guard, PgPool) {
    let (container, db_url) = database::start().await;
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
    service_with_kicker(pool, sender, NoopKicker)
}

fn service_with_kicker<K: SessionKicker + 'static>(
    pool: PgPool,
    sender: &RecordingEmailSender,
    kicker: K,
) -> Arc<AuthService<PgAuthPorts<RecordingEmailSender, K>>> {
    let ports = PgAuthPorts::new(pool, sender.clone(), kicker);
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

async fn seed_verified_alice<K: SessionKicker + 'static>(
    auth: &AuthService<PgAuthPorts<RecordingEmailSender, K>>,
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

async fn wait_for_row_lock_count(pool: &PgPool, min_count: i64) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM pg_stat_activity
                 WHERE wait_event IN ('transactionid', 'tuple')
                   AND datname = current_database()",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if count >= min_count {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("request must reach the lock barrier");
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

        // Used before the race: a first use would stop the DELETE at the device lock of its authentication.
        auth.authenticate_access(&session.access_token)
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
        let revoke_waits: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1 FROM pg_stat_activity
                WHERE wait_event = 'transactionid' AND datname = current_database()
                  AND query LIKE '%UPDATE devices%'
            )",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(
            revoke_waits,
            "DELETE must wait at its own device update, not in its authentication"
        );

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

#[tokio::test]
async fn auth_operations_serialize_and_fk_inserts_do_not_wait_under_for_no_key_update() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender);

    // 1. Pending user: verification against password reset serializes on users(U) FOR NO KEY UPDATE,
    // and foreign-key inserts into user_events do not wait on FOR NO KEY UPDATE.
    auth.register(
        handle("alice_pending"),
        email("alice.pending@example.com"),
        password("provisional pw"),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    let verify_code = sender.last_verify_code();

    auth.request_password_reset("alice.pending@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    let reset_code = sender.last_reset_code();

    let pending_user_id = UserId(
        sqlx::query_scalar("SELECT id FROM users WHERE handle = 'alice_pending'")
            .fetch_one(&pool)
            .await
            .unwrap(),
    );

    sqlx::raw_sql(
        "CREATE FUNCTION pause_auth_code_consume() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF NEW.used_at IS NOT NULL AND OLD.used_at IS NULL THEN
                PERFORM pg_advisory_xact_lock(831);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_auth_code_consume AFTER UPDATE OF used_at ON email_codes
        FOR EACH ROW EXECUTE FUNCTION pause_auth_code_consume();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(831)")
        .execute(&mut *blocker)
        .await
        .unwrap();

    let a1 = Arc::clone(&auth);
    let verify_task = tokio::spawn(async move {
        a1.verify_email(
            "alice.pending@example.com",
            &verify_code,
            "verified-pw-1",
            None,
        )
        .await
    });
    wait_for_lock(&pool, "advisory").await;

    // While verify_email holds users(U) FOR NO KEY UPDATE, a foreign-key insert referencing users(U)
    // takes FOR KEY SHARE and commits immediately without waiting.
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut fk_tx = pool.begin().await.unwrap();
        sqlx::query(
            "INSERT INTO user_events (user_id, event_seq, event_type)
             VALUES ($1, 1, 'conversation.created')",
        )
        .bind(pending_user_id.0)
        .execute(&mut *fk_tx)
        .await
        .unwrap();
        fk_tx.commit().await.unwrap();
    })
    .await
    .expect("FK KEY SHARE insert must not wait on FOR NO KEY UPDATE");

    // Concurrent reset blocks on users(U) FOR NO KEY UPDATE (transactionid) until verify commits.
    let a2 = Arc::clone(&auth);
    let reset_task = tokio::spawn(async move {
        a2.confirm_password_reset(
            "alice.pending@example.com",
            &reset_code,
            password("reset-pw-lost"),
        )
        .await
    });
    wait_for_lock(&pool, "transactionid").await;

    blocker.commit().await.unwrap();
    let (verify_res, reset_res) = tokio::join!(verify_task, reset_task);
    verify_res.unwrap().unwrap();
    assert!(
        matches!(reset_res.unwrap(), Err(AuthServiceError::InvalidCode)),
        "reset serialized behind verify must see invalidated code"
    );
    assert!(
        auth.login(
            handle("alice_pending"),
            password("verified-pw-1"),
            Platform::Android,
            None,
        )
        .await
        .is_ok()
    );

    // 2. Two auth operations at once (concurrent password resets) + reset against login.
    sqlx::query("UPDATE email_codes SET created_at = created_at - interval '1 hour'")
        .execute(&pool)
        .await
        .unwrap();
    auth.request_password_reset("alice.pending@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    let reset_code_2 = sender.last_reset_code();

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(831)")
        .execute(&mut *blocker)
        .await
        .unwrap();

    let a1 = Arc::clone(&auth);
    let rc1 = reset_code_2.clone();
    let reset_1 = tokio::spawn(async move {
        a1.confirm_password_reset(
            "alice.pending@example.com",
            &rc1,
            password("new valid password"),
        )
        .await
    });
    wait_for_lock(&pool, "advisory").await;

    // Second reset blocks on users(U) FOR NO KEY UPDATE, and login with old password also blocks.
    let a2 = Arc::clone(&auth);
    let rc2 = reset_code_2.clone();
    let reset_2 = tokio::spawn(async move {
        a2.confirm_password_reset(
            "alice.pending@example.com",
            &rc2,
            password("other valid password"),
        )
        .await
    });
    let a3 = Arc::clone(&auth);
    let login_old = tokio::spawn(async move {
        a3.login(
            handle("alice_pending"),
            password("verified-pw-1"),
            Platform::Android,
            None,
        )
        .await
    });
    wait_for_row_lock_count(&pool, 2).await;

    blocker.commit().await.unwrap();
    let (r1, r2, l_old) = tokio::join!(reset_1, reset_2, login_old);
    r1.unwrap().unwrap();
    assert!(matches!(r2.unwrap(), Err(AuthServiceError::InvalidCode)));
    assert!(
        matches!(l_old.unwrap(), Err(AuthServiceError::InvalidCredentials)),
        "serialized login must observe updated password hash and reject old password"
    );

    sqlx::raw_sql(
        "DROP TRIGGER pause_auth_code_consume ON email_codes; DROP FUNCTION pause_auth_code_consume();",
    )
    .execute(&pool)
    .await
    .unwrap();

    // 3. Concurrent logins at 4/5 devices serialize on users(U) FOR NO KEY UPDATE:
    // reset revoked all devices, so seed 4 devices then race 2 logins -> 1 succeeds, 1 hits DeviceLimit.
    for _ in 0..4 {
        auth.login(
            handle("alice_pending"),
            password("new valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    }
    let barrier = Arc::new(Barrier::new(2));
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..2 {
        let a = Arc::clone(&auth);
        let b = Arc::clone(&barrier);
        tasks.spawn(async move {
            b.wait().await;
            a.login(
                handle("alice_pending"),
                password("new valid password"),
                Platform::Ios,
                None,
            )
            .await
        });
    }
    let mut ok_count = 0;
    let mut limit_count = 0;
    while let Some(res) = tasks.join_next().await {
        match res.unwrap() {
            Ok(_) => ok_count += 1,
            Err(err) => {
                assert!(matches!(err, AuthServiceError::DeviceLimit), "{err:?}");
                limit_count += 1;
            }
        }
    }
    assert_eq!(ok_count, 1);
    assert_eq!(limit_count, 1);

    let active_devices: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM devices WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(pending_user_id.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active_devices, 5);
    assert_eq!(deadlock_count(&pool).await, 0);

    pool.close().await;
}

#[tokio::test]
async fn lost_reply_does_not_sign_out() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool, &sender);
    seed_verified_alice(&auth, &sender).await;
    let original = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let lost = auth.refresh(&original.refresh_token).await.unwrap();
    let recovered = auth.refresh(&original.refresh_token).await.unwrap();
    assert!(auth.authenticate_access(&lost.access_token).await.is_err());
    auth.authenticate_access(&recovered.access_token)
        .await
        .unwrap();
    let next = auth.refresh(&recovered.refresh_token).await.unwrap();
    auth.authenticate_access(&next.access_token).await.unwrap();
}

#[tokio::test]
async fn reversed_refresh_replies_reject_the_older_successor() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool, &sender);
    seed_verified_alice(&auth, &sender).await;
    let original = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let earlier = auth.refresh(&original.refresh_token).await.unwrap();
    let later = auth.refresh(&original.refresh_token).await.unwrap();
    // Deliver the later reply first, then overwrite it with the earlier one.
    let mut client_access = later.access_token.clone();
    assert_eq!(client_access, later.access_token);
    client_access = earlier.access_token.clone();
    assert!(auth.authenticate_access(&client_access).await.is_err());
    assert!(matches!(
        auth.refresh(&earlier.refresh_token).await,
        Err(AuthServiceError::TokenReused)
    ));
    assert!(auth.authenticate_access(&later.access_token).await.is_err());
}

#[tokio::test]
async fn replaced_token_replay() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool, &sender);
    seed_verified_alice(&auth, &sender).await;
    let original = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let replaced = auth.refresh(&original.refresh_token).await.unwrap();
    let recovered = auth.refresh(&original.refresh_token).await.unwrap();
    assert!(
        auth.authenticate_access(&replaced.access_token)
            .await
            .is_err()
    );
    assert!(matches!(
        auth.refresh(&replaced.refresh_token).await,
        Err(AuthServiceError::TokenReused)
    ));
    assert!(
        auth.authenticate_access(&recovered.access_token)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn repeated_loss_fixed_deadline() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender);
    seed_verified_alice(&auth, &sender).await;
    let original = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let _ = auth.refresh(&original.refresh_token).await.unwrap();
    let hash = relay_server::modules::auth::hash_token(&original.refresh_token);
    let before: time::OffsetDateTime =
        sqlx::query_scalar("SELECT rotated_at FROM sessions WHERE refresh_token_hash = $1")
            .bind(hash.as_slice())
            .fetch_one(&pool)
            .await
            .unwrap();
    let _ = auth.refresh(&original.refresh_token).await.unwrap();
    let recovered = auth.refresh(&original.refresh_token).await.unwrap();
    let after: time::OffsetDateTime =
        sqlx::query_scalar("SELECT rotated_at FROM sessions WHERE refresh_token_hash = $1")
            .bind(hash.as_slice())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(before, after);
    sqlx::query("UPDATE sessions SET rotated_at = $2 WHERE refresh_token_hash = $1")
        .bind(hash.as_slice())
        .bind(before - time::Duration::minutes(5))
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        auth.refresh(&original.refresh_token).await,
        Err(AuthServiceError::TokenReused)
    ));
    assert!(
        auth.authenticate_access(&recovered.access_token)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn expired_and_legacy_replay() {
    for expired in [false, true] {
        let (_container, pool) = setup_db().await;
        let sender = RecordingEmailSender::default();
        let kicker = FamilyKicker::default();
        let auth = service_with_kicker(pool.clone(), &sender, kicker.clone());
        seed_verified_alice(&auth, &sender).await;
        let original = auth
            .login(
                handle("alice"),
                password("valid password"),
                Platform::Android,
                None,
            )
            .await
            .unwrap();
        let successor = auth.refresh(&original.refresh_token).await.unwrap();
        let family: uuid::Uuid =
            sqlx::query_scalar("SELECT family_id FROM sessions WHERE refresh_token_hash = $1")
                .bind(relay_server::modules::auth::hash_token(&original.refresh_token).as_slice())
                .fetch_one(&pool)
                .await
                .unwrap();
        let sql = if expired {
            "UPDATE sessions SET expires_at = clock_timestamp() - interval '1 second' WHERE refresh_token_hash = $1"
        } else {
            "UPDATE sessions SET successor_id = NULL WHERE refresh_token_hash = $1"
        };
        sqlx::query(sql)
            .bind(relay_server::modules::auth::hash_token(&original.refresh_token).as_slice())
            .execute(&pool)
            .await
            .unwrap();
        assert!(kicker.0.lock().unwrap().is_empty());
        assert!(matches!(
            auth.refresh(&original.refresh_token).await,
            Err(AuthServiceError::TokenReused)
        ));
        // The kick closes the sockets of the family.
        assert_eq!(
            *kicker.0.lock().unwrap(),
            vec![relay_server::modules::auth::SessionFamily(family)]
        );
        assert!(
            auth.authenticate_access(&successor.access_token)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn use_and_replacement_serialize_in_both_orders() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender);
    seed_verified_alice(&auth, &sender).await;
    sqlx::raw_sql(
        "CREATE FUNCTION pause_session_use_or_replace() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF (OLD.used_at IS NULL AND NEW.used_at IS NOT NULL)
                OR (OLD.replaced_at IS NULL AND NEW.replaced_at IS NOT NULL) THEN
                PERFORM pg_advisory_xact_lock(989);
            END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER pause_session_use_or_replace AFTER UPDATE ON sessions
        FOR EACH ROW EXECUTE FUNCTION pause_session_use_or_replace();",
    )
    .execute(&pool)
    .await
    .unwrap();

    for refresh_use in [false, true] {
        for replacement_first in [false, true] {
            let original = auth
                .login(
                    handle("alice"),
                    password("valid password"),
                    Platform::Android,
                    None,
                )
                .await
                .unwrap();
            let successor = auth.refresh(&original.refresh_token).await.unwrap();
            let mut blocker = pool.begin().await.unwrap();
            sqlx::query("SELECT pg_advisory_xact_lock(989)")
                .execute(&mut *blocker)
                .await
                .unwrap();
            let first_auth = auth.clone();
            let first_old = original.refresh_token.clone();
            let first_access = successor.access_token.clone();
            let first_refresh = successor.refresh_token.clone();
            let first = tokio::spawn(async move {
                if replacement_first {
                    first_auth.refresh(&first_old).await.is_ok()
                } else if refresh_use {
                    first_auth.refresh(&first_refresh).await.is_ok()
                } else {
                    first_auth.authenticate_access(&first_access).await.is_ok()
                }
            });
            wait_for_lock(&pool, "advisory").await;
            let second_auth = auth.clone();
            let second_old = original.refresh_token.clone();
            let second_access = successor.access_token.clone();
            let second_refresh = successor.refresh_token.clone();
            let second = tokio::spawn(async move {
                if !replacement_first {
                    second_auth.refresh(&second_old).await.is_ok()
                } else if refresh_use {
                    second_auth.refresh(&second_refresh).await.is_ok()
                } else {
                    second_auth
                        .authenticate_access(&second_access)
                        .await
                        .is_ok()
                }
            });
            wait_for_lock(&pool, "transactionid").await;
            blocker.commit().await.unwrap();
            assert!(first.await.unwrap());
            assert!(!second.await.unwrap());
            if !replacement_first || refresh_use {
                assert!(
                    auth.authenticate_access(&successor.access_token)
                        .await
                        .is_err()
                );
            }
            // Keep the device limit from affecting later cases.
            sqlx::query("UPDATE devices SET revoked_at = now() WHERE id = $1")
                .bind(original.device_id.0)
                .execute(&pool)
                .await
                .unwrap();
        }
    }
}

#[tokio::test]
async fn rejected_in_band_token_does_not_consume_successor() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool, &sender);
    seed_verified_alice(&auth, &sender).await;
    let original = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let current = auth
        .authenticate_access(&original.access_token)
        .await
        .unwrap();
    let successor = auth.refresh(&original.refresh_token).await.unwrap();
    let wrong_family = relay_server::modules::auth::SessionFamily(uuid::Uuid::now_v7());
    assert!(
        auth.authenticate_in_band(&successor.access_token, &current, wrong_family)
            .await
            .is_err()
    );
    let recovered = auth.refresh(&original.refresh_token).await.unwrap();
    assert!(
        auth.authenticate_access(&recovered.access_token)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn time_is_taken_after_the_device_lock() {
    use relay_server::infrastructure::postgres::auth::PgSessionRepository;
    use relay_server::modules::auth::ports::SessionRepository;
    use time::{Duration as TimeDuration, OffsetDateTime};

    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender);
    seed_verified_alice(&auth, &sender).await;
    let original = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let successor = auth.refresh(&original.refresh_token).await.unwrap();
    let session: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM sessions WHERE refresh_token_hash = $1")
            .bind(relay_server::modules::auth::hash_token(&successor.refresh_token).as_slice())
            .fetch_one(&pool)
            .await
            .unwrap();
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM devices WHERE id = $1 FOR UPDATE")
        .bind(original.device_id.0)
        .fetch_one(&mut *blocker)
        .await
        .unwrap();
    let now = OffsetDateTime::now_utc();
    let repo = PgSessionRepository::new(pool.clone());
    let access = tokio::spawn(async move {
        repo.is_active_until(
            SessionId(session),
            now,
            now - TimeDuration::seconds(30) + TimeDuration::milliseconds(50),
        )
        .await
        .unwrap()
    });
    wait_for_lock(&pool, "transactionid").await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_millis(150)).await;
    tokio::time::resume();
    blocker.commit().await.unwrap();
    assert!(!access.await.unwrap());

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM devices WHERE id = $1 FOR UPDATE")
        .bind(original.device_id.0)
        .fetch_one(&mut *blocker)
        .await
        .unwrap();
    sqlx::query("UPDATE sessions SET rotated_at = $2 WHERE refresh_token_hash = $1")
        .bind(relay_server::modules::auth::hash_token(&original.refresh_token).as_slice())
        .bind(OffsetDateTime::now_utc() - TimeDuration::minutes(5) + TimeDuration::milliseconds(50))
        .execute(&mut *blocker)
        .await
        .unwrap();
    let auth2 = auth.clone();
    let token = original.refresh_token.clone();
    let retry = tokio::spawn(async move { auth2.refresh(&token).await });
    wait_for_lock(&pool, "transactionid").await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_millis(150)).await;
    tokio::time::resume();
    blocker.commit().await.unwrap();
    assert!(matches!(
        retry.await.unwrap(),
        Err(AuthServiceError::TokenReused)
    ));
}

#[tokio::test]
async fn retry_waiting_for_logout_reset_or_device_removal_issues_no_session() {
    for action in ["logout", "reset", "device"] {
        let (_container, pool) = setup_db().await;
        let sender = RecordingEmailSender::default();
        let auth = service(pool.clone(), &sender);
        seed_verified_alice(&auth, &sender).await;
        let original = auth
            .login(
                handle("alice"),
                password("valid password"),
                Platform::Android,
                None,
            )
            .await
            .unwrap();
        let _lost = auth.refresh(&original.refresh_token).await.unwrap();
        if action == "reset" {
            auth.request_password_reset("alice@example.com")
                .await
                .unwrap();
            auth.flush_email().await;
        }
        let reset_body = serde_json::json!({"email": "alice@example.com", "code": if action == "reset" { sender.last_reset_code() } else { String::new() }, "new_password": "valid password"}).to_string();
        sqlx::raw_sql("CREATE FUNCTION pause_revocation() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_advisory_xact_lock(990); RETURN NEW; END $$; CREATE TRIGGER pause_revocation BEFORE UPDATE ON devices FOR EACH ROW EXECUTE FUNCTION pause_revocation();")
            .execute(&pool).await.unwrap();
        let (address, drain, server) = start(auth.clone()).await;
        let mut blocker = pool.begin().await.unwrap();
        sqlx::query("SELECT pg_advisory_xact_lock(990)")
            .execute(&mut *blocker)
            .await
            .unwrap();
        let access = original.access_token.clone();
        let device = original.device_id;
        let revoke = tokio::spawn(async move {
            match action {
                "logout" => request(address, "POST", "/v1/auth/logout", Some(&access), None).await,
                "device" => {
                    request(
                        address,
                        "DELETE",
                        &format!("/v1/devices/{device}"),
                        Some(&access),
                        None,
                    )
                    .await
                }
                _ => {
                    request(
                        address,
                        "POST",
                        "/v1/auth/password-reset/confirm",
                        None,
                        Some(&reset_body),
                    )
                    .await
                }
            }
        });
        wait_for_lock(&pool, "advisory").await;
        let retry_auth = auth.clone();
        let token = original.refresh_token.clone();
        let retry = tokio::spawn(async move { retry_auth.refresh(&token).await });
        wait_for_lock(&pool, "transactionid").await;
        blocker.commit().await.unwrap();
        assert_eq!(revoke.await.unwrap().0, 204);
        assert!(retry.await.unwrap().is_err());
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE device_id = $1")
            .bind(original.device_id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 2);
        drain.cancel();
        server.await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn predecessor_copy_before_and_after_phone_use() {
    for copy_first in [true, false] {
        let (_container, pool) = setup_db().await;
        let sender = RecordingEmailSender::default();
        let auth = service(pool, &sender);
        seed_verified_alice(&auth, &sender).await;
        let original = auth
            .login(
                handle("alice"),
                password("valid password"),
                Platform::Android,
                None,
            )
            .await
            .unwrap();
        let phone = auth.refresh(&original.refresh_token).await.unwrap();
        if copy_first {
            let copy = auth.refresh(&original.refresh_token).await.unwrap();
            assert!(auth.authenticate_access(&phone.access_token).await.is_err());
            assert!(auth.authenticate_access(&copy.access_token).await.is_ok());
            assert!(matches!(
                auth.refresh(&phone.refresh_token).await,
                Err(AuthServiceError::TokenReused)
            ));
            assert!(auth.authenticate_access(&copy.access_token).await.is_err());
        } else {
            assert!(auth.authenticate_access(&phone.access_token).await.is_ok());
            assert!(matches!(
                auth.refresh(&original.refresh_token).await,
                Err(AuthServiceError::TokenReused)
            ));
            assert!(auth.authenticate_access(&phone.access_token).await.is_err());
        }
    }
}

#[derive(Clone, Default)]
struct FamilyKicker(Arc<Mutex<Vec<relay_server::modules::auth::SessionFamily>>>);

impl SessionKicker for FamilyKicker {
    fn kick_session(&self, _: SessionId) {}
    fn kick_family(&self, family: relay_server::modules::auth::SessionFamily) {
        self.0.lock().unwrap().push(family);
    }
    fn kick_device(&self, _: DeviceId) {}
    fn kick_user(&self, _: UserId) {}
}

#[tokio::test]
async fn replaced_refresh_kicks_the_family() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = FamilyKicker::default();
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret)]).unwrap();
    let auth = AuthService::new(
        PgAuthPorts::new(pool.clone(), sender.clone(), kicker.clone()),
        PasswordHasherPool::new(2),
        keys,
        "https://relay.example".into(),
    );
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
    let original = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let family: uuid::Uuid =
        sqlx::query_scalar("SELECT family_id FROM sessions WHERE refresh_token_hash = $1")
            .bind(relay_server::modules::auth::hash_token(&original.refresh_token).as_slice())
            .fetch_one(&pool)
            .await
            .unwrap();
    let replaced = auth.refresh(&original.refresh_token).await.unwrap();
    let recovered = auth.refresh(&original.refresh_token).await.unwrap();
    assert!(
        auth.authenticate_access(&replaced.access_token)
            .await
            .is_err()
    );
    assert!(kicker.0.lock().unwrap().is_empty());
    assert!(matches!(
        auth.refresh(&replaced.refresh_token).await,
        Err(AuthServiceError::TokenReused)
    ));
    assert_eq!(
        *kicker.0.lock().unwrap(),
        vec![relay_server::modules::auth::SessionFamily(family)]
    );
    assert!(
        auth.authenticate_access(&recovered.access_token)
            .await
            .is_err()
    );
}

#[derive(Clone)]
struct MovingClock(Arc<std::sync::atomic::AtomicU64>);

impl relay_domain::Clock for MovingClock {
    fn now(&self) -> relay_domain::Timestamp {
        relay_domain::Timestamp(
            std::time::UNIX_EPOCH
                + Duration::from_secs(self.0.load(std::sync::atomic::Ordering::SeqCst)),
        )
    }
}

struct TimedPorts {
    inner: PgAuthPorts<RecordingEmailSender, NoopKicker>,
    clock: MovingClock,
    devices: relay_server::modules::devices::DeviceService<
        relay_server::infrastructure::postgres::PgUnitOfWork,
        relay_server::infrastructure::postgres::devices::PgDeviceRepository,
        relay_server::infrastructure::postgres::auth::PgDeviceSessionRevoker,
        MovingClock,
        relay_domain::UuidV7Generator,
    >,
}

impl relay_server::modules::auth::AuthPorts for TimedPorts {
    type Uow = <PgAuthPorts<RecordingEmailSender, NoopKicker> as relay_server::modules::auth::AuthPorts>::Uow;
    type Users = <PgAuthPorts<RecordingEmailSender, NoopKicker> as relay_server::modules::auth::AuthPorts>::Users;
    type Devices = <PgAuthPorts<RecordingEmailSender, NoopKicker> as relay_server::modules::auth::AuthPorts>::Devices;
    type Revoker = <PgAuthPorts<RecordingEmailSender, NoopKicker> as relay_server::modules::auth::AuthPorts>::Revoker;
    type Sessions = <PgAuthPorts<RecordingEmailSender, NoopKicker> as relay_server::modules::auth::AuthPorts>::Sessions;
    type EmailCodes = <PgAuthPorts<RecordingEmailSender, NoopKicker> as relay_server::modules::auth::AuthPorts>::EmailCodes;
    type Email = RecordingEmailSender;
    type Clock = MovingClock;
    type Ids = relay_domain::UuidV7Generator;
    type Kicker = NoopKicker;

    fn uow(&self) -> &Self::Uow {
        self.inner.uow()
    }
    fn users(
        &self,
    ) -> &relay_server::modules::users::UserService<
        Self::Users,
        relay_server::infrastructure::postgres::PgTx,
    > {
        self.inner.users()
    }
    fn devices(
        &self,
    ) -> &relay_server::modules::devices::DeviceService<
        Self::Uow,
        Self::Devices,
        Self::Revoker,
        Self::Clock,
        Self::Ids,
    > {
        &self.devices
    }
    fn sessions(&self) -> &Self::Sessions {
        self.inner.sessions()
    }
    fn email_codes(&self) -> &Self::EmailCodes {
        self.inner.email_codes()
    }
    fn email(&self) -> &Self::Email {
        self.inner.email()
    }
    fn clock(&self) -> &Self::Clock {
        &self.clock
    }
    fn ids(&self) -> &Self::Ids {
        self.inner.ids()
    }
    fn kicker(&self) -> &Self::Kicker {
        self.inner.kicker()
    }
}

#[tokio::test]
async fn refresh_waiting_for_connection_rechecks_deadline_and_expiry() {
    use relay_server::infrastructure::postgres::{
        PgUnitOfWork, auth::PgDeviceSessionRevoker, devices::PgDeviceRepository,
    };
    use relay_server::modules::devices::DeviceService;
    use sqlx::postgres::PgPoolOptions;
    use std::sync::atomic::{AtomicU64, Ordering};

    for expires in [false, true] {
        let (_container, pool) = setup_db().await;
        let sender = RecordingEmailSender::default();
        let auth = service(pool.clone(), &sender);
        seed_verified_alice(&auth, &sender).await;
        let original = auth
            .login(
                handle("alice"),
                password("valid password"),
                Platform::Android,
                None,
            )
            .await
            .unwrap();
        let _lost = auth.refresh(&original.refresh_token).await.unwrap();
        let now = time::OffsetDateTime::now_utc();
        if expires {
            sqlx::query("UPDATE sessions SET expires_at = $2 WHERE refresh_token_hash = $1")
                .bind(relay_server::modules::auth::hash_token(&original.refresh_token).as_slice())
                .bind(now + time::Duration::seconds(60))
                .execute(&pool)
                .await
                .unwrap();
        }
        let single = PgPoolOptions::new()
            .max_connections(1)
            .connect_with((*pool.connect_options()).clone())
            .await
            .unwrap();
        let clock = MovingClock(Arc::new(AtomicU64::new(now.unix_timestamp() as u64)));
        let ports = TimedPorts {
            inner: PgAuthPorts::new(single.clone(), sender.clone(), NoopKicker),
            devices: DeviceService::new(
                PgUnitOfWork::new(single.clone()),
                PgDeviceRepository::new(single.clone()),
                PgDeviceSessionRevoker,
                clock.clone(),
                relay_domain::UuidV7Generator,
            ),
            clock: clock.clone(),
        };
        let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
        let keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret)]).unwrap();
        let timed = AuthService::new(
            ports,
            PasswordHasherPool::new(2),
            keys,
            "https://relay.example".into(),
        );
        let held = single.acquire().await.unwrap();
        let retry = timed.refresh(&original.refresh_token);
        tokio::pin!(retry);
        tokio::select! {
            biased;
            _ = &mut retry => panic!("refresh did not wait for the connection"),
            _ = tokio::task::yield_now() => {}
        }
        clock
            .0
            .fetch_add(if expires { 61 } else { 301 }, Ordering::SeqCst);
        drop(held);
        assert!(matches!(retry.await, Err(AuthServiceError::TokenReused)));
    }
}

#[tokio::test]
async fn access_check_waiting_for_connection_across_expiry_is_rejected() {
    use relay_server::infrastructure::postgres::auth::PgSessionRepository;
    use relay_server::modules::auth::{ACCESS_TOKEN_LEEWAY, ports::SessionRepository};
    use sqlx::postgres::PgPoolOptions;

    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender);
    seed_verified_alice(&auth, &sender).await;
    let login = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let single = PgPoolOptions::new()
        .max_connections(1)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let repo = PgSessionRepository::new(single.clone());
    let now = time::OffsetDateTime::now_utc();
    // The token stays acceptable for five more seconds.
    let expiry = now - ACCESS_TOKEN_LEEWAY + time::Duration::seconds(5);

    let held = single.acquire().await.unwrap();
    let access = repo.is_active_until(login.session_id, now, expiry);
    tokio::pin!(access);
    tokio::select! {
        biased;
        _ = &mut access => panic!("access check did not wait for the connection"),
        _ = tokio::task::yield_now() => {}
    }
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(10)).await;
    tokio::time::resume();
    drop(held);
    assert!(!access.await.unwrap());

    // Without the wait the same check passes, so only the expiry rejected it.
    assert!(
        repo.is_active_until(login.session_id, now, expiry)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn refresh_waiting_for_lock_rejects_an_expired_or_deleted_session() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender);
    seed_verified_alice(&auth, &sender).await;
    let login = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();

    for deleted in [false, true] {
        let mut blocker = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM devices WHERE id = $1 FOR UPDATE")
            .bind(login.device_id.0)
            .fetch_one(&mut *blocker)
            .await
            .unwrap();
        let waiting_auth = auth.clone();
        let token = login.refresh_token.clone();
        let refresh = tokio::spawn(async move { waiting_auth.refresh(&token).await });
        wait_for_lock(&pool, "transactionid").await;
        if deleted {
            sqlx::query("DELETE FROM sessions WHERE id = $1")
                .bind(login.session_id.0)
                .execute(&mut *blocker)
                .await
                .unwrap();
        } else {
            // Still valid when the refresh began to wait, expired when it gets the lock.
            sqlx::query("UPDATE sessions SET expires_at = $2 WHERE id = $1")
                .bind(login.session_id.0)
                .bind(time::OffsetDateTime::now_utc() + time::Duration::seconds(5))
                .execute(&mut *blocker)
                .await
                .unwrap();
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(10)).await;
            tokio::time::resume();
        }
        blocker.commit().await.unwrap();
        assert!(matches!(
            refresh.await.unwrap(),
            Err(AuthServiceError::Unauthorized)
        ));
        let sessions: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sessions WHERE device_id = $1 AND revoked_at IS NULL",
        )
        .bind(login.device_id.0)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(sessions, i64::from(!deleted));
    }
}

#[tokio::test(flavor = "current_thread")]
async fn access_checks_count_database_statements() {
    use relay_server::infrastructure::postgres::auth::PgSessionRepository;
    use relay_server::modules::auth::ports::SessionRepository;
    use sqlx::{ConnectOptions, postgres::PgPoolOptions};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tracing::instrument::WithSubscriber;
    use tracing_subscriber::{Layer, layer::Context, prelude::*};

    struct Count(Arc<AtomicUsize>);
    impl<S: tracing::Subscriber> Layer<S> for Count {
        fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
            if event.metadata().target() == "sqlx::query" {
                struct IsDataStatement(bool);
                impl tracing::field::Visit for IsDataStatement {
                    fn record_debug(
                        &mut self,
                        field: &tracing::field::Field,
                        value: &dyn std::fmt::Debug,
                    ) {
                        if field.name() == "summary" {
                            let summary = format!("{value:?}");
                            self.0 = summary.starts_with("SELECT")
                                || summary.starts_with("UPDATE")
                                || summary.starts_with("\"SELECT")
                                || summary.starts_with("\"UPDATE");
                        }
                    }
                }
                let mut data = IsDataStatement(false);
                event.record(&mut data);
                if data.0 {
                    self.0.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
    }
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender);
    seed_verified_alice(&auth, &sender).await;
    let login = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let session: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM sessions WHERE refresh_token_hash = $1")
            .bind(relay_server::modules::auth::hash_token(&login.refresh_token).as_slice())
            .fetch_one(&pool)
            .await
            .unwrap();
    let options = (*pool.connect_options())
        .clone()
        .log_statements(tracing::log::LevelFilter::Warn);
    let measured_pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let repo = PgSessionRepository::new(measured_pool);
    let count = Arc::new(AtomicUsize::new(0));
    let subscriber = tracing_subscriber::registry().with(Count(count.clone()));
    async {
        assert!(
            repo.is_active(SessionId(session), time::OffsetDateTime::now_utc())
                .await
                .unwrap()
        );
        assert_eq!(count.swap(0, Ordering::SeqCst), 5);
        assert!(
            repo.is_active(SessionId(session), time::OffsetDateTime::now_utc())
                .await
                .unwrap()
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
    .with_subscriber(subscriber)
    .await;
}

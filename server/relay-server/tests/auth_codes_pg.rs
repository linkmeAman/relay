#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "common/database.rs"]
mod database;

mod common;

use std::{
    io,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{DeviceId, SessionId, SystemClock, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgTx, PgUnitOfWork,
        auth::{PgDeviceSessionRevoker, PgSessionRepository},
        devices::PgDeviceRepository,
        email_codes::PgEmailCodeRepository,
        ports::PgAuthPorts,
        users::PgUserRepository,
    },
    modules::{
        auth::{
            AuthPorts, AuthService, AuthServiceError, PasswordHasherPool, SessionKicker,
            TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        devices::{DeviceService, Platform},
        uow::{StorageError, UnitOfWork},
        users::{Email, Handle, Password, UserService},
    },
    transport::http::{self, state::AppState},
};
use sqlx::PgPool;

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    task::JoinSet,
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
    fn verify_codes(&self) -> Vec<String> {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .filter(|m| m.subject.ends_with("is your Relay code"))
            .map(|m| m.subject.split_whitespace().next().unwrap().to_owned())
            .collect()
    }

    fn last_verify_code(&self) -> String {
        self.verify_codes().last().unwrap().clone()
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
struct RecordingKicker {
    sessions: Arc<Mutex<Vec<SessionId>>>,
    devices: Arc<Mutex<Vec<DeviceId>>>,
    users: Arc<Mutex<Vec<UserId>>>,
}

impl SessionKicker for RecordingKicker {
    fn kick_session(&self, session_id: SessionId) {
        self.sessions.lock().unwrap().push(session_id);
    }

    fn kick_family(&self, _: relay_server::modules::auth::SessionFamily) {}

    fn kick_device(&self, device_id: DeviceId) {
        self.devices.lock().unwrap().push(device_id);
    }

    fn kick_user(&self, user_id: UserId) {
        self.users.lock().unwrap().push(user_id);
    }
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
    kicker: &RecordingKicker,
) -> Arc<AuthService<PgAuthPorts<RecordingEmailSender, RecordingKicker>>> {
    let ports = PgAuthPorts::new(pool, sender.clone(), kicker.clone());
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

/// Sends one HTTP/1.1 request to the in-process router and returns status and body.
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

async fn start<P: AuthPorts>(
    auth: Arc<AuthService<P>>,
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

#[tokio::test]
async fn codes_over_http_verify_resend_me_and_one_public_failure() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool, &sender, &kicker);
    let (address, drain, server) = start(auth.clone()).await;

    let (status, _) = request(
        address,
        "POST",
        "/v1/auth/register",
        None,
        Some(r#"{"handle":"alice","email":"alice@example.com","password":"valid password"}"#),
    )
    .await;
    assert_eq!(status, 202);
    auth.flush_email().await;
    let codes = sender.verify_codes();
    assert_eq!(codes.len(), 1, "registration sends one verification code");
    let code = codes[0].clone();
    assert_eq!(code.len(), 6);
    assert!(code.bytes().all(|b| b.is_ascii_digit()));
    let mail = sender.messages.lock().unwrap()[0].clone();
    assert!(mail.text_body.contains(&code));
    assert!(mail.text_body.contains("It expires in 30 minutes."));
    assert!(mail.text_body.contains("relay verify --email"));
    assert!(
        !mail.text_body.contains("http") && !mail.subject.contains("http"),
        "a code email carries no link"
    );

    let wrong = if code == "000000" { "000001" } else { "000000" };
    let (status, wrong_body) = request(
        address,
        "POST",
        "/v1/auth/verify-email",
        None,
        Some(&format!(
            r#"{{"email":"alice@example.com","code":"{wrong}","new_password":"chosen verify password"}}"#
        )),
    )
    .await;
    assert_eq!(status, 400);
    let (status, unknown_body) = request(
        address,
        "POST",
        "/v1/auth/verify-email",
        None,
        Some(r#"{"email":"nobody@example.com","code":"123456","new_password":"chosen verify password"}"#),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(
        wrong_body, unknown_body,
        "a wrong code and an unknown email must share one public failure"
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&wrong_body).unwrap(),
        serde_json::json!({"code": "invalid_code", "message": "invalid code"})
    );

    let (status, _) = request(
        address,
        "POST",
        "/v1/auth/verify-email/resend",
        None,
        Some(r#"{"email":"alice@example.com"}"#),
    )
    .await;
    assert_eq!(status, 202, "resend always answers 202");
    assert_eq!(
        sender.verify_codes().len(),
        1,
        "a resend inside the 60 s cooldown sends nothing"
    );

    let (status, _) = request(
        address,
        "POST",
        "/v1/auth/verify-email",
        None,
        Some(&format!(
            r#"{{"email":"alice@example.com","code":"{code}","new_password":"chosen verify password"}}"#
        )),
    )
    .await;
    assert_eq!(status, 204);

    let (status, body) = request(
        address,
        "POST",
        "/v1/auth/login",
        None,
        Some(r#"{"handle":"alice","password":"chosen verify password","device":{"platform":"android","name":"Pixel"}}"#),
    )
    .await;
    assert_eq!(status, 200);
    let login: relay_protocol::http::LoginResponse = serde_json::from_str(&body).unwrap();

    let (status, body) = request(address, "GET", "/v1/me", Some(&login.access_token), None).await;
    assert_eq!(status, 200);
    let me: relay_protocol::http::MeResponse = serde_json::from_str(&body).unwrap();
    assert_eq!(me.user_id, login.user_id);
    assert_eq!(me.handle, "alice");
    assert_eq!(me.email, "alice@example.com");
    assert!(me.email_verified_at.is_some());
    assert!(!me.created_at.is_empty());

    let (status, _) = request(address, "GET", "/v1/me", None, None).await;
    assert_eq!(status, 401, "GET /v1/me needs a bearer");

    drain.cancel();
    server.await.unwrap().unwrap();
}

/// Every row of `users` or `email_codes` as JSON text, in a stable order, so
/// field values compare.
async fn rows(pool: &PgPool, table: &str) -> Vec<String> {
    let sql = match table {
        "users" => "SELECT row_to_json(t)::text FROM users t ORDER BY t.id",
        "email_codes" => "SELECT row_to_json(t)::text FROM email_codes t ORDER BY t.id",
        _ => unreachable!("unsupported table"),
    };
    sqlx::query_scalar(sql).fetch_all(pool).await.unwrap()
}

#[tokio::test]
async fn register_with_a_taken_email_changes_no_rows_and_sends_no_mail() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool.clone(), &sender, &kicker);
    auth.register(
        handle("alice"),
        email("alice@example.com"),
        password("valid password"),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    let (users, codes) = (rows(&pool, "users").await, rows(&pool, "email_codes").await);
    assert_eq!((users.len(), codes.len()), (1, 1));
    let mail = sender.messages.lock().unwrap().len();

    // Same 202 for the taken email, whatever its case, with another handle.
    auth.register(
        handle("mallory"),
        email("ALICE@example.com"),
        password("another password"),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    assert_eq!(rows(&pool, "users").await, users);
    assert_eq!(rows(&pool, "email_codes").await, codes);
    assert_eq!(sender.messages.lock().unwrap().len(), mail);
}

#[tokio::test]
async fn parallel_attempts_burn_one_code_and_resends_insert_one_code() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool.clone(), &sender, &kicker);

    auth.register(
        handle("alice"),
        email("alice@example.com"),
        password("valid password"),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    let code = sender.last_verify_code();

    // Ten parallel wrong verifies: the row locks serialize them, each counts.
    let user_id: uuid::Uuid = sqlx::query_scalar(
        "SELECT user_id FROM email_codes WHERE purpose = 'verify_email' ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let wrong = if code == "000000" { "000001" } else { "000000" };
    let mut tasks = JoinSet::new();
    for _ in 0..10 {
        let auth = auth.clone();
        let wrong = wrong.to_owned();
        tasks.spawn(async move {
            auth.verify_email("alice@example.com", &wrong, "chosen verify password", None)
                .await
        });
    }
    while let Some(result) = tasks.join_next().await {
        assert_eq!(result.unwrap(), Err(AuthServiceError::InvalidCode));
    }
    let row: (i32, bool) = sqlx::query_as(
        "SELECT attempts, used_at IS NOT NULL FROM email_codes
          WHERE user_id = $1 AND purpose = 'verify_email'
          ORDER BY created_at DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(row.1, "five wrong guesses burn the code");
    assert!(row.0 <= 5, "at most five attempts are ever counted");
    assert_eq!(
        auth.verify_email("alice@example.com", &code, "chosen verify password", None)
            .await,
        Err(AuthServiceError::InvalidCode),
        "a burned code can no longer succeed"
    );

    // The 60 s cooldown is counted from created_at; move the clock back for the test.
    sqlx::query(
        "UPDATE email_codes SET created_at = created_at - interval '61 seconds' WHERE user_id = $1",
    )
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap();

    // Five parallel resends: the user row lock lets exactly one insert.
    let mut tasks = JoinSet::new();
    for _ in 0..5 {
        let auth = auth.clone();
        tasks.spawn(async move { auth.resend_verification("alice@example.com").await });
    }
    while let Some(result) = tasks.join_next().await {
        assert_eq!(result.unwrap(), Ok(()), "resend always answers 202");
    }
    let codes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM email_codes WHERE user_id = $1 AND purpose = 'verify_email'",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(codes, 2, "five parallel resends insert exactly one code");
    auth.flush_email().await;
    assert_eq!(sender.verify_codes().len(), 2);

    // Two parallel correct verifies: exactly one succeeds.
    let fresh = sender.last_verify_code();
    let mut tasks = JoinSet::new();
    for _ in 0..2 {
        let auth = auth.clone();
        let fresh = fresh.clone();
        tasks.spawn(async move {
            auth.verify_email("alice@example.com", &fresh, "chosen verify password", None)
                .await
        });
    }
    let mut results = Vec::new();
    while let Some(result) = tasks.join_next().await {
        results.push(result.unwrap());
    }
    assert_eq!(
        results.iter().filter(|result| result.is_ok()).count(),
        1,
        "a code succeeds at most once"
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| **result == Err(AuthServiceError::InvalidCode))
            .count(),
        1
    );
}

#[tokio::test]
async fn reset_password_frees_device_slots_and_revokes_every_session() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool, &sender, &kicker);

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

    let mut sessions = Vec::new();
    for _ in 0..5 {
        sessions.push(
            auth.login(
                handle("alice"),
                password("valid password"),
                Platform::Android,
                None,
            )
            .await
            .unwrap(),
        );
    }
    assert!(matches!(
        auth.login(
            handle("alice"),
            password("valid password"),
            Platform::Ios,
            None
        )
        .await,
        Err(AuthServiceError::DeviceLimit)
    ));

    for session in &sessions {
        let caller = relay_server::modules::auth::AuthenticatedCaller {
            user_id: session.user_id,
            device_id: session.device_id,
            session_id: session.session_id,
        };
        let address = format!("reset-device-{}", session.device_id);
        auth.register_push_address(caller, Some(("fcm", "token", &address)))
            .await
            .unwrap();
    }

    auth.request_password_reset("alice@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    auth.confirm_password_reset(
        "alice@example.com",
        &sender.last_reset_code(),
        password("new valid password"),
    )
    .await
    .unwrap();

    for session in &sessions {
        assert_eq!(
            auth.authenticate_bearer(&session.access_token).await,
            Err(AuthServiceError::Unauthorized),
            "a reset revokes every session"
        );
        let caller = relay_server::modules::auth::AuthenticatedCaller {
            user_id: session.user_id,
            device_id: session.device_id,
            session_id: session.session_id,
        };
        assert!(matches!(
            auth.register_push_address(caller, Some(("fcm", "token", "after-reset")))
                .await,
            Err(relay_server::modules::devices::DevicesError::Inactive)
        ));
    }
    let after = auth
        .login(
            handle("alice"),
            password("new valid password"),
            Platform::Ios,
            None,
        )
        .await
        .unwrap();
    assert!(
        kicker.users.lock().unwrap().contains(&after.user_id),
        "a reset kicks the user's live connections"
    );
}

#[tokio::test]
async fn mixed_resend_verify_and_reset_finish_without_deadlock() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool, &sender, &kicker);

    auth.register(
        handle("alice"),
        email("alice@example.com"),
        password("valid password"),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    let code = sender.last_verify_code();
    auth.request_password_reset("alice@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    let reset = sender.last_reset_code();

    let resend = {
        let auth = auth.clone();
        tokio::spawn(async move { auth.resend_verification("alice@example.com").await })
    };
    let verify = {
        let auth = auth.clone();
        tokio::spawn(async move {
            auth.verify_email("alice@example.com", &code, "valid password", None)
                .await
        })
    };
    let reset = tokio::spawn(async move {
        auth.confirm_password_reset("alice@example.com", &reset, password("new valid password"))
            .await
    });
    // Hang detector only: PostgreSQL deadlocks error after deadlock_timeout (1 s), failing results.
    let (resend, verify, reset) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(resend, verify, reset)
    })
    .await
    .expect("a mixed resend, verify and reset must not deadlock");
    assert_eq!(resend.unwrap(), Ok(()), "resend always answers 202");
    for result in [verify.unwrap(), reset.unwrap()] {
        assert!(matches!(
            result,
            Ok(()) | Err(AuthServiceError::InvalidCode)
        ));
    }
}

#[tokio::test]
async fn reset_request_racing_promotion_preserves_code_ordering() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool.clone(), &sender, &kicker);
    auth.register(
        handle("alice"),
        email("alice@example.com"),
        password("valid password"),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    let verification = sender.last_verify_code();
    let barrier = Arc::new(tokio::sync::Barrier::new(3));
    let reset = tokio::spawn({
        let auth = auth.clone();
        let barrier = barrier.clone();
        async move {
            barrier.wait().await;
            auth.request_password_reset("alice@example.com").await
        }
    });
    let verify = tokio::spawn({
        let auth = auth.clone();
        let barrier = barrier.clone();
        async move {
            barrier.wait().await;
            auth.verify_email("alice@example.com", &verification, "valid password", None)
                .await
        }
    });
    barrier.wait().await;
    assert_eq!(reset.await.unwrap(), Ok(()));
    assert_eq!(verify.await.unwrap(), Ok(()));
    auth.flush_email().await;
    let code = sender.last_reset_code();
    let invalidated: bool = sqlx::query_scalar(
        "SELECT used_at IS NOT NULL FROM email_codes WHERE purpose = 'reset_password'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let result = auth
        .confirm_password_reset("alice@example.com", &code, password("new valid password"))
        .await;
    assert_eq!(
        result,
        if invalidated {
            Err(AuthServiceError::InvalidCode)
        } else {
            Ok(())
        }
    );
}

#[tokio::test]
async fn password_reset_succeeds_with_one_pool_connection() {
    let (_container, pool) = setup_db().await;
    // Reproduce RELAY_DB_MAX_CONNECTIONS=1; companion tests use the default pool.
    let single = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(60))
        .connect_with(pool.connect_options().as_ref().clone())
        .await
        .unwrap();
    let sender = RecordingEmailSender::default();
    let auth = service(single, &sender, &RecordingKicker::default());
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
    auth.login(
        handle("alice"),
        password("valid password"),
        Platform::Android,
        None,
    )
    .await
    .unwrap();
    auth.request_password_reset("alice@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    tokio::time::timeout(
        Duration::from_secs(60),
        auth.confirm_password_reset(
            "alice@example.com",
            &sender.last_reset_code(),
            password("new valid password"),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        auth.login(
            handle("alice"),
            password("new valid password"),
            Platform::Android,
            None
        )
        .await
        .is_ok()
    );
}

#[tokio::test]
async fn registration_waiting_for_verification_cannot_restore_address() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender, &RecordingKicker::default());
    auth.register(
        handle("pending"),
        email("pending@example.com"),
        password("valid password"),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    let code = sender.last_verify_code();
    let user: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'pending@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let device = uuid::Uuid::now_v7();
    let session = uuid::Uuid::now_v7();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(device)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at) VALUES ($1, $2, $3, $4, now() + interval '1 day')")
        .bind(session).bind(device).bind(uuid::Uuid::now_v7()).bind(session.as_bytes().as_slice()).execute(&pool).await.unwrap();
    let caller = relay_server::modules::auth::AuthenticatedCaller {
        user_id: UserId(user),
        device_id: DeviceId(device),
        session_id: SessionId(session),
    };
    auth.register_push_address(caller, Some(("fcm", "token", "before-verify")))
        .await
        .unwrap();
    sqlx::raw_sql("CREATE FUNCTION pause_push_verify() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_advisory_xact_lock(733); RETURN NEW; END $$; CREATE TRIGGER pause_push_verify BEFORE UPDATE ON sessions FOR EACH ROW EXECUTE FUNCTION pause_push_verify()")
        .execute(&pool).await.unwrap();
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(733)")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let verify_auth = auth.clone();
    let verify = tokio::spawn(async move {
        verify_auth
            .verify_email("pending@example.com", &code, "valid password", None)
            .await
    });
    wait_for_lock(&pool, "advisory").await;
    let register_auth = auth.clone();
    let register = tokio::spawn(async move {
        register_auth
            .register_push_address(caller, Some(("fcm", "token", "after-verify")))
            .await
    });
    wait_for_lock(&pool, "transactionid").await;
    blocker.commit().await.unwrap();
    verify.await.unwrap().unwrap();
    assert!(matches!(
        register.await.unwrap(),
        Err(relay_server::modules::devices::DevicesError::Inactive)
    ));
    let (token, generation): (Option<String>, i64) =
        sqlx::query_as("SELECT push_token, push_generation FROM devices WHERE id = $1")
            .bind(device)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((token, generation), (None, 2));
}

#[tokio::test]
async fn registration_waiting_for_password_reset_cannot_restore_address() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender, &RecordingKicker::default());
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
    let session = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let caller = relay_server::modules::auth::AuthenticatedCaller {
        user_id: session.user_id,
        device_id: session.device_id,
        session_id: session.session_id,
    };
    auth.register_push_address(caller, Some(("fcm", "token", "before-reset")))
        .await
        .unwrap();
    auth.request_password_reset("alice@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    let code = sender.last_reset_code();
    sqlx::raw_sql("CREATE FUNCTION pause_push_reset() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_advisory_xact_lock(732); RETURN NEW; END $$; CREATE TRIGGER pause_push_reset BEFORE UPDATE ON sessions FOR EACH ROW EXECUTE FUNCTION pause_push_reset()")
        .execute(&pool).await.unwrap();
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(732)")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let reset_auth = auth.clone();
    let reset = tokio::spawn(async move {
        reset_auth
            .confirm_password_reset("alice@example.com", &code, password("new valid password"))
            .await
    });
    wait_for_lock(&pool, "advisory").await;
    let register_auth = auth.clone();
    let register = tokio::spawn(async move {
        register_auth
            .register_push_address(caller, Some(("fcm", "token", "after-reset")))
            .await
    });
    wait_for_lock(&pool, "transactionid").await;
    blocker.commit().await.unwrap();
    reset.await.unwrap().unwrap();
    assert!(matches!(
        register.await.unwrap(),
        Err(relay_server::modules::devices::DevicesError::Inactive)
    ));
    let (token, generation): (Option<String>, i64) =
        sqlx::query_as("SELECT push_token, push_generation FROM devices WHERE id = $1")
            .bind(session.device_id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((token, generation), (None, 2));
}

#[tokio::test]
async fn concurrent_reset_and_http_device_revoke_follow_device_then_session_lock_order() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender, &RecordingKicker::default());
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
    // Pause reset after it locks a session, allowing DELETE to reach its own row lock.
    sqlx::raw_sql(
        "CREATE FUNCTION pause_session_update() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN PERFORM pg_advisory_xact_lock(731); RETURN NEW; END $$;
        CREATE TRIGGER pause_session_update BEFORE UPDATE ON sessions
        FOR EACH ROW EXECUTE FUNCTION pause_session_update();",
    )
    .execute(&pool)
    .await
    .unwrap();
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
        sqlx::query("UPDATE email_codes SET created_at = created_at - interval '1 hour'")
            .execute(&pool)
            .await
            .unwrap();
        auth.request_password_reset("alice@example.com")
            .await
            .unwrap();
        auth.flush_email().await;
        let reset_body = serde_json::json!({"email": "alice@example.com", "code": sender.last_reset_code(), "new_password": "valid password"}).to_string();
        let mut blocker = pool.begin().await.unwrap();
        sqlx::query("SELECT pg_advisory_xact_lock(731)")
            .execute(&mut *blocker)
            .await
            .unwrap();
        let reset = tokio::spawn(async move {
            request(
                address,
                "POST",
                "/v1/auth/password-reset/confirm",
                None,
                Some(&reset_body),
            )
            .await
            .0
        });
        wait_for_lock(&pool, "advisory").await;
        let revoke = tokio::spawn(async move {
            request(
                address,
                "DELETE",
                &format!("/v1/devices/{}", session.device_id),
                Some(&session.access_token),
                None,
            )
            .await
            .0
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
        let (reset, revoke) = tokio::time::timeout(Duration::from_secs(60), async {
            tokio::join!(reset, revoke)
        })
        .await
        .expect("reset and device revoke must not deadlock");
        assert_eq!(reset.unwrap(), 204);
        assert!(matches!(revoke.unwrap(), 204 | 401 | 404));
    }
    drain.cancel();
    server.await.unwrap().unwrap();
}

async fn wait_for_lock(pool: &PgPool, event: &str) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE wait_event = $1 AND datname = current_database())")
                .bind(event).fetch_one(pool).await.unwrap();
            if waiting { break; }
            tokio::task::yield_now().await;
        }
    }).await.expect("request must reach the lock barrier");
}

#[tokio::test]
async fn code_window_suppression_avoids_user_lock_and_eligible_races_recheck_pg() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool.clone(), &sender, &kicker);
    for reset in [false, true] {
        let address = if reset {
            "window_reset@example.com"
        } else {
            "window_verify@example.com"
        };
        let name = if reset {
            "window_reset"
        } else {
            "window_verify"
        };
        let purpose = if reset {
            "reset_password"
        } else {
            "verify_email"
        };
        auth.register(handle(name), email(address), password("valid password"))
            .await
            .unwrap();
        if reset {
            auth.request_password_reset(address).await.unwrap();
        }
        let user_id: uuid::Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
            .bind(address)
            .fetch_one(&pool)
            .await
            .unwrap();
        let mut blocker = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")
            .bind(user_id)
            .execute(&mut *blocker)
            .await
            .unwrap();
        let call = |auth: Arc<AuthService<PgAuthPorts<RecordingEmailSender, RecordingKicker>>>| {
            tokio::spawn(async move {
                if reset {
                    auth.request_password_reset(address).await
                } else {
                    auth.resend_verification(address).await
                }
            })
        };
        // A lock-first implementation cannot finish while the blocker holds the row.
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(60), call(auth.clone()))
                .await
                .unwrap()
                .unwrap(),
            Ok(())
        );
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM email_codes WHERE user_id = $1 AND purpose = $2",
        )
        .bind(user_id)
        .bind(purpose)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 1);
        blocker.commit().await.unwrap();

        sqlx::query("UPDATE email_codes SET created_at = now() - interval '2 minutes' WHERE user_id = $1 AND purpose = $2")
            .bind(user_id).bind(purpose).execute(&pool).await.unwrap();
        let mut blocker = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")
            .bind(user_id)
            .execute(&mut *blocker)
            .await
            .unwrap();
        let first = call(auth.clone());
        let second = call(auth.clone());
        // Both must pass the first window read before either can obtain the user lock.
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let waiters: i64 = sqlx::query_scalar("SELECT count(DISTINCT pid) FROM (SELECT * FROM pg_locks WHERE pid IN (SELECT pid FROM pg_stat_activity WHERE datname = current_database())) AS scoped_locks WHERE NOT granted AND pid <> pg_backend_pid()")
                    .fetch_one(&pool).await.unwrap();
                if waiters >= 2 { break; }
                tokio::task::yield_now().await;
            }
        }).await.expect("both eligible requests must wait for the user lock");
        blocker.commit().await.unwrap();
        assert_eq!(first.await.unwrap(), Ok(()));
        assert_eq!(second.await.unwrap(), Ok(()));
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM email_codes WHERE user_id = $1 AND purpose = $2",
        )
        .bind(user_id)
        .bind(purpose)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            count, 2,
            "the locked recheck must prevent a second issuance"
        );

        sqlx::query("UPDATE email_codes SET created_at = now() - interval '10 minutes' WHERE user_id = $1 AND purpose = $2")
            .bind(user_id).bind(purpose).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at, used_at, created_at) SELECT gen_random_uuid(), user_id, purpose, code_hash, expires_at, now(), now() - interval '2 minutes' FROM email_codes WHERE user_id = $1 AND purpose = $2 LIMIT 3")
            .bind(user_id).bind(purpose).execute(&pool).await.unwrap();
        // Add one more row: there are two existing rows and the SELECT above copies two.
        sqlx::query("INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at, used_at, created_at) SELECT gen_random_uuid(), user_id, purpose, code_hash, expires_at, now(), now() - interval '2 minutes' FROM email_codes WHERE user_id = $1 AND purpose = $2 LIMIT 1")
            .bind(user_id).bind(purpose).execute(&pool).await.unwrap();
        let mut blocker = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")
            .bind(user_id)
            .execute(&mut *blocker)
            .await
            .unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(60), call(auth.clone()))
                .await
                .unwrap()
                .unwrap(),
            Ok(()),
            "hourly cap must avoid the user lock"
        );
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM email_codes WHERE user_id = $1 AND purpose = $2",
        )
        .bind(user_id)
        .bind(purpose)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 5);
        blocker.commit().await.unwrap();
    }
}

#[tokio::test]
async fn register_duplicate_email_verified_and_deleted_leaves_no_rows_or_mail_pg() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool.clone(), &sender, &kicker);

    // Seed pending, verified, and deleted accounts before starting the HTTP router
    // so the three duplicate HTTP registrations stay within SEC-019's 5/h/IP budget.
    for (h, addr) in [
        ("pend_u", "pending.dup@example.com"),
        ("veri_u", "verified.dup@example.com"),
        ("dele_u", "deleted.dup@example.com"),
    ] {
        auth.register(handle(h), email(addr), password("valid password"))
            .await
            .unwrap();
    }
    auth.flush_email().await;
    let verify_code = sender
        .messages
        .lock()
        .unwrap()
        .iter()
        .find(|m| m.to == "verified.dup@example.com")
        .unwrap()
        .subject
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    auth.verify_email(
        "verified.dup@example.com",
        &verify_code,
        "chosen verify password",
        None,
    )
    .await
    .unwrap();
    common::delete_user_by_email(&pool, "deleted.dup@example.com")
        .await
        .unwrap();

    let (address, drain, server) = start(auth.clone()).await;
    let users_before = rows(&pool, "users").await;
    let codes_before = rows(&pool, "email_codes").await;
    let mail_before = sender.messages.lock().unwrap().len();

    for (h, addr) in [
        ("new_h1", "pending.dup@example.com"),
        ("new_h2", "VERIFIED.dup@example.com"),
    ] {
        let body = serde_json::json!({"handle": h, "email": addr, "password": "another password"})
            .to_string();
        assert_eq!(
            request(address, "POST", "/v1/auth/register", None, Some(&body))
                .await
                .0,
            202
        );
    }
    auth.flush_email().await;
    assert_eq!(rows(&pool, "users").await, users_before);
    assert_eq!(rows(&pool, "email_codes").await, codes_before);
    assert_eq!(sender.messages.lock().unwrap().len(), mail_before);

    // ADR-062 releases the deleted account's email for a new registration.
    let body = serde_json::json!({"handle": "new_h3", "email": "deleted.dup@example.com", "password": "another password"}).to_string();
    assert_eq!(
        request(address, "POST", "/v1/auth/register", None, Some(&body))
            .await
            .0,
        202
    );
    auth.flush_email().await;
    assert_eq!(rows(&pool, "users").await.len(), users_before.len() + 1);
    assert_eq!(
        rows(&pool, "email_codes").await.len(),
        codes_before.len() + 1
    );
    assert_eq!(sender.messages.lock().unwrap().len(), mail_before + 1);

    drain.cancel();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn register_concurrent_same_email_pg() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool.clone(), &sender, &kicker);
    let (address, drain, server) = start(auth.clone()).await;

    // 1. Two concurrent HTTP registrations of one address behind a barrier.
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let mut tasks = JoinSet::new();
    for idx in 0..2 {
        let barrier = barrier.clone();
        tasks.spawn(async move {
            let body = serde_json::json!({
                "handle": format!("pair_{idx}"),
                "email": "pair.race@example.com",
                "password": "valid password",
            })
            .to_string();
            barrier.wait().await;
            request(address, "POST", "/v1/auth/register", None, Some(&body))
                .await
                .0
        });
    }
    while let Some(res) = tasks.join_next().await {
        assert_eq!(res.unwrap(), 202);
    }
    auth.flush_email().await;
    let (users_count, codes_count): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM users WHERE lower(email) = 'pair.race@example.com'),
                (SELECT count(*) FROM email_codes c JOIN users u ON u.id = c.user_id
                  WHERE lower(u.email) = 'pair.race@example.com')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((users_count, codes_count), (1, 1));
    let pair_mails = sender
        .messages
        .lock()
        .unwrap()
        .iter()
        .filter(|m| m.to == "pair.race@example.com")
        .count();
    assert_eq!(pair_mails, 1);

    // 2. Deterministic unique-index collision: blocker holds an uncommitted insert
    // on users, forcing the server's savepoint insert to wait on transactionid and
    // observe EmailTaken on blocker commit, then commit its outer transaction cleanly.
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash)
         VALUES (gen_random_uuid(), 'first_locked', 'locked.dup@example.com', 'hash')",
    )
    .execute(&mut *blocker)
    .await
    .unwrap();
    let reg_task = tokio::spawn(async move {
        let body = serde_json::json!({
            "handle": "second_locked",
            "email": "locked.dup@example.com",
            "password": "valid password",
        })
        .to_string();
        request(address, "POST", "/v1/auth/register", None, Some(&body)).await
    });
    wait_for_lock(&pool, "transactionid").await;
    blocker.commit().await.unwrap();
    let (status, _) = reg_task.await.unwrap();
    assert_eq!(status, 202);
    auth.flush_email().await;
    let (locked_users, locked_codes): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM users WHERE lower(email) = 'locked.dup@example.com'),
                (SELECT count(*) FROM email_codes c JOIN users u ON u.id = c.user_id
                  WHERE lower(u.email) = 'locked.dup@example.com')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((locked_users, locked_codes), (1, 0));
    let locked_handle: String = sqlx::query_scalar(
        "SELECT handle FROM users WHERE lower(email) = 'locked.dup@example.com'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(locked_handle, "first_locked");
    let locked_mails = sender
        .messages
        .lock()
        .unwrap()
        .iter()
        .filter(|m| m.to == "locked.dup@example.com")
        .count();
    assert_eq!(locked_mails, 0);

    drain.cancel();
    server.await.unwrap().unwrap();
}

#[derive(Clone)]
struct CommitTerminatingUow {
    inner: PgUnitOfWork,
    admin_pool: PgPool,
    arm_terminate: Arc<AtomicBool>,
}

impl UnitOfWork for CommitTerminatingUow {
    type Tx = PgTx;

    async fn begin(&self) -> Result<PgTx, StorageError> {
        self.inner.begin().await
    }

    async fn commit(&self, mut tx: PgTx) -> Result<(), StorageError> {
        if self.arm_terminate.swap(false, Ordering::SeqCst) {
            // TST-006: a rolled-back savepoint leaves no surviving row mutations for a
            // PostgreSQL deferred constraint trigger, so we terminate the real backend
            // right before PgUnitOfWork::commit executes COMMIT. Unmodified production
            // paths are verified in register_concurrent_same_email_pg.
            let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *tx)
                .await
                .map_err(|_| StorageError)?;
            let terminated: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1, 5000)")
                .bind(pid)
                .fetch_one(&self.admin_pool)
                .await
                .map_err(|_| StorageError)?;
            assert!(terminated, "backend must terminate before commit");
        }
        self.inner.commit(tx).await
    }
}

struct CommitTerminatingAuthPorts<E: EmailSender + 'static, K: SessionKicker + 'static> {
    inner: PgAuthPorts<E, K>,
    uow: CommitTerminatingUow,
    devices: DeviceService<
        CommitTerminatingUow,
        PgDeviceRepository,
        PgDeviceSessionRevoker,
        SystemClock,
        UuidV7Generator,
    >,
}

impl<E: EmailSender + 'static, K: SessionKicker + 'static> CommitTerminatingAuthPorts<E, K> {
    fn new(pool: PgPool, email: E, kicker: K, uow: CommitTerminatingUow) -> Self {
        Self {
            inner: PgAuthPorts::new(pool.clone(), email, kicker),
            devices: DeviceService::new(
                uow.clone(),
                PgDeviceRepository::new(pool),
                PgDeviceSessionRevoker,
                SystemClock,
                UuidV7Generator,
            ),
            uow,
        }
    }
}

impl<E: EmailSender + 'static, K: SessionKicker + 'static> AuthPorts
    for CommitTerminatingAuthPorts<E, K>
{
    type Uow = CommitTerminatingUow;
    type Users = PgUserRepository;
    type Devices = PgDeviceRepository;
    type Revoker = PgDeviceSessionRevoker;
    type Sessions = PgSessionRepository;
    type EmailCodes = PgEmailCodeRepository;
    type Email = E;
    type Clock = SystemClock;
    type Ids = UuidV7Generator;
    type Kicker = K;

    fn uow(&self) -> &Self::Uow {
        &self.uow
    }
    fn users(&self) -> &UserService<Self::Users, PgTx> {
        self.inner.users()
    }
    fn devices(
        &self,
    ) -> &DeviceService<
        CommitTerminatingUow,
        PgDeviceRepository,
        PgDeviceSessionRevoker,
        SystemClock,
        UuidV7Generator,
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
        self.inner.clock()
    }
    fn ids(&self) -> &Self::Ids {
        self.inner.ids()
    }
    fn kicker(&self) -> &Self::Kicker {
        self.inner.kicker()
    }
}

#[tokio::test]
async fn register_duplicate_email_commit_failure_is_reported_pg() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let arm_terminate = Arc::new(AtomicBool::new(false));
    let ports = CommitTerminatingAuthPorts::new(
        pool.clone(),
        sender.clone(),
        kicker,
        CommitTerminatingUow {
            inner: PgUnitOfWork::new(pool.clone()),
            admin_pool: pool.clone(),
            arm_terminate: arm_terminate.clone(),
        },
    );
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret)]).unwrap();
    let auth = Arc::new(AuthService::new(
        ports,
        PasswordHasherPool::new(2),
        keys,
        "https://relay.example".into(),
    ));
    let (address, drain, server) = start(auth.clone()).await;

    let first = serde_json::json!({
        "handle": "commit_u",
        "email": "dup.commitfail@example.com",
        "password": "valid password",
    })
    .to_string();
    assert_eq!(
        request(address, "POST", "/v1/auth/register", None, Some(&first))
            .await
            .0,
        202
    );
    auth.flush_email().await;
    let users_before = rows(&pool, "users").await;
    let codes_before = rows(&pool, "email_codes").await;
    let mail_before = sender.messages.lock().unwrap().len();

    arm_terminate.store(true, Ordering::SeqCst);
    let dup = serde_json::json!({
        "handle": "commit_other",
        "email": "DUP.COMMITFAIL@example.com",
        "password": "another password",
    })
    .to_string();
    let (status, _) = request(address, "POST", "/v1/auth/register", None, Some(&dup)).await;
    assert_eq!(
        status, 500,
        "failing commit on EmailTaken must not return 202"
    );
    assert!(!arm_terminate.load(Ordering::SeqCst));
    auth.flush_email().await;
    assert_eq!(rows(&pool, "users").await, users_before);
    assert_eq!(rows(&pool, "email_codes").await, codes_before);
    assert_eq!(sender.messages.lock().unwrap().len(), mail_before);

    drain.cancel();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn verify_email_states_and_concurrent_winner_pg() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool.clone(), &sender, &kicker);
    let (address, drain, server) = start(auth.clone()).await;

    for (h, addr) in [
        ("vp_u", "v.pending@example.com"),
        ("vv_u", "v.verified@example.com"),
        ("vd_u", "v.deleted@example.com"),
    ] {
        let body = serde_json::json!({"handle": h, "email": addr, "password": "valid password"})
            .to_string();
        assert_eq!(
            request(address, "POST", "/v1/auth/register", None, Some(&body))
                .await
                .0,
            202
        );
    }
    auth.flush_email().await;
    let code_for = |addr: &str| {
        sender
            .messages
            .lock()
            .unwrap()
            .iter()
            .find(|m| m.to == addr)
            .unwrap()
            .subject
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    };
    let pending_code = code_for("v.pending@example.com");
    let verified_code = code_for("v.verified@example.com");
    let deleted_code = code_for("v.deleted@example.com");

    // Verify vv_u and delete vd_u.
    let verify_vv = serde_json::json!({
        "email": "v.verified@example.com",
        "code": verified_code,
        "new_password": "chosen verify password",
    })
    .to_string();
    assert_eq!(
        request(
            address,
            "POST",
            "/v1/auth/verify-email",
            None,
            Some(&verify_vv),
        )
        .await
        .0,
        204
    );
    common::delete_user_by_email(&pool, "v.deleted@example.com")
        .await
        .unwrap();

    // Verified, deleted, absent, and pending-wrong-code all return identical 400 invalid_code.
    let wrong = if pending_code == "000000" {
        "000001"
    } else {
        "000000"
    };
    let mut failure_bodies = Vec::new();
    for (addr, code) in [
        ("v.verified@example.com", verified_code.as_str()),
        ("v.deleted@example.com", deleted_code.as_str()),
        ("v.absent@example.com", "123456"),
        ("v.pending@example.com", wrong),
    ] {
        let body = serde_json::json!({
            "email": addr,
            "code": code,
            "new_password": "chosen verify password",
        })
        .to_string();
        let (st, resp) = request(address, "POST", "/v1/auth/verify-email", None, Some(&body)).await;
        assert_eq!(st, 400);
        let parsed: serde_json::Value = serde_json::from_str(&resp).unwrap();
        assert_eq!(parsed["code"], "invalid_code");
        failure_bodies.push(resp);
    }
    assert!(failure_bodies.windows(2).all(|w| w[0] == w[1]));

    // Two concurrent verify_email calls for v.pending@example.com behind user row lock -> 1 winner.
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM users WHERE lower(email) = 'v.pending@example.com' FOR UPDATE")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let ok_body = serde_json::json!({
        "email": "v.pending@example.com",
        "code": pending_code,
        "new_password": "chosen verify winner",
    })
    .to_string();
    let t1 = tokio::spawn({
        let b = ok_body.clone();
        async move { request(address, "POST", "/v1/auth/verify-email", None, Some(&b)).await }
    });
    let t2 = tokio::spawn(async move {
        request(
            address,
            "POST",
            "/v1/auth/verify-email",
            None,
            Some(&ok_body),
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity
                  WHERE wait_event_type = 'Lock' AND datname = current_database()",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            if waiting >= 2 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("both verify requests must reach the user lock");
    blocker.commit().await.unwrap();

    let (r1, r2) = tokio::join!(t1, t2);
    let mut results = [r1.unwrap(), r2.unwrap()];
    results.sort_by_key(|(s, _)| *s);
    assert_eq!(results[0].0, 204);
    assert_eq!(results[1].0, 400);
    let parsed: serde_json::Value = serde_json::from_str(&results[1].1).unwrap();
    assert_eq!(parsed["code"], "invalid_code");

    let (verified, used): (bool, bool) = sqlx::query_as(
        "SELECT u.email_verified_at IS NOT NULL, c.used_at IS NOT NULL
           FROM users u JOIN email_codes c ON c.user_id = u.id
          WHERE lower(u.email) = 'v.pending@example.com' AND c.purpose = 'verify_email'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((verified, used), (true, true));

    drain.cancel();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn confirmation_rechecks_snapshot_after_user_lock_pg() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool.clone(), &sender, &kicker);
    for reset in [false, true] {
        for change in ["replace", "expire", "invalidate", "delete"] {
            for correct in [false, true] {
                let suffix = format!("{}_{change}_{}", u8::from(reset), u8::from(correct));
                let address = format!("snapshot_{suffix}@example.com");
                let name = format!("snap{}{}{}", u8::from(reset), change, u8::from(correct));
                auth.register(handle(&name), email(&address), password("valid password"))
                    .await
                    .unwrap();
                auth.flush_email().await;
                let code = if reset {
                    auth.request_password_reset(&address).await.unwrap();
                    auth.flush_email().await;
                    sender.last_reset_code()
                } else {
                    sender.last_verify_code()
                };
                let submitted = if correct {
                    code.clone()
                } else if code == "000000" {
                    "000001".into()
                } else {
                    "000000".into()
                };
                let purpose = if reset {
                    "reset_password"
                } else {
                    "verify_email"
                };
                let mut blocker = pool.begin().await.unwrap();
                let user_id: uuid::Uuid =
                    sqlx::query_scalar("SELECT id FROM users WHERE lower(email) = $1 FOR UPDATE")
                        .bind(&address)
                        .fetch_one(&mut *blocker)
                        .await
                        .unwrap();
                let task = tokio::spawn({
                    let auth = auth.clone();
                    let address = address.clone();
                    async move {
                        if reset {
                            auth.confirm_password_reset(
                                &address,
                                &submitted,
                                password("new password"),
                            )
                            .await
                        } else {
                            auth.verify_email(&address, &submitted, "new password", None)
                                .await
                        }
                    }
                });
                wait_for_lock(&pool, "transactionid").await;
                match change {
                    "replace" => {
                        sqlx::query("UPDATE email_codes SET used_at = now() WHERE user_id = $1 AND purpose = $2 AND used_at IS NULL")
                            .bind(user_id).bind(purpose).execute(&mut *blocker).await.unwrap();
                        sqlx::query("INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at, created_at) SELECT gen_random_uuid(), user_id, purpose, code_hash, expires_at, created_at + interval '1 second' FROM email_codes WHERE user_id = $1 AND purpose = $2 ORDER BY created_at DESC LIMIT 1")
                            .bind(user_id).bind(purpose).execute(&mut *blocker).await.unwrap();
                    }
                    "expire" => {
                        sqlx::query("UPDATE email_codes SET expires_at = now() - interval '1 second' WHERE user_id = $1 AND purpose = $2")
                            .bind(user_id).bind(purpose).execute(&mut *blocker).await.unwrap();
                    }
                    "invalidate" => {
                        sqlx::query("UPDATE email_codes SET used_at = now() WHERE user_id = $1")
                            .bind(user_id)
                            .execute(&mut *blocker)
                            .await
                            .unwrap();
                    }
                    _ => {
                        common::delete_user(&mut *blocker, UserId(user_id))
                            .await
                            .unwrap();
                    }
                }
                blocker.commit().await.unwrap();
                assert_eq!(
                    tokio::time::timeout(Duration::from_secs(60), task)
                        .await
                        .unwrap()
                        .unwrap(),
                    Err(AuthServiceError::InvalidCode),
                    "{suffix}"
                );
                let attempts: i64 = sqlx::query_scalar("SELECT COALESCE(sum(attempts), 0) FROM email_codes WHERE user_id = $1 AND purpose = $2")
                    .bind(user_id).bind(purpose).fetch_one(&pool).await.unwrap();
                assert_eq!(
                    attempts, 0,
                    "stale proof must not charge any code: {suffix}"
                );
            }
        }
    }
}

#[tokio::test]
async fn reset_and_verification_serialize_in_both_orders_pg() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool.clone(), &sender, &kicker);
    sqlx::raw_sql("CREATE FUNCTION gate_proof_update() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_advisory_xact_lock(48271); RETURN NEW; END $$; CREATE TRIGGER gate_proof_update BEFORE UPDATE OF password_hash ON users FOR EACH ROW EXECUTE FUNCTION gate_proof_update();")
        .execute(&pool).await.unwrap();
    for verify_first in [true, false] {
        let address = if verify_first {
            "order_v@example.com"
        } else {
            "order_r@example.com"
        };
        let name = if verify_first { "order_v" } else { "order_r" };
        auth.register(handle(name), email(address), password("valid password"))
            .await
            .unwrap();
        auth.flush_email().await;
        let verify = sender.last_verify_code();
        auth.request_password_reset(address).await.unwrap();
        auth.flush_email().await;
        let reset = sender.last_reset_code();
        let mut gate = pool.acquire().await.unwrap();
        sqlx::query("SELECT pg_advisory_lock(48271)")
            .execute(&mut *gate)
            .await
            .unwrap();
        let run = |is_verify: bool| {
            let auth = auth.clone();
            let verify = verify.clone();
            let reset = reset.clone();
            tokio::spawn(async move {
                if is_verify {
                    auth.verify_email(address, &verify, "verified password", None)
                        .await
                } else {
                    auth.confirm_password_reset(address, &reset, password("reset password"))
                        .await
                }
            })
        };
        let first = run(verify_first);
        wait_for_lock(&pool, "advisory").await;
        let second = run(!verify_first);
        wait_for_lock(&pool, "transactionid").await;
        sqlx::query("SELECT pg_advisory_unlock(48271)")
            .execute(&mut *gate)
            .await
            .unwrap();
        let (first, second) = tokio::time::timeout(Duration::from_secs(60), async {
            tokio::join!(first, second)
        })
        .await
        .expect("confirmation requests must finish");
        assert_eq!(first.unwrap(), Ok(()));
        assert_eq!(
            second.unwrap(),
            if verify_first {
                Err(AuthServiceError::InvalidCode)
            } else {
                Ok(())
            }
        );
        assert!(
            auth.login(
                handle(name),
                password("verified password"),
                Platform::Ios,
                None
            )
            .await
            .is_ok()
        );
    }
}

#[tokio::test]
async fn competing_handle_claims_leave_loser_proof_usable_pg() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = service(pool, &sender, &kicker);
    for (name, address) in [
        ("claim_a", "claim_a@example.com"),
        ("claim_b", "claim_b@example.com"),
    ] {
        auth.register(handle(name), email(address), password("valid password"))
            .await
            .unwrap();
    }
    auth.flush_email().await;
    let messages = sender.messages.lock().unwrap().clone();
    let code_for = |address: &str| {
        messages
            .iter()
            .find(|m| m.to == address)
            .unwrap()
            .subject
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    };
    let mut tasks = JoinSet::new();
    for address in ["claim_a@example.com", "claim_b@example.com"] {
        let auth = auth.clone();
        let code = code_for(address);
        tasks.spawn(async move {
            (
                address,
                code.clone(),
                auth.verify_email(address, &code, "chosen password", Some("shared_claim"))
                    .await,
            )
        });
    }
    let results = tokio::time::timeout(Duration::from_secs(60), async {
        let mut results = Vec::new();
        while let Some(result) = tasks.join_next().await {
            results.push(result.unwrap());
        }
        results
    })
    .await
    .expect("handle claims must finish");
    assert_eq!(
        results
            .iter()
            .filter(|(_, _, result)| result.is_ok())
            .count(),
        1
    );
    let loser = results
        .iter()
        .find(|(_, _, result)| *result == Err(AuthServiceError::HandleTaken))
        .unwrap();
    auth.verify_email(
        loser.0,
        &loser.1,
        "chosen password",
        Some("available_claim"),
    )
    .await
    .unwrap();
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn proof_hashing_and_permit_wait_leave_database_connection_available_pg() {
    use std::sync::atomic::AtomicUsize;
    let (_container, pool) = setup_db().await;
    let single = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(pool.connect_options().as_ref().clone())
        .await
        .unwrap();
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let setup = service(single.clone(), &sender, &kicker);
    for reset in [false, true] {
        for job in 0..3 {
            let name = format!("pause_{}_{}", u8::from(reset), job);
            let address = format!("{name}@example.com");
            setup
                .register(handle(&name), email(&address), password("valid password"))
                .await
                .unwrap();
            setup.flush_email().await;
            let code = if reset {
                setup.request_password_reset(&address).await.unwrap();
                setup.flush_email().await;
                sender.last_reset_code()
            } else {
                sender.last_verify_code()
            };
            let reached = Arc::new(tokio::sync::Notify::new());
            let (release, held) = std::sync::mpsc::channel::<()>();
            let held = Mutex::new(held);
            let calls = AtomicUsize::new(0);
            let mut hasher = PasswordHasherPool::new(1);
            hasher.set_test_hook(Arc::new({
                let reached = reached.clone();
                move || {
                    if calls.fetch_add(1, Ordering::SeqCst) == usize::from(job == 2) {
                        reached.notify_one();
                        held.lock()
                            .unwrap()
                            .recv_timeout(Duration::from_secs(30))
                            .expect("release hash worker");
                    }
                }
            }));
            let ports = PgAuthPorts::new(single.clone(), sender.clone(), kicker.clone());
            let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
            let keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret)]).unwrap();
            let auth = Arc::new(AuthService::new(
                ports,
                hasher,
                keys,
                "https://relay.example".into(),
            ));
            let first = tokio::spawn({
                let auth = auth.clone();
                async move {
                    let address = if job == 0 {
                        "absent@example.com"
                    } else {
                        &address
                    };
                    if reset {
                        auth.confirm_password_reset(address, &code, password("new password"))
                            .await
                    } else {
                        auth.verify_email(address, &code, "new password", None)
                            .await
                    }
                }
            });
            tokio::time::timeout(Duration::from_secs(30), reached.notified())
                .await
                .expect("hash worker must start");
            let waiting = tokio::spawn({
                let auth = auth.clone();
                async move {
                    auth.verify_email("absent@example.com", "123456", "new password", None)
                        .await
                }
            });
            tokio::task::yield_now().await;
            let mut connection = tokio::time::timeout(Duration::from_secs(10), single.acquire())
                .await
                .expect("connection must remain available")
                .unwrap();
            let value: i32 = sqlx::query_scalar("SELECT 1")
                .fetch_one(&mut *connection)
                .await
                .unwrap();
            assert_eq!(value, 1);
            drop(connection);
            release.send(()).unwrap();
            let result = tokio::time::timeout(Duration::from_secs(30), first)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                result,
                if job == 0 {
                    Err(AuthServiceError::InvalidCode)
                } else {
                    Ok(())
                }
            );
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(30), waiting)
                    .await
                    .unwrap()
                    .unwrap(),
                Err(AuthServiceError::InvalidCode)
            );
        }
    }
}

type PushDeviceSessionRow = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<Vec<u8>>,
    Option<time::OffsetDateTime>,
    i64,
    Option<time::OffsetDateTime>,
    Option<time::OffsetDateTime>,
);

type PushVerifyRow = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<Vec<u8>>,
    Option<time::OffsetDateTime>,
    i64,
    Option<time::OffsetDateTime>,
    Option<time::OffsetDateTime>,
    Option<time::OffsetDateTime>,
);

#[tokio::test]
async fn registration_finishing_first_is_cleared_by_password_reset() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender, &RecordingKicker::default());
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
    let session = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let caller = relay_server::modules::auth::AuthenticatedCaller {
        user_id: session.user_id,
        device_id: session.device_id,
        session_id: session.session_id,
    };
    auth.request_password_reset("alice@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    let code = sender.last_reset_code();

    let mut session_lock = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM sessions WHERE id = $1 FOR UPDATE")
        .bind(session.session_id.0)
        .fetch_one(&mut *session_lock)
        .await
        .unwrap();
    let register = tokio::spawn({
        let auth = auth.clone();
        async move {
            auth.register_push_address(caller, Some(("fcm", "token", "before-reset")))
                .await
        }
    });
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if sqlx::query("SELECT id FROM devices WHERE id = $1 FOR UPDATE NOWAIT")
                .bind(session.device_id.0)
                .fetch_one(&pool)
                .await
                .is_err()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    common::races::wait_for_wait_event_count(&pool, "transactionid", 1).await;

    let reset = tokio::spawn({
        let auth = auth.clone();
        async move {
            auth.confirm_password_reset("alice@example.com", &code, password("new valid password"))
                .await
        }
    });
    common::races::wait_for_wait_event_count(&pool, "transactionid", 2).await;
    session_lock.commit().await.unwrap();
    register.await.unwrap().unwrap();
    reset.await.unwrap().unwrap();

    let row: PushDeviceSessionRow = sqlx::query_as(
        "SELECT d.push_provider, d.push_address_type, d.push_token, d.push_address_digest,
                d.push_registered_at, d.push_generation, d.revoked_at, s.revoked_at
         FROM devices d JOIN sessions s ON s.device_id = d.id WHERE s.id = $1",
    )
    .bind(session.session_id.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        row.0.is_none() && row.1.is_none() && row.2.is_none() && row.3.is_none() && row.4.is_none()
    );
    assert_eq!(row.5, 2);
    assert!(row.6.is_some() && row.7.is_some());
    assert_eq!(
        auth.authenticate_bearer(&session.access_token).await,
        Err(AuthServiceError::Unauthorized)
    );
    assert!(auth.refresh(&session.refresh_token).await.is_err());
    assert!(matches!(
        auth.register_push_address(caller, Some(("fcm", "token", "after-reset")))
            .await,
        Err(relay_server::modules::devices::DevicesError::Inactive)
    ));
}

#[tokio::test]
async fn registration_finishing_first_is_cleared_by_email_verification() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender, &RecordingKicker::default());
    auth.register(
        handle("pending2"),
        email("pending2@example.com"),
        password("valid password"),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    let code = sender.last_verify_code();
    let user: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'pending2@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let device = uuid::Uuid::now_v7();
    let session = uuid::Uuid::now_v7();
    let (refresh_token, refresh_hash) =
        relay_server::modules::auth::OpaqueToken::generate().unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(device)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
         VALUES ($1, $2, $3, $4, now() + interval '1 day')",
    )
    .bind(session)
    .bind(device)
    .bind(uuid::Uuid::now_v7())
    .bind(refresh_hash.as_slice())
    .execute(&pool)
    .await
    .unwrap();
    let caller = relay_server::modules::auth::AuthenticatedCaller {
        user_id: UserId(user),
        device_id: DeviceId(device),
        session_id: SessionId(session),
    };

    let mut session_lock = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM sessions WHERE id = $1 FOR UPDATE")
        .bind(session)
        .fetch_one(&mut *session_lock)
        .await
        .unwrap();
    let register = tokio::spawn({
        let auth = auth.clone();
        async move {
            auth.register_push_address(caller, Some(("fcm", "token", "before-verify")))
                .await
        }
    });
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if sqlx::query("SELECT id FROM devices WHERE id = $1 FOR UPDATE NOWAIT")
                .bind(device)
                .fetch_one(&pool)
                .await
                .is_err()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    common::races::wait_for_wait_event_count(&pool, "transactionid", 1).await;

    let verify = tokio::spawn({
        let auth = auth.clone();
        async move {
            auth.verify_email("pending2@example.com", &code, "chosen password", None)
                .await
        }
    });
    common::races::wait_for_wait_event_count(&pool, "transactionid", 2).await;
    session_lock.commit().await.unwrap();
    register.await.unwrap().unwrap();
    verify.await.unwrap().unwrap();

    let row: PushDeviceSessionRow = sqlx::query_as(
        "SELECT d.push_provider, d.push_address_type, d.push_token, d.push_address_digest,
                d.push_registered_at, d.push_generation, d.revoked_at, s.revoked_at
         FROM devices d JOIN sessions s ON s.device_id = d.id WHERE s.id = $1",
    )
    .bind(session)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        row.0.is_none() && row.1.is_none() && row.2.is_none() && row.3.is_none() && row.4.is_none()
    );
    assert_eq!(row.5, 2);
    assert!(row.6.is_some() && row.7.is_some());
    assert_eq!(
        auth.session_active(SessionId(session)).await,
        Err(AuthServiceError::Unauthorized)
    );
    assert!(auth.refresh(&refresh_token).await.is_err());
    assert!(matches!(
        auth.register_push_address(caller, Some(("fcm", "token", "after-verify")))
            .await,
        Err(relay_server::modules::devices::DevicesError::Inactive)
    ));
}

#[tokio::test]
async fn password_reset_failure_rolls_back_push_state_and_can_retry() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender, &RecordingKicker::default());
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
    let session = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let caller = relay_server::modules::auth::AuthenticatedCaller {
        user_id: session.user_id,
        device_id: session.device_id,
        session_id: session.session_id,
    };
    auth.register_push_address(caller, Some(("fcm", "token", "rollback-reset")))
        .await
        .unwrap();
    auth.request_password_reset("alice@example.com")
        .await
        .unwrap();
    auth.flush_email().await;
    let code = sender.last_reset_code();

    let snapshot = || async {
        sqlx::query_as::<_, PushDeviceSessionRow>(
            "SELECT d.push_provider, d.push_address_type, d.push_token, d.push_address_digest,
                    d.push_registered_at, d.push_generation, d.revoked_at, s.revoked_at
             FROM devices d JOIN sessions s ON s.device_id = d.id WHERE s.id = $1",
        )
        .bind(session.session_id.0)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = snapshot().await;

    sqlx::raw_sql(
        "CREATE FUNCTION fail_reset_session() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'injected reset failure'; END $$;
         CREATE TRIGGER fail_reset_session BEFORE UPDATE OF revoked_at ON sessions
         FOR EACH ROW EXECUTE FUNCTION fail_reset_session()",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        auth.confirm_password_reset("alice@example.com", &code, password("new valid password"))
            .await
            .is_err()
    );
    assert_eq!(snapshot().await, before);
    assert!(
        auth.authenticate_bearer(&session.access_token)
            .await
            .is_ok()
    );

    sqlx::raw_sql(
        "DROP TRIGGER fail_reset_session ON sessions; DROP FUNCTION fail_reset_session()",
    )
    .execute(&pool)
    .await
    .unwrap();
    auth.confirm_password_reset("alice@example.com", &code, password("new valid password"))
        .await
        .unwrap();
    let after = snapshot().await;
    assert!(
        after.0.is_none()
            && after.1.is_none()
            && after.2.is_none()
            && after.3.is_none()
            && after.4.is_none()
            && after.6.is_some()
            && after.7.is_some()
    );
    assert_eq!(after.5, before.5 + 1);
    assert_eq!(
        auth.authenticate_bearer(&session.access_token).await,
        Err(AuthServiceError::Unauthorized)
    );
    assert!(auth.refresh(&session.refresh_token).await.is_err());
    assert!(matches!(
        auth.register_push_address(caller, Some(("fcm", "token", "after-reset")))
            .await,
        Err(relay_server::modules::devices::DevicesError::Inactive)
    ));
}

#[tokio::test]
async fn email_verification_failure_rolls_back_push_state_and_can_retry() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = service(pool.clone(), &sender, &RecordingKicker::default());
    auth.register(
        handle("pending3"),
        email("pending3@example.com"),
        password("valid password"),
    )
    .await
    .unwrap();
    auth.flush_email().await;
    let code = sender.last_verify_code();
    let user: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'pending3@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let device = uuid::Uuid::now_v7();
    let session = uuid::Uuid::now_v7();
    let (refresh_token, refresh_hash) =
        relay_server::modules::auth::OpaqueToken::generate().unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(device)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
         VALUES ($1, $2, $3, $4, now() + interval '1 day')",
    )
    .bind(session)
    .bind(device)
    .bind(uuid::Uuid::now_v7())
    .bind(refresh_hash.as_slice())
    .execute(&pool)
    .await
    .unwrap();
    let caller = relay_server::modules::auth::AuthenticatedCaller {
        user_id: UserId(user),
        device_id: DeviceId(device),
        session_id: SessionId(session),
    };
    auth.register_push_address(caller, Some(("fcm", "token", "rollback-verify")))
        .await
        .unwrap();

    let snapshot = || async {
        sqlx::query_as::<_, PushVerifyRow>(
            "SELECT d.push_provider, d.push_address_type, d.push_token, d.push_address_digest,
                    d.push_registered_at, d.push_generation, d.revoked_at, s.revoked_at,
                    u.email_verified_at
             FROM devices d
             JOIN sessions s ON s.device_id = d.id
             JOIN users u ON u.id = d.user_id
             WHERE s.id = $1",
        )
        .bind(session)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = snapshot().await;
    assert!(before.8.is_none());

    sqlx::raw_sql(
        "CREATE FUNCTION fail_verify_session() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'injected verify failure'; END $$;
         CREATE TRIGGER fail_verify_session BEFORE UPDATE OF revoked_at ON sessions
         FOR EACH ROW EXECUTE FUNCTION fail_verify_session()",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        auth.verify_email("pending3@example.com", &code, "chosen password", None)
            .await
            .is_err()
    );
    assert_eq!(snapshot().await, before);
    assert!(auth.session_active(SessionId(session)).await.is_ok());

    sqlx::raw_sql(
        "DROP TRIGGER fail_verify_session ON sessions; DROP FUNCTION fail_verify_session()",
    )
    .execute(&pool)
    .await
    .unwrap();
    auth.verify_email("pending3@example.com", &code, "chosen password", None)
        .await
        .unwrap();
    let after = snapshot().await;
    assert!(
        after.0.is_none()
            && after.1.is_none()
            && after.2.is_none()
            && after.3.is_none()
            && after.4.is_none()
            && after.6.is_some()
            && after.7.is_some()
            && after.8.is_some()
    );
    assert_eq!(after.5, before.5 + 1);
    assert_eq!(
        auth.session_active(SessionId(session)).await,
        Err(AuthServiceError::Unauthorized)
    );
    assert!(auth.refresh(&refresh_token).await.is_err());
    assert!(matches!(
        auth.register_push_address(caller, Some(("fcm", "token", "after-verify")))
            .await,
        Err(relay_server::modules::devices::DevicesError::Inactive)
    ));
}

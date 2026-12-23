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
            AuthService, AuthServiceError, PasswordHasherPool, SessionKicker, TokenKeyring,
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

async fn start(
    auth: Arc<AuthService<PgAuthPorts<RecordingEmailSender, RecordingKicker>>>,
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

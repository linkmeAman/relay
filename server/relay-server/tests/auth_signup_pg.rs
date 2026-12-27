#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "common/database.rs"]
mod database;

mod common;

use std::{
    io,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::StreamExt;
use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{DeviceId, SessionId, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::{
        outbox::InProcessWakeBus,
        postgres::{
            self, PgUnitOfWork,
            conversations::PgConversationRepository,
            messaging::PgMessageRepository,
            outbox::PgOutboxWriter,
            ports::{PgAuthPorts, PgMessagingPorts, PgReceiptsPorts},
            sync::PgSyncRepository,
            users::PgUserRepository,
        },
    },
    modules::{
        auth::{
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, OpaqueToken, PasswordHasherPool,
            SessionKicker, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        conversations::{ConversationApi, ConversationHttpService, ConversationsService},
        devices::Platform,
        messaging::{ContentType, MessageBody, MessagingService, SendCommand},
        receipts::ReceiptsService,
        sync::SyncService,
        users::{Handle, Password, UserService},
    },
    transport::{
        http::{self, rate_limit, state::AppState},
        ws::{ConnectionRegistry, WsState, kicker::RegistryKicker},
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;

use time::OffsetDateTime;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Barrier,
    task::JoinSet,
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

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
    fn messages_snapshot(&self) -> Vec<OutgoingEmail> {
        self.messages.lock().unwrap().clone()
    }

    fn verify_codes_for(&self, to: &str) -> Vec<String> {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .filter(|m| m.to == to && m.subject.ends_with("is your Relay code"))
            .map(|m| m.subject.split_whitespace().next().unwrap().to_owned())
            .collect()
    }

    fn last_verify_code_for(&self, to: &str) -> String {
        self.verify_codes_for(to).last().unwrap().clone()
    }

    fn reset_codes_for(&self, to: &str) -> Vec<String> {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .filter(|m| m.to == to && m.subject == "Reset your Relay password")
            .map(|m| m.text_body.lines().next().unwrap().to_owned())
            .collect()
    }

    fn last_reset_code_for(&self, to: &str) -> String {
        self.reset_codes_for(to).last().unwrap().clone()
    }
}

#[derive(Clone, Default)]
struct RecordingKicker {
    users: Arc<Mutex<Vec<UserId>>>,
}

impl SessionKicker for RecordingKicker {
    fn kick_session(&self, _: SessionId) {}
    fn kick_family(&self, _: relay_server::modules::auth::SessionFamily) {}
    fn kick_device(&self, _: DeviceId) {}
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

fn make_auth<K: SessionKicker + Clone + 'static>(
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

async fn start_server<K: SessionKicker + Clone + 'static>(
    auth: Arc<AuthService<PgAuthPorts<RecordingEmailSender, K>>>,
) -> (
    SocketAddr,
    Arc<std::sync::atomic::AtomicU64>,
    CancellationToken,
    tokio::task::JoinHandle<io::Result<()>>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let drain = CancellationToken::new();
    let start = tokio::time::Instant::now();
    let offset = Arc::new(std::sync::atomic::AtomicU64::new(0));
    // Advanceable test clock avoids wall-clock sleeps while honoring ADR-047 delay logic.
    let limits = rate_limit::HttpRateLimits::with_clock(
        relay_server::rate_limit::Window::new(100, Duration::from_secs(60)),
        relay_server::rate_limit::Window::new(100, Duration::from_secs(60)),
        relay_server::rate_limit::Window::new(100, Duration::from_secs(60)),
        {
            let offset = offset.clone();
            move || start + Duration::from_secs(offset.load(std::sync::atomic::Ordering::SeqCst))
        },
    );
    let state = AppState::new(auth).with_rate_limits(limits);
    let server = tokio::spawn(http::serve(listener, http::router(state), drain.clone()));
    (address, offset, drain, server)
}

fn advance_clock(offset: &std::sync::atomic::AtomicU64, secs: u64) {
    offset.fetch_add(secs, std::sync::atomic::Ordering::SeqCst);
}

async fn request_raw(
    address: SocketAddr,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
) -> (u16, Vec<(String, String)>, String) {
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
    tokio::time::timeout(
        Duration::from_secs(60),
        stream.read_to_string(&mut response),
    )
    .await
    .unwrap()
    .unwrap();
    let (head, body) = response.split_once("\r\n\r\n").unwrap();
    let mut lines = head.lines();
    let status: u16 = lines
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers = lines
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        })
        .collect();
    (status, headers, body.to_owned())
}

async fn post_json(
    address: SocketAddr,
    path: &str,
    body: &Value,
) -> (u16, Vec<(String, String)>, String) {
    request_raw(address, "POST", path, None, Some(&body.to_string())).await
}

fn error_code(body: &str) -> String {
    serde_json::from_str::<Value>(body).unwrap()["code"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn ph1_http_and_clients() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = make_auth(pool.clone(), &sender, kicker.clone());
    let (addr, offset, drain, server) = start_server(auth.clone()).await;

    let attacker_pw = "attacker-password-P";
    let victim_pw = "victim-chosen-pw-Q";

    // 1. Attacker registers free H with victim's unused E and attacker password P.
    let (st, _, _) = post_json(
        addr,
        "/v1/auth/register",
        &json!({"handle": "victim_h", "email": "victim@example.com", "password": attacker_pw}),
    )
    .await;
    assert_eq!(st, 202);
    auth.flush_email().await;
    let mails = sender.messages_snapshot();
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].to, "victim@example.com");
    assert!(
        mails[0]
            .text_body
            .contains("Finish by choosing your password in Relay.")
    );
    assert!(
        mails[0]
            .text_body
            .contains("If you didn't start this signup, ignore this email.")
    );
    let verify_code = sender.last_verify_code_for("victim@example.com");

    // 2. Pending login with P matches absent handle uniformly and creates no device/session.
    let (st_pending, _, body_pending) = post_json(
        addr,
        "/v1/auth/login",
        &json!({"handle": "victim_h", "password": attacker_pw, "device": {"platform": "ios"}}),
    )
    .await;
    let (st_absent, _, body_absent) = post_json(
        addr,
        "/v1/auth/login",
        &json!({"handle": "absent_h", "password": attacker_pw, "device": {"platform": "ios"}}),
    )
    .await;
    assert_eq!(st_pending, 401);
    assert_eq!(st_absent, 401);
    assert_eq!(body_pending, body_absent);
    let device_cnt: i64 = sqlx::query_scalar("SELECT count(*) FROM devices")
        .fetch_one(&pool)
        .await
        .unwrap();
    let session_cnt: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((device_cnt, session_cnt), (0, 0));

    // Seed an anomalous pre-promotion device/session on the pending user to prove atomic revocation.
    let victim_uid: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE lower(email) = 'victim@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let stale_dev = Uuid::now_v7();
    let stale_sess = Uuid::now_v7();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(stale_dev)
        .bind(victim_uid)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
         VALUES ($1, $2, $3, $4, now() + interval '1 day')",
    )
    .bind(stale_sess)
    .bind(stale_dev)
    .bind(Uuid::now_v7())
    .bind(vec![9_u8; 32])
    .execute(&pool)
    .await
    .unwrap();

    // Also request a reset code before promotion (to prove replay/cross-purpose/invalidation).
    let (st, _, _) = post_json(
        addr,
        "/v1/auth/password-reset/request",
        &json!({"email": "victim@example.com"}),
    )
    .await;
    assert_eq!(st, 202);
    auth.flush_email().await;
    let reset_code = sender.last_reset_code_for("victim@example.com");

    // 3. Old client payload (missing new_password) and reset code cannot verify or restore P.
    let (st, _, body) = post_json(
        addr,
        "/v1/auth/verify-email",
        &json!({"email": "victim@example.com", "code": verify_code}),
    )
    .await;
    assert_eq!(st, 400);
    assert_eq!(error_code(&body), "invalid_request");

    let (st, _, body) = post_json(
        addr,
        "/v1/auth/verify-email",
        &json!({"email": "victim@example.com", "code": reset_code, "new_password": victim_pw}),
    )
    .await;
    assert_eq!(st, 400);
    assert_eq!(error_code(&body), "invalid_code");

    // Victim verifies with independently chosen Q.
    let (st, _, _) = post_json(
        addr,
        "/v1/auth/verify-email",
        &json!({"email": "victim@example.com", "code": verify_code, "new_password": victim_pw}),
    )
    .await;
    assert_eq!(st, 204);

    // No session/device created; seeded stale credentials revoked and user kicked.
    let active_devs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM devices WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(victim_uid)
    .fetch_one(&pool)
    .await
    .unwrap();
    let active_sess: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions WHERE device_id = $1 AND revoked_at IS NULL",
    )
    .bind(stale_dev)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((active_devs, active_sess), (0, 0));
    assert!(kicker.users.lock().unwrap().contains(&UserId(victim_uid)));

    // 4. Attacker login with P fails; victim login with Q succeeds; replay fails.
    advance_clock(&offset, 30);
    let (st, _, body) = post_json(
        addr,
        "/v1/auth/login",
        &json!({"handle": "victim_h", "password": attacker_pw, "device": {"platform": "ios"}}),
    )
    .await;
    assert_eq!(st, 401);
    assert_eq!(error_code(&body), "invalid_credentials");

    advance_clock(&offset, 30);
    let (st, _, _) = post_json(
        addr,
        "/v1/auth/login",
        &json!({"handle": "victim_h", "password": victim_pw, "device": {"platform": "ios"}}),
    )
    .await;
    assert_eq!(st, 200);

    let (st, _, body) = post_json(
        addr,
        "/v1/auth/verify-email",
        &json!({"email": "victim@example.com", "code": verify_code, "new_password": attacker_pw}),
    )
    .await;
    assert_eq!(st, 400);
    assert_eq!(error_code(&body), "invalid_code");

    drain.cancel();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn verify_conflict_password_choice() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = make_auth(pool.clone(), &sender, RecordingKicker::default());
    let (addr, offset, drain, server) = start_server(auth.clone()).await;

    // Two pending registrations share handle H.
    for (email, pw) in [
        ("u1@example.com", "provisional-p1"),
        ("u2@example.com", "provisional-p2"),
    ] {
        let (st, _, _) = post_json(
            addr,
            "/v1/auth/register",
            &json!({"handle": "shared_h", "email": email, "password": pw}),
        )
        .await;
        assert_eq!(st, 202);
    }
    auth.flush_email().await;
    let code1 = sender.last_verify_code_for("u1@example.com");
    let code2 = sender.last_verify_code_for("u2@example.com");

    // u1 claims H first.
    let (st, _, _) = post_json(
        addr,
        "/v1/auth/verify-email",
        &json!({"email": "u1@example.com", "code": code1, "new_password": "u1-chosen-password"}),
    )
    .await;
    assert_eq!(st, 204);

    let before_u2: (String, Option<OffsetDateTime>, i32, Option<OffsetDateTime>) = sqlx::query_as(
        "SELECT u.password_hash, u.email_verified_at, c.attempts, c.used_at
           FROM users u
           JOIN email_codes c ON c.user_id = u.id
          WHERE lower(u.email) = 'u2@example.com' AND c.purpose = 'verify_email'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    // u2 submits valid proof + Q2 for H -> 409 handle_taken, hash/state/budget unchanged.
    let (st, _, body) = post_json(
        addr,
        "/v1/auth/verify-email",
        &json!({"email": "u2@example.com", "code": code2, "new_password": "u2-chosen-pw-Q"}),
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(error_code(&body), "handle_taken");

    let after_u2: (String, Option<OffsetDateTime>, i32, Option<OffsetDateTime>) = sqlx::query_as(
        "SELECT u.password_hash, u.email_verified_at, c.attempts, c.used_at
           FROM users u
           JOIN email_codes c ON c.user_id = u.id
          WHERE lower(u.email) = 'u2@example.com' AND c.purpose = 'verify_email'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(after_u2, before_u2);

    // Retry with free handle J and Q2 -> 204; only Q2 authenticates.
    let (st, _, _) = post_json(
        addr,
        "/v1/auth/verify-email",
        &json!({"email": "u2@example.com", "code": code2, "new_password": "u2-chosen-pw-Q", "handle": "free_j"}),
    )
    .await;
    assert_eq!(st, 204);
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/login",
            &json!({"handle": "free_j", "password": "provisional-p2", "device": {"platform": "ios"}}),
        )
        .await
        .0,
        401
    );
    advance_clock(&offset, 30);
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/login",
            &json!({"handle": "free_j", "password": "u2-chosen-pw-Q", "device": {"platform": "ios"}}),
        )
        .await
        .0,
        200
    );

    // Separate run: conflict on shared_h2 with losing Q, retry with free_k and changed R -> only R authenticates.
    for (email, pw) in [
        ("u3@example.com", "provisional-p3"),
        ("u4@example.com", "provisional-p4"),
    ] {
        let (st, _, _) = post_json(
            addr,
            "/v1/auth/register",
            &json!({"handle": "shared_h2", "email": email, "password": pw}),
        )
        .await;
        assert_eq!(st, 202);
    }
    auth.flush_email().await;
    let code4 = sender.last_verify_code_for("u4@example.com");
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/verify-email",
            &json!({"email": "u4@example.com", "code": code4, "new_password": "u4-chosen-pw"}),
        )
        .await
        .0,
        204
    );
    let code3 = sender.last_verify_code_for("u3@example.com");
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/verify-email",
            &json!({"email": "u3@example.com", "code": code3, "new_password": "losing-retry-Q"}),
        )
        .await
        .0,
        409
    );
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/verify-email",
            &json!({"email": "u3@example.com", "code": code3, "new_password": "winning-retry-R", "handle": "free_k"}),
        )
        .await
        .0,
        204
    );
    for bad_pw in ["provisional-p3", "losing-retry-Q"] {
        advance_clock(&offset, 30);
        assert_eq!(
            post_json(
                addr,
                "/v1/auth/login",
                &json!({"handle": "free_k", "password": bad_pw, "device": {"platform": "ios"}}),
            )
            .await
            .0,
            401
        );
    }
    advance_clock(&offset, 30);
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/login",
            &json!({"handle": "free_k", "password": "winning-retry-R", "device": {"platform": "ios"}}),
        )
        .await
        .0,
        200
    );

    drain.cancel();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn precutover_pending_and_reset_ordering() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = make_auth(pool.clone(), &sender, RecordingKicker::default());
    let (addr, offset, drain, server) = start_server(auth.clone()).await;

    // Seed a pre-cutover style pending row + pending reset P -> R.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/register",
            &json!({"handle": "precut_h", "email": "precut@example.com", "password": "provisional-P"}),
        )
        .await
        .0,
        202
    );
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/password-reset/request",
            &json!({"email": "precut@example.com"}),
        )
        .await
        .0,
        202
    );
    auth.flush_email().await;
    let verify_code = sender.last_verify_code_for("precut@example.com");
    let reset_code_1 = sender.last_reset_code_for("precut@example.com");

    // Reset P -> R returns 204, leaves pending and unclaimed.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/password-reset/confirm",
            &json!({"email": "precut@example.com", "code": reset_code_1, "new_password": "pending-reset-R"}),
        )
        .await
        .0,
        204
    );
    // Test pending login with P on one handle and R on a distinct handle or check 401/429 without sleep:
    // Use separate handles / check P fails 401, then check R via a second pending user or after advancing clock.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/login",
            &json!({"handle": "precut_h", "password": "provisional-P", "device": {"platform": "ios"}}),
        )
        .await
        .0,
        401
    );

    // Issue a second pre-promotion reset code that remains unused before verify.
    sqlx::query("UPDATE email_codes SET created_at = created_at - interval '61 seconds'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/password-reset/request",
            &json!({"email": "precut@example.com"}),
        )
        .await
        .0,
        202
    );
    auth.flush_email().await;
    let outstanding_reset = sender.last_reset_code_for("precut@example.com");

    // Verification requires explicit Q (missing password fails; P/R never promote).
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/verify-email",
            &json!({"email": "precut@example.com", "code": verify_code}),
        )
        .await
        .0,
        400
    );
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/verify-email",
            &json!({"email": "precut@example.com", "code": verify_code, "new_password": "victim-final-Q"}),
        )
        .await
        .0,
        204
    );

    // Outstanding pre-promotion reset code is invalidated by promotion.
    let (st, _, body) = post_json(
        addr,
        "/v1/auth/password-reset/confirm",
        &json!({"email": "precut@example.com", "code": outstanding_reset, "new_password": "hijack-after-verify"}),
    )
    .await;
    assert_eq!(st, 400);
    assert_eq!(error_code(&body), "invalid_code");
    advance_clock(&offset, 30);
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/login",
            &json!({"handle": "precut_h", "password": "victim-final-Q", "device": {"platform": "ios"}}),
        )
        .await
        .0,
        200
    );

    // Only a post-promotion-issued reset code can change Q.
    sqlx::query("UPDATE email_codes SET created_at = created_at - interval '61 seconds'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/password-reset/request",
            &json!({"email": "precut@example.com"}),
        )
        .await
        .0,
        202
    );
    auth.flush_email().await;
    let post_reset = sender.last_reset_code_for("precut@example.com");
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/password-reset/confirm",
            &json!({"email": "precut@example.com", "code": post_reset, "new_password": "post-promo-reset-S"}),
        )
        .await
        .0,
        204
    );
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/login",
            &json!({"handle": "precut_h", "password": "post-promo-reset-S", "device": {"platform": "ios"}}),
        )
        .await
        .0,
        200
    );

    // Race verify vs reset-confirm under concurrency: never deadlocks, and pre-promotion reset never overwrites Q afterward.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/register",
            &json!({"handle": "race_h", "email": "race@example.com", "password": "provisional-P"}),
        )
        .await
        .0,
        202
    );
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/password-reset/request",
            &json!({"email": "race@example.com"}),
        )
        .await
        .0,
        202
    );
    auth.flush_email().await;
    let r_verify = sender.last_verify_code_for("race@example.com");
    let r_reset = sender.last_reset_code_for("race@example.com");
    let barrier = Arc::new(Barrier::new(2));
    let t_verify = tokio::spawn({
        let b = barrier.clone();
        async move {
            b.wait().await;
            post_json(
                addr,
                "/v1/auth/verify-email",
                &json!({"email": "race@example.com", "code": r_verify, "new_password": "raced-verify-Q"}),
            )
            .await
            .0
        }
    });
    let t_reset = tokio::spawn({
        let b = barrier.clone();
        async move {
            b.wait().await;
            post_json(
                addr,
                "/v1/auth/password-reset/confirm",
                &json!({"email": "race@example.com", "code": r_reset, "new_password": "raced-reset-R"}),
            )
            .await
            .0
        }
    });
    let (v_st, r_st) = tokio::join!(t_verify, t_reset);
    assert_eq!(v_st.unwrap(), 204);
    assert!(matches!(r_st.unwrap(), 204 | 400));
    // Whichever committed first, raced-verify-Q MUST authenticate and raced-reset-R MUST NOT!
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/login",
            &json!({"handle": "race_h", "password": "raced-verify-Q", "device": {"platform": "ios"}}),
        )
        .await
        .0,
        200
    );
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/login",
            &json!({"handle": "race_h", "password": "raced-reset-R", "device": {"platform": "ios"}}),
        )
        .await
        .0,
        401
    );

    drain.cancel();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn verify_proof_policy_matrix() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = make_auth(pool.clone(), &sender, RecordingKicker::default());
    let (addr, _offset, drain, server) = start_server(auth.clone()).await;

    // Seed: verified owner holding 'taken_h', deleted user, burned pending user, expired pending user, live pending user.
    for (h, e) in [
        ("taken_h", "taken@example.com"),
        ("deleted_u", "deleted@example.com"),
        ("burned_u", "burned@example.com"),
        ("expired_u", "expired@example.com"),
        ("live_u", "live@example.com"),
    ] {
        assert_eq!(
            post_json(
                addr,
                "/v1/auth/register",
                &json!({"handle": h, "email": e, "password": "provisional-pw"}),
            )
            .await
            .0,
            202
        );
    }
    auth.flush_email().await;
    let taken_code = sender.last_verify_code_for("taken@example.com");
    let burned_code = sender.last_verify_code_for("burned@example.com");
    let expired_code = sender.last_verify_code_for("expired@example.com");
    let live_code = sender.last_verify_code_for("live@example.com");

    assert_eq!(
        post_json(
            addr,
            "/v1/auth/verify-email",
            &json!({"email": "taken@example.com", "code": taken_code, "new_password": "owner-pw-123"}),
        )
        .await
        .0,
        204
    );
    common::delete_user_by_email(&pool, "deleted@example.com")
        .await
        .unwrap();
    sqlx::query(
        "UPDATE email_codes SET attempts = 5, used_at = now()
          WHERE user_id = (SELECT id FROM users WHERE lower(email) = 'burned@example.com')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE email_codes SET expires_at = now() - interval '1 second'
          WHERE user_id = (SELECT id FROM users WHERE lower(email) = 'expired@example.com')",
    )
    .execute(&pool)
    .await
    .unwrap();

    // Missing/non-string fields and password/handle policy failures return fixed 400 invalid_request without touching code attempts.
    let invalid_bodies = vec![
        json!({"email": "live@example.com", "code": live_code}),
        json!({"email": 123, "code": live_code, "new_password": "valid-password"}),
        json!({"email": "live@example.com", "code": 483920, "new_password": "valid-password"}),
        json!({"email": "live@example.com", "code": live_code, "new_password": 999}),
        json!({"email": "live@example.com", "code": live_code, "new_password": "valid-password", "handle": 42}),
        json!({"email": "live@example.com", "code": "12345", "new_password": "valid-password"}),
        json!({"email": "live@example.com", "code": "123456", "new_password": ""}),
        json!({"email": "live@example.com", "code": "123456", "new_password": "9".repeat(9)}),
        json!({"email": "live@example.com", "code": "123456", "new_password": "9".repeat(129)}),
        json!({"email": "live@example.com", "code": "123456", "new_password": "🦀".repeat(9)}),
        json!({"email": "live@example.com", "code": "123456", "new_password": "é".repeat(129)}),
        json!({"email": "live@example.com", "code": live_code, "new_password": "valid-password", "handle": "Bad Handle"}),
    ];
    let mut expected_invalid_request_body = None;
    for payload in invalid_bodies {
        let (st, _, body) = post_json(addr, "/v1/auth/verify-email", &payload).await;
        assert_eq!(st, 400, "payload={payload}");
        assert_eq!(error_code(&body), "invalid_request", "payload={payload}");
        if let Some(ref prev) = expected_invalid_request_body {
            assert_eq!(&body, prev);
        } else {
            expected_invalid_request_body = Some(body);
        }
    }
    let live_attempts: i32 = sqlx::query_scalar(
        "SELECT attempts FROM email_codes
          WHERE user_id = (SELECT id FROM users WHERE lower(email) = 'live@example.com')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(live_attempts, 0, "policy failures must cost zero attempts");

    // Policy-valid failed proofs across absent/deleted/verified/burned/expired/wrong x taken_h vs free_h:
    // uniform 400 invalid_code body, never 409 pre-proof.
    let valid_pws = [
        "a".repeat(10),
        "a".repeat(128),
        "🦀".repeat(10),
        "é".repeat(128),
        " ".repeat(10),
    ];
    let mut expected_invalid_code_body = None;
    for (email, code) in [
        ("absent@example.com", "123456"),
        ("deleted@example.com", "123456"),
        ("taken@example.com", taken_code.as_str()),
        ("burned@example.com", burned_code.as_str()),
        ("expired@example.com", expired_code.as_str()),
        (
            "live@example.com",
            if live_code == "000000" {
                "000001"
            } else {
                "000000"
            },
        ),
    ] {
        for (pw, h) in valid_pws.iter().zip([
            "taken_h",
            "free_matrix_h",
            "taken_h",
            "free_matrix_h",
            "taken_h",
        ]) {
            let (st, _, body) = post_json(
                addr,
                "/v1/auth/verify-email",
                &json!({"email": email, "code": code, "new_password": pw, "handle": h}),
            )
            .await;
            assert_eq!(st, 400, "email={email} h={h}");
            assert_eq!(error_code(&body), "invalid_code");
            if let Some(ref prev) = expected_invalid_code_body {
                assert_eq!(&body, prev);
            } else {
                expected_invalid_code_body = Some(body);
            }
        }
    }

    drain.cancel();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn verify_reset_resend_concurrency() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = make_auth(pool.clone(), &sender, RecordingKicker::default());
    let (addr, _offset, drain, server) = start_server(auth.clone()).await;

    // 1. Two competing users claiming the same handle H concurrently -> one 204, one reusable-proof 409;
    // then competing replacement handles J -> one 204, one 409; then conflict -> wrong guesses -> burn.
    for email in ["c1@example.com", "c2@example.com", "c3@example.com"] {
        assert_eq!(
            post_json(
                addr,
                "/v1/auth/register",
                &json!({"handle": "compete_h", "email": email, "password": "provisional-pw"}),
            )
            .await
            .0,
            202
        );
    }
    auth.flush_email().await;
    let c1_code = sender.last_verify_code_for("c1@example.com");
    let c2_code = sender.last_verify_code_for("c2@example.com");
    let c3_code = sender.last_verify_code_for("c3@example.com");

    let b = Arc::new(Barrier::new(2));
    let t1 = tokio::spawn({
        let b = b.clone();
        async move {
            b.wait().await;
            post_json(
                addr,
                "/v1/auth/verify-email",
                &json!({"email": "c1@example.com", "code": c1_code, "new_password": "c1-chosen-pw"}),
            )
            .await
            .0
        }
    });
    let t2 = tokio::spawn({
        let b = b.clone();
        async move {
            b.wait().await;
            post_json(
                addr,
                "/v1/auth/verify-email",
                &json!({"email": "c2@example.com", "code": c2_code, "new_password": "c2-chosen-pw"}),
            )
            .await
            .0
        }
    });
    let (s1, s2) = tokio::join!(t1, t2);
    let mut statuses = [s1.unwrap(), s2.unwrap()];
    statuses.sort();
    assert_eq!(statuses, [204, 409]);

    let (loser_email, loser_code) =
        if statuses[0] == 204 && s1_is_winner(&pool, "c1@example.com").await {
            (
                "c2@example.com",
                sender.last_verify_code_for("c2@example.com"),
            )
        } else {
            (
                "c1@example.com",
                sender.last_verify_code_for("c1@example.com"),
            )
        };

    // Competing replacement handle 'replace_j' between loser and c3: one 204, one 409.
    let b = Arc::new(Barrier::new(2));
    let lc = loser_code.clone();
    let le = loser_email.to_owned();
    let tl = tokio::spawn({
        let b = b.clone();
        async move {
            b.wait().await;
            post_json(
                addr,
                "/v1/auth/verify-email",
                &json!({"email": le, "code": lc, "new_password": "loser-retry-pw", "handle": "replace_j"}),
            )
            .await
            .0
        }
    });
    let t3 = tokio::spawn({
        let b = b.clone();
        let c3 = c3_code.clone();
        async move {
            b.wait().await;
            post_json(
                addr,
                "/v1/auth/verify-email",
                &json!({"email": "c3@example.com", "code": c3, "new_password": "c3-retry-pw", "handle": "replace_j"}),
            )
            .await
            .0
        }
    });
    let (sl, s3) = tokio::join!(tl, t3);
    let mut r_statuses = [sl.unwrap(), s3.unwrap()];
    r_statuses.sort();
    assert_eq!(r_statuses, [204, 409]);

    // Conflict -> wrong guesses -> burn at five. The conflict charged nothing.
    let (burn_email, burn_code) = if s1_is_winner(&pool, "c3@example.com").await {
        (loser_email, loser_code)
    } else {
        ("c3@example.com", c3_code)
    };
    assert_eq!(verify_code_state(&pool, burn_email).await, (0, false));
    let wrong = if burn_code == "000000" {
        "000001"
    } else {
        "000000"
    };
    for guess in 1..=5 {
        let (status, _, body) = post_json(
            addr,
            "/v1/auth/verify-email",
            &json!({"email": burn_email, "code": wrong, "new_password": "burn-password"}),
        )
        .await;
        assert_eq!(status, 400);
        assert_eq!(error_code(&body), "invalid_code");
        assert_eq!(
            verify_code_state(&pool, burn_email).await,
            (guess, guess == 5)
        );
    }
    // Even with a free replacement handle, the burned code now fails.
    let (status, _, body) = post_json(
        addr,
        "/v1/auth/verify-email",
        &json!({"email": burn_email, "code": burn_code, "new_password": "burn-password", "handle": "free_after_burn"}),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(error_code(&body), "invalid_code");
    assert_eq!(verify_code_state(&pool, burn_email).await, (5, true));

    // 2. Mixed reset/verify/resend completes within 5s without deadlock.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/register",
            &json!({"handle": "mix_h", "email": "mix@example.com", "password": "provisional-pw"}),
        )
        .await
        .0,
        202
    );
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/password-reset/request",
            &json!({"email": "mix@example.com"}),
        )
        .await
        .0,
        202
    );
    auth.flush_email().await;
    let m_v = sender.last_verify_code_for("mix@example.com");
    let m_r = sender.last_reset_code_for("mix@example.com");
    let b_resend = json!({"email": "mix@example.com"});
    let b_verify =
        json!({"email": "mix@example.com", "code": m_v, "new_password": "mix-chosen-pw"});
    let b_reset = json!({"email": "mix@example.com", "code": m_r, "new_password": "mix-reset-pw"});
    let (r_res, v_res, c_res) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            post_json(addr, "/v1/auth/verify-email/resend", &b_resend),
            post_json(addr, "/v1/auth/verify-email", &b_verify),
            post_json(addr, "/v1/auth/password-reset/confirm", &b_reset),
        )
    })
    .await
    .expect("mixed resend/verify/reset must finish within 5s without deadlock");
    assert_eq!(r_res.0, 202);
    assert_eq!(v_res.0, 204);
    assert!(matches!(c_res.0, 204 | 400));

    drain.cancel();
    server.await.unwrap().unwrap();
}

async fn s1_is_winner(pool: &PgPool, email: &str) -> bool {
    sqlx::query_scalar::<_, bool>(
        "SELECT email_verified_at IS NOT NULL FROM users WHERE lower(email) = lower($1)",
    )
    .bind(email)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn revocation_and_deleted_handle_reuse() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let registry = ConnectionRegistry::default();
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret.clone())]).unwrap();
    let auth_keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret)]).unwrap();
    let ports = PgAuthPorts::new(
        pool.clone(),
        sender.clone(),
        RegistryKicker::new(registry.clone()),
    );
    let auth = Arc::new(AuthService::new(
        ports,
        PasswordHasherPool::new(2),
        auth_keys,
        "https://relay.example".into(),
    ));
    let uow = PgUnitOfWork::new(pool.clone());
    let conversations = Arc::new(ConversationHttpService::new(
        ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow.clone(), PgSyncRepository),
        PgOutboxWriter,
        PgMessageRepository,
    ));
    let messaging = Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone())));
    let sync = Arc::new(SyncService::new(uow, PgSyncRepository));
    let receipts = Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone())));
    let wake_bus = Arc::new(InProcessWakeBus::default());
    let cancel = CancellationToken::new();
    let ws_state = WsState::new(
        messaging.clone(),
        sync,
        receipts,
        Arc::clone(&wake_bus),
        registry.clone(),
        cancel.clone(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(http::serve(
        listener,
        http::router_with_chat(
            AppState::new(auth.clone()),
            conversations.clone(),
            ws_state.clone(),
        ),
        cancel.clone(),
    ));

    // Register A and B, verify both.
    for (h, e) in [("reused_h", "a@example.com"), ("bob_peer", "b@example.com")] {
        assert_eq!(
            post_json(
                addr,
                "/v1/auth/register",
                &json!({"handle": h, "email": e, "password": "provisional-pw"}),
            )
            .await
            .0,
            202
        );
    }
    auth.flush_email().await;
    for (e, pw) in [
        ("a@example.com", "alice-pw-123"),
        ("b@example.com", "bob-pw-12345"),
    ] {
        let code = sender.last_verify_code_for(e);
        assert_eq!(
            post_json(
                addr,
                "/v1/auth/verify-email",
                &json!({"email": e, "code": code, "new_password": pw}),
            )
            .await
            .0,
            204
        );
    }

    // A opens conversation with B and sends a message, then A is deleted.
    let login_a = auth
        .login(
            Handle::parse("reused_h").unwrap(),
            Password::parse("alice-pw-123").unwrap(),
            Platform::Ios,
            None,
        )
        .await
        .unwrap();
    let login_b = auth
        .login(
            Handle::parse("bob_peer").unwrap(),
            Password::parse("bob-pw-12345").unwrap(),
            Platform::Ios,
            None,
        )
        .await
        .unwrap();
    let (conv, _) = conversations
        .open_direct_by_handle(login_a.user_id, Handle::parse("bob_peer").unwrap())
        .await
        .unwrap();
    messaging
        .send(
            login_a.user_id,
            login_a.device_id,
            SendCommand {
                conversation_id: conv.id,
                client_message_id: relay_domain::ClientMessageId(Uuid::now_v7()),
                content_type: ContentType::TextPlain,
                body: MessageBody::new("from-original-a".into()).unwrap(),
            },
        )
        .await
        .unwrap();

    common::delete_user(&pool, login_a.user_id).await.unwrap();

    // Deleted A cannot log in or appear in lookup.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/login",
            &json!({"handle": "reused_h", "password": "alice-pw-123", "device": {"platform": "ios"}}),
        )
        .await
        .0,
        401
    );
    let (st, _, _) = request_raw(
        addr,
        "GET",
        "/v1/users/by-handle/reused_h",
        Some(&login_b.access_token),
        None,
    )
    .await;
    assert_eq!(st, 404);

    // C registers and claims 'reused_h'.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/register",
            &json!({"handle": "reused_h", "email": "c@example.com", "password": "provisional-c"}),
        )
        .await
        .0,
        202
    );
    auth.flush_email().await;
    let c_code = sender.last_verify_code_for("c@example.com");
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/verify-email",
            &json!({"email": "c@example.com", "code": c_code, "new_password": "charlie-pw-123"}),
        )
        .await
        .0,
        204
    );

    // Lookup returns C's ID, while B's conversation & message still point to original A's user ID.
    let (st, _, body) = request_raw(
        addr,
        "GET",
        "/v1/users/by-handle/reused_h",
        Some(&login_b.access_token),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let lookup_uid: Uuid = serde_json::from_str::<Value>(&body).unwrap()["user_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_ne!(lookup_uid, login_a.user_id.0);

    let (st, _, hist_body) = request_raw(
        addr,
        "GET",
        &format!("/v1/conversations/{}/messages", conv.id),
        Some(&login_b.access_token),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let hist: Value = serde_json::from_str(&hist_body).unwrap();
    assert_eq!(
        hist["messages"][0]["sender_id"].as_str().unwrap(),
        login_a.user_id.0.to_string()
    );

    // Seed 5 devices + live WS on a pending user, verify_email revokes all 5 slots and kicks WS with 4002.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/register",
            &json!({"handle": "ws_pending", "email": "ws@example.com", "password": "provisional-ws"}),
        )
        .await
        .0,
        202
    );
    auth.flush_email().await;
    let ws_code = sender.last_verify_code_for("ws@example.com");
    let ws_uid: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE lower(email) = 'ws@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let mut last_access = String::new();
    let mut last_refresh = String::new();
    for _ in 0..5 {
        let dev = Uuid::now_v7();
        let sess = Uuid::now_v7();
        let now = OffsetDateTime::now_utc();
        let (rt, rth) = OpaqueToken::generate().unwrap();
        sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
            .bind(dev)
            .bind(ws_uid)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(sess)
        .bind(dev)
        .bind(Uuid::now_v7())
        .bind(rth.as_slice())
        .bind(now + time::Duration::days(1))
        .execute(&pool)
        .await
        .unwrap();
        last_access = keys
            .issue(&AccessClaims {
                user_id: UserId(ws_uid),
                device_id: DeviceId(dev),
                session_id: SessionId(sess),
                issued_at: now,
                expires_at: now + ACCESS_TOKEN_LIFETIME,
            })
            .unwrap();
        last_refresh = rt;
    }

    let mut req = format!("ws://{addr}/v1/ws").into_client_request().unwrap();
    req.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {last_access}")).unwrap(),
    );
    let (mut ws, _) = connect_async(req).await.unwrap();

    assert_eq!(
        post_json(
            addr,
            "/v1/auth/verify-email",
            &json!({"email": "ws@example.com", "code": ws_code, "new_password": "ws-chosen-pw"}),
        )
        .await
        .0,
        204
    );

    // Live WebSocket must close with 4002.
    let close_frame = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match ws.next().await.unwrap().unwrap() {
                Message::Close(frame) => return frame,
                _ => continue,
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(close_frame.unwrap().code, 4002.into());

    // Old refresh & access fail; device slots are freed so login succeeds.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/refresh",
            &json!({"refresh_token": last_refresh}),
        )
        .await
        .0,
        401
    );
    assert_eq!(
        request_raw(addr, "GET", "/v1/me", Some(&last_access), None)
            .await
            .0,
        401
    );
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/login",
            &json!({"handle": "ws_pending", "password": "ws-chosen-pw", "device": {"platform": "ios"}}),
        )
        .await
        .0,
        200
    );

    // Notification failure (DroppingKicker): storage revocation still rejects old tokens.
    #[derive(Clone)]
    struct DroppingKicker;
    impl SessionKicker for DroppingKicker {
        fn kick_session(&self, _: SessionId) {}
        fn kick_family(&self, _: relay_server::modules::auth::SessionFamily) {}
        fn kick_device(&self, _: DeviceId) {}
        fn kick_user(&self, _: UserId) {}
    }
    let drop_auth = make_auth(pool.clone(), &sender, DroppingKicker);
    drop_auth
        .register(
            Handle::parse("drop_u").unwrap(),
            relay_server::modules::users::Email::parse("drop@example.com").unwrap(),
            Password::parse("provisional-drop").unwrap(),
        )
        .await
        .unwrap();
    drop_auth.flush_email().await;
    let drop_uid: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE lower(email) = 'drop@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let d_id = Uuid::now_v7();
    let s_id = Uuid::now_v7();
    let now = OffsetDateTime::now_utc();
    let (d_rt, d_rth) = OpaqueToken::generate().unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(d_id)
        .bind(drop_uid)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(s_id)
    .bind(d_id)
    .bind(Uuid::now_v7())
    .bind(d_rth.as_slice())
    .bind(now + time::Duration::days(1))
    .execute(&pool)
    .await
    .unwrap();
    let push_caller = relay_server::modules::auth::AuthenticatedCaller {
        user_id: UserId(drop_uid),
        device_id: DeviceId(d_id),
        session_id: SessionId(s_id),
    };
    drop_auth
        .register_push_address(push_caller, Some(("fcm", "token", "verify-test")))
        .await
        .unwrap();
    drop_auth
        .verify_email(
            "drop@example.com",
            &sender.last_verify_code_for("drop@example.com"),
            "drop-chosen-pw",
            None,
        )
        .await
        .unwrap();
    assert!(matches!(
        drop_auth
            .register_push_address(push_caller, Some(("fcm", "token", "verify-test")))
            .await,
        Err(relay_server::modules::devices::DevicesError::Inactive)
    ));
    let token: Option<String> = sqlx::query_scalar("SELECT push_token FROM devices WHERE id = $1")
        .bind(d_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(token.is_none());
    assert!(drop_auth.refresh(&d_rt).await.is_err());

    cancel.cancel();
    ws_state.shutdown().await;
    server.await.unwrap().unwrap();
}

#[derive(Debug, PartialEq, Eq)]
struct OracleTranscript {
    reg_e: (u16, String),
    login_hp_before: (u16, String),
    lookup_before: u16,
    reg_a: (u16, String),
    a_mail_count: usize,
    a_mail_subjects: Vec<String>,
    login_hp_after: (u16, String),
    login_hq_after: (u16, String),
    lookup_mid: u16,
    resend_a: (u16, String),
    reset_req_a: (u16, String),
    resend_e: (u16, String),
    reset_req_e: (u16, String),
    a_mail_count_after_resends: usize,
    reset_confirm_a: u16,
    verify_a: u16,
    lookup_after: u16,
    login_q2_after: u16,
    repeat_verify_occupied: (u16, String),
    /// Response headers of every probe step, without `date`.
    headers: Vec<Vec<(String, String)>>,
    /// Every mail to A, subject and body, with its code masked.
    a_mails: Vec<(String, String)>,
    /// Status and `Retry-After` of further failed logins on H, exposing the
    /// delay streak and what is left of the login window.
    login_limits: Vec<(u16, Option<String>)>,
}

fn header_value(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone())
}

fn mask_code(mail: &OutgoingEmail) -> (String, String) {
    let code = if mail.subject.ends_with("is your Relay code") {
        mail.subject.split_whitespace().next()
    } else {
        mail.text_body.lines().next()
    }
    .unwrap();
    assert_eq!(code.len(), 6);
    assert!(code.bytes().all(|b| b.is_ascii_digit()));
    (
        mail.subject.replace(code, "<code>"),
        mail.text_body.replace(code, "<code>"),
    )
}

async fn run_world_sequence(world: &str) -> OracleTranscript {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = make_auth(pool.clone(), &sender, RecordingKicker::default());
    let (addr, offset, drain, server) = start_server(auth.clone()).await;

    // Seed an authenticated observer account for GET /v1/users/by-handle/{H}.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/register",
            &json!({"handle": "observer_1", "email": "observer@example.com", "password": "observer-password"}),
        )
        .await
        .0,
        202
    );
    auth.flush_email().await;
    let obs_code = sender.last_verify_code_for("observer@example.com");
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/verify-email",
            &json!({"email": "observer@example.com", "code": obs_code, "new_password": "observer-password"}),
        )
        .await
        .0,
        204
    );
    let (_, _, obs_login_body) = post_json(
        addr,
        "/v1/auth/login",
        &json!({"handle": "observer_1", "password": "observer-password", "device": {"platform": "ios"}}),
    )
    .await;
    let obs_token = serde_json::from_str::<Value>(&obs_login_body).unwrap()["access_token"]
        .as_str()
        .unwrap()
        .to_owned();

    // Prepare E world state.
    let e_email = "Target.E@Example.com";
    let e_variant = "target.e@example.com";
    match world {
        "absent" => {}
        "pending" => {
            assert_eq!(
                post_json(
                    addr,
                    "/v1/auth/register",
                    &json!({"handle": "other_e_h", "email": e_email, "password": "e-initial-pw"}),
                )
                .await
                .0,
                202
            );
        }
        "verified" => {
            assert_eq!(
                post_json(
                    addr,
                    "/v1/auth/register",
                    &json!({"handle": "other_e_h", "email": e_email, "password": "e-initial-pw"}),
                )
                .await
                .0,
                202
            );
            auth.flush_email().await;
            let ec = sender.last_verify_code_for(e_email);
            assert_eq!(
                post_json(
                    addr,
                    "/v1/auth/verify-email",
                    &json!({"email": e_email, "code": ec, "new_password": "e-verified-pw"}),
                )
                .await
                .0,
                204
            );
        }
        "deleted" => {
            assert_eq!(
                post_json(
                    addr,
                    "/v1/auth/register",
                    &json!({"handle": "other_e_h", "email": e_email, "password": "e-initial-pw"}),
                )
                .await
                .0,
                202
            );
            common::delete_user_by_email(&pool, e_email).await.unwrap();
        }
        _ => unreachable!(),
    }
    auth.flush_email().await;
    // Clear email_codes cooldown timestamps for deterministic testing without sleeps.
    sqlx::query("UPDATE email_codes SET created_at = created_at - interval '61 seconds'")
        .execute(&pool)
        .await
        .unwrap();

    let h = "Probe_H";
    let a_email = "attacker.a@example.com";
    let p_pw = "probe-password-P";
    let q_pw = "attacker-pw-Q";
    let q2_pw = "attacker-chosen-Q2";

    let reg_e = post_json(
        addr,
        "/v1/auth/register",
        &json!({"handle": h, "email": e_variant, "password": p_pw}),
    )
    .await;
    let login_hp_before = post_json(
        addr,
        "/v1/auth/login",
        &json!({"handle": "probe_h", "password": p_pw, "device": {"platform": "ios"}}),
    )
    .await;
    let lookup_before = request_raw(
        addr,
        "GET",
        "/v1/users/by-handle/probe_h",
        Some(&obs_token),
        None,
    )
    .await
    .0;

    let reg_a = post_json(
        addr,
        "/v1/auth/register",
        &json!({"handle": h, "email": a_email, "password": q_pw}),
    )
    .await;
    auth.flush_email().await;
    let a_mails_1: Vec<_> = sender
        .messages_snapshot()
        .into_iter()
        .filter(|m| m.to == a_email)
        .collect();

    advance_clock(&offset, 5);
    let login_hp_after = post_json(
        addr,
        "/v1/auth/login",
        &json!({"handle": "probe_h", "password": p_pw, "device": {"platform": "ios"}}),
    )
    .await;
    // Immediately follow with Q without advancing clock so ADR-047 429 + Retry-After parity is verified too.
    let login_hq_after = post_json(
        addr,
        "/v1/auth/login",
        &json!({"handle": "probe_h", "password": q_pw, "device": {"platform": "ios"}}),
    )
    .await;
    let lookup_mid = request_raw(
        addr,
        "GET",
        "/v1/users/by-handle/probe_h",
        Some(&obs_token),
        None,
    )
    .await
    .0;

    sqlx::query("UPDATE email_codes SET created_at = created_at - interval '61 seconds'")
        .execute(&pool)
        .await
        .unwrap();
    let resend_a = post_json(
        addr,
        "/v1/auth/verify-email/resend",
        &json!({"email": a_email}),
    )
    .await;
    let reset_req_a = post_json(
        addr,
        "/v1/auth/password-reset/request",
        &json!({"email": a_email}),
    )
    .await;
    let resend_e = post_json(
        addr,
        "/v1/auth/verify-email/resend",
        &json!({"email": e_variant}),
    )
    .await;
    let reset_req_e = post_json(
        addr,
        "/v1/auth/password-reset/request",
        &json!({"email": e_variant}),
    )
    .await;
    auth.flush_email().await;
    let a_mails_2: Vec<_> = sender
        .messages_snapshot()
        .into_iter()
        .filter(|m| m.to == a_email)
        .collect();

    let a_reset = sender.last_reset_code_for(a_email);
    let a_verify = sender.last_verify_code_for(a_email);
    let reset_confirm_a = post_json(
        addr,
        "/v1/auth/password-reset/confirm",
        &json!({"email": a_email, "code": a_reset, "new_password": "a-temp-reset-pw"}),
    )
    .await
    .0;
    let verify_a = post_json(
        addr,
        "/v1/auth/verify-email",
        &json!({"email": a_email, "code": a_verify, "new_password": q2_pw}),
    )
    .await
    .0;
    let lookup_after = request_raw(
        addr,
        "GET",
        "/v1/users/by-handle/probe_h",
        Some(&obs_token),
        None,
    )
    .await
    .0;
    advance_clock(&offset, 30);
    let login_q2_after = post_json(
        addr,
        "/v1/auth/login",
        &json!({"handle": "probe_h", "password": q2_pw, "device": {"platform": "ios"}}),
    )
    .await
    .0;
    let repeat_verify_occupied = post_json(
        addr,
        "/v1/auth/verify-email",
        &json!({"email": a_email, "code": a_verify, "new_password": "another-chosen-pw", "handle": "probe_h"}),
    )
    .await;

    let headers = [
        &reg_e,
        &login_hp_before,
        &reg_a,
        &login_hp_after,
        &login_hq_after,
        &resend_a,
        &reset_req_a,
        &resend_e,
        &reset_req_e,
        &repeat_verify_occupied,
    ]
    .map(|response| {
        response
            .1
            .iter()
            .filter(|(name, _)| name != "date")
            .cloned()
            .collect()
    })
    .to_vec();
    let a_mails = sender
        .messages_snapshot()
        .iter()
        .filter(|m| m.to == a_email)
        .map(mask_code)
        .collect();

    let mut login_limits = Vec::new();
    for _ in 0..12 {
        advance_clock(&offset, 60);
        for _ in 0..2 {
            // The second attempt comes at once, inside the delay of the first.
            let (status, headers, _) = post_json(
                addr,
                "/v1/auth/login",
                &json!({"handle": "probe_h", "password": p_pw, "device": {"platform": "ios"}}),
            )
            .await;
            login_limits.push((status, header_value(&headers, "retry-after")));
        }
    }

    drain.cancel();
    server.await.unwrap().unwrap();

    OracleTranscript {
        headers,
        a_mails,
        login_limits,
        reg_e: (reg_e.0, reg_e.2),
        login_hp_before: (login_hp_before.0, login_hp_before.2),
        lookup_before,
        reg_a: (reg_a.0, reg_a.2),
        a_mail_count: a_mails_1.len(),
        a_mail_subjects: a_mails_1
            .into_iter()
            .map(|m| {
                if m.subject.ends_with("is your Relay code") {
                    "verify".into()
                } else {
                    m.subject
                }
            })
            .collect(),
        login_hp_after: (login_hp_after.0, login_hp_after.2),
        login_hq_after: (login_hq_after.0, login_hq_after.2),
        lookup_mid,
        resend_a: (resend_a.0, resend_a.2),
        reset_req_a: (reset_req_a.0, reset_req_a.2),
        resend_e: (resend_e.0, resend_e.2),
        reset_req_e: (reset_req_e.0, reset_req_e.2),
        a_mail_count_after_resends: a_mails_2.len(),
        reset_confirm_a,
        verify_a,
        lookup_after,
        login_q2_after,
        repeat_verify_occupied: (repeat_verify_occupied.0, repeat_verify_occupied.2),
    }
}

#[tokio::test]
async fn two_email_world_oracle() {
    let baseline = run_world_sequence("absent").await;
    assert_eq!(baseline.reg_e.0, 202);
    assert_eq!(baseline.login_hp_before.0, 401);
    assert_eq!(baseline.lookup_before, 404);
    assert_eq!(baseline.reg_a.0, 202);
    assert_eq!(baseline.a_mail_count, 1);
    assert_eq!(baseline.lookup_mid, 404);
    assert_eq!(baseline.reset_confirm_a, 204);
    assert_eq!(baseline.verify_a, 204);
    assert_eq!(baseline.lookup_after, 200);
    assert_eq!(baseline.login_q2_after, 200);
    assert_eq!(baseline.repeat_verify_occupied.0, 400);
    assert_eq!(
        error_code(&baseline.repeat_verify_occupied.1),
        "invalid_code"
    );

    assert_eq!(baseline.a_mails.len(), baseline.a_mail_count_after_resends);
    assert!(baseline.a_mails.len() > baseline.a_mail_count);
    // Both kinds of refusal appear: the credential failure and the limit.
    for status in [401, 429] {
        assert!(baseline.login_limits.iter().any(|(s, _)| *s == status));
    }

    for world in ["pending", "verified", "deleted"] {
        let observed = run_world_sequence(world).await;
        assert_eq!(observed, baseline, "oracle leak detected when E is {world}");
    }
}

#[tokio::test]
async fn oracle_interleavings_and_limits() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let auth = make_auth(pool.clone(), &sender, RecordingKicker::default());
    let (addr, offset, drain, server) = start_server(auth.clone()).await;

    // 1. Verified owner of H + pending rows sharing H: pending rows never shadow verified login or lookup.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/register",
            &json!({"handle": "owner_h", "email": "p1@example.com", "password": "pending-pw-1"}),
        )
        .await
        .0,
        202
    );
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/register",
            &json!({"handle": "owner_h", "email": "owner@example.com", "password": "provisional-pw"}),
        )
        .await
        .0,
        202
    );
    auth.flush_email().await;
    let owner_code = sender.last_verify_code_for("owner@example.com");
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/verify-email",
            &json!({"email": "owner@example.com", "code": owner_code, "new_password": "owner-real-pw"}),
        )
        .await
        .0,
        204
    );

    // Pending password fails; verified owner password succeeds.
    assert_eq!(
        post_json(
            addr,
            "/v1/auth/login",
            &json!({"handle": "owner_h", "password": "pending-pw-1", "device": {"platform": "ios"}}),
        )
        .await
        .0,
        401
    );
    advance_clock(&offset, 30);
    let (st, _, login_body) = post_json(
        addr,
        "/v1/auth/login",
        &json!({"handle": "owner_h", "password": "owner-real-pw", "device": {"platform": "ios"}}),
    )
    .await;
    assert_eq!(st, 200);
    let token = serde_json::from_str::<Value>(&login_body).unwrap()["access_token"]
        .as_str()
        .unwrap()
        .to_owned();

    // Unauthenticated lookup -> 401; verified lookup -> 200; pending/absent -> 404.
    assert_eq!(
        request_raw(addr, "GET", "/v1/users/by-handle/owner_h", None, None)
            .await
            .0,
        401
    );
    assert_eq!(
        request_raw(
            addr,
            "GET",
            "/v1/users/by-handle/owner_h",
            Some(&token),
            None
        )
        .await
        .0,
        200
    );

    // 2. Occupied H on register with new email, existing pending email, existing verified email (both conflict),
    // and case variants returns identical 409 handle_taken and sends zero emails.
    let mail_before = sender.messages_snapshot().len();
    let mut conflict_bodies = Vec::new();
    for email in [
        "brand_new@example.com",
        "p1@example.com",
        "OWNER@example.com",
    ] {
        let (st, _, body) = post_json(
            addr,
            "/v1/auth/register",
            &json!({"handle": "Owner_H", "email": email, "password": "some-password"}),
        )
        .await;
        assert_eq!(st, 409);
        assert_eq!(error_code(&body), "handle_taken");
        conflict_bodies.push(body);
    }
    assert!(conflict_bodies.windows(2).all(|w| w[0] == w[1]));
    auth.flush_email().await;
    assert_eq!(sender.messages_snapshot().len(), mail_before);

    // 3. Same-email and shared-H registration races produce 202 and at most 1 row/code per unique email.
    let b = Arc::new(Barrier::new(4));
    let mut tasks = JoinSet::new();
    for idx in 0..4 {
        let b = b.clone();
        tasks.spawn(async move {
            b.wait().await;
            post_json(
                addr,
                "/v1/auth/register",
                &json!({"handle": format!("race_reg_{idx}"), "email": "dup.race@example.com", "password": "race-password"}),
            )
            .await
            .0
        });
    }
    while let Some(res) = tasks.join_next().await {
        assert_eq!(res.unwrap(), 202);
    }
    auth.flush_email().await;
    assert_eq!(sender.verify_codes_for("dup.race@example.com").len(), 1);
    let (user_count, code_count): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM users WHERE lower(email) = 'dup.race@example.com'),
                (SELECT count(*) FROM email_codes c JOIN users u ON u.id = c.user_id
                  WHERE lower(u.email) = 'dup.race@example.com')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((user_count, code_count), (1, 1));

    drain.cancel();
    server.await.unwrap().unwrap();
}

/// Attempts and burned state of the user's newest verification code, as committed.
async fn verify_code_state(pool: &PgPool, email: &str) -> (i32, bool) {
    sqlx::query_as(
        "SELECT c.attempts, c.used_at IS NOT NULL
           FROM email_codes c JOIN users u ON u.id = c.user_id
          WHERE lower(u.email) = lower($1) AND c.purpose = 'verify_email'
          ORDER BY c.created_at DESC LIMIT 1",
    )
    .bind(email)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Every row promotion may write, as committed.
async fn promotion_rows(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT concat_ws('|', 'user', id, handle, password_hash, email_verified_at) FROM users
         UNION ALL
         SELECT concat_ws('|', 'code', id, purpose, attempts, used_at, expires_at) FROM email_codes
         UNION ALL
         SELECT concat_ws('|', 'device', id, revoked_at) FROM devices
         UNION ALL
         SELECT concat_ws('|', 'session', id, revoked_at) FROM sessions
         ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Real PostgreSQL errors at each write of the promotion and at its commit.
/// Hashing failure and expiry need a controlled hasher and clock, so they are
/// in the service tests (`atomic_promotion_faults_and_expiry_unit`).
#[tokio::test]
async fn promotion_rolls_back_at_every_write_and_at_commit() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let auth = make_auth(pool.clone(), &sender, kicker.clone());
    let (addr, _offset, drain, server) = start_server(auth.clone()).await;

    for (path, body) in [
        (
            "/v1/auth/register",
            json!({"handle": "fault_h", "email": "fault@example.com", "password": "provisional-pw"}),
        ),
        (
            "/v1/auth/password-reset/request",
            json!({"email": "fault@example.com"}),
        ),
    ] {
        assert_eq!(post_json(addr, path, &body).await.0, 202);
    }
    auth.flush_email().await;
    let code = sender.last_verify_code_for("fault@example.com");

    // One live device with a session, and a live session on a revoked device,
    // which only the revoke-all-sessions write reaches.
    for (revoked, hash) in [(false, 1_u8), (true, 2_u8)] {
        let device = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO devices (id, user_id, platform, revoked_at)
             SELECT $1, id, 'android', CASE WHEN $2 THEN now() END FROM users",
        )
        .bind(device)
        .bind(revoked)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at)
             VALUES ($1, $2, $3, $4, now() + interval '1 day')",
        )
        .bind(Uuid::now_v7())
        .bind(device)
        .bind(Uuid::now_v7())
        .bind(vec![hash; 32])
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "CREATE FUNCTION inject_fault() RETURNS trigger LANGUAGE plpgsql AS
         $$ BEGIN RAISE EXCEPTION 'injected fault'; END $$",
    )
    .execute(&pool)
    .await
    .unwrap();

    let request = json!({
        "email": "fault@example.com",
        "code": code,
        "new_password": "chosen-after-faults",
        "handle": "fault_new",
    });
    let before = promotion_rows(&pool).await;
    for (table, trigger) in [
        (
            "users",
            "CREATE TRIGGER fault BEFORE UPDATE ON users FOR EACH ROW EXECUTE FUNCTION inject_fault()",
        ),
        (
            "email_codes",
            "CREATE TRIGGER fault BEFORE UPDATE ON email_codes FOR EACH ROW
             WHEN (OLD.purpose = 'verify_email') EXECUTE FUNCTION inject_fault()",
        ),
        (
            "email_codes",
            "CREATE TRIGGER fault BEFORE UPDATE ON email_codes FOR EACH ROW
             WHEN (OLD.purpose = 'reset_password') EXECUTE FUNCTION inject_fault()",
        ),
        (
            "devices",
            "CREATE TRIGGER fault BEFORE UPDATE ON devices FOR EACH ROW EXECUTE FUNCTION inject_fault()",
        ),
        (
            "sessions",
            "CREATE TRIGGER fault BEFORE UPDATE ON sessions FOR EACH ROW
             WHEN (OLD.refresh_token_hash = decode(repeat('02', 32), 'hex'))
             EXECUTE FUNCTION inject_fault()",
        ),
        // Deferred, so every write succeeds and the commit itself fails.
        (
            "users",
            "CREATE CONSTRAINT TRIGGER fault AFTER UPDATE ON users DEFERRABLE INITIALLY DEFERRED
             FOR EACH ROW EXECUTE FUNCTION inject_fault()",
        ),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(trigger))
            .execute(&pool)
            .await
            .unwrap();
        let (status, _, _) = post_json(addr, "/v1/auth/verify-email", &request).await;
        assert_eq!(status, 500, "{trigger}");
        assert_eq!(promotion_rows(&pool).await, before, "{trigger}");
        assert!(kicker.users.lock().unwrap().is_empty(), "{trigger}");
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP TRIGGER fault ON {table}"
        )))
        .execute(&pool)
        .await
        .unwrap();
    }

    // The same code is still usable.
    assert_eq!(
        post_json(addr, "/v1/auth/verify-email", &request).await.0,
        204
    );
    assert_eq!(kicker.users.lock().unwrap().len(), 1);

    drain.cancel();
    server.await.unwrap().unwrap();
}

/// Sends the requests while the test holds every user row, waits until all of
/// them queue on a lock, then releases it: they overlap on every run.
async fn race_behind_user_lock(
    pool: &PgPool,
    address: SocketAddr,
    path: &'static str,
    bodies: Vec<Value>,
) -> Vec<(u16, String)> {
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM users FOR UPDATE")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let count = i64::try_from(bodies.len()).unwrap();
    let mut tasks = JoinSet::new();
    for body in bodies {
        tasks.spawn(async move {
            let (status, _, body) = post_json(address, path, &body).await;
            (status, body)
        });
    }
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity
                  WHERE wait_event_type = 'Lock' AND datname = current_database()",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if waiting >= count {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("every request must reach the lock barrier");
    blocker.commit().await.unwrap();
    tasks.join_all().await
}

#[tokio::test]
async fn overlapping_verifies_guesses_and_resends() {
    let (_container, small_pool) = setup_db().await;
    // Ten waiting requests, the lock holder and the observer each need a connection.
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(16)
        .connect_with((*small_pool.connect_options()).clone())
        .await
        .unwrap();
    let sender = RecordingEmailSender::default();
    let auth = make_auth(pool.clone(), &sender, RecordingKicker::default());
    let (addr, _offset, drain, server) = start_server(auth.clone()).await;

    for (handle, email) in [
        ("twice_h", "twice@example.com"),
        ("guess_h", "guess@example.com"),
        ("resend_h", "resend@example.com"),
    ] {
        assert_eq!(
            post_json(
                addr,
                "/v1/auth/register",
                &json!({"handle": handle, "email": email, "password": "provisional-pw"}),
            )
            .await
            .0,
            202
        );
    }
    auth.flush_email().await;

    // Two correct verifications: one wins, the other finds the account verified.
    let body = json!({
        "email": "twice@example.com",
        "code": sender.last_verify_code_for("twice@example.com"),
        "new_password": "chosen-password",
    });
    let mut results = race_behind_user_lock(
        &pool,
        addr,
        "/v1/auth/verify-email",
        vec![body.clone(), body],
    )
    .await;
    results.sort();
    assert_eq!(results[0].0, 204);
    assert_eq!(results[1].0, 400);
    assert_eq!(error_code(&results[1].1), "invalid_code");

    // Ten wrong guesses: the code burns at five and counts no further.
    let code = sender.last_verify_code_for("guess@example.com");
    let wrong = if code == "000000" { "000001" } else { "000000" };
    let body = json!({
        "email": "guess@example.com",
        "code": wrong,
        "new_password": "chosen-password",
    });
    let results = race_behind_user_lock(&pool, addr, "/v1/auth/verify-email", vec![body; 10]).await;
    for (status, body) in results {
        assert_eq!(status, 400);
        assert_eq!(error_code(&body), "invalid_code");
    }
    assert_eq!(
        verify_code_state(&pool, "guess@example.com").await,
        (5, true)
    );

    // Five resends after the cooldown issue one code.
    sqlx::query("UPDATE email_codes SET created_at = created_at - interval '61 seconds'")
        .execute(&pool)
        .await
        .unwrap();
    let body = json!({"email": "resend@example.com"});
    let results =
        race_behind_user_lock(&pool, addr, "/v1/auth/verify-email/resend", vec![body; 5]).await;
    assert!(results.iter().all(|(status, _)| *status == 202));
    auth.flush_email().await;
    assert_eq!(sender.verify_codes_for("resend@example.com").len(), 2);
    let codes: (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE c.used_at IS NULL)
           FROM email_codes c JOIN users u ON u.id = c.user_id
          WHERE u.email = 'resend@example.com'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(codes, (2, 1));

    drain.cancel();
    server.await.unwrap().unwrap();
}

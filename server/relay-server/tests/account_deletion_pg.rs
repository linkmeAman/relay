#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "common/database.rs"]
mod database;

mod common;

use common::races::{deadlock_count, wait_for_wait_event_count};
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
            AuthService, AuthServiceError, AuthenticatedCaller, PasswordHasherPool, SessionFamily,
            SessionKicker, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        devices::Platform,
        users::{Handle, Password},
    },
};
use sqlx::{PgPool, Row};

use uuid::Uuid;

#[derive(Clone)]
struct Email;
impl EmailSender for Email {
    async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
        Ok(())
    }
}

#[derive(Clone)]
struct Kicker;
impl SessionKicker for Kicker {
    fn kick_session(&self, _: SessionId) {}
    fn kick_family(&self, _: SessionFamily) {}
    fn kick_device(&self, _: DeviceId) {}
    fn kick_user(&self, _: UserId) {}
}

type Auth = AuthService<PgAuthPorts<Email, Kicker>>;
fn password(s: &str) -> Password {
    Password::parse(s).unwrap()
}

async fn setup() -> (
    database::Guard,
    PgPool,
    Auth,
    relay_server::modules::auth::LoginResult,
) {
    let (container, url) = database::start().await;
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    let hash = PasswordHasherPool::new(2)
        .hash(password("correct-password"))
        .await
        .unwrap();
    let user = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1, 'alice', 'alice@example.com', $2, now())").bind(user).bind(hash)
        .execute(&pool).await.unwrap();
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret)]).unwrap();
    let auth = AuthService::new(
        PgAuthPorts::new(pool.clone(), Email, Kicker),
        PasswordHasherPool::new(2),
        keys,
        "https://relay.example".into(),
    );
    let login = auth
        .login(
            Handle::parse("alice").unwrap(),
            password("correct-password"),
            Platform::Ios,
            None,
        )
        .await
        .unwrap();
    (container, pool, auth, login)
}

fn caller(login: &relay_server::modules::auth::LoginResult) -> AuthenticatedCaller {
    AuthenticatedCaller {
        user_id: login.user_id,
        device_id: login.device_id,
        session_id: login.session_id,
    }
}

type PushDeviceRow = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<time::OffsetDateTime>,
    Option<Vec<u8>>,
    i64,
);

#[tokio::test]
async fn deletion_clears_push_registration_and_prevents_reregistration() {
    let (_container, pool, auth, login) = setup().await;
    let current = caller(&login);
    auth.register_push_address(current, Some(("fcm", "token", "delete-test")))
        .await
        .unwrap();
    let confirmed = auth
        .confirm_deletion(current, password("correct-password"))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    auth.delete_account_in(&mut tx, confirmed).await.unwrap();
    tx.commit().await.unwrap();
    let row: PushDeviceRow = sqlx::query_as(
        "SELECT push_token, push_provider, push_address_type, push_registered_at,
                push_address_digest, push_generation
         FROM devices WHERE id = $1",
    )
    .bind(login.device_id.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row, (None, None, None, None, None, 2));
    assert!(matches!(
        auth.register_push_address(current, Some(("fcm", "token", "delete-test")))
            .await,
        Err(relay_server::modules::devices::DevicesError::Inactive)
    ));
}

#[tokio::test]
async fn deletion_revokes_credentials_and_clears_identity() {
    let (_container, pool, auth, login) = setup().await;
    sqlx::query("UPDATE devices SET push_token = 'secret', push_provider = 'apns' WHERE id = $1")
        .bind(login.device_id.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at) VALUES ($1, $2, 'verify_email', 'hash', now() + interval '1 hour')").bind(Uuid::now_v7()).bind(login.user_id.0).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO email_tokens (id, user_id, purpose, token_hash, expires_at) VALUES ($1, $2, 'verify_email', $3, now() + interval '1 hour')").bind(Uuid::now_v7()).bind(login.user_id.0).bind(&[1_u8; 32][..]).execute(&pool).await.unwrap();
    let confirmed = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    auth.delete_account_in(&mut tx, confirmed).await.unwrap();
    tx.commit().await.unwrap();
    let codes: i64 = sqlx::query_scalar(r#"SELECT (SELECT count(*) FROM email_codes WHERE user_id = $1) + (SELECT count(*) FROM email_tokens WHERE user_id = $1) AS count"#).bind(login.user_id.0).fetch_one(&pool).await.unwrap();
    assert_eq!(codes, 0);
    let row = sqlx::query(r#"SELECT deleted_at IS NOT NULL AS deleted, email, password_hash, email_verified_at, handle FROM users WHERE id = $1"#).bind(login.user_id.0).fetch_one(&pool).await.unwrap();
    assert!(row.get::<bool, _>("deleted"));
    assert!(row.get::<Option<String>, _>("email").is_none());
    assert!(row.get::<Option<String>, _>("password_hash").is_none());
    assert!(
        row.get::<Option<time::OffsetDateTime>, _>("email_verified_at")
            .is_none()
    );
    assert_eq!(
        row.get::<String, _>("handle"),
        login.user_id.0.simple().to_string()
    );
    let device = sqlx::query(
        r#"SELECT revoked_at IS NOT NULL AS revoked, push_token FROM devices WHERE id = $1"#,
    )
    .bind(login.device_id.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(device.get::<bool, _>("revoked"));
    assert!(device.get::<Option<String>, _>("push_token").is_none());
    assert!(matches!(
        auth.session_active(login.session_id).await,
        Err(AuthServiceError::Unauthorized)
    ));
    assert!(matches!(
        auth.authenticate_bearer(&login.access_token).await,
        Err(AuthServiceError::Unauthorized)
    ));
    assert!(auth.refresh(&login.refresh_token).await.is_err());
    assert!(
        auth.login(
            Handle::parse("alice").unwrap(),
            password("correct-password"),
            Platform::Ios,
            None
        )
        .await
        .is_err()
    );
    assert!(
        auth.lookup_user(&Handle::parse("alice").unwrap())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn failed_proofs_and_rollback_leave_user_live() {
    let (_container, pool, auth, login) = setup().await;
    assert!(matches!(
        auth.confirm_deletion(caller(&login), password("wrong-password"))
            .await,
        Err(AuthServiceError::InvalidCredentials)
    ));
    let confirmed = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    auth.delete_account_in(&mut tx, confirmed).await.unwrap();
    tx.rollback().await.unwrap();
    assert!(auth.session_active(login.session_id).await.is_ok());
    let confirmed = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    sqlx::query("UPDATE users SET password_hash = 'changed' WHERE id = $1")
        .bind(login.user_id.0)
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(matches!(
        auth.delete_account_in(&mut tx, confirmed).await,
        Err(AuthServiceError::Unauthorized)
    ));
    tx.rollback().await.unwrap();
    assert!(auth.session_active(login.session_id).await.is_ok());
}

#[tokio::test]
async fn revoked_session_between_proof_and_transaction_is_rejected() {
    let (_container, pool, auth, login) = setup().await;
    let confirmed = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE id = $1")
        .bind(login.session_id.0)
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(matches!(
        auth.delete_account_in(&mut tx, confirmed).await,
        Err(AuthServiceError::Unauthorized)
    ));
    tx.rollback().await.unwrap();
    let live: bool = user_live(&pool, login.user_id).await;
    assert!(live);
    let device_live: bool =
        sqlx::query_scalar(r#"SELECT revoked_at IS NULL AS live FROM devices WHERE id = $1"#)
            .bind(login.device_id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(device_live);
}

#[tokio::test]
async fn concurrent_deletions_have_one_winner() {
    let (_container, pool, auth, login) = setup().await;
    let deadlocks = deadlock_count(&pool).await;
    let first = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let second = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let auth = std::sync::Arc::new(auth);
    let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    let run = |confirmed| {
        let (auth, pool, barrier) = (auth.clone(), pool.clone(), barrier.clone());
        tokio::spawn(async move {
            let mut tx = pool.begin().await.unwrap();
            barrier.wait().await;
            let result = auth.delete_account_in(&mut tx, confirmed).await;
            if result.is_ok() {
                tx.commit().await.unwrap();
            } else {
                tx.rollback().await.unwrap();
            }
            result
        })
    };
    let a = run(first);
    let b = run(second);
    let (a, b) = (a.await.unwrap(), b.await.unwrap());
    assert!(matches!(
        (&a, &b),
        (Ok(()), Err(AuthServiceError::Unauthorized))
            | (Err(AuthServiceError::Unauthorized), Ok(()))
    ));
    assert_eq!(deadlock_count(&pool).await, deadlocks);
}

#[tokio::test]
async fn failed_write_rolls_back_all_deletion_changes() {
    let (_container, pool, auth, login) = setup().await;
    sqlx::query("CREATE FUNCTION reject_code_deletion() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'test failure'; END $$").execute(&pool).await.unwrap();
    sqlx::query("CREATE TRIGGER reject_code_deletion BEFORE DELETE ON email_codes FOR EACH STATEMENT EXECUTE FUNCTION reject_code_deletion()").execute(&pool).await.unwrap();
    let confirmed = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(matches!(
        auth.delete_account_in(&mut tx, confirmed).await,
        Err(AuthServiceError::Internal)
    ));
    tx.rollback().await.unwrap();
    assert!(auth.session_active(login.session_id).await.is_ok());
    let live: bool = user_live(&pool, login.user_id).await;
    assert!(live);
    let count: i64 = sqlx::query_scalar(
        r#"SELECT count(*) AS count FROM user_event_counters WHERE user_id = $1"#,
    )
    .bind(login.user_id.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn deleted_identity_can_register_again_without_old_memberships() {
    use relay_server::modules::users::Email as UserEmail;
    let (_container, pool, auth, login) = setup().await;
    let chat = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', 'old-chat')",
    )
    .bind(chat)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2)")
        .bind(chat)
        .bind(login.user_id.0)
        .execute(&pool)
        .await
        .unwrap();
    let confirmed = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    auth.delete_account_in(&mut tx, confirmed).await.unwrap();
    tx.commit().await.unwrap();
    let absent = lookup_email(&pool).await;
    assert!(absent.is_none());
    auth.register(
        Handle::parse("alice").unwrap(),
        UserEmail::parse("alice@example.com").unwrap(),
        password("new-password"),
    )
    .await
    .unwrap();
    let new_id = lookup_email(&pool).await.unwrap();
    assert_ne!(new_id, login.user_id.0);
    let memberships: i64 = sqlx::query_scalar(
        r#"SELECT count(*) AS count FROM conversation_members WHERE user_id = $1"#,
    )
    .bind(new_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(memberships, 0);
}

#[tokio::test]
async fn deletion_rejects_a_refresh_committed_after_confirmation() {
    let (_container, pool, auth, login) = setup().await;
    let confirmed = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let refreshed = auth.refresh(&login.refresh_token).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    auth.delete_account_in(&mut tx, confirmed).await.unwrap();
    tx.commit().await.unwrap();
    assert!(auth.refresh(&refreshed.refresh_token).await.is_err());
    assert!(
        auth.authenticate_bearer(&refreshed.access_token)
            .await
            .is_err()
    );
    let sessions = active_sessions(&pool, login.user_id).await;
    assert_eq!(sessions, 0);
    // Last, because replaying the rotated token revokes the family itself.
    assert!(auth.refresh(&login.refresh_token).await.is_err());
}

#[tokio::test]
async fn login_waiting_on_deletion_cannot_create_a_session() {
    use std::sync::Arc;
    use std::time::Duration;
    let (_container, pool, auth, login) = setup().await;
    let auth = Arc::new(auth);
    let confirmed = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    auth.delete_account_in(&mut tx, confirmed).await.unwrap();
    let deadlocks = deadlock_count(&pool).await;
    let pending = tokio::spawn({
        let auth = auth.clone();
        async move {
            auth.login(
                Handle::parse("alice").unwrap(),
                password("correct-password"),
                Platform::Ios,
                None,
            )
            .await
        }
    });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;
    tx.commit().await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(30), pending)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    let active = active_sessions(&pool, login.user_id).await;
    assert_eq!(active, 0);
    let after = deadlock_count(&pool).await;
    assert_eq!(deadlocks, after);
}

#[tokio::test]
async fn send_before_and_after_deletion_preserves_message_count() {
    use relay_domain::{ClientMessageId, ConversationId};
    use relay_server::{
        infrastructure::postgres::ports::PgMessagingPorts,
        modules::messaging::{ContentType, MessageBody, MessagingService, SendCommand},
    };
    let (_container, pool, auth, login) = setup().await;
    let peer = Uuid::now_v7();
    let device = Uuid::now_v7();
    let chat = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1, 'bob', 'bob@example.com', 'hash', now())").bind(peer).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
        .bind(device)
        .bind(peer)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', 'deletion-test')",
    )
    .bind(chat)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO conversation_counters (conversation_id) VALUES ($1)")
        .bind(chat)
        .execute(&pool)
        .await
        .unwrap();
    for user in [peer, login.user_id.0] {
        sqlx::query("INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2)")
            .bind(chat)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    let messaging = std::sync::Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone())));
    let command = || SendCommand {
        conversation_id: ConversationId(chat),
        client_message_id: ClientMessageId(Uuid::now_v7()),
        content_type: ContentType::TextPlain,
        body: MessageBody::new("hello".into()).unwrap(),
    };
    messaging
        .send(UserId(peer), DeviceId(device), command())
        .await
        .unwrap();
    messaging
        .send(login.user_id, login.device_id, command())
        .await
        .unwrap();
    let confirmed = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    auth.delete_account_in(&mut tx, confirmed).await.unwrap();
    let deadlocks = deadlock_count(&pool).await;
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM user_events WHERE user_id = $1")
        .bind(login.user_id.0)
        .fetch_one(&pool)
        .await
        .unwrap();
    let receipt = tokio::spawn({
        let pool = pool.clone();
        async move {
            let service = relay_server::modules::receipts::ReceiptsService::new(
                relay_server::infrastructure::postgres::ports::PgReceiptsPorts::new(pool),
            );
            service
                .ack_cursor(UserId(peer), DeviceId(device), relay_domain::EventSeq(2))
                .await
        }
    });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;
    let pending = tokio::spawn({
        let messaging = messaging.clone();
        let pending_command = command();
        async move {
            messaging
                .send(UserId(peer), DeviceId(device), pending_command)
                .await
        }
    });
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND datname = current_database()")
                .fetch_one(&pool).await.unwrap();
            if count >= 2 { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    tx.commit().await.unwrap();
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(30), pending)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    tokio::time::timeout(std::time::Duration::from_secs(30), receipt)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(deadlock_count(&pool).await, deadlocks);
    assert!(
        messaging
            .send(UserId(peer), DeviceId(device), command())
            .await
            .is_err()
    );
    let messages: i64 =
        sqlx::query_scalar(r#"SELECT count(*) AS count FROM messages WHERE conversation_id = $1"#)
            .bind(chat)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(messages, 2);
    let after: i64 = sqlx::query_scalar(
        r#"SELECT count(*) AS count FROM user_events WHERE user_id = $1 AND event_seq > 0"#,
    )
    .bind(login.user_id.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(before, after);
}

async fn lookup_email(pool: &PgPool) -> Option<Uuid> {
    sqlx::query_scalar("SELECT id FROM users WHERE lower(email) = lower($1) AND deleted_at IS NULL")
        .bind("alice@example.com")
        .fetch_optional(pool)
        .await
        .unwrap()
}

async fn active_sessions(pool: &PgPool, user: UserId) -> i64 {
    sqlx::query_scalar(r#"SELECT count(*) AS count FROM sessions s JOIN devices d ON d.id = s.device_id WHERE d.user_id = $1 AND s.revoked_at IS NULL"#).bind(user.0)
        .fetch_one(pool).await.unwrap()
}

#[tokio::test]
async fn reset_and_deletion_serialize_in_either_order() {
    use relay_server::modules::auth::EmailCode;
    for reset_first in [true, false] {
        let (_container, pool, auth, login) = setup().await;
        let code = EmailCode::parse("123456").unwrap();
        let hash = PasswordHasherPool::new(2).hash_code(&code).await.unwrap();
        let id = Uuid::now_v7();
        sqlx::query("INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at) VALUES ($1, $2, 'reset_password', $3, now() + interval '15 minutes')").bind(id).bind(login.user_id.0).bind(hash).execute(&pool).await.unwrap();
        let proof = auth
            .confirm_deletion(caller(&login), password("correct-password"))
            .await
            .unwrap();
        if reset_first {
            auth.confirm_password_reset(
                "alice@example.com",
                "123456",
                password("replacement-password"),
            )
            .await
            .unwrap();
            let mut tx = pool.begin().await.unwrap();
            assert!(matches!(
                auth.delete_account_in(&mut tx, proof).await,
                Err(AuthServiceError::Unauthorized)
            ));
            tx.rollback().await.unwrap();
            assert!(
                auth.login(
                    Handle::parse("alice").unwrap(),
                    password("replacement-password"),
                    Platform::Ios,
                    None
                )
                .await
                .is_ok()
            );
        } else {
            let mut tx = pool.begin().await.unwrap();
            auth.delete_account_in(&mut tx, proof).await.unwrap();
            tx.commit().await.unwrap();
            assert!(
                auth.confirm_password_reset(
                    "alice@example.com",
                    "123456",
                    password("replacement-password")
                )
                .await
                .is_err()
            );
            assert!(
                auth.login(
                    Handle::parse("alice").unwrap(),
                    password("replacement-password"),
                    Platform::Ios,
                    None
                )
                .await
                .is_err()
            );
        }
    }
}

#[tokio::test]
async fn refresh_waiting_on_deletion_does_not_create_a_session() {
    use std::sync::Arc;
    use std::time::Duration;
    let (_container, pool, auth, login) = setup().await;
    let auth = Arc::new(auth);
    let proof = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    auth.delete_account_in(&mut tx, proof).await.unwrap();
    let deadlocks = deadlock_count(&pool).await;
    let token = login.refresh_token.clone();
    let refresh = tokio::spawn({
        let auth = auth.clone();
        async move { auth.refresh(&token).await }
    });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;
    tx.commit().await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(30), refresh)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    assert_eq!(active_sessions(&pool, login.user_id).await, 0);
    assert_eq!(deadlock_count(&pool).await, deadlocks);
}

#[tokio::test]
async fn retry_of_a_rotated_token_waiting_on_deletion_does_not_create_a_session() {
    use std::sync::Arc;
    use std::time::Duration;
    let (_container, pool, auth, login) = setup().await;
    let auth = Arc::new(auth);
    // The reply is lost: its successor stays unused, so without the deletion a retry would replace it.
    let _lost = auth.refresh(&login.refresh_token).await.unwrap();
    let proof = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let replaceable: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions p JOIN sessions s ON s.id = p.successor_id
         WHERE p.id = $1 AND s.used_at IS NULL AND s.replaced_at IS NULL AND s.revoked_at IS NULL",
    )
    .bind(login.session_id.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(replaceable, 1);
    let mut tx = pool.begin().await.unwrap();
    auth.delete_account_in(&mut tx, proof).await.unwrap();
    let deadlocks = deadlock_count(&pool).await;
    let token = login.refresh_token.clone();
    let retry = tokio::spawn({
        let auth = auth.clone();
        async move { auth.refresh(&token).await }
    });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;
    tx.commit().await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(30), retry)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE device_id = $1")
        .bind(login.device_id.0)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(sessions, 2, "only the predecessor and its first successor");
    assert_eq!(active_sessions(&pool, login.user_id).await, 0);
    assert_eq!(deadlock_count(&pool).await, deadlocks);
}

async fn user_live(pool: &PgPool, user: UserId) -> bool {
    sqlx::query_scalar(r#"SELECT deleted_at IS NULL AS live FROM users WHERE id = $1"#)
        .bind(user.0)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn password_reset_waiting_for_deletion_cannot_change_the_tombstone() {
    use relay_server::modules::auth::EmailCode;
    use std::{sync::Arc, time::Duration};
    let (_container, pool, auth, login) = setup().await;
    let hash = PasswordHasherPool::new(2)
        .hash_code(&EmailCode::parse("123456").unwrap())
        .await
        .unwrap();
    sqlx::query("INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at) VALUES ($1, $2, 'reset_password', $3, now() + interval '16 minutes')").bind(Uuid::now_v7()).bind(login.user_id.0).bind(hash).execute(&pool).await.unwrap();
    let auth = Arc::new(auth);
    let proof = auth
        .confirm_deletion(caller(&login), password("correct-password"))
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    auth.delete_account_in(&mut tx, proof).await.unwrap();
    let deadlocks = deadlock_count(&pool).await;
    let task = tokio::spawn({
        let auth = auth.clone();
        async move {
            auth.confirm_password_reset(
                "alice@example.com",
                "123456",
                password("replacement-password"),
            )
            .await
        }
    });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;
    tx.commit().await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(30), task)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    assert!(!user_live(&pool, login.user_id).await);
    assert_eq!(active_sessions(&pool, login.user_id).await, 0);
    assert_eq!(deadlock_count(&pool).await, deadlocks);
}

#[tokio::test]
async fn opponents_that_write_first_serialize_with_deletion() {
    use common::races::{hold_advisory, pause_after};
    use relay_domain::{ClientMessageId, ConversationId, EventSeq};
    use relay_server::{
        infrastructure::postgres::ports::{PgMessagingPorts, PgReceiptsPorts},
        modules::{
            auth::EmailCode,
            messaging::{ContentType, MessageBody, MessagingService, SendCommand},
            receipts::ReceiptsService,
        },
    };
    use std::{sync::Arc, time::Duration};

    for opponent in ["send", "login", "refresh", "reset", "receipt"] {
        let (_container, pool, auth, login) = setup().await;
        let auth = Arc::new(auth);
        let peer = UserId(Uuid::now_v7());
        let peer_device = DeviceId(Uuid::now_v7());
        let chat = ConversationId(Uuid::now_v7());
        sqlx::query("INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1, 'bob', 'bob@example.com', 'hash', now())").bind(peer.0).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'android')")
            .bind(peer_device.0)
            .bind(peer.0)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO conversations (id, kind, direct_key) VALUES ($1, 'direct', 'race')",
        )
        .bind(chat.0)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO conversation_counters (conversation_id) VALUES ($1)")
            .bind(chat.0)
            .execute(&pool)
            .await
            .unwrap();
        for user in [peer, login.user_id] {
            sqlx::query(
                "INSERT INTO conversation_members (conversation_id, user_id) VALUES ($1, $2)",
            )
            .bind(chat.0)
            .bind(user.0)
            .execute(&pool)
            .await
            .unwrap();
        }
        let messaging = Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone())));
        let receipts = Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone())));
        let command = || SendCommand {
            conversation_id: chat,
            client_message_id: ClientMessageId(Uuid::now_v7()),
            content_type: ContentType::TextPlain,
            body: MessageBody::new("hello".into()).unwrap(),
        };
        if opponent == "receipt" {
            messaging
                .send(login.user_id, login.device_id, command())
                .await
                .unwrap();
        }
        if opponent == "reset" {
            let hash = PasswordHasherPool::new(2)
                .hash_code(&EmailCode::parse("123456").unwrap())
                .await
                .unwrap();
            sqlx::query("INSERT INTO email_codes (id, user_id, purpose, code_hash, expires_at) VALUES ($1, $2, 'reset_password', $3, now() + interval '15 minutes')").bind(Uuid::now_v7()).bind(login.user_id.0).bind(hash).execute(&pool).await.unwrap();
        }
        let proof = auth
            .confirm_deletion(caller(&login), password("correct-password"))
            .await
            .unwrap();
        let (write, table, condition) = match opponent {
            "send" => ("INSERT", "messages", "true".to_string()),
            "login" => (
                "INSERT",
                "devices",
                format!("NEW.user_id = '{}'::uuid", login.user_id.0),
            ),
            "refresh" => (
                "UPDATE",
                "sessions",
                format!("NEW.id = '{}'::uuid", login.session_id.0),
            ),
            "reset" => (
                "UPDATE",
                "email_codes",
                format!("NEW.user_id = '{}'::uuid", login.user_id.0),
            ),
            _ => (
                "UPDATE",
                "user_event_counters",
                format!("NEW.user_id = '{}'::uuid", login.user_id.0),
            ),
        };
        pause_after(&pool, write, table, &condition).await;
        let blocker = hold_advisory(&pool).await;
        let deadlocks = deadlock_count(&pool).await;
        let task = tokio::spawn({
            let auth = auth.clone();
            let messaging = messaging.clone();
            let receipts = receipts.clone();
            let token = login.refresh_token.clone();
            let command = command();
            async move {
                match opponent {
                    "send" => messaging.send(peer, peer_device, command).await.is_ok(),
                    "login" => auth
                        .login(
                            Handle::parse("alice").unwrap(),
                            password("correct-password"),
                            Platform::Ios,
                            None,
                        )
                        .await
                        .is_ok(),
                    "refresh" => auth.refresh(&token).await.is_ok(),
                    "reset" => auth
                        .confirm_password_reset(
                            "alice@example.com",
                            "123456",
                            password("replacement-password"),
                        )
                        .await
                        .is_ok(),
                    _ => receipts
                        .ack_cursor(peer, peer_device, EventSeq(1))
                        .await
                        .is_ok(),
                }
            }
        });
        wait_for_wait_event_count(&pool, "advisory", 1).await;
        let deletion = tokio::spawn({
            let pool = pool.clone();
            let auth = auth.clone();
            async move {
                let mut tx = pool.begin().await.unwrap();
                let result = auth.delete_account_in(&mut tx, proof).await;
                if result.is_ok() {
                    tx.commit().await.unwrap();
                } else {
                    tx.rollback().await.unwrap();
                }
                result
            }
        });
        wait_for_wait_event_count(&pool, "transactionid", 1).await;
        blocker.commit().await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_secs(30), task)
                .await
                .unwrap()
                .unwrap(),
            "{opponent}"
        );
        let result = tokio::time::timeout(Duration::from_secs(30), deletion)
            .await
            .unwrap()
            .unwrap();
        if opponent == "reset" {
            assert!(matches!(result, Err(AuthServiceError::Unauthorized)));
            let renewed = auth
                .login(
                    Handle::parse("alice").unwrap(),
                    password("replacement-password"),
                    Platform::Ios,
                    None,
                )
                .await
                .unwrap();
            let proof = auth
                .confirm_deletion(caller(&renewed), password("replacement-password"))
                .await
                .unwrap();
            let mut tx = pool.begin().await.unwrap();
            auth.delete_account_in(&mut tx, proof).await.unwrap();
            tx.commit().await.unwrap();
        } else {
            result.unwrap();
        }
        assert!(!user_live(&pool, login.user_id).await, "{opponent}");
        assert!(
            auth.login(
                Handle::parse("alice").unwrap(),
                password("correct-password"),
                Platform::Ios,
                None
            )
            .await
            .is_err()
        );
        assert!(auth.refresh(&login.refresh_token).await.is_err());
        assert!(messaging.send(peer, peer_device, command()).await.is_err());
        assert_eq!(active_sessions(&pool, login.user_id).await, 0, "{opponent}");
        let devices: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM devices WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(login.user_id.0)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(devices, 0, "{opponent}");
        if opponent == "send" || opponent == "receipt" {
            let messages: i64 =
                sqlx::query_scalar("SELECT count(*) FROM messages WHERE conversation_id = $1")
                    .bind(chat.0)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(messages, 1, "{opponent}");
        }
        if opponent == "receipt" {
            let events: i64 = sqlx::query_scalar("SELECT count(*) FROM user_events WHERE user_id = $1 AND event_type = 'message.delivered'").bind(login.user_id.0).fetch_one(&pool).await.unwrap();
            assert_eq!(events, 1);
        }
        assert_eq!(deadlock_count(&pool).await, deadlocks, "{opponent}");
    }
}

#[tokio::test]
async fn removal_serializes_with_refresh_and_deleted_users_ack() {
    use relay_domain::EventSeq;
    use relay_server::{
        infrastructure::postgres::{
            auth::PgSessionRepository, devices::PgDeviceRepository, messaging::PgMessageRepository,
            ports::PgReceiptsPorts, push_attempts::PgRemovalPushAttempts, users::PgUserRepository,
        },
        modules::{deletion::remove_access_in, receipts::ReceiptsService},
    };
    use std::{sync::Arc, time::Duration};
    let (_container, pool, auth, login) = setup().await;
    common::delete_user(&pool, login.user_id).await.unwrap();
    let deadlocks = deadlock_count(&pool).await;
    let users = PgUserRepository::new(pool.clone());
    let devices = PgDeviceRepository::new(pool.clone());
    let sessions = PgSessionRepository::new(pool.clone());
    let mut tx = pool.begin().await.unwrap();
    assert!(
        !remove_access_in(
            &mut tx,
            login.user_id,
            time::OffsetDateTime::now_utc(),
            &users,
            &devices,
            &sessions,
            &PgMessageRepository,
            &PgRemovalPushAttempts
        )
        .await
        .unwrap()
    );
    let receipts = ReceiptsService::new(PgReceiptsPorts::new(pool.clone()));
    let user = login.user_id;
    let device = login.device_id;
    let ack = tokio::spawn(async move { receipts.ack_cursor(user, device, EventSeq(0)).await });
    wait_for_wait_event_count(&pool, "transactionid", 1).await;
    let auth = Arc::new(auth);
    let token = login.refresh_token.clone();
    let refresh = tokio::spawn(async move { auth.refresh(&token).await });
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE wait_event_type='Lock' AND datname=current_database()").fetch_one(&pool).await.unwrap();
            if count >= 2 { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    tx.commit().await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(30), ack)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    assert!(
        tokio::time::timeout(Duration::from_secs(30), refresh)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    assert_eq!(active_sessions(&pool, user).await, 0);
    let mut tx = pool.begin().await.unwrap();
    assert!(
        !relay_server::modules::deletion::remove_events_in(
            &mut tx,
            user,
            100,
            &users,
            &postgres::sync::PgSyncRepository,
            &postgres::outbox::PgOutboxWriter
        )
        .await
        .unwrap()
    );
    tx.commit().await.unwrap();
    let left: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM user_event_counters WHERE user_id=$1)+(SELECT count(*) FROM user_events WHERE user_id=$1)+(SELECT count(*) FROM outbox_events WHERE user_id=$1)").bind(user.0).fetch_one(&pool).await.unwrap();
    assert_eq!(left, 0);
    assert_eq!(deadlock_count(&pool).await, deadlocks);
}

#[tokio::test]
async fn receipt_after_event_removal_does_not_recreate_deleted_users_counter() {
    use relay_domain::{ClientMessageId, ConversationId, EventSeq};
    use relay_server::{
        infrastructure::postgres::{
            outbox::PgOutboxWriter,
            ports::{PgMessagingPorts, PgReceiptsPorts},
            sync::PgSyncRepository,
            users::PgUserRepository,
        },
        modules::{
            deletion::remove_events_in,
            messaging::{ContentType, MessageBody, MessagingService, SendCommand},
            receipts::ReceiptsService,
        },
    };
    for receipt_first in [true, false] {
        let (_container, pool, _auth, login) = setup().await;
        let peer = UserId(Uuid::now_v7());
        let peer_device = DeviceId(Uuid::now_v7());
        let chat = ConversationId(Uuid::now_v7());
        sqlx::query("INSERT INTO users (id,handle,email,password_hash) VALUES ($1,'bobby','bob@example.com','hash')").bind(peer.0).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO devices (id,user_id,platform) VALUES ($1,$2,'ios')")
            .bind(peer_device.0)
            .bind(peer.0)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO conversations (id,kind,direct_key) VALUES ($1,'direct',$2)")
            .bind(chat.0)
            .bind(chat.0.to_string())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO conversation_counters (conversation_id) VALUES ($1)")
            .bind(chat.0)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO conversation_members (conversation_id,user_id) VALUES ($1,$2),($1,$3)",
        )
        .bind(chat.0)
        .bind(login.user_id.0)
        .bind(peer.0)
        .execute(&pool)
        .await
        .unwrap();
        MessagingService::new(PgMessagingPorts::new(pool.clone()))
            .send(
                login.user_id,
                login.device_id,
                SendCommand {
                    conversation_id: chat,
                    client_message_id: ClientMessageId(Uuid::now_v7()),
                    content_type: ContentType::TextPlain,
                    body: MessageBody::new("hello".into()).unwrap(),
                },
            )
            .await
            .unwrap();
        common::delete_user(&pool, login.user_id).await.unwrap();
        let deadlocks = deadlock_count(&pool).await;
        if receipt_first {
            common::races::pause_after(
                &pool,
                "UPDATE",
                "user_event_counters",
                &format!("NEW.user_id = '{}'::uuid", login.user_id.0),
            )
            .await;
            let blocker = common::races::hold_advisory(&pool).await;
            let receipts = ReceiptsService::new(PgReceiptsPorts::new(pool.clone()));
            let ack =
                tokio::spawn(
                    async move { receipts.ack_cursor(peer, peer_device, EventSeq(1)).await },
                );
            common::races::wait_for_wait_event_count(&pool, "advisory", 1).await;
            let removal_pool = pool.clone();
            let user = login.user_id;
            let removal = async {
                let mut tx: postgres::PgTx = removal_pool.begin().await.unwrap();
                let users = PgUserRepository::new(removal_pool.clone());
                assert!(
                    !remove_events_in(
                        &mut tx,
                        user,
                        100,
                        &users,
                        &PgSyncRepository,
                        &PgOutboxWriter
                    )
                    .await
                    .unwrap()
                );
                tx.commit().await.unwrap();
            };
            let release = async {
                wait_for_wait_event_count(&pool, "transactionid", 1).await;
                blocker.commit().await.unwrap();
            };
            tokio::join!(removal, release);
            ack.await.unwrap().unwrap();
        } else {
            let mut tx = pool.begin().await.unwrap();
            assert!(
                !remove_events_in(
                    &mut tx,
                    login.user_id,
                    100,
                    &PgUserRepository::new(pool.clone()),
                    &PgSyncRepository,
                    &PgOutboxWriter
                )
                .await
                .unwrap()
            );
            let receipts = ReceiptsService::new(PgReceiptsPorts::new(pool.clone()));
            let ack =
                tokio::spawn(
                    async move { receipts.ack_cursor(peer, peer_device, EventSeq(1)).await },
                );
            wait_for_wait_event_count(&pool, "transactionid", 1).await;
            tx.commit().await.unwrap();
            ack.await.unwrap().unwrap();
        }
        let remaining: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM user_events WHERE user_id=$1) + (SELECT count(*) FROM user_event_counters WHERE user_id=$1) + (SELECT count(*) FROM outbox_events WHERE user_id=$1)")
        .bind(login.user_id.0).fetch_one(&pool).await.unwrap();
        assert_eq!(remaining, 0);
        assert_eq!(deadlock_count(&pool).await, deadlocks);
    }
}

#[tokio::test]
async fn refresh_and_ack_already_waiting_on_device_finish_before_access_removal() {
    use relay_domain::EventSeq;
    use relay_server::{
        infrastructure::postgres::{
            auth::PgSessionRepository, devices::PgDeviceRepository, messaging::PgMessageRepository,
            outbox::PgOutboxWriter, ports::PgReceiptsPorts, push_attempts::PgRemovalPushAttempts,
            sync::PgSyncRepository, users::PgUserRepository,
        },
        modules::{
            deletion::{remove_access_in, remove_events_in},
            receipts::ReceiptsService,
        },
    };
    use std::time::Duration;
    for refresh_first in [true, false] {
        let (_container, pool, auth, login) = setup().await;
        common::delete_user(&pool, login.user_id).await.unwrap();
        let deadlocks = deadlock_count(&pool).await;
        let mut held = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM devices WHERE id=$1 FOR UPDATE")
            .bind(login.device_id.0)
            .fetch_one(&mut *held)
            .await
            .unwrap();
        let user = login.user_id;
        let device = login.device_id;
        let token = login.refresh_token.clone();
        let receipts = ReceiptsService::new(PgReceiptsPorts::new(pool.clone()));
        let opponent = tokio::spawn(async move {
            if refresh_first {
                auth.refresh(&token).await.is_err()
            } else {
                receipts
                    .ack_cursor(user, device, EventSeq(0))
                    .await
                    .is_err()
            }
        });
        wait_for_wait_event_count(&pool, "transactionid", 1).await;
        let removal_pool = pool.clone();
        let removal = async {
            let mut tx: postgres::PgTx = removal_pool.begin().await.unwrap();
            let users = PgUserRepository::new(removal_pool.clone());
            let devices = PgDeviceRepository::new(removal_pool.clone());
            let sessions = PgSessionRepository::new(removal_pool.clone());
            assert!(
                !remove_access_in(
                    &mut tx,
                    user,
                    time::OffsetDateTime::now_utc(),
                    &users,
                    &devices,
                    &sessions,
                    &PgMessageRepository,
                    &PgRemovalPushAttempts
                )
                .await
                .unwrap()
            );
            tx.commit().await.unwrap();
        };
        let release = async {
            tokio::time::timeout(Duration::from_secs(30), async {
                loop {
                    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE wait_event_type='Lock' AND datname=current_database()").fetch_one(&pool).await.unwrap();
                    if count >= 2 { break; }
                    tokio::task::yield_now().await;
                }
            }).await.unwrap();
            held.commit().await.unwrap();
        };
        tokio::join!(removal, release);
        assert!(opponent.await.unwrap());
        let mut tx = pool.begin().await.unwrap();
        assert!(
            !remove_events_in(
                &mut tx,
                user,
                100,
                &PgUserRepository::new(pool.clone()),
                &PgSyncRepository,
                &PgOutboxWriter
            )
            .await
            .unwrap()
        );
        tx.commit().await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM user_event_counters WHERE user_id=$1)+(SELECT count(*) FROM user_events WHERE user_id=$1)+(SELECT count(*) FROM outbox_events WHERE user_id=$1)").bind(user.0).fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0);
        assert_eq!(deadlock_count(&pool).await, deadlocks);
    }
}

#[tokio::test]
async fn read_receipt_and_event_removal_overlap_in_both_orders() {
    use relay_domain::{ClientMessageId, ConversationId, SequenceNumber};
    use relay_server::{
        infrastructure::postgres::{
            outbox::PgOutboxWriter,
            ports::{PgMessagingPorts, PgReceiptsPorts},
            sync::PgSyncRepository,
            users::PgUserRepository,
        },
        modules::{
            deletion::remove_events_in,
            messaging::{ContentType, MessageBody, MessagingService, SendCommand},
            receipts::ReceiptsService,
        },
    };
    for receipt_first in [true, false] {
        let (_container, pool, _auth, login) = setup().await;
        let peer = UserId(Uuid::now_v7());
        let peer_device = DeviceId(Uuid::now_v7());
        let chat = ConversationId(Uuid::now_v7());
        sqlx::query("INSERT INTO users (id,handle,email,password_hash) VALUES ($1,'bobby','bob@example.com','hash')").bind(peer.0).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO devices (id,user_id,platform) VALUES ($1,$2,'ios')")
            .bind(peer_device.0)
            .bind(peer.0)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO conversations (id,kind,direct_key) VALUES ($1,'direct',$2)")
            .bind(chat.0)
            .bind(chat.0.to_string())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO conversation_counters (conversation_id) VALUES ($1)")
            .bind(chat.0)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO conversation_members (conversation_id,user_id) VALUES ($1,$2),($1,$3)",
        )
        .bind(chat.0)
        .bind(login.user_id.0)
        .bind(peer.0)
        .execute(&pool)
        .await
        .unwrap();
        MessagingService::new(PgMessagingPorts::new(pool.clone()))
            .send(
                login.user_id,
                login.device_id,
                SendCommand {
                    conversation_id: chat,
                    client_message_id: ClientMessageId(Uuid::now_v7()),
                    content_type: ContentType::TextPlain,
                    body: MessageBody::new("hello".into()).unwrap(),
                },
            )
            .await
            .unwrap();
        common::delete_user(&pool, login.user_id).await.unwrap();
        let deadlocks = deadlock_count(&pool).await;
        if receipt_first {
            common::races::pause_after(
                &pool,
                "UPDATE",
                "user_event_counters",
                &format!("NEW.user_id = '{}'::uuid", login.user_id.0),
            )
            .await;
            let blocker = common::races::hold_advisory(&pool).await;
            let receipts = ReceiptsService::new(PgReceiptsPorts::new(pool.clone()));
            let ack = tokio::spawn(async move {
                receipts
                    .mark_read(peer, peer_device, chat, SequenceNumber(1))
                    .await
            });
            common::races::wait_for_wait_event_count(&pool, "advisory", 1).await;
            let removal_pool = pool.clone();
            let user = login.user_id;
            let removal = async {
                let mut tx: postgres::PgTx = removal_pool.begin().await.unwrap();
                let users = PgUserRepository::new(removal_pool.clone());
                assert!(
                    !remove_events_in(
                        &mut tx,
                        user,
                        100,
                        &users,
                        &PgSyncRepository,
                        &PgOutboxWriter
                    )
                    .await
                    .unwrap()
                );
                tx.commit().await.unwrap();
            };
            let release = async {
                wait_for_wait_event_count(&pool, "transactionid", 1).await;
                blocker.commit().await.unwrap();
            };
            tokio::join!(removal, release);
            ack.await.unwrap().unwrap();
        } else {
            let mut tx = pool.begin().await.unwrap();
            assert!(
                !remove_events_in(
                    &mut tx,
                    login.user_id,
                    100,
                    &PgUserRepository::new(pool.clone()),
                    &PgSyncRepository,
                    &PgOutboxWriter
                )
                .await
                .unwrap()
            );
            let receipts = ReceiptsService::new(PgReceiptsPorts::new(pool.clone()));
            let ack = tokio::spawn(async move {
                receipts
                    .mark_read(peer, peer_device, chat, SequenceNumber(1))
                    .await
            });
            wait_for_wait_event_count(&pool, "transactionid", 1).await;
            tx.commit().await.unwrap();
            ack.await.unwrap().unwrap();
        }
        let remaining: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM user_events WHERE user_id=$1) + (SELECT count(*) FROM user_event_counters WHERE user_id=$1) + (SELECT count(*) FROM outbox_events WHERE user_id=$1)")
        .bind(login.user_id.0).fetch_one(&pool).await.unwrap();
        assert_eq!(remaining, 0);
        let position: i64 = sqlx::query_scalar("SELECT last_read_sequence FROM conversation_members WHERE conversation_id=$1 AND user_id=$2")
            .bind(chat.0).bind(peer.0).fetch_one(&pool).await.unwrap();
        assert_eq!(position, 1);
        assert_eq!(deadlock_count(&pool).await, deadlocks);
    }
}

#[tokio::test]
async fn access_removal_refuses_waiting_refresh_and_ack() {
    use relay_domain::EventSeq;
    use relay_server::{
        infrastructure::postgres::{
            auth::PgSessionRepository, devices::PgDeviceRepository, messaging::PgMessageRepository,
            ports::PgReceiptsPorts, push_attempts::PgRemovalPushAttempts, users::PgUserRepository,
        },
        modules::{
            deletion::remove_access_in,
            devices::InactiveCause,
            receipts::{ReceiptsError, ReceiptsService},
        },
    };
    for refresh in [true, false] {
        let (_container, pool, auth, login) = setup().await;
        common::delete_user(&pool, login.user_id).await.unwrap();
        let deadlocks = deadlock_count(&pool).await;
        common::races::pause_after(
            &pool,
            "DELETE",
            "sessions",
            &format!("OLD.id = '{}'::uuid", login.session_id.0),
        )
        .await;
        let blocker = common::races::hold_advisory(&pool).await;
        let user = login.user_id;
        let device = login.device_id;
        let removal_pool = pool.clone();
        let removal = async move {
            let mut tx: postgres::PgTx = removal_pool.begin().await.unwrap();
            assert!(
                !remove_access_in(
                    &mut tx,
                    user,
                    time::OffsetDateTime::now_utc(),
                    &PgUserRepository::new(removal_pool.clone()),
                    &PgDeviceRepository::new(removal_pool.clone()),
                    &PgSessionRepository::new(removal_pool.clone()),
                    &PgMessageRepository,
                    &PgRemovalPushAttempts,
                )
                .await
                .unwrap()
            );
            tx.commit().await.unwrap();
        };
        let opponent = async {
            wait_for_wait_event_count(&pool, "advisory", 1).await;
            let token = login.refresh_token.clone();
            let receipts = ReceiptsService::new(PgReceiptsPorts::new(pool.clone()));
            let opponent = tokio::spawn(async move {
                if refresh {
                    assert!(matches!(
                        auth.refresh(&token).await,
                        Err(AuthServiceError::Unauthorized)
                    ));
                } else {
                    assert!(matches!(
                        receipts.ack_cursor(user, device, EventSeq(0)).await,
                        Err(ReceiptsError::Inactive(InactiveCause::UserDeleted))
                    ));
                }
            });
            wait_for_wait_event_count(&pool, "transactionid", 1).await;
            blocker.commit().await.unwrap();
            opponent.await.unwrap();
        };
        tokio::join!(removal, opponent);
        let left: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM devices WHERE id=$1) + (SELECT count(*) FROM sessions WHERE id=$2)")
            .bind(device.0).bind(login.session_id.0).fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0);
        assert_eq!(deadlock_count(&pool).await, deadlocks);
    }
}

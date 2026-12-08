#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{DeviceId, SessionId, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork, auth::PgDeviceSessionRevoker, ports::PgAuthPorts,
    },
    modules::{
        auth::{
            AuthService, AuthServiceError, PasswordHasherPool, SessionKicker, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        devices::{DeviceSessionRevoker, Platform},
        uow::UnitOfWork,
        users::{Email, Handle, Password},
    },
};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use time::OffsetDateTime;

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
    fn last_token(&self) -> String {
        self.messages
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .text_body
            .split("token=")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    }
}

#[derive(Clone, Default)]
struct RecordingKicker {
    sessions: Arc<Mutex<Vec<SessionId>>>,
    users: Arc<Mutex<Vec<UserId>>>,
}

impl SessionKicker for RecordingKicker {
    fn kick_session(&self, session_id: SessionId) {
        self.sessions.lock().unwrap().push(session_id);
    }

    fn kick_device(&self, _: DeviceId) {}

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
) -> AuthService<PgAuthPorts<RecordingEmailSender, RecordingKicker>> {
    let ports = PgAuthPorts::new(pool, sender.clone(), kicker.clone());
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("k1".into(), vec![("k1".into(), pair.secret)]).unwrap();
    AuthService::new(
        ports,
        PasswordHasherPool::new(2),
        keys,
        "https://relay.example".into(),
    )
}

fn password(value: &str) -> Password {
    Password::parse(value).unwrap()
}

fn handle(value: &str) -> Handle {
    Handle::parse(value).unwrap()
}

#[tokio::test]
async fn pg_auth_ports_register_verify_login_refresh_reuse_logout_and_reset() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let service = service(pool, &sender, &kicker);
    let pass = password("correct horse battery");

    service
        .register(
            handle("alice"),
            Email::parse("alice@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
    service.verify_email(&sender.last_token()).await.unwrap();

    let first = service
        .login(handle("alice"), pass.clone(), Platform::Android, None)
        .await
        .unwrap();
    let refreshed = service.refresh(&first.refresh_token).await.unwrap();
    assert!(
        matches!(
            service.refresh(&first.refresh_token).await,
            Err(AuthServiceError::TokenReused)
        ),
        "reusing a rotated token must report token_reused"
    );
    assert!(
        matches!(
            service.refresh(&refreshed.refresh_token).await,
            Err(AuthServiceError::Unauthorized)
        ),
        "reuse must revoke the whole token family"
    );

    let second = service
        .login(handle("alice"), pass.clone(), Platform::Android, None)
        .await
        .unwrap();
    let caller = service
        .authenticate_bearer(&second.access_token)
        .await
        .unwrap();
    service.logout(caller).await.unwrap();
    assert!(
        kicker.sessions.lock().unwrap().contains(&second.session_id),
        "logout must kick the live session"
    );
    assert!(matches!(
        service.authenticate_bearer(&second.access_token).await,
        Err(AuthServiceError::Unauthorized)
    ));

    service
        .request_password_reset("alice@example.com")
        .await
        .unwrap();
    service
        .confirm_password_reset(&sender.last_token(), password("new valid password"))
        .await
        .unwrap();
    assert!(
        kicker.users.lock().unwrap().contains(&second.user_id),
        "password reset must kick all of the user's connections"
    );
    assert!(matches!(
        service.refresh(&second.refresh_token).await,
        Err(AuthServiceError::Unauthorized)
    ));
}

#[tokio::test]
async fn pg_device_session_revoker_revokes_all_sessions_of_the_device() {
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let kicker = RecordingKicker::default();
    let service = service(pool.clone(), &sender, &kicker);
    let pass = password("correct horse battery");

    service
        .register(
            handle("bob"),
            Email::parse("bob@example.com").unwrap(),
            pass.clone(),
        )
        .await
        .unwrap();
    service.verify_email(&sender.last_token()).await.unwrap();
    let login = service
        .login(handle("bob"), pass, Platform::Ios, None)
        .await
        .unwrap();

    let uow = PgUnitOfWork::new(pool);
    let mut tx = uow.begin().await.unwrap();
    PgDeviceSessionRevoker
        .revoke_by_device(&mut tx, login.device_id, OffsetDateTime::now_utc())
        .await
        .unwrap();
    uow.commit(tx).await.unwrap();

    assert!(matches!(
        service.refresh(&login.refresh_token).await,
        Err(AuthServiceError::Unauthorized)
    ));
}

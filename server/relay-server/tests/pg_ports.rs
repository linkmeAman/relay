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
struct RecordingKicker {
    sessions: Arc<Mutex<Vec<SessionId>>>,
    users: Arc<Mutex<Vec<UserId>>>,
}

impl SessionKicker for RecordingKicker {
    fn kick_session(&self, session_id: SessionId) {
        self.sessions.lock().unwrap().push(session_id);
    }

    fn kick_family(&self, _: relay_server::modules::auth::SessionFamily) {}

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

fn service<K: SessionKicker + Clone + 'static>(
    pool: PgPool,
    sender: &RecordingEmailSender,
    kicker: &K,
) -> AuthService<PgAuthPorts<RecordingEmailSender, K>> {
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
async fn refresh_token_storage_and_expiry() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use relay_server::{
        infrastructure::postgres::auth::PgSessionRepository,
        modules::auth::{hash_token, ports::SessionRepository},
    };
    use time::Duration;
    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let service = service(pool.clone(), &sender, &RecordingKicker::default());
    service
        .register(
            handle("alice"),
            Email::parse("alice@example.com").unwrap(),
            password("valid password"),
        )
        .await
        .unwrap();
    service.flush_email().await;
    service
        .verify_email(
            "alice@example.com",
            &sender.last_verify_code(),
            "valid password",
            None,
        )
        .await
        .unwrap();
    let login = service
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Ios,
            None,
        )
        .await
        .unwrap();
    let rotated = service.refresh(&login.refresh_token).await.unwrap();
    assert!(login.refresh_token != rotated.refresh_token);
    for raw in [&login.refresh_token, &rotated.refresh_token] {
        assert_eq!(URL_SAFE_NO_PAD.decode(raw).unwrap().len(), 32);
        let hash = hash_token(raw);
        let (id, stored, created, expires): (uuid::Uuid, Vec<u8>, OffsetDateTime, OffsetDateTime) =
            sqlx::query_as("SELECT id, refresh_token_hash, created_at, expires_at FROM sessions WHERE refresh_token_hash = $1")
                .bind(hash.as_slice()).fetch_one(&pool).await.unwrap();
        assert!(stored == hash);
        assert!(stored != raw.as_bytes());
        assert_eq!(expires - created, Duration::days(30));
        let repo = PgSessionRepository::new(pool.clone());
        assert!(
            repo.is_active(SessionId(id), expires - Duration::seconds(1))
                .await
                .unwrap()
        );
        assert!(!repo.is_active(SessionId(id), expires).await.unwrap());
    }
}

#[tokio::test]
async fn device_list_and_revoke() {
    use relay_server::transport::{
        http::{self, state::AppState},
        ws::{
            self, ConnectionIdentity, ConnectionRegistry, FrameSink, FrameSource, InboundHandler,
            WsFrame, kicker::RegistryKicker,
        },
    };
    use std::{io, net::SocketAddr, time::Duration};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        sync::mpsc,
        task::JoinSet,
    };
    use tokio_util::sync::CancellationToken;

    struct Idle;
    impl FrameSource for Idle {
        async fn next(&mut self) -> io::Result<Option<WsFrame>> {
            std::future::pending().await
        }
    }
    impl InboundHandler for Idle {
        async fn handle(&mut self, _: String) -> io::Result<Option<WsFrame>> {
            Ok(None)
        }
        async fn catch_up(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    struct Sink(mpsc::Sender<WsFrame>);
    impl FrameSink for Sink {
        async fn send(&mut self, frame: WsFrame) -> io::Result<()> {
            self.0.send(frame).await.map_err(io::Error::other)
        }
        async fn close(&mut self, code: relay_protocol::CloseCode) -> io::Result<()> {
            self.send(WsFrame::Close(Some(code.as_u16()))).await
        }
    }
    async fn request(address: SocketAddr, token: &str, method: &str, path: &str) -> (u16, String) {
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let wire = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(wire.as_bytes()).await.unwrap();
        let mut response = String::new();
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

    let (_container, pool) = setup_db().await;
    let sender = RecordingEmailSender::default();
    let registry = ConnectionRegistry::default();
    let auth = Arc::new(service(
        pool.clone(),
        &sender,
        &RegistryKicker::new(registry.clone()),
    ));
    auth.register(
        handle("alice"),
        Email::parse("alice@example.com").unwrap(),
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
    let caller = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Ios,
            None,
        )
        .await
        .unwrap();
    let target = auth
        .login(
            handle("alice"),
            password("valid password"),
            Platform::Android,
            None,
        )
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let drain = CancellationToken::new();
    let server = tokio::spawn(http::serve(
        listener,
        http::router(AppState::new(auth.clone())),
        drain.clone(),
    ));
    let (status, body) = request(address, &caller.access_token, "GET", "/v1/devices").await;
    assert_eq!(status, 200);
    let devices: relay_protocol::http::DeviceListResponse = serde_json::from_str(&body).unwrap();
    assert_eq!(devices.devices.len(), 2);
    assert!(
        devices
            .devices
            .iter()
            .any(|d| d.id == target.device_id && !d.current)
    );
    assert!(
        devices
            .devices
            .iter()
            .any(|d| d.id == caller.device_id && d.current)
    );
    let mut tasks = JoinSet::new();
    let (frames, mut output) = mpsc::channel(8);
    ws::spawn(
        &mut tasks,
        registry.clone(),
        ConnectionIdentity {
            user_id: target.user_id,
            device_id: target.device_id,
            session_id: target.session_id,
            family: None,
        },
        Idle,
        Sink(frames),
        Idle,
        drain.clone(),
    );
    let path = format!("/v1/devices/{}", target.device_id);
    let (status, _) = request(address, &caller.access_token, "DELETE", &path).await;
    assert_eq!(status, 204);
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(60), output.recv())
            .await
            .unwrap(),
        Some(WsFrame::Close(Some(4002)))
    );
    tasks.join_next().await.unwrap().unwrap().unwrap();
    assert!(registry.is_empty());
    assert!(matches!(
        auth.authenticate_bearer(&target.access_token).await,
        Err(AuthServiceError::Unauthorized)
    ));
    assert!(auth.authenticate_bearer(&caller.access_token).await.is_ok());
    let revoked: bool =
        sqlx::query_scalar("SELECT revoked_at IS NOT NULL FROM sessions WHERE id = $1")
            .bind(target.session_id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(revoked);
    let (status, body) = request(address, &caller.access_token, "GET", "/v1/devices").await;
    assert_eq!(status, 200);
    let devices: relay_protocol::http::DeviceListResponse = serde_json::from_str(&body).unwrap();
    assert_eq!(devices.devices.len(), 1);
    assert_eq!(devices.devices[0].id, caller.device_id);
    drain.cancel();
    tokio::time::timeout(Duration::from_secs(60), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    pool.close().await;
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
    service.flush_email().await;
    service
        .verify_email(
            "alice@example.com",
            &sender.last_verify_code(),
            "correct horse battery",
            None,
        )
        .await
        .unwrap();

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
    service.flush_email().await;
    service
        .confirm_password_reset(
            "alice@example.com",
            &sender.last_reset_code(),
            password("new valid password"),
        )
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
    service.flush_email().await;
    service
        .verify_email(
            "bob@example.com",
            &sender.last_verify_code(),
            "correct horse battery",
            None,
        )
        .await
        .unwrap();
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

#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Shared HTTP + PostgreSQL test fixture and helpers for contact-stops integration tests.

use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{DeviceId, SessionId, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository,
        messaging::PgMessageRepository, outbox::PgOutboxWriter, ports::PgAuthPorts,
        sync::PgSyncRepository, users::PgUserRepository,
    },
    modules::{
        auth::{
            ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, PasswordHasherPool, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
            hash_token,
        },
        conversations::{ContactStopsService, ConversationHttpService, ConversationsService},
        sync::SyncService,
        users::UserService,
    },
    transport::{
        http::{self, state::AppState},
        ws::{ConnectionRegistry, kicker::RegistryKicker},
    },
};
use serde_json::Value;
use sqlx::PgPool;
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use time::OffsetDateTime;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub struct UnusedEmail;
impl EmailSender for UnusedEmail {
    async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
        Err(EmailError::Delivery)
    }
}

#[derive(Clone, Default)]
pub struct LogBuffer(Arc<Mutex<Vec<u8>>>);
pub struct LogWriter(Arc<Mutex<Vec<u8>>>);
impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuffer {
    type Writer = LogWriter;
    fn make_writer(&'a self) -> LogWriter {
        LogWriter(self.0.clone())
    }
}
impl std::io::Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl LogBuffer {
    pub fn captured(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

pub struct ServerHandle {
    pub address: SocketAddr,
    cancel: CancellationToken,
    task: JoinHandle<std::io::Result<()>>,
}

impl ServerHandle {
    pub async fn stop(self) {
        self.cancel.cancel();
        self.task.await.unwrap().unwrap();
    }
}

pub type TestAuthPorts = PgAuthPorts<UnusedEmail, RegistryKicker>;

pub struct Fixture {
    _container: ContainerAsync<Postgres>,
    pub pool: PgPool,
    keys: TokenKeyring,
    pub stops: Arc<
        ContactStopsService<
            PgUnitOfWork,
            PgConversationRepository,
            PgUserRepository,
            PgSyncRepository,
            PgOutboxWriter,
        >,
    >,
    chats: Arc<
        ConversationHttpService<
            PgUnitOfWork,
            PgConversationRepository,
            UuidV7Generator,
            PgUserRepository,
            PgSyncRepository,
            PgOutboxWriter,
            PgMessageRepository,
        >,
    >,
    auth: Arc<AuthService<TestAuthPorts>>,
}

impl Fixture {
    pub async fn start() -> Self {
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
            DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone()))
                .unwrap();
        let pool = postgres::connect_pool(&config).await.unwrap();
        postgres::run_migrations(&pool).await.unwrap();

        let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
        let keys =
            TokenKeyring::new("test".into(), vec![("test".into(), pair.secret.clone())]).unwrap();
        let auth_keys =
            TokenKeyring::new("test".into(), vec![("test".into(), pair.secret)]).unwrap();
        let auth = Arc::new(AuthService::new(
            PgAuthPorts::new(
                pool.clone(),
                UnusedEmail,
                RegistryKicker::new(ConnectionRegistry::default()),
            ),
            PasswordHasherPool::new(2),
            auth_keys,
            "http://127.0.0.1".into(),
        ));
        let uow = PgUnitOfWork::new(pool.clone());
        let stops = Arc::new(ContactStopsService::new(
            uow.clone(),
            PgConversationRepository,
            UserService::new(PgUserRepository::new(pool.clone())),
            SyncService::new(uow.clone(), PgSyncRepository),
            PgOutboxWriter,
        ));
        let chats = Arc::new(ConversationHttpService::new(
            ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
            UserService::new(PgUserRepository::new(pool.clone())),
            SyncService::new(uow, PgSyncRepository),
            PgOutboxWriter,
            PgMessageRepository,
        ));
        Self {
            _container: container,
            pool,
            keys,
            stops,
            chats,
            auth,
        }
    }

    pub fn state(&self, contact_stops_enabled: bool) -> AppState<TestAuthPorts> {
        let mut state = AppState::new(self.auth.clone());
        state.contact_stops_enabled = contact_stops_enabled;
        state
    }

    pub async fn spawn_router(&self, router: axum::Router) -> ServerHandle {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let task = tokio::spawn(http::serve(listener, router, cancel.clone()));
        ServerHandle {
            address,
            cancel,
            task,
        }
    }

    pub async fn spawn_http(&self, contact_stops_enabled: bool) -> ServerHandle {
        let state = self.state(contact_stops_enabled);
        let app = http::router_with_conversations(state.clone(), self.chats.clone())
            .merge(http::contact_stops_router(state, self.stops.clone()));
        self.spawn_router(app).await
    }

    pub async fn user(&self, handle: &str) -> UserId {
        self.user_with_id(UserId(Uuid::now_v7()), handle).await
    }

    pub async fn user_with_id(&self, id: UserId, handle: &str) -> UserId {
        sqlx::query(
            "INSERT INTO users (id, handle, email, password_hash, email_verified_at)
             VALUES ($1, $2, $3, 'hash', now())",
        )
        .bind(id.0)
        .bind(handle)
        .bind(format!("{handle}@example.com"))
        .execute(&self.pool)
        .await
        .unwrap();
        id
    }

    pub async fn bearer(&self, user_id: UserId) -> (String, DeviceId) {
        let device_id = DeviceId(Uuid::now_v7());
        let session_id = SessionId(Uuid::now_v7());
        let now = OffsetDateTime::now_utc();
        sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
            .bind(device_id.0)
            .bind(user_id.0)
            .execute(&self.pool)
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
        .execute(&self.pool)
        .await
        .unwrap();
        let token = self
            .keys
            .issue(&AccessClaims {
                user_id,
                device_id,
                session_id,
                issued_at: now,
                expires_at: now + ACCESS_TOKEN_LIFETIME,
            })
            .unwrap();
        (token, device_id)
    }
}

pub async fn request(
    address: SocketAddr,
    token: Option<&str>,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, Value) {
    request_body(address, token, method, path, body, false, false).await
}

pub async fn request_body(
    address: SocketAddr,
    token: Option<&str>,
    method: &str,
    path: &str,
    body: &str,
    chunked: bool,
    oversized: bool,
) -> (u16, Value) {
    let id = path
        .strip_prefix("/v1/contacts/")
        .and_then(|p| p.strip_suffix("/block"))
        .map(str::to_owned);
    let authorization = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    let framing = if chunked {
        format!(
            "Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
            body.len()
        )
    } else {
        format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            if oversized { 2_097_153 } else { body.len() }
        )
    };
    let wire = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{authorization}Content-Type: application/json\r\n{framing}"
    );
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(if oversized {
                10
            } else {
                60
            })))
            .unwrap();
        stream.write_all(wire.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (headers, raw_body) = response.split_once("\r\n\r\n").unwrap();
        let status = headers.split_whitespace().nth(1).unwrap().parse().unwrap();
        if status == 429 {
            assert!(
                headers
                    .lines()
                    .any(|line| line.to_ascii_lowercase().starts_with("retry-after: "))
            );
        }
        if let Some(id) = id.filter(|id| Uuid::parse_str(id).is_ok()) {
            assert!(!raw_body.contains(&id));
        }
        let json_body: Value = serde_json::from_str(raw_body).unwrap_or(Value::Null);
        let code = match status {
            400 => Some("invalid_request"),
            401 => Some("unauthorized"),
            404 => Some("not_found"),
            429 => Some("rate_limited"),
            _ => None,
        };
        if let Some(code) = code {
            assert_eq!(json_body["code"], code);
        }
        (status, json_body)
    })
    .await
    .unwrap()
}

pub async fn get(address: SocketAddr, token: Option<&str>, path: &str) -> (u16, Value) {
    request(address, token, "GET", path, "").await
}

pub async fn block(address: SocketAddr, token: &str, target: UserId) -> u16 {
    request(
        address,
        Some(token),
        "PUT",
        &format!("/v1/contacts/{target}/block"),
        "",
    )
    .await
    .0
}

pub async fn unblock(address: SocketAddr, token: &str, target: UserId) -> u16 {
    request(
        address,
        Some(token),
        "DELETE",
        &format!("/v1/contacts/{target}/block"),
        "",
    )
    .await
    .0
}

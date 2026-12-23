#![allow(clippy::unwrap_used, clippy::expect_used)]
//! End-to-end proof that the SEC-001 redaction layer strips secrets from JSON logs.

use std::sync::{Arc, Mutex};

use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{ClientMessageId, UserId, UuidV7Generator};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::{
        outbox::{
            InProcessWakeBus,
            publisher::{AtomicOutboxMetrics, NoopPushPublisher, OutboxPublisher},
        },
        postgres::{
            self, PgUnitOfWork,
            conversations::PgConversationRepository,
            messaging::PgMessageRepository,
            outbox::{PgOutboxStore, PgOutboxWriter},
            ports::{PgAuthPorts, PgMessagingPorts, PgReceiptsPorts},
            sync::PgSyncRepository,
            users::PgUserRepository,
        },
    },
    modules::{
        auth::{
            AuthService, PasswordHasherPool, TokenKeyring,
            email::{EmailError, EmailSender, OutgoingEmail},
        },
        conversations::{ConversationApi, ConversationHttpService, ConversationsService},
        messaging::{ContentType, MessageBody, MessagingService, SendCommand},
        receipts::ReceiptsService,
        sync::SyncService,
        users::{Handle, Password, UserService},
    },
    telemetry::RedactingMakeWriter,
    transport::{
        http::{self, state::AppState},
        ws::{ConnectionRegistry, WsState, kicker::RegistryKicker},
    },
};

use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::fmt::MakeWriter;
use uuid::Uuid;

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

async fn insert_user(pool: &PgPool, handle: &str) -> UserId {
    let id = UserId(Uuid::now_v7());
    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1, $2, $3, 'hash', now())",
    )
    .bind(id.0)
    .bind(handle)
    .bind(format!("{handle}@example.com"))
    .execute(pool)
    .await
    .unwrap();
    id
}

#[tokio::test]
async fn telemetry_redaction_end_to_end() {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let db_url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.unwrap(),
        container.get_host_port_ipv4(5432).await.unwrap()
    );
    let db_config =
        DatabaseConfig::from_env(|k| (k == "RELAY_DATABASE_URL").then(|| db_url.clone())).unwrap();
    let pool = postgres::connect_pool(&db_config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();

    let bob = insert_user(&pool, "bob_red").await;

    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("ws-test".into(), vec![("ws-test".into(), pair.secret)]).unwrap();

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
    let password = "correct horse battery staple!";
    // Real service register (email send fails -> logged, but register succeeds).
    auth.register(
        Handle::parse("alice_red").unwrap(),
        relay_server::modules::users::Email::parse("alice_red@example.com").unwrap(),
        Password::parse(password).unwrap(),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE users SET email_verified_at = now() WHERE handle = 'alice_red'")
        .execute(&pool)
        .await
        .unwrap();
    let alice: (Uuid,) = sqlx::query_as("SELECT id FROM users WHERE handle = 'alice_red'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let alice = UserId(alice.0);

    let uow = PgUnitOfWork::new(pool.clone());
    let conversations = Arc::new(ConversationHttpService::new(
        ConversationsService::new(uow.clone(), PgConversationRepository, UuidV7Generator),
        UserService::new(PgUserRepository::new(pool.clone())),
        SyncService::new(uow.clone(), PgSyncRepository),
        PgOutboxWriter,
        PgMessageRepository,
    ));
    let conv = conversations
        .open_direct_by_handle(alice, Handle::parse("bob_red").unwrap())
        .await
        .unwrap()
        .0;

    let state = AppState::new(auth.clone());
    let messaging = Arc::new(MessagingService::new(PgMessagingPorts::new(pool.clone())));
    let sync = Arc::new(SyncService::new(uow, PgSyncRepository));
    let shutdown = CancellationToken::new();
    let wake_bus = Arc::new(InProcessWakeBus::default());
    let publisher = OutboxPublisher::new(
        PgOutboxStore::new(pool.clone()),
        Arc::clone(&wake_bus),
        NoopPushPublisher,
        Arc::new(AtomicOutboxMetrics::default()),
    );
    tokio::spawn(publisher.run(shutdown.clone()));
    let ws_state = WsState::new(
        messaging.clone(),
        sync,
        Arc::new(ReceiptsService::new(PgReceiptsPorts::new(pool.clone()))),
        Arc::clone(&wake_bus),
        registry,
        shutdown.clone(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(http::serve(
        listener,
        http::router_with_chat(state, conversations, ws_state),
        shutdown.clone(),
    ));

    let buf = Buf::default();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_writer(RedactingMakeWriter::new(buf.clone()))
        .finish();
    let dispatch = tracing::Dispatch::new(subscriber);
    let _guard = tracing::dispatcher::set_default(&dispatch);

    let body = "TOPSECRET-MESSAGE-BODY-42";

    // Real service code: login (password handled inside service) and message send.
    let login = auth
        .login(
            Handle::parse("alice_red").unwrap(),
            Password::parse(password).unwrap(),
            "ios".parse().unwrap(),
            None,
        )
        .await
        .unwrap();
    let access_token = login.access_token.clone();

    // A synthetic log line that includes secret-shaped values proves the layer redacts.
    tracing::info!(
        password = password,
        access_token = %access_token,
        authorization = %format!("Bearer {access_token}"),
        body = body,
        "telemetry_redaction_probe"
    );

    // Trigger an email-delivery-failed log from real service code (UnusedEmail).
    auth.request_password_reset("alice_red@example.com")
        .await
        .unwrap();

    let _accepted = messaging
        .send(
            alice,
            login.device_id,
            SendCommand {
                conversation_id: conv.id,
                client_message_id: ClientMessageId(Uuid::now_v7()),
                content_type: ContentType::parse("text/plain").unwrap(),
                body: MessageBody::new(body.to_owned()).unwrap(),
            },
        )
        .await
        .unwrap();

    drop(_guard);
    shutdown.cancel();
    let _ = login;
    let _ = bob;
    let _ = addr;

    let captured = String::from_utf8(buf.0.lock().expect("lock").clone()).unwrap();
    assert!(
        !captured.trim().is_empty(),
        "test must capture at least one log line"
    );
    assert!(!captured.contains(password), "password leaked to logs");
    assert!(
        !captured.contains(&access_token),
        "access token leaked to logs"
    );
    assert!(
        !captured.contains(&login.refresh_token),
        "refresh token leaked to logs"
    );
    assert!(!captured.contains(body), "message body leaked to logs");
    assert!(
        captured.contains("telemetry_redaction_probe"),
        "probe log missing"
    );
}

#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_server::transport::http;

use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn health_and_shutdown() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let token = CancellationToken::new();
    let task = tokio::spawn(http::serve(
        listener,
        axum::Router::new().route("/healthz", axum::routing::get(|| async { "ok" })),
        token.clone(),
    ));
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
    assert!(response.ends_with("\r\n\r\nok"), "{response}");
    token.cancel();
    tokio::time::timeout(Duration::from_secs(60), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

async fn readiness_status(pool: sqlx::PgPool) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let token = CancellationToken::new();
    let task = tokio::spawn(http::serve(
        listener,
        http::readiness_router(pool),
        token.clone(),
    ));
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /readyz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    token.cancel();
    task.await.unwrap().unwrap();
    response
}

#[tokio::test]
async fn readiness_accepts_postgres() {
    use testcontainers_modules::{
        postgres::Postgres,
        testcontainers::{ImageExt, runners::AsyncRunner},
    };
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let pool = sqlx::PgPool::connect(&format!(
        "postgres://postgres:postgres@{host}:{port}/postgres"
    ))
    .await
    .unwrap();
    let response = readiness_status(pool).await;
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
}

#[tokio::test]
async fn drain_marks_readiness_false_before_stopping_acceptance_and_closing_4010() {
    use std::sync::Arc;

    use futures_util::{SinkExt, StreamExt};
    use pasetors::{
        keys::{AsymmetricKeyPair, Generate},
        version4::V4,
    };
    use relay_domain::{DeviceId, SessionId, UserId, UuidV7Generator};
    use relay_server::{
        bootstrap,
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
                ACCESS_TOKEN_LIFETIME, AccessClaims, AuthService, PasswordHasherPool, TokenKeyring,
                email::{EmailError, EmailSender, OutgoingEmail},
                hash_token,
            },
            conversations::{ConversationHttpService, ConversationsService},
            messaging::MessagingService,
            receipts::ReceiptsService,
            sync::SyncService,
            users::UserService,
        },
        transport::{
            http::state::AppState,
            ws::{ConnectionRegistry, WsState, kicker::RegistryKicker},
        },
    };
    use testcontainers_modules::{
        postgres::Postgres,
        testcontainers::{ImageExt, runners::AsyncRunner},
    };
    use time::OffsetDateTime;
    use tokio::sync::Notify;
    use tokio_tungstenite::{
        connect_async,
        tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
    };
    use uuid::Uuid;

    struct UnusedEmail;
    impl EmailSender for UnusedEmail {
        async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
            Err(EmailError::Delivery)
        }
    }

    async fn get_readyz(addr: std::net::SocketAddr) -> String {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(b"GET /readyz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }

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

    let user = UserId(Uuid::now_v7());
    sqlx::query(
        "INSERT INTO users (id, handle, email, password_hash, email_verified_at) VALUES ($1, 'health_alice', 'health_alice@example.com', 'hash', now())",
    )
    .bind(user.0)
    .execute(&pool)
    .await
    .unwrap();
    let device = DeviceId(Uuid::now_v7());
    let session = SessionId(Uuid::now_v7());
    let now = OffsetDateTime::now_utc();
    sqlx::query("INSERT INTO devices (id, user_id, platform) VALUES ($1, $2, 'ios')")
        .bind(device.0)
        .bind(user.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, device_id, family_id, refresh_token_hash, expires_at) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(session.0)
    .bind(device.0)
    .bind(Uuid::now_v7())
    .bind(hash_token(&session.to_string()).as_slice())
    .bind(now + time::Duration::days(1))
    .execute(&pool)
    .await
    .unwrap();

    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("health".into(), vec![("health".into(), pair.secret)]).unwrap();
    let token_str = keys
        .issue(&AccessClaims {
            user_id: user,
            device_id: device,
            session_id: session,
            issued_at: now,
            expires_at: now + ACCESS_TOKEN_LIFETIME,
        })
        .unwrap();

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
    let ws_drain_token = CancellationToken::new();
    let accept_token = CancellationToken::new();
    let readiness = http::ReadinessState::new(pool.clone());
    let ws_state = WsState::new(
        messaging,
        sync,
        receipts,
        wake_bus,
        registry,
        ws_drain_token,
    );
    let router = http::router_with_chat(AppState::new(auth), conversations, ws_state.clone())
        .merge(http::readiness_router_with_state(readiness.clone()));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let trigger_drain = Arc::new(Notify::new());
    let entered_not_ready = Arc::new(Notify::new());
    let allow_stop_accept = Arc::new(Notify::new());
    let serve_task = tokio::spawn(bootstrap::serve_with_ordered_drain(
        listener,
        router,
        readiness,
        accept_token,
        ws_state,
        {
            let trigger_drain = Arc::clone(&trigger_drain);
            async move { trigger_drain.notified().await }
        },
        {
            let entered_not_ready = Arc::clone(&entered_not_ready);
            let allow_stop_accept = Arc::clone(&allow_stop_accept);
            move || async move {
                entered_not_ready.notify_one();
                allow_stop_accept.notified().await;
            }
        },
    ));

    // Before drain: /readyz returns 200 OK and WebSocket is live.
    let before = get_readyz(addr).await;
    assert!(before.starts_with("HTTP/1.1 200 OK\r\n"), "{before}");

    let mut req = format!("ws://{addr}/v1/ws").into_client_request().unwrap();
    req.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {token_str}")).unwrap(),
    );
    let (mut ws, _) = tokio::time::timeout(Duration::from_secs(10), connect_async(req))
        .await
        .expect("ws connect timed out")
        .unwrap();

    // Phase 1: trigger drain; readiness flips to 503 while acceptance and WS stay open.
    trigger_drain.notify_one();
    tokio::time::timeout(Duration::from_secs(10), entered_not_ready.notified())
        .await
        .expect("entered_not_ready timed out");

    let during = tokio::time::timeout(Duration::from_secs(10), get_readyz(addr))
        .await
        .expect("get_readyz during phase 1 timed out");
    assert!(
        during.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
        "expected /readyz to answer 503 while still accepting before shutdown; got {during:?}"
    );
    ws.send(Message::Ping(b"alive".to_vec().into()))
        .await
        .unwrap();
    let pong = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Pong(data))) => break Some(data),
                Some(Ok(Message::Ping(_))) => continue,
                _ => break None,
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(pong.as_deref(), Some(b"alive".as_slice()));

    // Phase 2: release barrier; acceptance stops and live WS closes with 4010.
    allow_stop_accept.notify_one();
    tokio::time::timeout(Duration::from_secs(10), serve_task)
        .await
        .expect("serve_task timed out")
        .unwrap()
        .unwrap();
    assert!(
        tokio::net::TcpStream::connect(addr).await.is_err(),
        "listener must stop accepting once drain enters phase 2"
    );
    let close_code = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Close(Some(frame)))) => break Some(u16::from(frame.code)),
                Some(Ok(_)) => continue,
                _ => break None,
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(close_code, Some(4010));
    pool.close().await;
}

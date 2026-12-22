#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::future::join_all;
use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{self, ports::PgAuthPorts},
    modules::auth::{
        AuthService, PasswordHasherPool, TokenKeyring,
        email::{EmailError, EmailSender, OutgoingEmail},
    },
    transport::{
        http::{self, state::AppState},
        ws::{ConnectionRegistry, kicker::RegistryKicker},
    },
};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

struct UnusedEmail;
impl EmailSender for UnusedEmail {
    async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
        Err(EmailError::Delivery)
    }
}

async fn database() -> (ContainerAsync<Postgres>, DatabaseConfig, PgPool) {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let url = format!("postgres://postgres:postgres@{host}:{port}/postgres");
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    (container, config, pool)
}

async fn get(addr: std::net::SocketAddr, path: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(
            format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}

#[tokio::test]
async fn repeated_timed_out_readiness_probes_do_not_exhaust_pool() {
    let (_container, config, pool) = database().await;
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("ready".into(), vec![("ready".into(), pair.secret)]).unwrap();
    let auth = Arc::new(AuthService::new(
        PgAuthPorts::new(
            pool.clone(),
            UnusedEmail,
            RegistryKicker::new(ConnectionRegistry::default()),
        ),
        PasswordHasherPool::new(2),
        keys,
        "http://127.0.0.1".into(),
    ));

    let router = http::router(AppState::new(auth)).merge(http::readiness_router(pool.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let token = CancellationToken::new();
    let server = tokio::spawn(http::serve(listener, router, token.clone()));

    let initial = get(addr, "/readyz").await;
    assert!(initial.starts_with("HTTP/1.1 200 OK\r\n"), "{initial}");

    // Hold every connection in the production-sized pool so /readyz probes wait for
    // acquisition and hit the 2 s whole-probe deadline before the 5 s ACQUIRE_TIMEOUT.
    let mut held = Vec::with_capacity(config.max_connections as usize);
    for _ in 0..config.max_connections {
        held.push(pool.acquire().await.unwrap());
    }

    for wave in 0..2 {
        let start = Instant::now();
        let probes = join_all((0..8).map(|_| get(addr, "/readyz"))).await;
        let elapsed = start.elapsed();
        for response in probes {
            assert!(
                response.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
                "wave {wave}: expected 503, got {response:?}"
            );
        }
        assert!(
            elapsed >= http::READINESS_PROBE_TIMEOUT - Duration::from_millis(200),
            "wave {wave}: probe returned too early ({elapsed:?})"
        );
        assert!(
            elapsed < postgres::ACQUIRE_TIMEOUT,
            "wave {wave}: probe must fail at 2 s deadline, not 5 s ACQUIRE_TIMEOUT ({elapsed:?})"
        );
    }

    // /healthz stays dependency-free while PostgreSQL readiness is failing.
    let health = get(addr, "/healthz").await;
    assert!(health.starts_with("HTTP/1.1 200 OK\r\n"), "{health}");

    // Release the held connections and confirm the full pool is reusable.
    drop(held);

    let recovered = get(addr, "/readyz").await;
    assert!(
        recovered.starts_with("HTTP/1.1 200 OK\r\n"),
        "expected /readyz to recover after pool release, got {recovered:?}"
    );

    let queries = join_all((0..config.max_connections).map(|_| async {
        sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(&pool)
            .await
    }))
    .await;
    for result in queries {
        assert_eq!(result.unwrap(), 1);
    }

    token.cancel();
    server.await.unwrap().unwrap();
    pool.close().await;
}

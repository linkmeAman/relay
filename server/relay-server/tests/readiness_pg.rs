#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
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
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};
use tokio_util::sync::CancellationToken;

/// Generous wall-clock watchdog for container-backed tests; exact 2 s deadline timing
/// is verified in the paused-time unit tests in `transport::http::tests` (`TST-004`).
const WATCHDOG_TIMEOUT: Duration = Duration::from_secs(30);

struct UnusedEmail;
impl EmailSender for UnusedEmail {
    async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
        Err(EmailError::Delivery)
    }
}

async fn start_postgres() -> (ContainerAsync<Postgres>, String, u16) {
    let container = Postgres::default()
        .with_tag("17-alpine")
        .start()
        .await
        .unwrap();
    let host = container.get_host().await.unwrap().to_string();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    (container, host, port)
}

async fn connect_and_migrate(host: &str, port: u16) -> (DatabaseConfig, PgPool) {
    let url = format!("postgres://postgres:postgres@{host}:{port}/postgres");
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    (config, pool)
}

fn spawn_readiness_server(
    pool: PgPool,
) -> (
    SocketAddr,
    CancellationToken,
    tokio::task::JoinHandle<std::io::Result<()>>,
) {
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

    let router = http::router(AppState::new(auth)).merge(http::readiness_router(pool));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let listener = TcpListener::from_std(listener).unwrap();
    let addr = listener.local_addr().unwrap();
    let token = CancellationToken::new();
    let server = tokio::spawn(http::serve(listener, router, token.clone()));
    (addr, token, server)
}

async fn get(addr: SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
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

/// Acquires and holds all `max_connections` simultaneously while running `SELECT 1` on each
/// so any leaked or stuck pool permit surfaces instead of being masked by connection reuse.
async fn assert_full_pool_capacity(pool: &PgPool, max_connections: u32) {
    let mut held = Vec::with_capacity(max_connections as usize);
    tokio::time::timeout(WATCHDOG_TIMEOUT, async {
        for _ in 0..max_connections {
            let mut conn = pool.acquire().await.unwrap();
            let one: i32 = sqlx::query_scalar("SELECT 1")
                .fetch_one(&mut *conn)
                .await
                .unwrap();
            assert_eq!(one, 1);
            held.push(conn);
        }
    })
    .await
    .expect("timed out reacquiring full pool capacity");
    assert_eq!(held.len(), max_connections as usize);
    drop(held);
}

/// Transparent PostgreSQL wire-protocol v3 proxy that lets startup/auth and idle `Sync` pings
/// complete normally, while stalling responses to already-executing queries (`Parse`/`Bind`/
/// `Execute`/`Query`) during an active wave so `/readyz` hits its 2 s deadline mid-query.
struct PgQueryStallProxy {
    addr: SocketAddr,
    stall_wave: watch::Sender<Option<u64>>,
    stalled_queries: Arc<AtomicUsize>,
    shutdown: CancellationToken,
}

impl PgQueryStallProxy {
    async fn start(upstream_host: String, upstream_port: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stall_wave, _) = watch::channel(None);
        let stalled_queries = Arc::new(AtomicUsize::new(0));
        let shutdown = CancellationToken::new();

        let accept_shutdown = shutdown.clone();
        let accept_stall = stall_wave.clone();
        let accept_count = Arc::clone(&stalled_queries);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = accept_shutdown.cancelled() => break,
                    accepted = listener.accept() => {
                        let Ok((client, _)) = accepted else {
                            break;
                        };
                        let upstream_host = upstream_host.clone();
                        let stall_rx = accept_stall.subscribe();
                        let stalled_queries = Arc::clone(&accept_count);
                        let conn_shutdown = accept_shutdown.clone();
                        tokio::spawn(async move {
                            let Ok(upstream) =
                                TcpStream::connect((upstream_host.as_str(), upstream_port)).await
                            else {
                                return;
                            };
                            proxy_pg_connection(
                                client,
                                upstream,
                                stall_rx,
                                stalled_queries,
                                conn_shutdown,
                            )
                            .await;
                        });
                    }
                }
            }
        });

        Self {
            addr,
            stall_wave,
            stalled_queries,
            shutdown,
        }
    }

    fn set_stalling(&self, wave: u64) {
        self.stall_wave.send_replace(Some(wave));
    }

    fn release(&self) {
        self.stall_wave.send_replace(None);
    }

    fn stalled_count(&self) -> usize {
        self.stalled_queries.load(Ordering::SeqCst)
    }
}

impl Drop for PgQueryStallProxy {
    fn drop(&mut self) {
        self.release();
        self.shutdown.cancel();
    }
}

async fn forward_startup_packet(
    client_r: &mut tokio::net::tcp::OwnedReadHalf,
    upstream_w: &mut tokio::net::tcp::OwnedWriteHalf,
) -> Result<bool, ()> {
    let mut len_buf = [0u8; 4];
    if client_r.read_exact(&mut len_buf).await.is_err() {
        return Err(());
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    if !(8..=1024 * 1024).contains(&len) {
        return Err(());
    }
    let mut rest = vec![0u8; len - 4];
    if client_r.read_exact(&mut rest).await.is_err() {
        return Err(());
    }
    if upstream_w.write_all(&len_buf).await.is_err()
        || upstream_w.write_all(&rest).await.is_err()
        || upstream_w.flush().await.is_err()
    {
        return Err(());
    }
    let code = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]);
    // SSLRequest (80877103) and GSSENCRequest (80877104) are followed by StartupMessage.
    Ok(code == 80_877_103 || code == 80_877_104)
}

async fn proxy_pg_connection(
    client: TcpStream,
    upstream: TcpStream,
    stall_rx: watch::Receiver<Option<u64>>,
    stalled_queries: Arc<AtomicUsize>,
    shutdown: CancellationToken,
) {
    let (mut client_r, mut client_w) = client.into_split();
    let (mut upstream_r, mut upstream_w) = upstream.into_split();
    let conn_stall_gen = Arc::new(AtomicU64::new(0));

    let s2c_stall_gen = Arc::clone(&conn_stall_gen);
    let mut s2c_watch = stall_rx.clone();
    let s2c_shutdown = shutdown.clone();
    let s2c = tokio::spawn(async move {
        let mut buf = [0u8; 8192];
        loop {
            let n = tokio::select! {
                () = s2c_shutdown.cancelled() => break,
                read = upstream_r.read(&mut buf) => match read {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                },
            };
            let wave = s2c_stall_gen.load(Ordering::Acquire);
            if wave != 0 {
                if *s2c_watch.borrow_and_update() == Some(wave) {
                    let wait = s2c_watch.wait_for(|v| *v != Some(wave));
                    tokio::select! {
                        () = s2c_shutdown.cancelled() => break,
                        res = wait => {
                            if res.is_err() {
                                break;
                            }
                        }
                    }
                }
                let _ =
                    s2c_stall_gen.compare_exchange(wave, 0, Ordering::AcqRel, Ordering::Relaxed);
            }
            if client_w.write_all(&buf[..n]).await.is_err() {
                break;
            }
        }
    });

    let c2s_stall_gen = Arc::clone(&conn_stall_gen);
    let c2s_watch = stall_rx;
    let c2s = tokio::spawn(async move {
        if let Ok(true) = forward_startup_packet(&mut client_r, &mut upstream_w).await
            && forward_startup_packet(&mut client_r, &mut upstream_w)
                .await
                .is_err()
        {
            return;
        }

        let mut last_stalled_gen: Option<u64> = None;
        let mut header = [0u8; 5];
        loop {
            if client_r.read_exact(&mut header).await.is_err() {
                break;
            }
            let tag = header[0];
            let len = u32::from_be_bytes([header[1], header[2], header[3], header[4]]) as usize;
            if !(4..=16 * 1024 * 1024).contains(&len) {
                break;
            }
            let mut payload = vec![0u8; len - 4];
            if client_r.read_exact(&mut payload).await.is_err() {
                break;
            }

            if matches!(tag, b'P' | b'B' | b'E' | b'Q')
                && let Some(wave) = *c2s_watch.borrow()
            {
                c2s_stall_gen.store(wave, Ordering::Release);
                if last_stalled_gen != Some(wave) {
                    last_stalled_gen = Some(wave);
                    stalled_queries.fetch_add(1, Ordering::SeqCst);
                }
            }

            if upstream_w.write_all(&header).await.is_err()
                || upstream_w.write_all(&payload).await.is_err()
                || upstream_w.flush().await.is_err()
            {
                break;
            }
        }
        let _ = upstream_w.shutdown().await;
    });

    let mut c2s = c2s;
    let mut s2c = s2c;
    tokio::select! {
        () = shutdown.cancelled() => {
            c2s.abort();
            s2c.abort();
        }
        _ = &mut c2s => {
            let _ = s2c.await;
        }
        _ = &mut s2c => {
            c2s.abort();
        }
    }
}

#[tokio::test]
async fn repeated_timed_out_readiness_probes_do_not_exhaust_pool() {
    let (_container, host, port) = start_postgres().await;
    let (config, pool) = connect_and_migrate(&host, port).await;
    let (addr, token, server) = spawn_readiness_server(pool.clone());

    let initial = tokio::time::timeout(WATCHDOG_TIMEOUT, get(addr, "/readyz"))
        .await
        .expect("initial /readyz timed out");
    assert!(initial.starts_with("HTTP/1.1 200 OK\r\n"), "{initial}");

    // Hold every connection in the production-sized pool so /readyz probes wait for
    // acquisition and hit the 2 s whole-probe deadline before the 5 s ACQUIRE_TIMEOUT.
    let mut held = Vec::with_capacity(config.max_connections as usize);
    for _ in 0..config.max_connections {
        held.push(pool.acquire().await.unwrap());
    }

    for wave in 0..2 {
        let probes = tokio::time::timeout(
            WATCHDOG_TIMEOUT,
            join_all((0..8).map(|_| get(addr, "/readyz"))),
        )
        .await;
        assert!(probes.is_ok(), "wave {wave} exceeded watchdog");
        for response in probes.unwrap() {
            assert!(
                response.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
                "wave {wave}: expected 503, got {response:?}"
            );
        }
    }

    // /healthz stays dependency-free while PostgreSQL readiness is failing.
    let health = tokio::time::timeout(WATCHDOG_TIMEOUT, get(addr, "/healthz"))
        .await
        .expect("/healthz timed out");
    assert!(health.starts_with("HTTP/1.1 200 OK\r\n"), "{health}");

    // Release the held connections and prove full max_connections capacity came back.
    drop(held);

    let recovered = tokio::time::timeout(WATCHDOG_TIMEOUT, get(addr, "/readyz"))
        .await
        .expect("recovered /readyz timed out");
    assert!(
        recovered.starts_with("HTTP/1.1 200 OK\r\n"),
        "expected /readyz to recover after pool release, got {recovered:?}"
    );
    assert_full_pool_capacity(&pool, config.max_connections).await;

    token.cancel();
    server.await.unwrap().unwrap();
    pool.close().await;
}

#[tokio::test]
async fn repeated_in_flight_readiness_query_cancellations_do_not_exhaust_pool() {
    let (_container, host, port) = start_postgres().await;
    let proxy = PgQueryStallProxy::start(host, port).await;
    let (config, pool) = connect_and_migrate(&proxy.addr.ip().to_string(), proxy.addr.port()).await;
    let (addr, token, server) = spawn_readiness_server(pool.clone());

    let initial = tokio::time::timeout(WATCHDOG_TIMEOUT, get(addr, "/readyz"))
        .await
        .expect("initial /readyz timed out");
    assert!(initial.starts_with("HTTP/1.1 200 OK\r\n"), "{initial}");

    // Keep pool connections free so every probe acquires a connection immediately and is
    // already executing `SELECT 1` when the 2 s READINESS_PROBE_TIMEOUT cancels its future.
    // Waves 1 and 2 overlap (8 concurrent/sequential cancelled queries < max_connections = 10)
    // before the slow backend clears; wave 3 repeats after recovery (> max_connections total).
    for (wave, release_after) in [(1_u64, false), (2_u64, true), (3_u64, true)] {
        proxy.set_stalling(wave);
        let before = proxy.stalled_count();
        let probes = tokio::time::timeout(
            WATCHDOG_TIMEOUT,
            join_all((0..4).map(|_| get(addr, "/readyz"))),
        )
        .await;
        assert!(probes.is_ok(), "in-flight wave {wave} exceeded watchdog");
        for response in probes.unwrap() {
            assert!(
                response.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
                "in-flight wave {wave}: expected 503, got {response:?}"
            );
        }
        assert_eq!(
            proxy.stalled_count() - before,
            4,
            "in-flight wave {wave}: every probe must enter query execution before timeout"
        );

        let health = tokio::time::timeout(WATCHDOG_TIMEOUT, get(addr, "/healthz"))
            .await
            .expect("/healthz timed out");
        assert!(health.starts_with("HTTP/1.1 200 OK\r\n"), "{health}");

        if release_after {
            proxy.release();
            let recovered = tokio::time::timeout(WATCHDOG_TIMEOUT, get(addr, "/readyz"))
                .await
                .expect("recovered /readyz timed out");
            assert!(
                recovered.starts_with("HTTP/1.1 200 OK\r\n"),
                "in-flight wave {wave}: expected /readyz to recover, got {recovered:?}"
            );
            assert_full_pool_capacity(&pool, config.max_connections).await;
        }
    }

    token.cancel();
    server.await.unwrap().unwrap();
    pool.close().await;
}

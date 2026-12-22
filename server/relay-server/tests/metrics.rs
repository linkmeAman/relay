#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{collections::VecDeque, net::SocketAddr, sync::Arc, time::Duration};

use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    version4::V4,
};
use relay_domain::{EventSeq, UserId};
use relay_server::{
    bootstrap,
    infrastructure::{
        outbox::{
            ClaimedRow, InProcessWakeBus, MAX_ATTEMPTS, OutboxError, OutboxStore, Topic,
            WakePayload,
            publisher::{OutboxPublisher, PushPublisher},
        },
        postgres::ports::PgAuthPorts,
    },
    modules::auth::{
        AuthService, PasswordHasherPool, TokenKeyring,
        email::{EmailError, EmailSender, OutgoingEmail},
    },
    observability::ServerMetrics,
    transport::{
        http::{self, state::AppState},
        ws::{ConnectionRegistry, kicker::RegistryKicker},
    },
};
use time::OffsetDateTime;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Default)]
struct TestOutboxStore {
    lag: Duration,
    rows: Vec<ClaimedRow>,
    dead_count: u64,
    purge_batches: VecDeque<Result<u64, OutboxError>>,
}

impl OutboxStore for TestOutboxStore {
    async fn lag(&mut self) -> Result<Duration, OutboxError> {
        Ok(self.lag)
    }

    async fn claim_batch(&mut self, _: u32) -> Result<Vec<ClaimedRow>, OutboxError> {
        Ok(std::mem::take(&mut self.rows))
    }

    async fn mark_published(&mut self, _: &[i64]) -> Result<(), OutboxError> {
        Ok(())
    }

    async fn mark_failed(&mut self, _: i64, _: OffsetDateTime) -> Result<(), OutboxError> {
        Ok(())
    }

    async fn mark_dead(&mut self, _: i64) -> Result<(), OutboxError> {
        self.dead_count += 1;
        Ok(())
    }

    async fn dead_letter_count(&mut self) -> Result<u64, OutboxError> {
        Ok(self.dead_count)
    }

    async fn delete_published_batch(
        &mut self,
        _: OffsetDateTime,
        _: u32,
    ) -> Result<u64, OutboxError> {
        self.purge_batches.pop_front().unwrap_or(Ok(0))
    }
}

struct FailingPush;

impl PushPublisher for FailingPush {
    async fn publish(&self, _: UserId, _: WakePayload) -> Result<(), OutboxError> {
        Err(OutboxError::InvalidRow)
    }
}

async fn send_http(addr: SocketAddr, request: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap();
    let status: u16 = head
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let content_type = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-type")
                .then(|| value.trim().to_owned())
        })
        .unwrap_or_default();
    (status, content_type, body.to_owned())
}

fn contains_uuid(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.windows(36).any(|w| {
        w[8] == b'-'
            && w[13] == b'-'
            && w[18] == b'-'
            && w[23] == b'-'
            && w.iter()
                .enumerate()
                .all(|(i, b)| matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit())
    })
}

fn row(id: i64, topic: Topic, attempts: u32, user_id: UserId) -> ClaimedRow {
    ClaimedRow {
        id,
        topic,
        attempts,
        user_id,
        payload: WakePayload {
            event_head: EventSeq(7),
        },
    }
}

#[tokio::test]
async fn exports_outbox_signals_content_types_alerts_and_sec_001_hygiene() {
    let metrics = Arc::new(ServerMetrics::new());
    let listener = bootstrap::bind_metrics_listener("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let token = CancellationToken::new();
    let mut tasks = JoinSet::new();
    bootstrap::spawn_metrics_server(&mut tasks, listener, Arc::clone(&metrics), token.clone());

    let user_id = UserId(Uuid::now_v7());
    let store = TestOutboxStore {
        lag: Duration::from_millis(42_500),
        rows: vec![
            row(1, Topic::Wake, 0, user_id),
            row(2, Topic::Wake, 0, user_id),
            row(3, Topic::Push, 0, user_id),
            row(4, Topic::Push, MAX_ATTEMPTS - 1, user_id),
        ],
        dead_count: 2,
        purge_batches: VecDeque::from([Ok(5), Err(OutboxError::InvalidClaim), Ok(0)]),
    };
    let mut publisher = OutboxPublisher::new(
        store,
        InProcessWakeBus::default(),
        FailingPush,
        Arc::new(metrics.outbox()),
    );

    // Startup/first purge: counts 2 dead rows, deletes 5 published rows, records ok run.
    publisher.purge().await.unwrap();
    // Batch: 2 published, 2 failed (1 retry + 1 dead-lettered => dead_letter_rows becomes 3).
    assert_eq!(publisher.publish_batch().await.unwrap(), 4);
    // Failed purge increments outcome="error".
    assert!(publisher.purge().await.is_err());

    let (status, ct_openmetrics, body_om) = send_http(
        addr,
        "GET /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        ct_openmetrics,
        "application/openmetrics-text; version=1.0.0; charset=utf-8"
    );
    assert!(body_om.ends_with("# EOF\n"), "{body_om}");

    for expected in [
        "# HELP relay_outbox_attempts ",
        "# TYPE relay_outbox_attempts counter",
        "relay_outbox_attempts_total{outcome=\"published\"} 2",
        "relay_outbox_attempts_total{outcome=\"failed\"} 2",
        "# HELP relay_outbox_dead_letter ",
        "# TYPE relay_outbox_dead_letter counter",
        "relay_outbox_dead_letter_total 1",
        "# HELP relay_outbox_dead_letter_rows ",
        "# TYPE relay_outbox_dead_letter_rows gauge",
        "relay_outbox_dead_letter_rows 3",
        "# HELP relay_outbox_lag_seconds ",
        "# TYPE relay_outbox_lag_seconds gauge",
        "relay_outbox_lag_seconds 42.5",
        "# HELP relay_outbox_purged ",
        "# TYPE relay_outbox_purged counter",
        "relay_outbox_purged_total 5",
        "# HELP relay_retention_runs ",
        "# TYPE relay_retention_runs counter",
        "relay_retention_runs_total{job=\"outbox_cleanup\",outcome=\"ok\"} 1",
        "relay_retention_runs_total{job=\"outbox_cleanup\",outcome=\"error\"} 1",
    ] {
        assert!(
            body_om.contains(expected),
            "missing `{expected}` in:\n{body_om}"
        );
    }

    // Reconcile dead_letter_rows back to 1 on next purge (simulating manual row cleanup).
    let store2 = TestOutboxStore {
        dead_count: 1,
        ..TestOutboxStore::default()
    };
    let mut publisher2 = OutboxPublisher::new(
        store2,
        InProcessWakeBus::default(),
        FailingPush,
        Arc::new(metrics.outbox()),
    );
    publisher2.purge().await.unwrap();

    let (status, ct_prom, body_prom) = send_http(
        addr,
        "GET /metrics HTTP/1.1\r\nHost: localhost\r\nAccept: text/plain; version=0.0.4\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(ct_prom, "text/plain; version=0.0.4; charset=utf-8");
    assert!(!body_prom.ends_with("# EOF\n"), "{body_prom}");
    for expected in [
        "# HELP relay_outbox_attempts_total ",
        "# TYPE relay_outbox_attempts_total counter",
        "relay_outbox_attempts_total{outcome=\"published\"} 2",
        "relay_outbox_attempts_total{outcome=\"failed\"} 2",
        "# HELP relay_outbox_dead_letter_total ",
        "# TYPE relay_outbox_dead_letter_total counter",
        "relay_outbox_dead_letter_total 1",
        "# HELP relay_outbox_dead_letter_rows ",
        "# TYPE relay_outbox_dead_letter_rows gauge",
        "relay_outbox_dead_letter_rows 1",
        "# HELP relay_outbox_lag_seconds ",
        "# TYPE relay_outbox_lag_seconds gauge",
        "relay_outbox_lag_seconds 42.5",
        "# HELP relay_outbox_purged_total ",
        "# TYPE relay_outbox_purged_total counter",
        "relay_outbox_purged_total 5",
        "# HELP relay_retention_runs_total ",
        "# TYPE relay_retention_runs_total counter",
        "relay_retention_runs_total{job=\"outbox_cleanup\",outcome=\"ok\"} 2",
        "relay_retention_runs_total{job=\"outbox_cleanup\",outcome=\"error\"} 1",
    ] {
        assert!(
            body_prom.contains(expected),
            "missing `{expected}` in:\n{body_prom}"
        );
    }

    // SEC-001 hygiene: no UUIDs, emails, handles, or tokens in either format.
    for body in [&body_om, &body_prom] {
        assert!(!contains_uuid(body), "UUID leaked in metrics:\n{body}");
        assert!(!body.contains(&user_id.0.to_string()));
        for forbidden in ["@", "Bearer", "v4.public", "alice", "token"] {
            assert!(
                !body.contains(forbidden),
                "sensitive token `{forbidden}` leaked in metrics:\n{body}"
            );
        }
    }

    // Alert expressions in alerts.yml must match metrics actually exported above.
    let alerts_yml = include_str!("../../../infrastructure/monitoring/prometheus/alerts.yml");
    let exprs: Vec<&str> = alerts_yml
        .lines()
        .filter_map(|line| line.trim().strip_prefix("expr:"))
        .map(str::trim)
        .collect();
    assert_eq!(exprs.len(), 2, "expected 2 alert rules in alerts.yml");
    for expr in exprs {
        let metric_name = expr.split_whitespace().next().unwrap();
        assert!(
            body_om.contains(&format!("# TYPE {metric_name} "))
                && body_om.contains(&format!("{metric_name} ")),
            "OpenMetrics output missing alerted metric `{metric_name}`"
        );
        assert!(
            body_prom.contains(&format!("# TYPE {metric_name} "))
                && body_prom.contains(&format!("{metric_name} ")),
            "Prometheus text output missing alerted metric `{metric_name}`"
        );
    }

    // Clean shutdown joins the internal listener and closes the port.
    token.cancel();
    assert!(matches!(tasks.join_next().await, Some(Ok(()))));
    assert!(tasks.is_empty());
    assert!(TcpStream::connect(addr).await.is_err());
}

#[tokio::test]
async fn public_router_rejects_metrics_and_internal_router_rejects_other_paths_and_methods() {
    struct UnusedEmail;
    impl EmailSender for UnusedEmail {
        async fn send(&self, _: OutgoingEmail) -> Result<(), EmailError> {
            Err(EmailError::Delivery)
        }
    }

    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://localhost/relay")
        .unwrap();
    let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
    let keys = TokenKeyring::new("metrics".into(), vec![("metrics".into(), pair.secret)]).unwrap();
    let auth = Arc::new(AuthService::new(
        PgAuthPorts::new(
            pool.clone(),
            UnusedEmail,
            RegistryKicker::new(ConnectionRegistry::default()),
        ),
        PasswordHasherPool::new(1),
        keys,
        "http://127.0.0.1".into(),
    ));
    let public_router = http::router(AppState::new(auth)).merge(http::readiness_router(pool));
    let public_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let public_addr = public_listener.local_addr().unwrap();
    let public_token = CancellationToken::new();
    let public_task = tokio::spawn(http::serve(
        public_listener,
        public_router,
        public_token.clone(),
    ));

    let (status, _, _) = send_http(
        public_addr,
        "GET /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 404);
    public_token.cancel();
    public_task.await.unwrap().unwrap();

    let metrics = Arc::new(ServerMetrics::new());
    let metrics_listener = bootstrap::bind_metrics_listener("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let metrics_addr = metrics_listener.local_addr().unwrap();
    let metrics_token = CancellationToken::new();
    let mut tasks = JoinSet::new();
    bootstrap::spawn_metrics_server(&mut tasks, metrics_listener, metrics, metrics_token.clone());

    for (req, expected_status) in [
        (
            "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            404,
        ),
        (
            "GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            404,
        ),
        (
            "GET /readyz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            404,
        ),
        (
            "POST /metrics HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            405,
        ),
        (
            "PUT /metrics HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            405,
        ),
        (
            "DELETE /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            405,
        ),
    ] {
        let (status, _, _) = send_http(metrics_addr, req).await;
        assert_eq!(status, expected_status, "unexpected status for `{req}`");
    }

    metrics_token.cancel();
    assert!(matches!(tasks.join_next().await, Some(Ok(()))));
}

#[tokio::test]
async fn metrics_bind_failure_returns_clear_error() {
    let occupied = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = occupied.local_addr().unwrap();
    let err = bootstrap::bind_metrics_listener(addr).await.unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("RELAY_METRICS_ADDR") && msg.contains(&addr.to_string()),
        "expected clear bind failure message naming RELAY_METRICS_ADDR and {addr}, got: {msg}"
    );
}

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
            ClaimedPush, ClaimedRow, HandoverFailure, HandoverOutcome, InProcessWakeBus,
            MAX_ATTEMPTS, OutboxError, OutboxStore, PushHandoverStore, Topic, WakePayload,
            publisher::OutboxPublisher, push_handover::PushHandoverWorker,
        },
        postgres::ports::PgAuthPorts,
    },
    modules::auth::{
        AuthService, PasswordHasherPool, TokenKeyring,
        email::{EmailError, EmailSender, OutgoingEmail},
    },
    modules::deletion::DeletionMetrics,
    observability::ServerMetrics,
    transport::{
        http::{self, state::AppState},
        ws::{
            CloseOutcome, CloseReason, ConnectionRegistry, ReceiptMetrics, ReceiptOperation,
            ReceiptOutcome, SafetyPollMetrics, SafetyPollOutcome, WsCloseMetrics,
            kicker::RegistryKicker,
        },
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

#[tokio::test(start_paused = true)]
async fn safety_poll_metrics_series_are_bounded_and_counted() {
    let metrics = ServerMetrics::new();
    let before = metrics.encode_prometheus_text().unwrap();
    assert_eq!(
        before
            .lines()
            .filter(|line| line.starts_with("relay_ws_safety_polls_total{"))
            .count(),
        5
    );
    for outcome in [
        SafetyPollOutcome::Current,
        SafetyPollOutcome::Behind,
        SafetyPollOutcome::Reset,
        SafetyPollOutcome::NoPosition,
        SafetyPollOutcome::Error,
    ] {
        metrics.safety_polls().record_poll(outcome);
    }
    let body = metrics.encode_prometheus_text().unwrap();
    for (outcome, count) in [
        ("current", 1),
        ("behind", 1),
        ("reset", 1),
        ("no_position", 1),
        ("error", 1),
    ] {
        assert!(body.contains(&format!(
            "relay_ws_safety_polls_total{{outcome=\"{outcome}\"}} {count}"
        )));
    }
    let series: Vec<_> = body
        .lines()
        .filter(|line| line.starts_with("relay_ws_safety_polls_total{"))
        .collect();
    assert_eq!(series.len(), 5);
    for line in series {
        assert!(!line.contains("user_id"));
        assert!(!line.contains("device_id"));
        assert!(!line.contains("request_id"));
        assert_eq!(line.matches('=').count(), 1);
    }
}

#[derive(Default)]
struct TestOutboxStore {
    lag: Duration,
    fail_lag: bool,
    rows: Vec<ClaimedRow>,
    dead_count: u64,
    purge_batches: VecDeque<Result<u64, OutboxError>>,
}

impl OutboxStore for TestOutboxStore {
    async fn lag(&mut self) -> Result<Duration, OutboxError> {
        if self.fail_lag {
            return Err(OutboxError::InvalidClaim);
        }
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

/// Fails the handover of each job once and records the failure.
struct FailingHandover(Vec<ClaimedPush>);

impl PushHandoverStore for FailingHandover {
    async fn handover_one(&mut self) -> Result<HandoverOutcome, HandoverFailure> {
        let Some(job) = self.0.pop() else {
            return Ok(HandoverOutcome::Empty);
        };
        Err(HandoverFailure {
            error: OutboxError::InvalidRow,
            claimed: Some(job),
        })
    }

    async fn record_failure(
        &mut self,
        _: ClaimedPush,
        _: OffsetDateTime,
        _: bool,
    ) -> Result<bool, OutboxError> {
        Ok(true)
    }
}

fn header_value(head: &str, target: &str) -> String {
    head.lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case(target)
                .then(|| value.trim().to_owned())
        })
        .unwrap_or_default()
}

async fn send_http(addr: SocketAddr, request: &str) -> (u16, String, String, String) {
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
    let content_type = header_value(head, "content-type");
    let vary = header_value(head, "vary");
    (status, content_type, vary, body.to_owned())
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
        ],
        dead_count: 2,
        purge_batches: VecDeque::from([Ok(5), Err(OutboxError::InvalidClaim), Ok(0)]),
        ..TestOutboxStore::default()
    };
    let mut publisher = OutboxPublisher::new(
        store,
        InProcessWakeBus::default(),
        Arc::new(metrics.outbox()),
    );

    // Startup/first reconcile and purge: counts 2 dead rows, deletes 5 published rows, records ok run.
    assert_eq!(publisher.reconcile_dead_letters().await.unwrap(), 2);
    publisher.purge().await.unwrap();
    // Wake batch: 2 published. Push jobs are handed over one by one since ADR-059: 2 failed
    // (1 retry + 1 dead-lettered => dead_letter_rows becomes 3).
    assert_eq!(publisher.publish_batch().await.unwrap(), 2);
    let last_attempt = i32::try_from(MAX_ATTEMPTS - 1).unwrap();
    let jobs = [(3, 0), (4, last_attempt)].map(|(id, attempts)| ClaimedPush { id, attempts });
    let mut pushes =
        PushHandoverWorker::new(FailingHandover(jobs.into()), Arc::new(metrics.outbox()));
    assert!(pushes.handover_next().await.unwrap());
    assert!(pushes.handover_next().await.unwrap());
    // Failed purge increments outcome="error".
    assert!(publisher.purge().await.is_err());
    // One close that completed and one that hit the 2 s deadline.
    let ws_close = metrics.ws_close();
    ws_close.record_close(
        CloseReason::ServerDraining,
        CloseOutcome::Completed,
        Duration::from_millis(10),
    );
    ws_close.record_close(
        CloseReason::SessionRevoked,
        CloseOutcome::DeadlineExpired,
        Duration::from_millis(2_001),
    );
    // Receipt request metrics by closed operation and outcome enums (ADR-028 §4, SEC-001).
    let receipt_metrics = metrics.receipts();
    receipt_metrics.record(ReceiptOperation::Ack, ReceiptOutcome::Advanced);
    receipt_metrics.record(ReceiptOperation::Read, ReceiptOutcome::Unchanged);
    receipt_metrics.record(ReceiptOperation::Read, ReceiptOutcome::Rejected);
    receipt_metrics.record(ReceiptOperation::Ack, ReceiptOutcome::ResetRequired);
    receipt_metrics.record(ReceiptOperation::Ack, ReceiptOutcome::Inactive);
    receipt_metrics.record(ReceiptOperation::Read, ReceiptOutcome::Error);
    for outcome in [
        SafetyPollOutcome::Current,
        SafetyPollOutcome::Behind,
        SafetyPollOutcome::Reset,
        SafetyPollOutcome::NoPosition,
        SafetyPollOutcome::Error,
    ] {
        metrics.safety_polls().record_poll(outcome);
    }

    metrics.deletion().set_open(3, 42);
    metrics.deletion().batch_failed();

    let (status, ct_openmetrics, vary_om, body_om) = send_http(
        addr,
        "GET /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        ct_openmetrics,
        "application/openmetrics-text; version=1.0.0; charset=utf-8"
    );
    assert_eq!(vary_om, "Accept");
    assert!(body_om.ends_with("# EOF\n"), "{body_om}");

    for expected in [
        "# HELP relay_deletion_open_jobs ",
        "# TYPE relay_deletion_open_jobs gauge",
        "relay_deletion_open_jobs 3",
        "# HELP relay_deletion_oldest_open_job_seconds ",
        "# TYPE relay_deletion_oldest_open_job_seconds gauge",
        "relay_deletion_oldest_open_job_seconds 42",
        "# HELP relay_deletion_failed_batches ",
        "# TYPE relay_deletion_failed_batches counter",
        "relay_deletion_failed_batches_total 1",
        "# HELP relay_outbox_attempts ",
        "# TYPE relay_outbox_attempts counter",
        "relay_outbox_attempts_total{outcome=\"published\"} 2",
        "relay_outbox_attempts_total{outcome=\"failed\"} 2",
        "# HELP relay_outbox_batch_errors ",
        "# TYPE relay_outbox_batch_errors counter",
        "relay_outbox_batch_errors_total 0",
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
        "# HELP relay_ws_closes ",
        "# TYPE relay_ws_closes counter",
        "relay_ws_closes_total{reason=\"server_draining\",outcome=\"completed\"} 1",
        "relay_ws_closes_total{reason=\"session_revoked\",outcome=\"deadline_expired\"} 1",
        "# HELP relay_ws_close_duration_seconds ",
        "# TYPE relay_ws_close_duration_seconds histogram",
        "# HELP relay_receipt_requests ",
        "# TYPE relay_receipt_requests counter",
        "relay_receipt_requests_total{operation=\"ack\",outcome=\"advanced\"} 1",
        "relay_receipt_requests_total{operation=\"read\",outcome=\"unchanged\"} 1",
        "relay_receipt_requests_total{operation=\"read\",outcome=\"rejected\"} 1",
        "relay_receipt_requests_total{operation=\"ack\",outcome=\"reset_required\"} 1",
        "relay_receipt_requests_total{operation=\"ack\",outcome=\"inactive\"} 1",
        "relay_receipt_requests_total{operation=\"read\",outcome=\"error\"} 1",
        "relay_retention_runs_total{job=\"outbox_cleanup\",outcome=\"error\"} 1",
    ] {
        assert!(
            body_om.contains(expected),
            "missing `{expected}` in:\n{body_om}"
        );
    }

    // Reconcile dead_letter_rows back to 1 (simulating manual row cleanup).
    let store2 = TestOutboxStore {
        dead_count: 1,
        ..TestOutboxStore::default()
    };
    let mut publisher2 = OutboxPublisher::new(
        store2,
        InProcessWakeBus::default(),
        Arc::new(metrics.outbox()),
    );
    assert_eq!(publisher2.reconcile_dead_letters().await.unwrap(), 1);
    publisher2.purge().await.unwrap();

    let (status, ct_prom, vary_prom, body_prom) = send_http(
        addr,
        "GET /metrics HTTP/1.1\r\nHost: localhost\r\nAccept: text/plain; version=0.0.4\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(ct_prom, "text/plain; version=0.0.4; charset=utf-8");
    assert_eq!(vary_prom, "Accept");
    assert!(!body_prom.ends_with("# EOF\n"), "{body_prom}");
    for expected in [
        "# HELP relay_outbox_attempts_total ",
        "# TYPE relay_outbox_attempts_total counter",
        "relay_outbox_attempts_total{outcome=\"published\"} 2",
        "relay_outbox_attempts_total{outcome=\"failed\"} 2",
        "# HELP relay_outbox_batch_errors_total ",
        "# TYPE relay_outbox_batch_errors_total counter",
        "relay_outbox_batch_errors_total 0",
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
        "# HELP relay_ws_closes_total ",
        "# TYPE relay_ws_closes_total counter",
        "relay_ws_closes_total{reason=\"server_draining\",outcome=\"completed\"} 1",
        "relay_ws_closes_total{reason=\"session_revoked\",outcome=\"deadline_expired\"} 1",
        "# HELP relay_ws_close_duration_seconds ",
        "# TYPE relay_ws_close_duration_seconds histogram",
        "# HELP relay_receipt_requests_total ",
        "# TYPE relay_receipt_requests_total counter",
        "relay_receipt_requests_total{operation=\"ack\",outcome=\"advanced\"} 1",
        "relay_receipt_requests_total{operation=\"read\",outcome=\"unchanged\"} 1",
        "relay_receipt_requests_total{operation=\"read\",outcome=\"rejected\"} 1",
        "relay_receipt_requests_total{operation=\"ack\",outcome=\"reset_required\"} 1",
        "relay_receipt_requests_total{operation=\"ack\",outcome=\"inactive\"} 1",
        "relay_receipt_requests_total{operation=\"read\",outcome=\"error\"} 1",
        "relay_retention_runs_total{job=\"outbox_cleanup\",outcome=\"error\"} 1",
    ] {
        assert!(
            body_prom.contains(expected),
            "missing `{expected}` in:\n{body_prom}"
        );
    }

    // SEC-001 hygiene: no UUIDs, emails, handles, or tokens in either format.
    for body in [&body_om, &body_prom] {
        for outcome in ["current", "behind", "reset", "no_position", "error"] {
            assert!(body.contains(&format!(
                "relay_ws_safety_polls_total{{outcome=\"{outcome}\"}} 1"
            )));
        }
        let poll_series: Vec<_> = body
            .lines()
            .filter(|line| line.starts_with("relay_ws_safety_polls_total{"))
            .collect();
        assert_eq!(poll_series.len(), 5);
        for line in poll_series {
            assert_eq!(line.matches('=').count(), 1);
            assert!(!line.contains("user_id"));
            assert!(!line.contains("device_id"));
        }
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
    assert!(
        alerts_yml.contains("alert: RelayOutboxPublisherFailing")
            && alerts_yml.contains("expr: increase(relay_outbox_batch_errors_total[2m]) > 0")
            && alerts_yml.contains("for: 5m"),
        "missing expected RelayOutboxPublisherFailing rule in alerts.yml"
    );
    let exprs: Vec<&str> = alerts_yml
        .lines()
        .filter_map(|line| line.trim().strip_prefix("expr:"))
        .map(str::trim)
        .collect();
    assert_eq!(exprs.len(), 6, "expected 6 alert rules in alerts.yml");
    for expr in exprs {
        let metric_name = expr
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .find(|tok| tok.starts_with("relay_"))
            .unwrap();
        let openmetrics_type_name = metric_name.strip_suffix("_total").unwrap_or(metric_name);
        assert!(
            body_om.contains(&format!("# TYPE {openmetrics_type_name} "))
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
async fn exports_ws_close_counts_and_duration_buckets_around_the_deadline() {
    let metrics = Arc::new(ServerMetrics::new());
    let listener = bootstrap::bind_metrics_listener("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let token = CancellationToken::new();
    let mut tasks = JoinSet::new();
    bootstrap::spawn_metrics_server(&mut tasks, listener, Arc::clone(&metrics), token.clone());

    let ws_close = metrics.ws_close();
    // Either side of the 1.9 s and 2.1 s bounds, plus one deadline expiry.
    for millis in [1_899, 1_950] {
        ws_close.record_close(
            CloseReason::SlowConsumer,
            CloseOutcome::Completed,
            Duration::from_millis(millis),
        );
    }
    ws_close.record_close(
        CloseReason::PeerClosed,
        CloseOutcome::DeadlineExpired,
        Duration::from_millis(2_001),
    );

    let (status, _, _, body) = send_http(
        addr,
        "GET /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);

    for expected in [
        "relay_ws_closes_total{reason=\"slow_consumer\",outcome=\"completed\"} 2",
        "relay_ws_closes_total{reason=\"peer_closed\",outcome=\"deadline_expired\"} 1",
        "relay_ws_closes_total{reason=\"idle_timeout\",outcome=\"error\"} 0",
        "relay_ws_close_duration_seconds_count{outcome=\"completed\"} 2",
        "relay_ws_close_duration_seconds_count{outcome=\"deadline_expired\"} 1",
        "relay_ws_close_duration_seconds_count{outcome=\"error\"} 0",
    ] {
        assert!(
            body.lines().any(|line| line == expected),
            "missing `{expected}` in:\n{body}"
        );
    }

    let buckets = |outcome: &str| -> Vec<(String, u64)> {
        body.lines()
            .filter_map(|line| line.strip_prefix("relay_ws_close_duration_seconds_bucket{le=\""))
            .filter_map(|rest| {
                let (le, rest) = rest.split_once('"')?;
                let count = rest.strip_prefix(&format!(",outcome=\"{outcome}\"}} "))?;
                Some((le.to_owned(), count.parse().unwrap()))
            })
            .collect()
    };
    let expected = |counts: [u64; 9]| -> Vec<(String, u64)> {
        [
            "0.005", "0.025", "0.1", "0.5", "1.0", "1.9", "2.1", "5.0", "+Inf",
        ]
        .into_iter()
        .map(str::to_owned)
        .zip(counts)
        .collect()
    };
    assert_eq!(
        buckets("completed"),
        expected([0, 0, 0, 0, 0, 1, 2, 2, 2]),
        "{body}"
    );
    assert_eq!(
        buckets("deadline_expired"),
        expected([0, 0, 0, 0, 0, 0, 1, 1, 1]),
        "{body}"
    );
    // The histogram carries `outcome` only.
    assert!(
        body.lines()
            .filter(|line| line.starts_with("relay_ws_close_duration_seconds"))
            .all(|line| !line.contains("reason=")),
        "{body}"
    );

    token.cancel();
    assert!(matches!(tasks.join_next().await, Some(Ok(()))));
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

    let (status, _, _, _) = send_http(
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
        (
            "HEAD /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            405,
        ),
    ] {
        let (status, _, _, _) = send_http(metrics_addr, req).await;
        assert_eq!(status, expected_status, "unexpected status for `{req}`");
    }

    metrics_token.cancel();
    assert!(matches!(tasks.join_next().await, Some(Ok(()))));
}

#[tokio::test]
async fn batch_error_keeps_last_lag_increments_batch_errors_and_recovers() {
    let metrics = Arc::new(ServerMetrics::new());
    let listener = bootstrap::bind_metrics_listener("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let token = CancellationToken::new();
    let mut tasks = JoinSet::new();
    bootstrap::spawn_metrics_server(&mut tasks, listener, Arc::clone(&metrics), token.clone());

    let mut publisher = OutboxPublisher::new(
        TestOutboxStore {
            lag: Duration::from_secs(12),
            ..TestOutboxStore::default()
        },
        InProcessWakeBus::default(),
        Arc::new(metrics.outbox()),
    );
    publisher.publish_batch().await.unwrap();

    // Inject failure: lag keeps 12s and batch_errors increments to 1.
    let mut failing = OutboxPublisher::new(
        TestOutboxStore {
            fail_lag: true,
            ..TestOutboxStore::default()
        },
        InProcessWakeBus::default(),
        Arc::new(metrics.outbox()),
    );
    assert!(failing.publish_batch().await.is_err());

    let (_, _, _, during_failure) = send_http(
        addr,
        "GET /metrics HTTP/1.1\r\nHost: localhost\r\nAccept: text/plain; version=0.0.4\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        during_failure.contains("relay_outbox_lag_seconds 12\n")
            || during_failure.contains("relay_outbox_lag_seconds 12.0\n"),
        "{during_failure}"
    );
    assert!(
        during_failure.contains("relay_outbox_batch_errors_total 1\n"),
        "{during_failure}"
    );

    // Recovery: lag updates to 2s and batch_errors stays 1.
    let mut recovered = OutboxPublisher::new(
        TestOutboxStore {
            lag: Duration::from_secs(2),
            ..TestOutboxStore::default()
        },
        InProcessWakeBus::default(),
        Arc::new(metrics.outbox()),
    );
    recovered.publish_batch().await.unwrap();

    let (_, _, _, after_recovery) = send_http(
        addr,
        "GET /metrics HTTP/1.1\r\nHost: localhost\r\nAccept: text/plain; version=0.0.4\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        after_recovery.contains("relay_outbox_lag_seconds 2\n")
            || after_recovery.contains("relay_outbox_lag_seconds 2.0\n"),
        "{after_recovery}"
    );
    assert!(
        after_recovery.contains("relay_outbox_batch_errors_total 1\n"),
        "{after_recovery}"
    );

    token.cancel();
    assert!(matches!(tasks.join_next().await, Some(Ok(()))));
}

#[tokio::test]
async fn silent_metrics_client_cannot_block_shutdown_or_prevent_publisher_exit() {
    let metrics = Arc::new(ServerMetrics::new());
    let listener = bootstrap::bind_metrics_listener("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let background_token = CancellationToken::new();
    let mut background_tasks = JoinSet::new();

    let (pub_tx, pub_rx) = tokio::sync::oneshot::channel();
    let publisher = OutboxPublisher::new(
        TestOutboxStore::default(),
        InProcessWakeBus::default(),
        Arc::new(metrics.outbox()),
    );
    let pub_token = background_token.clone();
    background_tasks.spawn(async move {
        publisher.run(pub_token).await;
        let _ = pub_tx.send(());
    });
    bootstrap::spawn_metrics_server(
        &mut background_tasks,
        listener,
        metrics,
        background_token.clone(),
    );

    // Connect a client that starts a request, never finishes it, and stays open.
    let mut silent_client = TcpStream::connect(addr).await.unwrap();
    silent_client
        .write_all(b"GET /metrics HTTP/1.1\r\n")
        .await
        .unwrap();
    // Complete one request on a second connection made afterwards; since a listener accepts in
    // order, this proves `silent_client` has already been accepted before we cancel.
    let (status, _, _, _) = send_http(
        addr,
        "GET /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    // Let the accepted connection task read the partial request before cancelling.
    tokio::task::yield_now().await;

    background_token.cancel();

    tokio::time::timeout(Duration::from_secs(1), pub_rx)
        .await
        .expect("outbox publisher did not stop promptly")
        .expect("outbox publisher task was aborted instead of exiting normally");

    tokio::time::timeout(
        Duration::from_millis(5500),
        bootstrap::shutdown_tasks(background_tasks),
    )
    .await
    .expect("server shutdown exceeded the 5-second bound");
    drop(silent_client);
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

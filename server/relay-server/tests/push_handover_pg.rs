//! Push handover on real PostgreSQL: jobs settle one by one, apart from wakes (ADR-059, BE-017..BE-020).
#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "common/database.rs"]
mod database;
#[path = "common/races.rs"]
mod races;

use relay_domain::{ClientMessageId, ConversationId, DeviceId, EventSeq, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::{
        outbox::{
            ClaimedPush, HandoverOutcome, HandoverSkipReason, InProcessWakeBus, MAX_ATTEMPTS,
            OutboxError, PushHandoverStore, WakeBus, backoff, publisher::OutboxPublisher,
            push_handover::PushHandoverWorker,
        },
        postgres::{
            self, outbox::PgOutboxStore, ports::PgMessagingPorts,
            push_handover::PgPushHandoverStore,
        },
    },
    modules::messaging::{ContentType, MessageBody, MessagingService, SendCommand},
    observability::{PrometheusOutboxMetrics, ServerMetrics},
};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::sync::Arc;
use time::{Duration, OffsetDateTime};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
};
use uuid::Uuid;

async fn database() -> (database::Guard, PgPool) {
    let (container, url) = database::start().await;
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    (container, pool)
}

/// A direct chat; the recipient's device has an address, so only the switch prevents attempts.
async fn chat(pool: &PgPool) -> impl AsyncFn() {
    let [alice, bob, device, phone, conversation] = std::array::from_fn(|_| Uuid::now_v7());
    sqlx::query(
        "WITH u AS (INSERT INTO users (id, handle, email, password_hash)
                    VALUES ($1, 'alice_1', 'a@example.com', 'hash'),
                           ($2, 'bob_1', 'b@example.com', 'hash')),
              d AS (INSERT INTO devices (id, user_id, platform, push_provider, push_token)
                    VALUES ($3, $1, 'android', NULL, NULL), ($4, $2, 'android', 'fcm', 'address')),
              c AS (INSERT INTO conversations (id, kind, direct_key) VALUES ($5, 'direct', 'pair')),
              n AS (INSERT INTO conversation_counters (conversation_id) VALUES ($5))
         INSERT INTO conversation_members (conversation_id, user_id) VALUES ($5, $1), ($5, $2)",
    )
    .bind(alice)
    .bind(bob)
    .bind(device)
    .bind(phone)
    .bind(conversation)
    .execute(pool)
    .await
    .unwrap();
    let service = MessagingService::new(PgMessagingPorts::new(pool.clone()));
    async move || {
        let command = SendCommand {
            conversation_id: ConversationId(conversation),
            client_message_id: ClientMessageId(Uuid::now_v7()),
            content_type: ContentType::TextPlain,
            body: MessageBody::new("hello".into()).unwrap(),
        };
        service
            .send(UserId(alice), DeviceId(device), command)
            .await
            .unwrap();
    }
}

/// Earlier failures of the inserted rows. The next backoff is then 64 s, so a slow machine cannot
/// make a deferred job due again in the middle of a test.
const EARLIER: i32 = 6;

async fn insert(pool: &PgPool, topic: &str, user: UserId, payload: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO outbox_events (topic, user_id, payload, attempts)
         VALUES ($1, $2, $3::text::jsonb, $4) RETURNING id",
    )
    .bind(topic)
    .bind(user.0)
    .bind(payload)
    .bind(EARLIER)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn insert_push(pool: &PgPool, payload: &str) -> i64 {
    insert(pool, "push", UserId(Uuid::now_v7()), payload).await
}

/// Published, dead, attempts, next attempt.
type Job = (bool, bool, i32, OffsetDateTime);
async fn job(pool: &PgPool, id: i64) -> Job {
    sqlx::query_as(
        "SELECT published_at IS NOT NULL, dead, attempts, next_attempt
         FROM outbox_events WHERE id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn count(pool: &PgPool, query: &'static str) -> i64 {
    sqlx::query_scalar(query).fetch_one(pool).await.unwrap()
}

async fn run_sql(pool: &PgPool, sql: &'static str) {
    sqlx::raw_sql(sql).execute(pool).await.unwrap();
}

/// A real SQL error whenever a push job with event head 1 is settled.
const BREAK_SETTLING: &str = "
    CREATE OR REPLACE FUNCTION fail_handover() RETURNS trigger LANGUAGE plpgsql AS
    $$ BEGIN RAISE EXCEPTION 'injected fault'; END $$;
    CREATE TRIGGER fault BEFORE UPDATE ON outbox_events FOR EACH ROW
    WHEN (NEW.topic = 'push' AND NEW.published_at IS NOT NULL AND NEW.payload->>'event_head' = '1')
    EXECUTE FUNCTION fail_handover()";
/// The same error, deferred: every statement succeeds and the commit itself fails.
const BREAK_COMMIT: &str = "
    CREATE OR REPLACE FUNCTION fail_handover() RETURNS trigger LANGUAGE plpgsql AS
    $$ BEGIN RAISE EXCEPTION 'injected fault'; END $$;
    CREATE CONSTRAINT TRIGGER fault AFTER UPDATE ON outbox_events DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    WHEN (NEW.topic = 'push' AND NEW.published_at IS NOT NULL AND NEW.payload->>'event_head' = '1')
    EXECUTE FUNCTION fail_handover()";
const REPAIR: &str = "DROP TRIGGER fault ON outbox_events";
const MAKE_DUE: &str = "UPDATE outbox_events SET next_attempt = now() - interval '1 second'";

type Worker = PushHandoverWorker<PgPushHandoverStore, PrometheusOutboxMetrics>;
fn worker(pool: &PgPool, metrics: &ServerMetrics) -> Worker {
    PushHandoverWorker::new(
        PgPushHandoverStore::new(pool.clone()),
        Arc::new(metrics.outbox()),
    )
}

#[track_caller]
fn assert_series(metrics: &ServerMetrics, expected: &[(&str, i64)]) {
    let text = metrics.encode_prometheus_text().unwrap();
    for (series, value) in expected {
        let line = format!("{series} {value}");
        assert!(text.lines().any(|l| l == line), "missing `{line}`:\n{text}");
    }
}
const PUBLISHED: &str = "relay_outbox_attempts_total{outcome=\"published\"}";
const FAILED: &str = "relay_outbox_attempts_total{outcome=\"failed\"}";
const DEAD: &str = "relay_outbox_dead_letter_total";
const ERRORS: &str = "relay_outbox_batch_errors_total";
const NOT_CONFIGURED: &str =
    "relay_push_handovers_without_attempt_total{reason=\"not_configured\"}";

/// N1-08, both cases. Catches: a no-op that reports delivery, a backlog of attempts while sending
/// is off, and a job settled without its reason.
#[tokio::test]
async fn while_sending_is_off_every_push_settles_as_not_configured() {
    let (_container, pool) = database().await;
    let send = chat(&pool).await;
    let metrics = ServerMetrics::new();
    for switched_off_later in [false, true] {
        if switched_off_later {
            run_sql(
                &pool,
                "UPDATE push_delivery_control SET started_at = now(), enabled = true;
                 UPDATE push_delivery_control SET enabled = false",
            )
            .await;
        }
        // A new worker for each message: a restart while still off changes nothing.
        for _ in 0..2 {
            send().await;
            let mut worker = worker(&pool, &metrics);
            assert!(worker.handover_next().await.unwrap());
            assert!(!worker.handover_next().await.unwrap());
        }
    }
    let settled = "SELECT count(*) FROM outbox_events
                   WHERE topic = 'push' AND published_at IS NOT NULL AND attempts = 0";
    assert_eq!(count(&pool, settled).await, 4);
    assert_eq!(count(&pool, "SELECT count(*) FROM push_attempts").await, 0);
    assert_series(
        &metrics,
        &[
            (NOT_CONFIGURED, 4),
            (PUBLISHED, 4),
            (FAILED, 0),
            (ERRORS, 0),
        ],
    );
    // Every documented reason is exported from the start, and no other.
    let text = metrics.encode_prometheus_text().unwrap();
    let reasons: Vec<_> = text
        .lines()
        .filter_map(|l| l.strip_prefix("relay_push_handovers_without_attempt_total{reason=\""))
        .map(|l| l.split('"').next().unwrap())
        .collect();
    for reason in [
        "not_configured",
        "before_start",
        "not_a_message",
        "event_missing",
        "no_device",
    ] {
        assert!(reasons.contains(&reason), "{reason}: {reasons:?}");
    }
    assert_eq!(reasons.len(), 5);
}

/// N1-06 and the dead-job half of N1-24. Catches: an aborted transaction that prevents recording
/// the failure, a missing backoff, a job dead too early or never, and a failed alert that touches
/// the message or its sender.
#[tokio::test]
async fn a_push_that_always_fails_ends_dead_and_leaves_the_message_alone() {
    let (_container, pool) = database().await;
    let send = chat(&pool).await;
    let metrics = ServerMetrics::new();
    send().await;
    let effects = "SELECT (SELECT count(*) FROM messages WHERE body IS NOT NULL) * 100
                   + (SELECT count(*) FROM user_events) * 10 + (SELECT count(*) FROM outbox_events)";
    assert_eq!(count(&pool, effects).await, 123);
    let id = count(&pool, "SELECT id FROM outbox_events WHERE topic = 'push'").await;
    run_sql(&pool, BREAK_SETTLING).await;
    for attempt in 1..=MAX_ATTEMPTS {
        let before = OffsetDateTime::now_utc();
        assert!(worker(&pool, &metrics).handover_next().await.unwrap());
        let (published, dead, attempts, next_attempt) = job(&pool, id).await;
        assert!(!published);
        assert_eq!(attempts, i32::try_from(attempt).unwrap());
        assert_eq!(dead, attempt == MAX_ATTEMPTS);
        let delay = next_attempt - before - backoff(attempt - 1);
        assert!(
            delay > -Duration::milliseconds(1) && delay < Duration::minutes(1),
            "{delay}"
        );
        if backoff(attempt - 1) > Duration::minutes(1) {
            assert!(
                !worker(&pool, &metrics).handover_next().await.unwrap(),
                "backoff"
            );
        }
        run_sql(&pool, MAKE_DUE).await;
    }
    // A dead job is never claimed again, even when nothing fails any more.
    run_sql(&pool, REPAIR).await;
    assert!(!worker(&pool, &metrics).handover_next().await.unwrap());
    assert_eq!(count(&pool, effects).await, 123);
    assert_eq!(count(&pool, "SELECT count(*) FROM push_attempts").await, 0);
    let failed = i64::from(MAX_ATTEMPTS);
    assert_series(
        &metrics,
        &[
            (FAILED, failed),
            (DEAD, 1),
            (PUBLISHED, 0),
            (NOT_CONFIGURED, 0),
            (ERRORS, 0),
        ],
    );
}

/// N1-21. Catches: a failing push job that rolls back or delays wakes or other pushes, wakes that
/// claim push rows, and a failed commit taken for a success.
#[tokio::test]
async fn a_failing_push_holds_up_neither_wakes_nor_other_pushes() {
    let (_container, pool) = database().await;
    for (fault, head) in [(BREAK_SETTLING, 2), (BREAK_COMMIT, 3)] {
        run_sql(&pool, fault).await;
        let user = UserId(Uuid::now_v7());
        let failing = insert_push(&pool, r#"{"event_head": 1}"#).await;
        let wake = insert(&pool, "wake", user, &format!("{{\"event_head\": {head}}}")).await;
        let other = insert_push(&pool, r#"{"event_head": 2}"#).await;

        let (metrics, wake_metrics) = (ServerMetrics::new(), ServerMetrics::new());
        let bus = Arc::new(InProcessWakeBus::default());
        let woken = bus.subscribe(user).await.unwrap();
        let mut publisher = OutboxPublisher::new(
            PgOutboxStore::new(pool.clone()),
            bus,
            Arc::new(wake_metrics.outbox()),
        );
        let mut pushes = worker(&pool, &metrics);
        let before = OffsetDateTime::now_utc();
        let (wakes, handed_over) = tokio::join!(publisher.publish_batch(), async {
            [pushes.handover_next().await, pushes.handover_next().await]
        });
        assert_eq!(wakes, Ok(1), "the wake batch holds wakes only");
        assert_eq!(*woken.borrow(), Some(EventSeq(head)));
        assert!(job(&pool, wake).await.0);
        assert_eq!(handed_over, [Ok(true), Ok(true)]);
        let (published, dead, attempts, next_attempt) = job(&pool, failing).await;
        assert_eq!(
            (published, dead, attempts),
            (false, false, EARLIER + 1),
            "{fault}"
        );
        assert!(next_attempt > before + Duration::minutes(1));
        assert!(job(&pool, other).await.0);
        assert_series(
            &metrics,
            &[(PUBLISHED, 1), (FAILED, 1), (DEAD, 0), (ERRORS, 0)],
        );
        assert_series(&wake_metrics, &[(PUBLISHED, 1), (FAILED, 0), (ERRORS, 0)]);
        run_sql(&pool, REPAIR).await;
    }
    assert_eq!(count(&pool, "SELECT count(*) FROM push_attempts").await, 0);
}

/// N1-28. Catches: a late failure that reopens or kills a job which another worker has published
/// or already counted, or that is taken for recorded although the job is gone.
#[tokio::test]
async fn a_late_failure_never_overwrites_a_job_that_moved_on() {
    let (_container, pool) = database().await;
    let [mut a, mut b] = [(); 2].map(|()| PgPushHandoverStore::new(pool.clone()));
    let id = insert_push(&pool, r#"{"event_head": 1}"#).await;
    run_sql(&pool, BREAK_SETTLING).await;
    let claimed = |attempts| ClaimedPush { id, attempts };
    let failure = a.handover_one().await.map_err(|failure| failure.claimed);
    assert_eq!(failure, Err(Some(claimed(EARLIER))));
    let later = OffsetDateTime::now_utc() + Duration::hours(1);

    // Another worker counts the same failure first: it counts once.
    assert!(
        b.record_failure(claimed(EARLIER), later, false)
            .await
            .unwrap()
    );
    assert!(
        !a.record_failure(claimed(EARLIER), later, true)
            .await
            .unwrap()
    );
    let (published, dead, attempts, _) = job(&pool, id).await;
    assert_eq!((published, dead, attempts), (false, false, EARLIER + 1));

    // Another worker publishes the job first.
    run_sql(&pool, MAKE_DUE).await;
    let failure = a.handover_one().await.map_err(|failure| failure.claimed);
    assert_eq!(failure, Err(Some(claimed(EARLIER + 1))));
    run_sql(&pool, REPAIR).await;
    assert_eq!(
        b.handover_one().await,
        Ok(HandoverOutcome::WithoutAttempt(
            HandoverSkipReason::NotConfigured
        ))
    );
    let published = job(&pool, id).await;
    assert!(published.0);
    assert!(
        !a.record_failure(claimed(EARLIER + 1), later, true)
            .await
            .unwrap()
    );
    assert_eq!(job(&pool, id).await, published);

    // The removal of a deleted account takes the job away meanwhile (ADR-062).
    run_sql(&pool, "DELETE FROM outbox_events").await;
    assert!(
        !a.record_failure(claimed(EARLIER + 1), later, true)
            .await
            .unwrap()
    );
}

/// A pool with one connection, which breaks at its first COMMIT. PostgreSQL gets that COMMIT only
/// if `delivered`; the client learns of the break, without any answer, once `meanwhile` is done.
async fn pool_broken_at_commit(
    pool: &PgPool,
    delivered: bool,
    meanwhile: impl Future<Output = ()> + Send + 'static,
) -> PgPool {
    let options = PgConnectOptions::clone(&pool.connect_options());
    let server = (options.get_host().to_owned(), options.get_port());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut client, _) = listener.accept().await.unwrap();
        let mut database = TcpStream::connect(server.clone()).await.unwrap();
        let (mut question, mut answer) = ([0; 8192], [0; 8192]);
        loop {
            tokio::select! {
                read = client.read(&mut question) => {
                    let sent = &question[..read.unwrap()];
                    let commit = sent.windows(7).any(|bytes| bytes == b"COMMIT\0");
                    if !commit || delivered {
                        database.write_all(sent).await.unwrap();
                    }
                    if commit {
                        break;
                    }
                }
                read = database.read(&mut answer) => {
                    client.write_all(&answer[..read.unwrap()]).await.unwrap();
                }
            }
        }
        if delivered {
            // The answer proves the commit; the client never sees it.
            let read = database.read(&mut answer).await.unwrap();
            assert!(answer[..read].windows(7).any(|bytes| bytes == b"COMMIT\0"));
        }
        drop(database);
        meanwhile.await;
        drop(client);
        let (mut client, _) = listener.accept().await.unwrap();
        let mut database = TcpStream::connect(server).await.unwrap();
        let _ = copy_bidirectional(&mut client, &mut database).await;
    });
    PgPoolOptions::new()
        .max_connections(1)
        .connect_lazy_with(options.host("127.0.0.1").port(port))
}

/// D63. Catches: a commit whose answer was lost taken for a failure, which would spend an attempt
/// or run the job again, and a count for a commit that nobody can attribute.
#[tokio::test]
async fn a_lost_commit_answer_neither_fails_nor_counts_the_job() {
    let (_container, pool) = database().await;
    let metrics = ServerMetrics::new();
    let id = insert_push(&pool, r#"{"event_head": 1}"#).await;
    let broken = pool_broken_at_commit(&pool, true, async {}).await;
    let mut worker = worker(&broken, &metrics);
    assert_eq!(worker.handover_next().await, Ok(true));
    let (published, dead, attempts, _) = job(&pool, id).await;
    assert_eq!((published, dead, attempts), (true, false, EARLIER));
    assert_eq!(worker.handover_next().await, Ok(false), "handled once");
    assert_series(
        &metrics,
        &[
            (PUBLISHED, 0),
            (NOT_CONFIGURED, 0),
            (FAILED, 0),
            (ERRORS, 0),
        ],
    );
}

/// D63. Catches: two workers that both count one job, because the one whose commit was lost finds
/// it published by the other.
#[tokio::test]
async fn a_job_published_by_another_worker_after_a_lost_commit_counts_once() {
    let (_container, pool) = database().await;
    let metrics = Arc::new(ServerMetrics::new());
    let id = insert_push(&pool, r#"{"event_head": 1}"#).await;
    let (other_pool, other_metrics) = (pool.clone(), Arc::clone(&metrics));
    let broken = pool_broken_at_commit(&pool, false, async move {
        // PostgreSQL rolls the first claim back when it notices the break.
        let mut other = worker(&other_pool, &other_metrics);
        while !other.handover_next().await.unwrap() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await;
    assert_eq!(
        worker(&broken, &metrics).handover_next().await,
        Ok(true),
        "the worker goes on to the next job"
    );
    let (published, dead, attempts, _) = job(&pool, id).await;
    assert_eq!((published, dead, attempts), (true, false, EARLIER));
    assert_series(
        &metrics,
        &[
            (PUBLISHED, 1),
            (NOT_CONFIGURED, 1),
            (FAILED, 0),
            (ERRORS, 0),
        ],
    );
}

/// Catches: a claim that waits for another worker's job or takes it a second time.
#[tokio::test]
async fn workers_claiming_at_the_same_time_take_different_jobs() {
    let (_container, pool) = database().await;
    let metrics = Arc::new(ServerMetrics::new());
    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.push(insert_push(&pool, r#"{"event_head": 1}"#).await);
    }
    races::pause_after(
        &pool,
        "UPDATE",
        "outbox_events",
        "NEW.published_at IS NOT NULL",
    )
    .await;
    let deadlocks = races::deadlock_count(&pool).await;
    let hold = races::hold_advisory(&pool).await;
    let tasks = [(); 2].map(|()| {
        let (pool, metrics) = (pool.clone(), Arc::clone(&metrics));
        tokio::spawn(async move { worker(&pool, &metrics).handover_next().await })
    });
    // Both have claimed and settled a job before either of them may commit.
    races::wait_for_wait_event_count(&pool, "advisory", 2).await;
    hold.rollback().await.unwrap();
    for task in tasks {
        assert_eq!(task.await.unwrap(), Ok(true));
    }
    let mut published = Vec::new();
    for id in ids {
        published.push(job(&pool, id).await.0);
    }
    assert_eq!(published, [true, true, false], "the two oldest, once each");
    assert_series(&metrics, &[(PUBLISHED, 2), (FAILED, 0), (ERRORS, 0)]);
    assert_eq!(races::deadlock_count(&pool).await, deadlocks);
}

/// N1-29. Catches: a malformed first payload that blocks the pushes behind it.
#[tokio::test]
async fn an_unreadable_payload_is_a_failure_and_the_next_push_is_handled() {
    let (_container, pool) = database().await;
    let metrics = ServerMetrics::new();
    let unreadable = insert_push(&pool, r#"{"event_head": "SECRET"}"#).await;
    let valid = insert_push(&pool, r#"{"event_head": 2}"#).await;
    let mut worker = worker(&pool, &metrics);
    let before = OffsetDateTime::now_utc();
    assert!(worker.handover_next().await.unwrap());
    let (published, dead, attempts, next_attempt) = job(&pool, unreadable).await;
    assert_eq!((published, dead, attempts), (false, false, EARLIER + 1));
    assert!(next_attempt > before + Duration::minutes(1));
    assert!(!job(&pool, valid).await.0);
    assert!(worker.handover_next().await.unwrap());
    assert!(job(&pool, valid).await.0);
    assert_series(
        &metrics,
        &[
            (PUBLISHED, 1),
            (FAILED, 1),
            (NOT_CONFIGURED, 1),
            (ERRORS, 0),
        ],
    );
}

/// The switch must stay off until attempts can be created. Catches: a server that is switched on
/// too early and loses alerts as settled or dead jobs instead of keeping them and raising an error.
#[tokio::test]
async fn switched_on_without_attempts_keeps_the_job_and_reports_an_error() {
    let (_container, pool) = database().await;
    let metrics = ServerMetrics::new();
    let id = insert_push(&pool, r#"{"event_head": 1}"#).await;
    let untouched = job(&pool, id).await;
    run_sql(
        &pool,
        "UPDATE push_delivery_control SET started_at = now(), enabled = true",
    )
    .await;
    let mut worker = worker(&pool, &metrics);
    for _ in 0..=MAX_ATTEMPTS {
        assert_eq!(
            worker.handover_next().await,
            Err(OutboxError::AttemptsUnavailable)
        );
    }
    assert_eq!(job(&pool, id).await, untouched);
    let errors = i64::from(MAX_ATTEMPTS) + 1;
    assert_series(
        &metrics,
        &[(PUBLISHED, 0), (FAILED, 0), (DEAD, 0), (ERRORS, errors)],
    );
    run_sql(&pool, "UPDATE push_delivery_control SET enabled = false").await;
    assert!(worker.handover_next().await.unwrap());
    assert!(job(&pool, id).await.0);
}

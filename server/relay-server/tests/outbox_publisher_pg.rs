#![allow(clippy::unwrap_used)]
use relay_domain::{EventSeq, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::{
        outbox::{
            InProcessWakeBus, OutboxRow, OutboxWriter, Topic, WakeBus, WakePayload,
            publisher::{AtomicOutboxMetrics, NoopPushPublisher, OutboxPublisher},
        },
        postgres::{
            self,
            outbox::{PgOutboxStore, PgOutboxWriter},
        },
    },
};
use std::{sync::Arc, time::Duration};
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ImageExt, runners::AsyncRunner},
};
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn drains_written_rows_and_wakes_latest_head() {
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
    let user = UserId(uuid::Uuid::now_v7());
    let rows = [1, 2].map(|head| OutboxRow {
        topic: Topic::Wake,
        user_id: user,
        payload: WakePayload {
            event_head: EventSeq(head),
        },
    });
    let mut tx = pool.begin().await.unwrap();
    PgOutboxWriter.insert_rows(&mut tx, &rows).await.unwrap();
    tx.commit().await.unwrap();
    let bus = InProcessWakeBus::default();
    let mut receiver = bus.subscribe(user).await.unwrap();
    let cancel = CancellationToken::new();
    let publisher = OutboxPublisher::new(
        PgOutboxStore::new(pool.clone()),
        bus,
        NoopPushPublisher,
        Arc::new(AtomicOutboxMetrics::default()),
    );
    let task = tokio::spawn(publisher.run(cancel.clone()));
    // Hang detector only; publishing through the container is not a latency assertion.
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM outbox_events WHERE published_at IS NULL")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            if count == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(*receiver.borrow_and_update(), Some(EventSeq(2)));
    cancel.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn purge_is_bounded_idempotent_and_keeps_dead_rows() {
    use relay_server::infrastructure::outbox::OutboxStore;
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
    sqlx::query("INSERT INTO outbox_events (topic, user_id, payload, published_at, dead) SELECT 'wake', $1, '{}', now() - interval '8 days', n = 4 FROM generate_series(1, 4) n")
        .bind(uuid::Uuid::now_v7()).execute(&pool).await.unwrap();
    let mut store = PgOutboxStore::new(pool.clone());
    let cutoff = time::OffsetDateTime::now_utc() - time::Duration::days(7);
    assert_eq!(store.delete_published_batch(cutoff, 2).await.unwrap(), 2);
    assert_eq!(store.delete_published_batch(cutoff, 2).await.unwrap(), 1);
    assert_eq!(store.delete_published_batch(cutoff, 2).await.unwrap(), 0);
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox_events WHERE dead")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(remaining, 1);
}

#[tokio::test]
async fn batch_rollback_on_later_row_error_leaves_metrics_unchanged_and_retry_counts_once() {
    use relay_server::{
        infrastructure::outbox::{MAX_ATTEMPTS, publisher::PushPublisher},
        observability::ServerMetrics,
    };

    struct FailingPush;
    impl PushPublisher for FailingPush {
        async fn publish(
            &self,
            _: UserId,
            _: WakePayload,
        ) -> Result<(), relay_server::infrastructure::outbox::OutboxError> {
            Err(relay_server::infrastructure::outbox::OutboxError::InvalidRow)
        }
    }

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

    let user = UserId(uuid::Uuid::now_v7());
    let row1_id: i64 = sqlx::query_scalar(
        "INSERT INTO outbox_events (topic, user_id, payload, attempts, next_attempt)
         VALUES ('push', $1, '{\"event_head\": 1}'::jsonb, $2, now() - interval '1 second')
         RETURNING id",
    )
    .bind(user.0)
    .bind(i32::try_from(MAX_ATTEMPTS - 1).unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    let row2_id: i64 = sqlx::query_scalar(
        "INSERT INTO outbox_events (topic, user_id, payload, attempts, next_attempt)
         VALUES ('wake', $1, '{\"event_head\": 2}'::jsonb, 0, now() - interval '1 second')
         RETURNING id",
    )
    .bind(user.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(row1_id < row2_id);

    // Fail the later row's UPDATE inside the shared batch transaction.
    sqlx::query(
        "CREATE FUNCTION fail_wake_update() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF NEW.topic = 'wake' THEN
                 RAISE EXCEPTION 'injected update failure';
             END IF;
             RETURN NEW;
         END; $$",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER fail_wake_update_trg
         BEFORE UPDATE ON outbox_events
         FOR EACH ROW EXECUTE FUNCTION fail_wake_update()",
    )
    .execute(&pool)
    .await
    .unwrap();

    let metrics = Arc::new(ServerMetrics::new());
    let mut publisher = OutboxPublisher::new(
        PgOutboxStore::new(pool.clone()),
        InProcessWakeBus::default(),
        FailingPush,
        Arc::new(metrics.outbox()),
    );

    // First batch fails on row 2, rolling back row 1's mark_dead.
    assert!(publisher.publish_batch().await.is_err());

    let table_dead: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox_events WHERE dead")
        .fetch_one(&pool)
        .await
        .unwrap();
    let table_published: i64 =
        sqlx::query_scalar("SELECT count(*) FROM outbox_events WHERE published_at IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(table_dead, 0);
    assert_eq!(table_published, 0);

    let text = metrics.encode_prometheus_text().unwrap();
    assert!(
        text.contains("relay_outbox_attempts_total{outcome=\"published\"} 0\n"),
        "{text}"
    );
    assert!(
        text.contains("relay_outbox_attempts_total{outcome=\"failed\"} 0\n"),
        "{text}"
    );
    assert!(
        text.contains("relay_outbox_dead_letter_total 0\n"),
        "{text}"
    );
    assert!(
        text.contains(&format!("relay_outbox_dead_letter_rows {table_dead}\n")),
        "{text}"
    );
    assert!(
        text.contains("relay_outbox_batch_errors_total 1\n"),
        "{text}"
    );

    // Remove the trigger, ensure rollback locks released, and retry.
    sqlx::query("DROP TRIGGER fail_wake_update_trg ON outbox_events")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DROP FUNCTION fail_wake_update()")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("SELECT id FROM outbox_events WHERE id IN ($1, $2) FOR UPDATE")
        .bind(row1_id)
        .bind(row2_id)
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(publisher.publish_batch().await.unwrap(), 2);

    let table_dead_after: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox_events WHERE dead")
        .fetch_one(&pool)
        .await
        .unwrap();
    let table_published_after: i64 =
        sqlx::query_scalar("SELECT count(*) FROM outbox_events WHERE published_at IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(table_dead_after, 1);
    assert_eq!(table_published_after, 1);

    let text_after = metrics.encode_prometheus_text().unwrap();
    assert!(
        text_after.contains("relay_outbox_attempts_total{outcome=\"published\"} 1\n"),
        "{text_after}"
    );
    assert!(
        text_after.contains("relay_outbox_attempts_total{outcome=\"failed\"} 1\n"),
        "{text_after}"
    );
    assert!(
        text_after.contains("relay_outbox_dead_letter_total 1\n"),
        "{text_after}"
    );
    assert!(
        text_after.contains(&format!(
            "relay_outbox_dead_letter_rows {table_dead_after}\n"
        )),
        "{text_after}"
    );
    assert!(
        text_after.contains("relay_outbox_batch_errors_total 1\n"),
        "{text_after}"
    );
}

#[tokio::test]
async fn lag_tracks_oldest_pending_row_and_clamps_future() {
    use relay_server::infrastructure::outbox::OutboxStore;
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
    let mut store = PgOutboxStore::new(pool.clone());
    assert_eq!(store.lag().await.unwrap(), Duration::ZERO);
    sqlx::query("INSERT INTO outbox_events (topic, user_id, payload, next_attempt, published_at, dead) VALUES ('wake', $1, '{}', now() - interval '2 hours', now(), false), ('wake', $1, '{}', now() - interval '3 hours', NULL, true), ('wake', $1, '{}', now() + interval '1 hour', NULL, false)")
        .bind(uuid::Uuid::now_v7()).execute(&pool).await.unwrap();
    assert_eq!(store.lag().await.unwrap(), Duration::ZERO);
    sqlx::query("INSERT INTO outbox_events (topic, user_id, payload, next_attempt) VALUES ('wake', $1, '{}', now() - interval '1 minute'), ('wake', $1, '{}', now() - interval '2 minutes')")
        .bind(uuid::Uuid::now_v7()).execute(&pool).await.unwrap();
    let lag = store.lag().await.unwrap();
    assert!(lag >= Duration::from_secs(120) && lag < Duration::from_secs(150));
}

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

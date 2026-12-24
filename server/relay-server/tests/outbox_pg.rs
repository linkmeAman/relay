#![allow(clippy::unwrap_used)]

use relay_domain::{EventSeq, UserId};
use relay_server::{
    config::DatabaseConfig,
    infrastructure::{
        outbox::{OutboxError, OutboxRow, OutboxStore, OutboxWriter, Topic, WakePayload},
        postgres::{
            self,
            outbox::{PgOutboxStore, PgOutboxWriter},
        },
    },
};
use sqlx::PgPool;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

async fn database() -> (ContainerAsync<Postgres>, PgPool) {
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
    (container, pool)
}

fn row(head: u64) -> OutboxRow {
    OutboxRow {
        topic: Topic::Wake,
        user_id: UserId(Uuid::now_v7()),
        payload: WakePayload {
            event_head: EventSeq(head),
        },
    }
}

async fn insert(pool: &PgPool, rows: &[OutboxRow]) {
    let mut tx = pool.begin().await.unwrap();
    PgOutboxWriter.insert_rows(&mut tx, rows).await.unwrap();
    tx.commit().await.unwrap();
}

async fn wait_for_unlock(pool: &PgPool, id: i64) {
    // Transaction drop queues rollback; wait before the next SKIP LOCKED claim.
    sqlx::query("SELECT id FROM outbox_events WHERE id = $1 FOR UPDATE")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn insert_uses_the_callers_transaction_and_validates_event_range() {
    let (_container, pool) = database().await;
    let mut tx = pool.begin().await.unwrap();
    PgOutboxWriter
        .insert_rows(&mut tx, &[row(1)])
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM outbox_events")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        PgOutboxWriter.insert_rows(&mut tx, &[row(u64::MAX)]).await,
        Err(OutboxError::InvalidRow)
    );
    tx.rollback().await.unwrap();
    insert(&pool, &[row(42)]).await;
    let mut store = PgOutboxStore::new(pool);
    let claimed = store.claim_batch(100).await.unwrap();
    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].payload.event_head, EventSeq(42));
    assert_eq!(claimed[0].topic, Topic::Wake);
    assert_eq!(claimed[0].attempts, 0);
}

#[tokio::test]
async fn parallel_claims_skip_locks_and_dropped_claims_are_recoverable() {
    let (_container, pool) = database().await;
    insert(&pool, &[row(1), row(2)]).await;
    let mut first = PgOutboxStore::new(pool.clone());
    let mut second = PgOutboxStore::new(pool.clone());
    let (a, b) = tokio::join!(first.claim_batch(1), second.claim_batch(1));
    let a = a.unwrap();
    let b = b.unwrap();
    assert_eq!(a.len(), 1);
    assert_eq!(b.len(), 1);
    assert_ne!(a[0].id, b[0].id);
    assert_eq!(first.claim_batch(1).await, Err(OutboxError::InvalidClaim));
    assert_eq!(
        first.mark_published(&[b[0].id]).await,
        Err(OutboxError::InvalidClaim)
    );
    drop(first);
    second.mark_published(&[b[0].id]).await.unwrap();
    wait_for_unlock(&pool, a[0].id).await;
    let retry = second.claim_batch(1).await.unwrap();
    assert_eq!(retry[0].id, a[0].id);
    second.mark_published(&[a[0].id]).await.unwrap();
    assert!(second.claim_batch(100).await.unwrap().is_empty());
}

#[tokio::test]
async fn failed_rows_defer_and_dead_rows_are_excluded() {
    let (_container, pool) = database().await;
    insert(&pool, &[row(1), row(2)]).await;
    let mut store = PgOutboxStore::new(pool.clone());
    let batch = store.claim_batch(100).await.unwrap();
    let deadline = OffsetDateTime::now_utc() + Duration::hours(1);
    store.mark_failed(batch[0].id, deadline).await.unwrap();
    let mut other = PgOutboxStore::new(pool.clone());
    assert!(other.claim_batch(100).await.unwrap().is_empty());
    assert_eq!(other.dead_letter_count().await.unwrap(), 0);
    store.mark_dead(batch[1].id).await.unwrap();
    assert_eq!(store.dead_letter_count().await.unwrap(), 1);
    let (attempts, next_attempt, published): (i32, OffsetDateTime, Option<OffsetDateTime>) =
        sqlx::query_as(
            "SELECT attempts, next_attempt, published_at FROM outbox_events WHERE id = $1",
        )
        .bind(batch[0].id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(attempts, 1);
    assert!((next_attempt - deadline).abs() < Duration::microseconds(1));
    assert!(published.is_none());
    assert!(store.claim_batch(100).await.unwrap().is_empty());
    sqlx::query("UPDATE outbox_events SET next_attempt = now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();
    let retry = store.claim_batch(100).await.unwrap();
    assert_eq!(retry.len(), 1);
    assert_eq!(retry[0].id, batch[0].id);
    assert_eq!(retry[0].attempts, 1);
    store.mark_published(&[retry[0].id]).await.unwrap();
}

#[tokio::test]
async fn cleanup_deletes_only_published_rows_strictly_before_cutoff() {
    let (_container, pool) = database().await;
    insert(&pool, &[row(1), row(2), row(3), row(4), row(5)]).await;
    let mut store = PgOutboxStore::new(pool.clone());
    let batch = store.claim_batch(100).await.unwrap();
    store
        .mark_published(&[batch[0].id, batch[1].id, batch[2].id])
        .await
        .unwrap();
    store.mark_dead(batch[3].id).await.unwrap();
    store
        .mark_failed(batch[4].id, OffsetDateTime::now_utc() + Duration::hours(1))
        .await
        .unwrap();
    let cutoff = (OffsetDateTime::now_utc() - Duration::days(7))
        .replace_nanosecond(0)
        .unwrap();
    for (id, published) in [
        (batch[0].id, cutoff - Duration::seconds(1)),
        (batch[1].id, cutoff),
        (batch[2].id, cutoff + Duration::seconds(1)),
    ] {
        sqlx::query("UPDATE outbox_events SET published_at = $2 WHERE id = $1")
            .bind(id)
            .bind(published)
            .execute(&pool)
            .await
            .unwrap();
    }
    assert_eq!(store.delete_published_before(cutoff).await.unwrap(), 1);
    let remaining: Vec<i64> = sqlx::query_scalar("SELECT id FROM outbox_events ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(
        remaining,
        batch[1..].iter().map(|row| row.id).collect::<Vec<_>>()
    );

    // A restarted publisher claims only the failed row, never a published or dead one.
    sqlx::query("UPDATE outbox_events SET next_attempt = now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();
    drop(store);
    let mut restarted = PgOutboxStore::new(pool);
    let claimed = restarted.claim_batch(100).await.unwrap();
    assert_eq!(
        claimed.iter().map(|row| row.id).collect::<Vec<_>>(),
        [batch[4].id]
    );
}

#[tokio::test]
async fn dropping_a_partly_settled_batch_rolls_back_all_outcomes() {
    let (_container, pool) = database().await;
    insert(&pool, &[row(1), row(2)]).await;
    let mut store = PgOutboxStore::new(pool.clone());
    let batch = store.claim_batch(100).await.unwrap();
    store.mark_published(&[batch[0].id]).await.unwrap();
    drop(store);
    wait_for_unlock(&pool, batch[0].id).await;
    let mut restarted = PgOutboxStore::new(pool);
    let recovered = restarted.claim_batch(100).await.unwrap();
    assert_eq!(recovered, batch);
    let ids: Vec<_> = recovered.iter().map(|row| row.id).collect();
    restarted.mark_published(&ids).await.unwrap();
}

#[tokio::test]
async fn claims_are_ordered_and_capped_at_one_hundred() {
    let (_container, pool) = database().await;
    let rows: Vec<_> = (0..101).map(row).collect();
    insert(&pool, &rows).await;
    let mut store = PgOutboxStore::new(pool.clone());
    assert!(store.claim_batch(0).await.unwrap().is_empty());
    let batch = store.claim_batch(u32::MAX).await.unwrap();
    assert_eq!(batch.len(), 100);
    assert!(batch.windows(2).all(|pair| pair[0].id < pair[1].id));
    let ids: Vec<_> = batch.iter().map(|row| row.id).collect();
    store.mark_published(&ids).await.unwrap();
    let last = store.claim_batch(100).await.unwrap();
    assert_eq!(last.len(), 1);
    assert!(last[0].id > batch[99].id);
    store.mark_published(&[last[0].id]).await.unwrap();
}

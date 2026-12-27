//! Push control and retention on PostgreSQL (ADR-059, BE-049).
#![allow(clippy::unwrap_used)]
#[path = "common/database.rs"]
mod database;

use relay_domain::UserId;
use relay_server::{
    config::DatabaseConfig,
    infrastructure::postgres::{
        self,
        push_attempts::{PgPushControl, PgRemovalPushAttempts, maintain_push},
    },
    modules::deletion::RemovalPushAttempts,
};
use sqlx::PgPool;
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

async fn setup() -> (database::Guard, PgPool) {
    let (guard, url) = database::start().await;
    let config =
        DatabaseConfig::from_env(|key| (key == "RELAY_DATABASE_URL").then(|| url.clone())).unwrap();
    let pool = postgres::connect_pool(&config).await.unwrap();
    postgres::run_migrations(&pool).await.unwrap();
    (guard, pool)
}

async fn attempt(pool: &PgPool, user: Uuid, state: &str, age: i64) {
    sqlx::query("INSERT INTO push_attempts (id, user_id, device_id, push_generation, kind, conversation_id, event_seq, message_seq, state, claim_until, next_attempt, expires_at, finalized_at) VALUES ($1, $2, $3, 0, 'message', $4, 1, 1, $5, CASE WHEN $5 = 'sending' THEN now() + interval '1 hour' END, now() - $6::bigint * interval '1 second', now() + interval '1 day', CASE WHEN $5 = 'accepted' THEN now() - $6::bigint * interval '1 second' END)")
        .bind(Uuid::now_v7()).bind(user).bind(Uuid::now_v7()).bind(Uuid::now_v7()).bind(state).bind(age).execute(pool).await.unwrap();
}

#[tokio::test]
async fn switch_keeps_first_start_and_age_ignores_off_and_future() {
    let (_guard, pool) = setup().await;
    let control = PgPushControl(pool.clone());
    assert!(!control.state().await.unwrap().enabled);
    let error = relay_server::bootstrap::dispatch(&["push-delivery", "on"])
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "this version can't send alerts yet");
    let state = control.state().await.unwrap();
    assert!(!state.enabled);
    assert!(state.started_at.is_none());
    let user = Uuid::now_v7();
    attempt(&pool, user, "waiting", 3600).await;
    attempt(&pool, user, "waiting", -3600).await;
    assert_eq!(control.oldest_due_ms().await.unwrap(), 0);
    let first = control.set_enabled(true).await.unwrap().started_at.unwrap();
    let age = control.oldest_due_ms().await.unwrap();
    assert!((3_600_000..3_610_000).contains(&age));
    let metrics = relay_server::observability::ServerMetrics::new();
    metrics.push_age(age);
    let encoded = metrics.encode_prometheus_text().unwrap();
    let reported: f64 = encoded
        .lines()
        .find_map(|line| line.strip_prefix("relay_push_oldest_due_waiting_age_seconds "))
        .unwrap()
        .parse()
        .unwrap();
    assert!((3600.0..3610.0).contains(&reported));
    for hours in [1_i64, 25] {
        control.set_enabled(false).await.unwrap();
        assert_eq!(control.oldest_due_ms().await.unwrap(), 0);
        sqlx::query(
            "UPDATE push_delivery_control SET started_at = $1::timestamptz - $2::bigint * interval '1 hour'",
        )
        .bind(first)
        .bind(hours)
        .execute(&pool)
        .await
        .unwrap();
        let saved = control.state().await.unwrap().started_at;
        assert_eq!(control.set_enabled(true).await.unwrap().started_at, saved);
    }
    sqlx::query(
        "UPDATE push_attempts SET next_attempt = now() + interval '1 hour' WHERE state = 'waiting'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(control.oldest_due_ms().await.unwrap(), 0);
}

#[tokio::test]
async fn retention_is_bounded_and_keeps_live_and_recent_attempts() {
    let (_guard, pool) = setup().await;
    let control = PgPushControl(pool.clone());
    let user = Uuid::now_v7();
    attempt(&pool, user, "waiting", 8 * 86400).await;
    attempt(&pool, user, "sending", 8 * 86400).await;
    for _ in 0..3 {
        attempt(&pool, user, "accepted", 7 * 86400 + 1).await;
    }
    attempt(&pool, user, "accepted", 7 * 86400 - 1).await;
    assert_eq!(control.delete_final_batch(2).await.unwrap(), 2);
    assert_eq!(control.delete_final_batch(2).await.unwrap(), 1);
    let states: Vec<String> = sqlx::query_scalar("SELECT state FROM push_attempts ORDER BY state")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(states, ["accepted", "sending", "waiting"]);
}

#[tokio::test]
async fn age_query_uses_waiting_index() {
    let (_guard, pool) = setup().await;
    let user = Uuid::now_v7();
    sqlx::query("INSERT INTO push_attempts (id, user_id, device_id, push_generation, kind, conversation_id, event_seq, message_seq, state, next_attempt, expires_at) SELECT gen_random_uuid(), $1, gen_random_uuid(), 0, 'message', gen_random_uuid(), 1, 1, 'waiting', now() - n * interval '1 second', now() + interval '1 day' FROM generate_series(1, 5000) n")
        .bind(user).execute(&pool).await.unwrap();
    PgPushControl(pool.clone()).set_enabled(true).await.unwrap();
    sqlx::query("ANALYZE push_attempts")
        .execute(&pool)
        .await
        .unwrap();
    let plan: Vec<String> = sqlx::query_scalar(r#"EXPLAIN WITH instant AS MATERIALIZED (SELECT clock_timestamp() AS now) SELECT COALESCE((EXTRACT(EPOCH FROM (instant.now - a.next_attempt)) * 1000)::bigint, 0) AS "age!" FROM push_delivery_control c CROSS JOIN instant LEFT JOIN LATERAL (SELECT next_attempt FROM push_attempts WHERE c.enabled AND state = 'waiting' AND next_attempt <= instant.now ORDER BY next_attempt, id LIMIT 1) a ON true WHERE c.singleton"#)
        .fetch_all(&pool).await.unwrap();
    let plan = plan.join("\n");
    assert!(plan.contains("push_attempts_due"), "{plan}");
    assert!(!plan.contains("Seq Scan on push_attempts"), "{plan}");
    assert!(PgPushControl(pool).oldest_due_ms().await.unwrap() >= 5_000_000);
}

#[tokio::test]
async fn cleanup_skips_rows_locked_by_another_cleanup() {
    let (_guard, pool) = setup().await;
    let user = Uuid::now_v7();
    for _ in 0..8 {
        attempt(&pool, user, "accepted", 8 * 86400).await;
    }
    let mut first = pool.begin().await.unwrap();
    let locked: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM push_attempts WHERE finalized_at < clock_timestamp() - interval '7 days' ORDER BY finalized_at, id LIMIT 4 FOR UPDATE SKIP LOCKED")
        .fetch_all(&mut *first).await.unwrap();
    assert_eq!(locked.len(), 4);
    let deleted = tokio::time::timeout(
        Duration::from_secs(5),
        PgPushControl(pool.clone()).delete_final_batch(4),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(deleted, 4);
    let left: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM push_attempts ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    let mut expected = locked.clone();
    expected.sort();
    assert_eq!(left, expected);
    let deleted = sqlx::query("DELETE FROM push_attempts WHERE id = ANY($1)")
        .bind(&locked)
        .execute(&mut *first)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(deleted, 4);
    first.commit().await.unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM push_attempts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn account_removal_skips_rows_locked_by_cleanup() {
    let (_guard, pool) = setup().await;
    let user = Uuid::now_v7();
    for _ in 0..8 {
        attempt(&pool, user, "accepted", 8 * 86400).await;
    }
    let mut cleanup = pool.begin().await.unwrap();
    let locked: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM push_attempts WHERE finalized_at < clock_timestamp() - interval '7 days' ORDER BY finalized_at, id LIMIT 4 FOR UPDATE SKIP LOCKED")
        .fetch_all(&mut *cleanup).await.unwrap();
    assert_eq!(locked.len(), 4);
    let mut removal = pool.begin().await.unwrap();
    let remaining = tokio::time::timeout(
        Duration::from_secs(5),
        PgRemovalPushAttempts.remove_settled(
            &mut removal,
            UserId(user),
            time::OffsetDateTime::now_utc(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(remaining);
    removal.commit().await.unwrap();
    let left: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM push_attempts WHERE user_id = $1 ORDER BY id")
            .bind(user)
            .fetch_all(&pool)
            .await
            .unwrap();
    let mut expected = locked.clone();
    expected.sort();
    assert_eq!(left, expected);
    let deleted = sqlx::query("DELETE FROM push_attempts WHERE id = ANY($1)")
        .bind(&locked)
        .execute(&mut *cleanup)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(deleted, 4);
    cleanup.commit().await.unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM push_attempts WHERE user_id = $1")
        .bind(user)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn scheduled_cleanup_drains_multiple_batches_and_stops() {
    let (_guard, pool) = setup().await;
    sqlx::query("INSERT INTO push_attempts (id, user_id, device_id, push_generation, kind, conversation_id, event_seq, message_seq, state, next_attempt, expires_at, finalized_at) SELECT gen_random_uuid(), gen_random_uuid(), gen_random_uuid(), 0, 'message', gen_random_uuid(), 1, 1, 'accepted', now(), now() + interval '1 day', now() - interval '8 days' FROM generate_series(1, 1001)")
        .execute(&pool).await.unwrap();
    let metrics = Arc::new(relay_server::observability::ServerMetrics::new());
    let cancel = CancellationToken::new();
    let task = tokio::spawn(maintain_push(
        PgPushControl(pool.clone()),
        metrics.clone(),
        cancel.clone(),
    ));
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let encoded = metrics.encode_prometheus_text().unwrap();
            if encoded.lines().any(|line| {
                line == "relay_retention_runs_total{job=\"push_cleanup\",outcome=\"ok\"} 1"
            }) {
                assert!(
                    encoded
                        .lines()
                        .any(|line| line == "relay_push_attempts_purged_total 1001")
                );
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM push_attempts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
}

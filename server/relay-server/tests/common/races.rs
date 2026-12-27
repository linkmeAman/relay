use sqlx::{PgPool, Postgres, Transaction};
use std::time::Duration;

pub async fn pause_after(pool: &PgPool, write: &str, table: &str, when: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE FUNCTION cleanup_race_pause() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN PERFORM pg_advisory_xact_lock(982341); RETURN NEW; END $$;
         CREATE TRIGGER cleanup_race_pause AFTER {write} ON {table}
         FOR EACH ROW WHEN ({when}) EXECUTE FUNCTION cleanup_race_pause();"
    )))
    .execute(pool)
    .await
    .unwrap();
}

pub async fn hold_advisory(pool: &PgPool) -> Transaction<'static, Postgres> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(982341)")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx
}

pub async fn wait_for_wait_event_count(pool: &PgPool, event: &str, minimum: i64) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE wait_event = $1 AND datname = current_database()")
                .bind(event).fetch_one(pool).await.unwrap();
            if count >= minimum { break; }
            tokio::task::yield_now().await;
        }
    }).await.expect("transaction must reach lock barrier");
}

#[allow(dead_code)]
pub async fn wait_for_lock_count(pool: &PgPool, minimum: i64) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND datname = current_database()")
                .fetch_one(pool).await.unwrap();
            if count >= minimum { break; }
            tokio::task::yield_now().await;
        }
    }).await.expect("transaction must reach lock barrier");
}

pub async fn deadlock_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT deadlocks FROM pg_stat_database WHERE datname = current_database()")
        .fetch_one(pool)
        .await
        .unwrap()
}

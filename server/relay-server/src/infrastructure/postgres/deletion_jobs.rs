//! PostgreSQL persistence for durable account cleanup jobs.
use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error},
    modules::{deletion::DeletionJobs, uow::StorageError},
};
use relay_domain::UserId;
use sqlx::PgPool;
use time::OffsetDateTime;

pub struct PgDeletionJobs(pub PgPool);

impl DeletionJobs<PgTx> for PgDeletionJobs {
    async fn any(&self) -> Result<bool, StorageError> {
        sqlx::query_scalar!("SELECT EXISTS (SELECT 1 FROM deletion_jobs) AS \"exists!\"")
            .fetch_one(&self.0)
            .await
            .map_err(storage_error("deletion.any"))
    }
    async fn create(
        &self,
        tx: &mut PgTx,
        user: UserId,
        now: OffsetDateTime,
    ) -> Result<(), StorageError> {
        sqlx::query!("INSERT INTO deletion_jobs (user_id, created_at, next_attempt_at) VALUES ($1,$2,$2) ON CONFLICT DO NOTHING", user.0, now)
            .execute(&mut **tx).await.map_err(storage_error("deletion.create"))?;
        Ok(())
    }
    async fn claim(&self) -> Result<Option<(UserId, i64, i32)>, StorageError> {
        let row = sqlx::query!("UPDATE deletion_jobs SET lease_token=lease_token+1, leased_until=clock_timestamp()+interval '5 minutes' WHERE user_id=(SELECT user_id FROM deletion_jobs WHERE finished_at IS NULL AND next_attempt_at <= clock_timestamp() AND (leased_until IS NULL OR leased_until <= clock_timestamp()) ORDER BY next_attempt_at, created_at, user_id FOR UPDATE SKIP LOCKED LIMIT 1) RETURNING user_id, lease_token, failures")
            .fetch_optional(&self.0).await.map_err(storage_error("deletion.claim"))?;
        Ok(row.map(|r| (UserId(r.user_id), r.lease_token, r.failures)))
    }
    async fn release(&self, user: UserId, token: i64, wait: bool) -> Result<bool, StorageError> {
        Ok(sqlx::query!("UPDATE deletion_jobs SET leased_until=NULL, next_attempt_at=clock_timestamp()+CASE WHEN $3 THEN interval '1 minute' ELSE interval '0 seconds' END WHERE user_id=$1 AND lease_token=$2 AND leased_until > clock_timestamp() AND finished_at IS NULL", user.0, token, wait)
            .execute(&self.0).await.map_err(storage_error("deletion.release"))?.rows_affected() != 0)
    }
    async fn fail(
        &self,
        user: UserId,
        token: i64,
        delay_minutes: i32,
    ) -> Result<bool, StorageError> {
        Ok(sqlx::query!("UPDATE deletion_jobs SET failures=failures+1, leased_until=NULL, next_attempt_at=clock_timestamp()+$3::integer * interval '1 minute' WHERE user_id=$1 AND lease_token=$2 AND leased_until > clock_timestamp() AND finished_at IS NULL", user.0, token, delay_minutes)
            .execute(&self.0).await.map_err(storage_error("deletion.fail"))?.rows_affected() != 0)
    }
    async fn finish(&self, tx: &mut PgTx, user: UserId, token: i64) -> Result<bool, StorageError> {
        Ok(sqlx::query!("UPDATE deletion_jobs SET finished_at=clock_timestamp(), leased_until=NULL WHERE user_id=$1 AND lease_token=$2 AND leased_until > clock_timestamp() AND finished_at IS NULL", user.0, token)
            .execute(&mut **tx).await.map_err(storage_error("deletion.finish"))?.rows_affected() != 0)
    }
    async fn counts(&self) -> Result<(u64, u64), StorageError> {
        let r = sqlx::query!("SELECT count(*)::bigint AS \"n!\", COALESCE(EXTRACT(EPOCH FROM (clock_timestamp()-min(created_at)))::bigint,0) AS \"age!\" FROM deletion_jobs WHERE finished_at IS NULL")
            .fetch_one(&self.0).await.map_err(storage_error("deletion.counts"))?;
        Ok((
            u64::try_from(r.n).unwrap_or(0),
            u64::try_from(r.age).unwrap_or(0),
        ))
    }
    async fn now(&self, tx: &mut PgTx) -> Result<OffsetDateTime, StorageError> {
        sqlx::query_scalar!("SELECT clock_timestamp() AS \"now!\"")
            .fetch_one(&mut **tx)
            .await
            .map_err(storage_error("deletion.now"))
    }
}

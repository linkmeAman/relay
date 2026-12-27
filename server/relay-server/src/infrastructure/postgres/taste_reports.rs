//! Taste-owned PostgreSQL queries for introduction reports (`ARC-022`, `ADR-069`).
use relay_domain::UserId;
use sqlx::types::Uuid;

use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error, taste::PgTasteRepository},
    modules::{
        taste::{ReportReason, TasteReportsRepository, UnhandledReport},
        uow::StorageError,
    },
};

impl TasteReportsRepository<PgTx> for PgTasteRepository {
    async fn find_report_target(
        &self,
        tx: &mut PgTx,
        introduction: Uuid,
        user: UserId,
    ) -> Result<Option<UserId>, StorageError> {
        let other = sqlx::query_scalar!(
            "SELECT COALESCE(
                (SELECT reported FROM taste_reports WHERE introduction_id = $1 AND reporter = $2),
                (SELECT other_user_id FROM taste_introduction_sides
                 WHERE introduction_id = $1 AND user_id = $2)
            )",
            introduction,
            user.0,
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("taste.report_target"))?;
        Ok(other.map(UserId))
    }

    async fn has_report(
        &self,
        tx: &mut PgTx,
        introduction: Uuid,
        reporter: UserId,
    ) -> Result<bool, StorageError> {
        let exists = sqlx::query_scalar!(
            "SELECT EXISTS (
                SELECT 1 FROM taste_reports
                WHERE introduction_id = $1 AND reporter = $2
            ) AS \"exists!\"",
            introduction,
            reporter.0,
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("taste.report_exists"))?;
        Ok(exists)
    }

    async fn insert_report(
        &self,
        tx: &mut PgTx,
        id: Uuid,
        reporter: UserId,
        reported: UserId,
        introduction: Uuid,
        reason: ReportReason,
    ) -> Result<bool, StorageError> {
        let res = sqlx::query!(
            "INSERT INTO taste_reports (id, reporter, reported, introduction_id, reason, created_at)
             VALUES ($1, $2, $3, $4, $5, now())
             ON CONFLICT (introduction_id, reporter) DO NOTHING",
            id,
            reporter.0,
            reported.0,
            introduction,
            reason.as_str(),
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.report_insert"))?;
        Ok(res.rows_affected() == 1)
    }

    async fn list_unhandled(&self, tx: &mut PgTx) -> Result<Vec<UnhandledReport>, StorageError> {
        let rows = sqlx::query!(
            "SELECT id, created_at, reason, reporter, reported
             FROM taste_reports
             WHERE handled_at IS NULL
             ORDER BY (reason IN ('underage', 'threat')) DESC, created_at ASC, id ASC
             LIMIT 501",
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("taste.reports_unhandled"))?;
        rows.into_iter()
            .map(|row| {
                Ok(UnhandledReport {
                    id: row.id,
                    created_at: row.created_at,
                    reason: ReportReason::parse(&row.reason).map_err(|_| StorageError)?,
                    reporter: UserId(row.reporter),
                    reported: UserId(row.reported),
                })
            })
            .collect()
    }

    async fn mark_handled(&self, tx: &mut PgTx, id: Uuid) -> Result<bool, StorageError> {
        let res = sqlx::query!(
            "UPDATE taste_reports
             SET handled_at = COALESCE(handled_at, now())
             WHERE id = $1",
            id,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.report_handle"))?;
        Ok(res.rows_affected() == 1)
    }

    async fn prune_handled_batch(
        &self,
        tx: &mut PgTx,
        kept_days: i32,
        limit: i64,
    ) -> Result<u64, StorageError> {
        let res = sqlx::query!(
            "DELETE FROM taste_reports
             WHERE id IN (
                 SELECT id FROM taste_reports
                 WHERE handled_at IS NOT NULL
                   AND handled_at < now() - make_interval(days => $1)
                 ORDER BY handled_at ASC, id ASC
                 LIMIT $2
             )",
            kept_days,
            limit,
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("taste.reports_prune"))?;
        Ok(res.rows_affected())
    }
}

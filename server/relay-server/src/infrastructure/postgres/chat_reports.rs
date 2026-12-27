//! Conversation-owned PostgreSQL chat report queries (ADR-072, ARC-022).
use relay_domain::{ConversationId, UserId};
use sqlx::types::Uuid;

use crate::{
    infrastructure::postgres::{
        PgTx, conversations::PgConversationRepository, failure::storage_error,
    },
    modules::{
        conversations::{ChatReport, ChatReportsRepository},
        uow::StorageError,
    },
};

impl ChatReportsRepository<PgTx> for PgConversationRepository {
    async fn insert_report(
        &self,
        tx: &mut PgTx,
        reporter: UserId,
        reported: UserId,
        chat: ConversationId,
        reason: relay_protocol::taste::ReportReason,
    ) -> Result<(), StorageError> {
        sqlx::query!(
            "INSERT INTO chat_reports (id, reporter, reported, conversation_id, reason)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (reporter, conversation_id) WHERE handled_at IS NULL DO NOTHING",
            Uuid::now_v7(),
            reporter.0,
            reported.0,
            chat.0,
            reason.as_str(),
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("conversations.report_insert"))?;
        Ok(())
    }

    async fn list_unhandled(&self, tx: &mut PgTx) -> Result<Vec<ChatReport>, StorageError> {
        let rows = sqlx::query!(
            "SELECT id, created_at, reason, reporter, reported, conversation_id FROM chat_reports
             WHERE handled_at IS NULL
             ORDER BY (reason IN ('underage', 'threat')) DESC, created_at, id LIMIT 501"
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("conversations.reports_unhandled"))?;
        Ok(rows
            .into_iter()
            .map(|row| ChatReport {
                id: row.id,
                created_at: row.created_at,
                reason: row.reason,
                reporter: UserId(row.reporter),
                reported: UserId(row.reported),
                conversation_id: row.conversation_id,
            })
            .collect())
    }

    async fn mark_handled(&self, tx: &mut PgTx, id: Uuid) -> Result<bool, StorageError> {
        let result = sqlx::query!(
            "UPDATE chat_reports SET handled_at = COALESCE(handled_at, now()) WHERE id = $1",
            id
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("conversations.report_handle"))?;
        Ok(result.rows_affected() == 1)
    }

    async fn prune_handled_batch(
        &self,
        tx: &mut PgTx,
        days: i32,
        limit: i64,
    ) -> Result<u64, StorageError> {
        let result = sqlx::query!(
            "DELETE FROM chat_reports WHERE id IN (
            SELECT id FROM chat_reports WHERE handled_at IS NOT NULL
              AND handled_at < now() - make_interval(days => $1)
            ORDER BY handled_at, id LIMIT $2)",
            days,
            limit
        )
        .execute(&mut **tx)
        .await
        .map_err(storage_error("conversations.reports_prune"))?;
        Ok(result.rows_affected())
    }
}

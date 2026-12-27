//! Chat report administration (ADR-072).
use std::{fmt, future::Future};

use relay_domain::{ConversationId, UserId};
use sqlx::types::Uuid;
use time::OffsetDateTime;

use crate::modules::uow::{StorageError, UnitOfWork};

#[derive(Clone)]
pub struct ChatReport {
    pub id: Uuid,
    pub created_at: OffsetDateTime,
    pub reason: String,
    pub reporter: UserId,
    pub reported: UserId,
    pub conversation_id: Uuid,
}

impl fmt::Debug for ChatReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChatReport([redacted])")
    }
}

pub trait ChatReportsRepository<Tx: Send>: Send + Sync {
    fn insert_report(
        &self,
        tx: &mut Tx,
        reporter: UserId,
        reported: UserId,
        chat: ConversationId,
        reason: relay_protocol::taste::ReportReason,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;
    fn list_unhandled(
        &self,
        tx: &mut Tx,
    ) -> impl Future<Output = Result<Vec<ChatReport>, StorageError>> + Send;
    fn mark_handled(
        &self,
        tx: &mut Tx,
        id: Uuid,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;
    fn prune_handled_batch(
        &self,
        tx: &mut Tx,
        days: i32,
        limit: i64,
    ) -> impl Future<Output = Result<u64, StorageError>> + Send;
}

pub struct ChatReportAdmin<U: UnitOfWork, R> {
    uow: U,
    repo: R,
}

impl<U: UnitOfWork, R: ChatReportsRepository<U::Tx>> ChatReportAdmin<U, R> {
    pub fn new(uow: U, repo: R) -> Self {
        Self { uow, repo }
    }

    pub async fn list_unhandled(&self) -> Result<Vec<ChatReport>, StorageError> {
        let mut tx = self.uow.begin().await?;
        let reports = self.repo.list_unhandled(&mut tx).await?;
        self.uow.commit(tx).await?;
        Ok(reports)
    }

    pub async fn mark_handled(&self, id: Uuid) -> Result<bool, StorageError> {
        let mut tx = self.uow.begin().await?;
        let found = self.repo.mark_handled(&mut tx, id).await?;
        self.uow.commit(tx).await?;
        Ok(found)
    }

    pub async fn prune_handled(&self, days: i32) -> Result<u64, StorageError> {
        if days < 0 {
            return Err(StorageError);
        }
        let mut deleted = 0_u64;
        loop {
            let mut tx = self.uow.begin().await?;
            let batch = self.repo.prune_handled_batch(&mut tx, days, 500).await?;
            self.uow.commit(tx).await?;
            deleted = deleted.saturating_add(batch);
            if batch < 500 {
                return Ok(deleted);
            }
        }
    }
}

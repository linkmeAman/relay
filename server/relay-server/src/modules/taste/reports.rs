//! Introduction reports and operator handling (`ADR-069`, `ADR-063`, `BE-006`, `SEC-001`).
use std::{fmt, future::Future, sync::Arc};

use relay_domain::{IdGenerator, UserId};
use sqlx::types::Uuid;
use time::OffsetDateTime;

use super::TasteError;
use crate::{
    infrastructure::outbox::OutboxWriter,
    modules::{
        conversations::{
            ContactStopReason, ContactStopRepository, ContactStopsService, ConversationRepository,
            ConversationsError,
        },
        sync::SyncRepository,
        uow::{EligibilityBarrier, StorageError, UnitOfWork},
        users::UserRepository,
    },
};

/// Days a handled report is retained after `handled_at`. The project owner decided this on 2026-12-26.
pub const KEPT_DAYS: i32 = 90;

pub const LIST_LIMIT: usize = 500;
const PRUNE_BATCH_LIMIT: i64 = 500;

/// Why a caller reported an introduction (`crates/relay-protocol/src/taste.rs`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReportReason {
    Spam,
    Harassment,
    Underage,
    Sexual,
    Threat,
    Other,
}

impl ReportReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Spam => "spam",
            Self::Harassment => "harassment",
            Self::Underage => "underage",
            Self::Sexual => "sexual",
            Self::Threat => "threat",
            Self::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Result<Self, TasteError> {
        match value {
            "spam" => Ok(Self::Spam),
            "harassment" => Ok(Self::Harassment),
            "underage" => Ok(Self::Underage),
            "sexual" => Ok(Self::Sexual),
            "threat" => Ok(Self::Threat),
            "other" => Ok(Self::Other),
            _ => Err(TasteError::InvalidInput),
        }
    }
}

impl TryFrom<relay_protocol::taste::ReportReason> for ReportReason {
    type Error = TasteError;

    fn try_from(reason: relay_protocol::taste::ReportReason) -> Result<Self, Self::Error> {
        Self::parse(reason.as_str())
    }
}

impl fmt::Debug for ReportReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReportReason([redacted])")
    }
}

/// One unhandled report for operator review via `matching-reports` (`ADR-069`).
#[derive(Clone, PartialEq, Eq)]
pub struct UnhandledReport {
    pub id: Uuid,
    pub created_at: OffsetDateTime,
    pub reason: ReportReason,
    pub reporter: UserId,
    pub reported: UserId,
}

impl fmt::Debug for UnhandledReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("UnhandledReport([redacted])")
    }
}

/// Taste-owned repository port for `taste_reports` (`ARC-022`).
pub trait TasteReportsRepository<Tx: Send>: Send + Sync {
    /// Finds the other user if `user` has a side in `introduction` (while the row exists) or has
    /// already reported `introduction`, without taking row locks.
    fn find_report_target(
        &self,
        tx: &mut Tx,
        introduction: Uuid,
        user: UserId,
    ) -> impl Future<Output = Result<Option<UserId>, StorageError>> + Send;

    fn has_report(
        &self,
        tx: &mut Tx,
        introduction: Uuid,
        reporter: UserId,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;

    fn insert_report(
        &self,
        tx: &mut Tx,
        id: Uuid,
        reporter: UserId,
        reported: UserId,
        introduction: Uuid,
        reason: ReportReason,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;

    fn list_unhandled(
        &self,
        tx: &mut Tx,
    ) -> impl Future<Output = Result<Vec<UnhandledReport>, StorageError>> + Send;

    fn mark_handled(
        &self,
        tx: &mut Tx,
        id: Uuid,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send;

    fn prune_handled_batch(
        &self,
        tx: &mut Tx,
        kept_days: i32,
        limit: i64,
    ) -> impl Future<Output = Result<u64, StorageError>> + Send;
}

/// Application service for filing and handling introduction reports (`ADR-069`, `ADR-063`).
pub struct ReportService<U: UnitOfWork, R, B, S, I> {
    uow: U,
    repo: R,
    barrier: B,
    stops: S,
    ids: I,
    contact_stops_enabled: bool,
}

/// Operator handle for listing, handling, and pruning reports.
pub struct ReportAdmin<U: UnitOfWork, R> {
    uow: U,
    repo: R,
}

impl<U, R> ReportAdmin<U, R>
where
    U: UnitOfWork,
    R: TasteReportsRepository<U::Tx>,
{
    pub fn new(uow: U, repo: R) -> Self {
        Self { uow, repo }
    }

    /// Lists the highest-priority 500 reports and indicates whether more remain.
    pub async fn list_unhandled(&self) -> Result<(Vec<UnhandledReport>, bool), TasteError> {
        let mut tx = self.uow.begin().await?;
        let mut reports = self.repo.list_unhandled(&mut tx).await?;
        self.uow.commit(tx).await?;
        let more = reports.len() > LIST_LIMIT;
        reports.truncate(LIST_LIMIT);
        Ok((reports, more))
    }

    /// Marks one report handled (idempotent) and returns `NotFound` if no such report exists.
    pub async fn mark_handled(&self, id: Uuid) -> Result<(), TasteError> {
        let mut tx = self.uow.begin().await?;
        let found = self.repo.mark_handled(&mut tx, id).await?;
        if !found {
            return Err(TasteError::NotFound);
        }
        self.uow.commit(tx).await?;
        Ok(())
    }

    /// Deletes handled reports older than `kept_days` after `handled_at` in bounded batches.
    pub async fn prune_handled(&self, kept_days: i32) -> Result<u64, TasteError> {
        if kept_days < 0 {
            return Err(TasteError::InvalidInput);
        }
        let mut deleted = 0_u64;
        loop {
            let mut tx = self.uow.begin().await?;
            let batch = self
                .repo
                .prune_handled_batch(&mut tx, kept_days, PRUNE_BATCH_LIMIT)
                .await?;
            self.uow.commit(tx).await?;
            deleted = deleted.saturating_add(batch);
            if batch < PRUNE_BATCH_LIMIT as u64 {
                break;
            }
        }
        Ok(deleted)
    }
}

impl<U, R, B, C, US, S, O, I> ReportService<U, R, B, Arc<ContactStopsService<U, C, US, S, O>>, I>
where
    U: UnitOfWork,
    R: TasteReportsRepository<U::Tx>,
    B: EligibilityBarrier<U::Tx>,
    C: ConversationRepository<U::Tx> + ContactStopRepository<U::Tx> + EligibilityBarrier<U::Tx>,
    US: UserRepository<U::Tx>,
    S: SyncRepository<U::Tx>,
    O: OutboxWriter<U::Tx>,
    I: IdGenerator + Send + Sync,
{
    pub fn new(
        uow: U,
        repo: R,
        barrier: B,
        stops: Arc<ContactStopsService<U, C, US, S, O>>,
        ids: I,
        contact_stops_enabled: bool,
    ) -> Self {
        Self {
            uow,
            repo,
            barrier,
            stops,
            ids,
            contact_stops_enabled,
        }
    }

    /// Files an introduction report and, when `RELAY_CONTACT_STOPS` is enabled and the other
    /// account is still active and verified, creates the caller's block (with its owner event and
    /// wake) in the same transaction in global lock order (`ADR-063`, `ADR-069`, `BE-006`).
    pub async fn report(
        &self,
        user: UserId,
        introduction: Uuid,
        reason: ReportReason,
    ) -> Result<(), TasteError> {
        let mut tx = self.uow.begin().await?;
        self.barrier.lock_shared(&mut tx).await?;

        let other = match self
            .repo
            .find_report_target(&mut tx, introduction, user)
            .await?
        {
            Some(other) => other,
            None => return Err(TasteError::NotFound),
        };

        let other_reachable = self
            .stops
            .lock_pair_and_users(&mut tx, user, other)
            .await
            .map_err(map_conversations_error)?;

        if self.repo.has_report(&mut tx, introduction, user).await? {
            self.uow.commit(tx).await?;
            return Ok(());
        }

        // A block excludes the pair, and rounds also exclude reports in either direction. After
        // a handled report is deleted after 90 days, only an existing block keeps excluding it.
        if self.contact_stops_enabled && other_reachable {
            self.stops
                .create_after_users_locked(&mut tx, user, other, ContactStopReason::Block)
                .await
                .map_err(map_conversations_error)?;
        }

        self.repo
            .insert_report(
                &mut tx,
                self.ids.new_id(),
                user,
                other,
                introduction,
                reason,
            )
            .await?;

        self.uow.commit(tx).await?;
        Ok(())
    }
}

fn map_conversations_error(err: ConversationsError) -> TasteError {
    match err {
        ConversationsError::InvalidRequest | ConversationsError::SelfPair => {
            TasteError::InvalidInput
        }
        ConversationsError::NotFound => TasteError::NotFound,
        ConversationsError::Storage(error) => TasteError::Storage(error),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn reason_and_report_redact_debug_and_parse_contract_values() {
        for (raw, expected) in [
            ("spam", ReportReason::Spam),
            ("harassment", ReportReason::Harassment),
            ("underage", ReportReason::Underage),
            ("sexual", ReportReason::Sexual),
            ("threat", ReportReason::Threat),
            ("other", ReportReason::Other),
        ] {
            assert_eq!(ReportReason::parse(raw).unwrap(), expected);
            assert_eq!(expected.as_str(), raw);
            let wire = relay_protocol::taste::ReportReason::from_wire(raw).unwrap();
            assert_eq!(ReportReason::try_from(wire).unwrap(), expected);
        }
        assert_eq!(
            ReportReason::try_from(relay_protocol::taste::ReportReason::Unknown),
            Err(TasteError::InvalidInput)
        );
        assert_eq!(
            ReportReason::parse("private"),
            Err(TasteError::InvalidInput)
        );
        assert!(!format!("{:?}", ReportReason::Threat).contains("Threat"));
        assert!(!format!("{:?}", ReportReason::Threat).contains("threat"));

        let item = UnhandledReport {
            id: Uuid::from_u128(1),
            created_at: OffsetDateTime::UNIX_EPOCH,
            reason: ReportReason::Harassment,
            reporter: UserId(Uuid::from_u128(2)),
            reported: UserId(Uuid::from_u128(3)),
        };
        let debug = format!("{item:?}");
        assert!(!debug.contains("00000000"));
        assert!(!debug.contains("Harassment"));
        assert!(!debug.contains("harassment"));
    }
}

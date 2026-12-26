//! Shared unit-of-work port (ARC-024, BE-039): one transaction spans writes made through
//! several owner modules' repositories without any module writing another's tables.
use std::future::Future;

/// Storage failure with no query text, parameters or row data attached (SEC-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("storage unavailable")]
pub struct StorageError;

/// Begins and commits transactions; dropping an uncommitted `Tx` rolls it back.
pub trait UnitOfWork: Send + Sync {
    type Tx: Send;
    fn begin(&self) -> impl Future<Output = Result<Self::Tx, StorageError>> + Send;
    fn commit(&self, tx: Self::Tx) -> impl Future<Output = Result<(), StorageError>> + Send;
}

/// Transaction-scoped eligibility barrier (ADR-065).
/// Stop and other eligibility changes take shared; a round takes exclusive and no pair lock.
/// Always acquire it before a pair lock and every row lock, never while holding either, and never
/// go from shared to exclusive. A round uses READ COMMITTED, so that its recheck reads what was
/// committed while it waited, and keeps the locked part short: waiting stops hold pool connections.
pub trait EligibilityBarrier<Tx>: Send + Sync {
    fn lock_shared(&self, tx: &mut Tx) -> impl Future<Output = Result<(), StorageError>> + Send;
    fn lock_exclusive(&self, tx: &mut Tx) -> impl Future<Output = Result<(), StorageError>> + Send;
}

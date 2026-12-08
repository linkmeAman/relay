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

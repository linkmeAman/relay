use crate::modules::uow::StorageError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OutboxError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error("invalid outbox row")]
    InvalidRow,
    #[error("outbox claim is unfinished or does not own these rows")]
    InvalidClaim,
    #[error("push sending is switched on, but this server cannot create push attempts")]
    AttemptsUnavailable,
}

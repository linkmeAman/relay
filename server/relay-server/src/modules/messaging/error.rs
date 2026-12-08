use crate::modules::uow::StorageError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MessagingError {
    #[error("conversation not found")]
    NotFound,
    #[error("idempotency conflict")]
    IdempotencyConflict,
    #[error("invalid request")]
    InvalidRequest,
    #[error("invalid content type")]
    InvalidContentType,
    #[error("message body too large")]
    BodyTooLarge,
    #[error(transparent)]
    Storage(#[from] StorageError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InsertMessageError {
    #[error("message key already exists")]
    DuplicateKey,
    #[error(transparent)]
    Storage(#[from] StorageError),
}

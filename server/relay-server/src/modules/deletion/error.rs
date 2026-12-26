use crate::modules::uow::StorageError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CleanupError {
    #[error("author is not deleted")]
    AuthorNotDeleted,
    #[error("author is not a member of the conversation")]
    NotMember,
    #[error("batch size or page limit is invalid")]
    InvalidBatch,
    #[error(transparent)]
    Storage(#[from] StorageError),
}

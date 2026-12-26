use crate::modules::uow::StorageError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TasteError {
    #[error("invalid taste input")]
    InvalidInput,
    #[error("account not found")]
    NotFound,
    #[error("membership not found")]
    NotMember,
    #[error("stale membership generation")]
    Stale,
    #[error(transparent)]
    Storage(#[from] StorageError),
}

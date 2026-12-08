use crate::modules::uow::StorageError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ConversationsError {
    #[error("invalid request")]
    InvalidRequest,
    #[error("cannot create a conversation with yourself")]
    SelfPair,
    #[error("conversation not found")]
    NotFound,
    #[error(transparent)]
    Storage(#[from] StorageError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CreateDirectError {
    #[error("direct conversation already exists")]
    AlreadyExists,
    #[error(transparent)]
    Storage(#[from] StorageError),
}

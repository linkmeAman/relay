use crate::modules::uow::StorageError;

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("invalid token key configuration")]
    KeyConfig,
    #[error("invalid authentication token or key")]
    InvalidToken,
    #[error("random token generation failed")]
    Random,
    #[error("password does not meet policy")]
    PasswordPolicy,
    #[error("password hashing failed")]
    PasswordHash,
    #[error(transparent)]
    Storage(#[from] StorageError),
}

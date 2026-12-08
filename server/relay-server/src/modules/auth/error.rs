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

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AuthServiceError {
    #[error("invalid request")]
    InvalidRequest,
    #[error("invalid email token")]
    InvalidEmailToken,
    #[error("invalid credentials")]
    InvalidCredentials,
    #[error("unauthorized")]
    Unauthorized,
    #[error("token reused")]
    TokenReused,
    #[error("email not verified")]
    EmailNotVerified,
    #[error("handle taken")]
    HandleTaken,
    #[error("device limit reached")]
    DeviceLimit,
    #[error("internal error")]
    Internal,
}

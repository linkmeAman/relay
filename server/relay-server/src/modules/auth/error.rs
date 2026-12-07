#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("password does not meet policy")]
    PasswordPolicy,
    #[error("password hashing failed")]
    PasswordHash,
}

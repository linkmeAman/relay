mod codes;
pub mod email;
mod error;
mod model;
mod password;
pub mod ports;
mod retention;
mod secrets;
mod tokens;

pub use codes::EmailCode;
pub use error::{AuthError, AuthServiceError};
pub use model::{AuthenticatedCaller, LoginResult, RefreshResult, SessionFamily, SessionKicker};
pub use password::PasswordHasherPool;
pub use retention::{EMAIL_CODE_PRUNE_BATCH, EMAIL_CODE_RETENTION, EmailCodePruner};
pub use secrets::{OpaqueToken, hash_token};
pub use service::{AuthPorts, AuthService, ConfirmedDeletion, DeletionPorts};
pub use tokens::{ACCESS_TOKEN_LEEWAY, ACCESS_TOKEN_LIFETIME, AccessClaims, TokenKeyring};

mod service;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

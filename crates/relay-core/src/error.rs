use relay_protocol::http::HttpErrorCode;

/// Stable, redacted failures shared by account use cases and the bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CoreError {
    /// The server answered with a catalogued error status.
    #[error("the server rejected the request")]
    Api(HttpErrorCode),
    /// The membership changed since the request was prepared.
    #[error("the membership has changed")]
    Stale,
    /// The server refused the operation.
    #[error("the server refused the operation")]
    Forbidden,
    /// No HTTP response: DNS, TLS, timeout or connection failure.
    #[error("could not contact the server; check the server URL and connection")]
    Network,
    /// A signed-in session is required for this call.
    #[error("sign in to continue")]
    NotSignedIn,
    /// Chat storage must be configured before chat commands run.
    #[error("configure chat storage to continue")]
    ChatNotConfigured,
    /// A supplied value failed validation.
    #[error("check the supplied input")]
    InvalidInput,
    /// The lifecycle transition is not allowed in the current state.
    #[error("the engine cannot perform this lifecycle transition")]
    InvalidState,
    /// The local database could not be opened.
    #[error("database is unreadable")]
    StorageUnreadable,
    /// The local schema is newer than this build supports.
    #[error("database schema is newer than supported")]
    StorageNewerSchema,
    /// The local database failed an integrity check.
    #[error("database is corrupt")]
    StorageCorrupt,
    /// A local schema migration failed.
    #[error("database migration failed")]
    StorageMigration,
    /// Another local storage operation failed.
    #[error("storage operation failed")]
    Storage,
    /// An unexpected internal failure; details are never exposed.
    #[error("an internal error occurred")]
    Internal,
}

impl CoreError {
    /// Server catalog codes are preserved; local failures have fixed codes.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Api(code) => code.as_str(),
            Self::Stale => "stale",
            Self::Network => "network",
            Self::Forbidden => "forbidden",
            Self::NotSignedIn => "not_signed_in",
            Self::ChatNotConfigured => "chat_not_configured",
            Self::InvalidInput | Self::InvalidState => "invalid_input",
            Self::StorageUnreadable => "storage_unreadable",
            Self::StorageNewerSchema => "storage_newer_schema",
            Self::StorageCorrupt => "storage_corrupt",
            Self::StorageMigration => "storage_migration",
            Self::Storage => "storage",
            Self::Internal => "internal",
        }
    }

    /// Errors treated as transient when restoring or refreshing a session.
    pub(crate) const fn is_transient(self) -> bool {
        matches!(
            self,
            Self::Network
                | Self::Internal
                | Self::Api(HttpErrorCode::Internal | HttpErrorCode::RateLimited)
        )
    }

    /// Errors proving the stored credentials are no longer accepted.
    pub(crate) const fn is_credential_rejection(self) -> bool {
        matches!(
            self,
            Self::NotSignedIn
                | Self::Api(
                    HttpErrorCode::Unauthorized
                        | HttpErrorCode::InvalidToken
                        | HttpErrorCode::TokenReused
                )
        )
    }
}

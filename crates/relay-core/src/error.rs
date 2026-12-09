use relay_protocol::http::HttpErrorCode;

/// Stable, redacted failures shared by account use cases and the bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CoreError {
    #[error("the server rejected the request")]
    Api(HttpErrorCode),
    #[error("could not contact the server; check the server URL and connection")]
    Network,
    #[error("sign in to continue")]
    NotSignedIn,
    #[error("configure chat storage to continue")]
    ChatNotConfigured,
    #[error("check the supplied input")]
    InvalidInput,
    #[error("the engine cannot perform this lifecycle transition")]
    InvalidState,
    #[error("database is unreadable")]
    StorageUnreadable,
    #[error("database schema is newer than supported")]
    StorageNewerSchema,
    #[error("database is corrupt")]
    StorageCorrupt,
    #[error("database migration failed")]
    StorageMigration,
    #[error("storage operation failed")]
    Storage,
    #[error("an internal error occurred")]
    Internal,
}

impl CoreError {
    /// Server catalog codes are preserved; local failures have fixed codes.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Api(code) => code.as_str(),
            Self::Network => "network",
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
}

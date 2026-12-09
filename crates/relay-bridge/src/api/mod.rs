//! Public FFI contract. Refresh credentials belong only in platform secure storage.
#![forbid(unsafe_code)]

pub mod account;
pub mod chat;
pub mod engine;

// Account switches wait for chat commands so a retained service cannot authenticate as another user.
pub(crate) static ACCOUNT_SWITCH: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

use flutter_rust_bridge::{for_generated::futures::FutureExt, frb};
use relay_core::CoreError;
use std::{
    fmt,
    future::Future,
    panic::{AssertUnwindSafe, catch_unwind},
};

/// Flat, sanitized failure; machine codes match the shared server catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeError {
    pub code: String,
    pub message: String,
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for BridgeError {}

impl From<CoreError> for BridgeError {
    fn from(error: CoreError) -> Self {
        Self {
            code: error.code().into(),
            message: error.to_string(),
        }
    }
}

#[frb(ignore)]
pub(crate) fn guard<T>(action: impl FnOnce() -> Result<T, BridgeError>) -> Result<T, BridgeError> {
    catch_unwind(AssertUnwindSafe(action)).unwrap_or_else(|_| Err(CoreError::Internal.into()))
}

#[frb(ignore)]
pub(crate) async fn guard_async<T>(
    future: impl Future<Output = Result<T, BridgeError>>,
) -> Result<T, BridgeError> {
    AssertUnwindSafe(async {
        let token = relay_core::EngineRuntime::global()?.cancellation_token()?;
        tokio::select! {
            biased;
            result = future => result,
            _ = token.cancelled() => Err(CoreError::InvalidState.into()),
        }
    })
    .catch_unwind()
    .await
    .unwrap_or_else(|_| Err(CoreError::Internal.into()))
}

#[cfg(test)]
#[allow(clippy::panic, clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn sync_panic_becomes_flat_internal_error() {
        let result = guard::<()>(|| panic!("test panic"));
        assert_eq!(result.unwrap_err(), BridgeError::from(CoreError::Internal));
    }
    #[tokio::test]
    async fn async_panic_after_yield_becomes_internal_error() {
        let result = guard_async::<()>(async {
            tokio::task::yield_now().await;
            panic!("test panic")
        })
        .await;
        assert_eq!(result.unwrap_err(), BridgeError::from(CoreError::Internal));
    }
}

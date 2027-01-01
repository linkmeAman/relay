//! Public FFI contract. Refresh credentials belong only in platform secure storage.
#![forbid(unsafe_code)]

pub mod account;
pub mod chat;
pub mod draft;
pub mod engine;
pub mod guest;
pub mod taste;
pub mod together;
pub mod update;

// Account switches wait for chat commands so a retained service cannot authenticate as another user.
// Draft commands never authenticate and hold it only while they fetch the service.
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
    /// Stable machine code from the shared error catalog.
    pub code: String,
    /// User-safe message; never a stack trace or secret (SEC-001).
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
    fn bridge_panic_guard_turns_a_sync_panic_into_a_flat_error() {
        let result = guard::<()>(|| panic!("test panic"));
        assert_eq!(result.unwrap_err(), BridgeError::from(CoreError::Internal));
    }
    #[tokio::test]
    async fn bridge_panic_guard_turns_an_async_panic_into_a_flat_error() {
        let result = guard_async::<()>(async {
            tokio::task::yield_now().await;
            panic!("test panic")
        })
        .await;
        assert_eq!(result.unwrap_err(), BridgeError::from(CoreError::Internal));
    }

    fn strip_leading_ws_and_comments(mut s: &str) -> &str {
        loop {
            s = s.trim_start();
            if let Some(rest) = s.strip_prefix("//") {
                match rest.find('\n') {
                    Some(end) => s = &rest[end + 1..],
                    None => return "",
                }
            } else if let Some(mut rest) = s.strip_prefix("/*") {
                let mut depth = 1usize;
                while depth > 0 {
                    let next_open = rest.find("/*");
                    let next_close = rest.find("*/");
                    match (next_open, next_close) {
                        (_, None) => return "",
                        (Some(o), Some(c)) if o < c => {
                            depth += 1;
                            rest = &rest[o + 2..];
                        }
                        (_, Some(c)) => {
                            depth -= 1;
                            rest = &rest[c + 2..];
                        }
                    }
                }
                s = rest;
            } else {
                return s;
            }
        }
    }

    fn has_panic_guard(body: &str, is_async: bool) -> bool {
        let Some(inner) = body.trim_start().strip_prefix('{') else {
            return false;
        };
        let first_expr = strip_leading_ws_and_comments(inner);
        let prefix = if is_async { "guard_async(" } else { "guard(" };
        first_expr.starts_with(prefix)
    }

    #[test]
    fn bridge_panic_guard_predicate_rejects_comments_aliases_and_late_guards() {
        assert!(has_panic_guard("{ guard(|| Ok(())) }", false));
        assert!(has_panic_guard(
            "{ // leading note\n guard(|| Ok(())) }",
            false
        ));
        assert!(has_panic_guard(
            "{ /* leading note */ guard_async(async { Ok(()) }).await }",
            true
        ));
        assert!(!has_panic_guard("{ // guard(\n Ok(()) }", false));
        assert!(!has_panic_guard("{ /* guard( */ Ok(()) }", false));
        assert!(!has_panic_guard("{ safe_guard(|| Ok(())) }", false));
        assert!(!has_panic_guard(
            "{ do_unguarded(); guard(|| Ok(())) }",
            false
        ));
        assert!(!has_panic_guard(
            "{ do_unguarded(); guard_async(async { Ok(()) }).await }",
            true
        ));
        assert!(!has_panic_guard("{ guard(|| Ok(())) }", true));
        assert!(!has_panic_guard(
            "{ guard_async(async { Ok(()) }).await }",
            false
        ));
    }

    /// CE-014: every exported FFI entrypoint must run inside `guard` or `guard_async`,
    /// so a new function cannot reach Dart without a panic guard.
    #[test]
    fn bridge_panic_guard_wraps_every_exported_entrypoint() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api");
        let mut checked = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let source = std::fs::read_to_string(&path).unwrap();
            let exported = source.split("#[cfg(test)]").next().unwrap_or_default();
            let starts: Vec<(usize, bool)> = exported
                .match_indices("\npub fn ")
                .map(|(at, _)| (at, false))
                .chain(
                    exported
                        .match_indices("\npub async fn ")
                        .map(|(at, _)| (at, true)),
                )
                .collect();
            for (start, is_async) in starts {
                let rest = &exported[start..];
                let open = rest.find('{').unwrap();
                let mut depth = 0usize;
                let mut end = open;
                for (offset, ch) in rest[open..].char_indices() {
                    match ch {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        end = open + offset;
                        break;
                    }
                }
                let body = &rest[open..=end];
                assert!(
                    has_panic_guard(body, is_async),
                    "unguarded bridge entrypoint in {}: {}",
                    path.display(),
                    rest.lines().nth(1).unwrap_or_default()
                );
                checked += 1;
            }
        }
        assert!(checked >= 30, "scanned only {checked} entrypoints");
    }
}

//! Redaction helpers for push spike diagnostics (SEC-001).

use aws_lc_rs::digest;
use std::fmt;

/// Returns a non-reversible short SHA-256 fingerprint for a push token or secret.
///
/// Logs and HTTP responses use this fingerprint instead of raw tokens so push
/// tokens and bearer JWTs never enter telemetry (`SEC-001`).
pub fn token_fingerprint(raw: &str) -> String {
    let hash = digest::digest(&digest::SHA256, raw.as_bytes());
    let bytes = hash.as_ref();
    format!(
        "sha256:{:02x}{:02x}{:02x}{:02x}..{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[30], bytes[31]
    )
}

/// Wrapper whose `Debug` and `Display` implementations always redact the inner string.
#[derive(Clone, PartialEq, Eq)]
pub struct Redacted(String);

impl Redacted {
    /// Wraps a sensitive value (token, key, or credential).
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Exposes the sensitive string only at explicit network/crypto boundaries.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Redacted({})", token_fingerprint(&self.0))
    }
}

impl fmt::Display for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secret_in_debug_and_display() {
        let secret = Redacted::new("super-secret-device-token-123456");
        let debug = format!("{secret:?}");
        let display = format!("{secret}");
        assert!(!debug.contains("super-secret-device-token-123456"));
        assert!(debug.starts_with("Redacted(sha256:"));
        assert_eq!(display, "[REDACTED]");
    }
}

//! Configuration for FCM HTTP v1 and APNs token-based push delivery.

use crate::redact::Redacted;
use std::path::PathBuf;

/// Default Google OAuth2 token endpoint for service-account JWT exchange.
pub const DEFAULT_GOOGLE_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
/// Default FCM HTTP v1 API base URL.
pub const DEFAULT_FCM_BASE_URL: &str = "https://fcm.googleapis.com";
/// Default APNs sandbox HTTP/2 base URL.
pub const DEFAULT_APNS_SANDBOX_URL: &str = "https://api.sandbox.push.apple.com";
/// Default APNs production HTTP/2 base URL.
pub const DEFAULT_APNS_PROD_URL: &str = "https://api.push.apple.com";

/// Configuration for sending FCM HTTP v1 notifications.
#[derive(Debug, Clone)]
pub struct FcmConfig {
    /// Path to the Firebase / GCP service account JSON file.
    pub service_account_path: PathBuf,
    /// Optional override for the FCM base URL (used in tests).
    pub fcm_base_url: String,
    /// Optional override for the OAuth2 token URL (used in tests).
    pub token_uri_override: Option<String>,
}

impl FcmConfig {
    /// Creates an FCM configuration targeting the production FCM HTTP v1 endpoint.
    pub fn new(service_account_path: impl Into<PathBuf>) -> Self {
        Self {
            service_account_path: service_account_path.into(),
            fcm_base_url: DEFAULT_FCM_BASE_URL.to_owned(),
            token_uri_override: None,
        }
    }
}

/// Configuration for sending APNs token-based (`.p8`) notifications.
#[derive(Debug, Clone)]
pub struct ApnsConfig {
    /// Path to the Apple `.p8` PKCS#8 private key file.
    pub key_path: PathBuf,
    /// 10-character Apple Key ID (`kid` JWT header).
    pub key_id: String,
    /// 10-character Apple Developer Team ID (`iss` JWT claim).
    pub team_id: String,
    /// App bundle identifier (`apns-topic` header).
    pub bundle_id: String,
    /// Whether to target `api.sandbox.push.apple.com` instead of production.
    pub sandbox: bool,
    /// Optional override for the APNs base URL (used in tests).
    pub base_url_override: Option<String>,
}

impl ApnsConfig {
    /// Resolves the target APNs base URL from `base_url_override` or `sandbox`.
    pub fn base_url(&self) -> &str {
        if let Some(ref url) = self.base_url_override {
            return url;
        }
        if self.sandbox {
            DEFAULT_APNS_SANDBOX_URL
        } else {
            DEFAULT_APNS_PROD_URL
        }
    }
}

/// Platform identifier for device push token registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    /// Android (FCM).
    Android,
    /// iOS (APNs).
    Ios,
}

impl Platform {
    /// Stable lowercase string representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Android => "android",
            Self::Ios => "ios",
        }
    }
}

/// Redacted device push token wrapper.
#[derive(Debug, Clone)]
pub struct DeviceToken(pub Redacted);

impl DeviceToken {
    /// Wraps a non-empty device token after trimming surrounding whitespace.
    pub fn parse(raw: &str) -> Result<Self, &'static str> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("device push token must not be empty");
        }
        Ok(Self(Redacted::new(trimmed.to_owned())))
    }

    /// Exposes the token at the outbound request boundary only.
    pub fn expose(&self) -> &str {
        self.0.expose()
    }
}

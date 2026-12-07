//! APNs HTTP/2 token-based (`.p8`) push client.

use crate::config::{ApnsConfig, DeviceToken};
use crate::jwt::{JwtError, sign_apns_jwt};
use crate::payload::{PayloadError, assert_generic_payload, build_apns_payload};
use crate::redact::token_fingerprint;
use thiserror::Error;
use time::OffsetDateTime;

/// Errors produced when reading `.p8` credentials or calling APNs HTTP/2.
#[derive(Debug, Error)]
pub enum ApnsError {
    /// Could not read the `.p8` key file.
    #[error("failed to read APNs .p8 key file: {0}")]
    Io(#[from] std::io::Error),
    /// JWT signing failed.
    #[error("APNs ES256 JWT signing failed: {0}")]
    Jwt(#[from] JwtError),
    /// Payload JSON serialization failed.
    #[error("APNs payload JSON serialization failed: {0}")]
    Json(#[from] serde_json::Error),
    /// Outbound HTTP/2 request failed.
    #[error("APNs HTTP/2 request failed: {0}")]
    Http(#[from] reqwest::Error),
    /// APNs returned a non-success HTTP status.
    #[error("APNs returned HTTP {status}: {body}")]
    Rejected {
        /// HTTP status code.
        status: u16,
        /// Error JSON body from APNs.
        body: String,
    },
    /// Generic payload assertion failed.
    #[error(transparent)]
    Payload(#[from] PayloadError),
}

/// Result returned by a successful APNs HTTP/2 send.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ApnsSendResult {
    /// HTTP status code (`200` on success).
    pub status: u16,
    /// `apns-id` response header if returned by APNs.
    pub apns_id: Option<String>,
}

/// Client for Apple Push Notification service (`POST /3/device/{device_token}`).
#[derive(Debug, Clone)]
pub struct ApnsClient {
    http: reqwest::Client,
    config: ApnsConfig,
}

impl ApnsClient {
    /// Constructs a new HTTP/2-capable `ApnsClient` backed by `rustls`.
    ///
    /// When targeting `https://` endpoints (production or sandbox APNs), ALPN
    /// negotiates HTTP/2 automatically; for `http://` test overrides we use
    /// HTTP/2 prior knowledge only when requested via [`Self::new_with_http2_prior_knowledge`].
    pub fn new(config: ApnsConfig) -> Result<Self, ApnsError> {
        let http = reqwest::Client::builder().build()?;
        Ok(Self { http, config })
    }

    /// Constructs a client configured for cleartext HTTP/2 (`h2c`) local test servers.
    pub fn new_with_http2_prior_knowledge(config: ApnsConfig) -> Result<Self, ApnsError> {
        let http = reqwest::Client::builder().http2_prior_knowledge().build()?;
        Ok(Self { http, config })
    }

    /// Signs a short-lived ES256 provider JWT from the `.p8` key and dispatches
    /// one generic alert notification to APNs.
    pub async fn send_generic(
        &self,
        device_token: &DeviceToken,
    ) -> Result<ApnsSendResult, ApnsError> {
        let p8_pem = tokio::fs::read(&self.config.key_path).await?;
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let jwt = sign_apns_jwt(&p8_pem, &self.config.key_id, &self.config.team_id, now)?;

        let payload = build_apns_payload();
        let payload_json = serde_json::to_value(&payload)?;
        assert_generic_payload(&payload_json)?;

        let url = format!(
            "{}/3/device/{}",
            self.config.base_url().trim_end_matches('/'),
            device_token.expose()
        );

        let token_fp = token_fingerprint(device_token.expose());
        tracing::info!(
            sandbox = self.config.sandbox,
            bundle_id = %self.config.bundle_id,
            token_fp = %token_fp,
            "dispatching generic APNs notification"
        );

        let resp = self
            .http
            .post(&url)
            .header("authorization", format!("bearer {jwt}"))
            .header("apns-topic", &self.config.bundle_id)
            .header("apns-push-type", "alert")
            .header("apns-priority", "10")
            .json(&payload_json)
            .send()
            .await?;

        let status = resp.status();
        let apns_id = resp
            .headers()
            .get("apns-id")
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);

        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ApnsError::Rejected {
                status: status.as_u16(),
                body,
            });
        }

        Ok(ApnsSendResult {
            status: status.as_u16(),
            apns_id,
        })
    }
}

//! FCM HTTP v1 push client using a Google service-account JSON file.

use crate::config::{DEFAULT_GOOGLE_TOKEN_URI, DeviceToken, FcmConfig};
use crate::jwt::{JwtError, sign_google_oauth_jwt};
use crate::payload::{PayloadError, assert_generic_payload, build_fcm_payload};
use crate::redact::token_fingerprint;
use serde::Deserialize;
use std::fmt;
use thiserror::Error;
use time::OffsetDateTime;

/// OAuth2 scope for Firebase Cloud Messaging HTTP v1.
pub const FCM_OAUTH_SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";

/// Errors produced when loading service-account credentials or calling FCM HTTP v1.
#[derive(Debug, Error)]
pub enum FcmError {
    /// Could not read the service-account JSON file.
    #[error("failed to read FCM service-account JSON: {0}")]
    Io(#[from] std::io::Error),
    /// Service-account JSON or provider response could not be parsed.
    #[error("invalid JSON in FCM flow: {0}")]
    Json(#[from] serde_json::Error),
    /// JWT creation failed.
    #[error("FCM OAuth2 assertion signing failed: {0}")]
    Jwt(#[from] JwtError),
    /// Outbound HTTP failure.
    #[error("FCM HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    /// OAuth2 token exchange failed with non-success HTTP status.
    #[error("Google OAuth2 token endpoint returned HTTP {status}: {body}")]
    OAuthRejected {
        /// HTTP status code.
        status: u16,
        /// Error body returned by the token endpoint.
        body: String,
    },
    /// FCM HTTP v1 endpoint returned non-success HTTP status.
    #[error("FCM messages:send returned HTTP {status}: {body}")]
    SendRejected {
        /// HTTP status code.
        status: u16,
        /// Error body returned by FCM.
        body: String,
    },
    /// Generic payload assertion failed.
    #[error(transparent)]
    Payload(#[from] PayloadError),
}

/// Subset of fields required from a GCP/Firebase service-account JSON file.
#[derive(Deserialize)]
pub struct ServiceAccountJson {
    /// Firebase / GCP project ID.
    pub project_id: String,
    /// Service-account email (`iss`).
    pub client_email: String,
    /// PKCS#8 PEM private key (not printed in `Debug`).
    pub private_key: String,
    /// OAuth2 token endpoint URI (defaults to `https://oauth2.googleapis.com/token`).
    pub token_uri: Option<String>,
}

impl fmt::Debug for ServiceAccountJson {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceAccountJson")
            .field("project_id", &self.project_id)
            .field("client_email", &self.client_email)
            .field("private_key", &"[REDACTED]")
            .field("token_uri", &self.token_uri)
            .finish()
    }
}

#[derive(Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
}

/// Result returned by a successful FCM HTTP v1 send.
#[derive(Debug, Clone, serde::Serialize)]
pub struct FcmSendResult {
    /// HTTP status code (200 on success).
    pub status: u16,
    /// FCM message resource name (`projects/.../messages/...`).
    pub message_name: String,
}

#[derive(Deserialize)]
struct FcmSuccessResponse {
    name: String,
}

/// Client for Google FCM HTTP v1 (`POST /v1/projects/{project_id}/messages:send`).
#[derive(Debug, Clone)]
pub struct FcmClient {
    http: reqwest::Client,
    config: FcmConfig,
}

impl FcmClient {
    /// Constructs a new `FcmClient` backed by `rustls`.
    pub fn new(config: FcmConfig) -> Result<Self, FcmError> {
        let http = reqwest::Client::builder().build()?;
        Ok(Self { http, config })
    }

    /// Loads the service account JSON, exchanges a signed RS256 assertion for an
    /// OAuth2 bearer token, and delivers one generic notification via FCM HTTP v1.
    pub async fn send_generic(
        &self,
        device_token: &DeviceToken,
    ) -> Result<FcmSendResult, FcmError> {
        let raw = tokio::fs::read(&self.config.service_account_path).await?;
        let sa: ServiceAccountJson = serde_json::from_slice(&raw)?;

        let payload = build_fcm_payload(device_token.expose());
        let payload_json = serde_json::to_value(&payload)?;
        assert_generic_payload(&payload_json)?;

        let token_uri = self
            .config
            .token_uri_override
            .as_deref()
            .or(sa.token_uri.as_deref())
            .unwrap_or(DEFAULT_GOOGLE_TOKEN_URI);

        let now = OffsetDateTime::now_utc().unix_timestamp();
        let assertion = sign_google_oauth_jwt(
            sa.private_key.as_bytes(),
            &sa.client_email,
            token_uri,
            FCM_OAUTH_SCOPE,
            now,
            now + 3600,
        )?;

        let oauth_resp = self
            .http
            .post(token_uri)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", &assertion),
            ])
            .send()
            .await?;

        let oauth_status = oauth_resp.status();
        if !oauth_status.is_success() {
            let body = oauth_resp.text().await.unwrap_or_default();
            return Err(FcmError::OAuthRejected {
                status: oauth_status.as_u16(),
                body,
            });
        }
        let oauth_token: OAuthTokenResponse = oauth_resp.json().await?;

        let endpoint = format!(
            "{}/v1/projects/{}/messages:send",
            self.config.fcm_base_url.trim_end_matches('/'),
            sa.project_id
        );

        let token_fp = token_fingerprint(device_token.expose());
        tracing::info!(
            project_id = %sa.project_id,
            token_fp = %token_fp,
            "dispatching generic FCM HTTP v1 notification"
        );

        let resp = self
            .http
            .post(&endpoint)
            .bearer_auth(&oauth_token.access_token)
            .json(&payload_json)
            .send()
            .await?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(FcmError::SendRejected {
                status: status.as_u16(),
                body,
            });
        }

        let parsed: FcmSuccessResponse = resp.json().await?;
        Ok(FcmSendResult {
            status: status.as_u16(),
            message_name: parsed.name,
        })
    }
}

//! Throwaway spike HTTP server (`POST /register`, `POST /send`) per `push-spike.md` step 3.

use crate::apns::ApnsClient;
use crate::config::{ApnsConfig, DeviceToken, FcmConfig, Platform};
use crate::fcm::FcmClient;
use crate::redact::token_fingerprint;
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Shared state for the throwaway spike server.
#[derive(Clone)]
pub struct SpikeServerState {
    tokens: Arc<RwLock<HashMap<PlatformKey, DeviceToken>>>,
    fcm: Option<FcmClient>,
    apns: Option<ApnsClient>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PlatformKey {
    Android,
    Ios,
}

impl From<Platform> for PlatformKey {
    fn from(value: Platform) -> Self {
        match value {
            Platform::Android => Self::Android,
            Platform::Ios => Self::Ios,
        }
    }
}

impl SpikeServerState {
    /// Builds server state with optional FCM and APNs clients.
    pub fn new(
        fcm_config: Option<FcmConfig>,
        apns_config: Option<ApnsConfig>,
    ) -> anyhow::Result<Self> {
        let fcm = match fcm_config {
            Some(cfg) => Some(FcmClient::new(cfg)?),
            None => None,
        };
        let apns = match apns_config {
            Some(cfg) => Some(ApnsClient::new(cfg)?),
            None => None,
        };
        Ok(Self {
            tokens: Arc::new(RwLock::new(HashMap::new())),
            fcm,
            apns,
        })
    }

    /// Builds server state from pre-built clients (used in tests).
    pub fn from_clients(fcm: Option<FcmClient>, apns: Option<ApnsClient>) -> Self {
        Self {
            tokens: Arc::new(RwLock::new(HashMap::new())),
            fcm,
            apns,
        }
    }
}

/// Request body for `POST /register`.
#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    /// Raw push registration token from FCM or APNs.
    pub token: String,
    /// `"android"` or `"ios"`.
    pub platform: Platform,
}

/// Response body for `POST /register`.
#[derive(Debug, Serialize)]
pub struct RegisterResponse {
    /// Always `"registered"`.
    pub status: &'static str,
    /// Registered platform.
    pub platform: Platform,
    /// Non-reversible SHA-256 fingerprint of the token (SEC-001).
    pub token_fingerprint: String,
}

/// Request body for `POST /send`.
#[derive(Debug, Deserialize)]
pub struct SendRequest {
    /// Target platform (`"android"` or `"ios"`).
    pub platform: Platform,
    /// Optional explicit token; if omitted, uses the most recently registered token for `platform`.
    pub token: Option<String>,
}

/// Response body for `POST /send`.
#[derive(Debug, Serialize)]
pub struct SendResponse {
    /// Always `"sent"`.
    pub status: &'static str,
    /// Target platform.
    pub platform: Platform,
    /// Upstream provider HTTP status code.
    pub provider_status: u16,
    /// Upstream message/delivery identifier if returned.
    pub provider_id: Option<String>,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    code: &'static str,
    message: String,
}

struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ErrorBody {
                code: self.code,
                message: self.message,
            }),
        )
            .into_response()
    }
}

/// Constructs the Axum router for the throwaway push spike server.
pub fn router(state: SpikeServerState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/register", post(register))
        .route("/send", post(send))
        .with_state(state)
}

async fn healthz() -> &'static str {
    "ok"
}

async fn register(
    State(state): State<SpikeServerState>,
    Json(req): Json<RegisterRequest>,
) -> Result<Json<RegisterResponse>, ApiError> {
    let token = DeviceToken::parse(&req.token).map_err(|msg| ApiError {
        status: StatusCode::BAD_REQUEST,
        code: "invalid_token",
        message: msg.to_owned(),
    })?;
    let fp = token_fingerprint(token.expose());
    tracing::info!(platform = req.platform.as_str(), token_fp = %fp, "registered push token");

    state
        .tokens
        .write()
        .await
        .insert(req.platform.into(), token);

    Ok(Json(RegisterResponse {
        status: "registered",
        platform: req.platform,
        token_fingerprint: fp,
    }))
}

async fn send(
    State(state): State<SpikeServerState>,
    Json(req): Json<SendRequest>,
) -> Result<Json<SendResponse>, ApiError> {
    let token = match req.token {
        Some(raw) => DeviceToken::parse(&raw).map_err(|msg| ApiError {
            status: StatusCode::BAD_REQUEST,
            code: "invalid_token",
            message: msg.to_owned(),
        })?,
        None => state
            .tokens
            .read()
            .await
            .get(&req.platform.into())
            .cloned()
            .ok_or_else(|| ApiError {
                status: StatusCode::NOT_FOUND,
                code: "token_not_registered",
                message: format!("no registered token for platform {}", req.platform.as_str()),
            })?,
    };

    match req.platform {
        Platform::Android => {
            let client = state.fcm.as_ref().ok_or_else(|| ApiError {
                status: StatusCode::SERVICE_UNAVAILABLE,
                code: "fcm_not_configured",
                message: "FCM_SERVICE_ACCOUNT_JSON is not configured on this server".to_owned(),
            })?;
            let result = client.send_generic(&token).await.map_err(|err| ApiError {
                status: StatusCode::BAD_GATEWAY,
                code: "fcm_send_failed",
                message: err.to_string(),
            })?;
            Ok(Json(SendResponse {
                status: "sent",
                platform: Platform::Android,
                provider_status: result.status,
                provider_id: Some(result.message_name),
            }))
        }
        Platform::Ios => {
            let client = state.apns.as_ref().ok_or_else(|| ApiError {
                status: StatusCode::SERVICE_UNAVAILABLE,
                code: "apns_not_configured",
                message: "APNs env vars are not configured on this server".to_owned(),
            })?;
            let result = client.send_generic(&token).await.map_err(|err| ApiError {
                status: StatusCode::BAD_GATEWAY,
                code: "apns_send_failed",
                message: err.to_string(),
            })?;
            Ok(Json(SendResponse {
                status: "sent",
                platform: Platform::Ios,
                provider_status: result.status,
                provider_id: result.apns_id,
            }))
        }
    }
}

use super::{error::ApiError, extract::ApiJson, state::AppState};
use crate::modules::{
    auth::{AuthPorts, AuthenticatedCaller},
    devices::{DeviceName, Platform},
    users::{Email, Handle, Password},
};
use axum::{Json, extract::State, http::StatusCode};
use relay_protocol::http::*;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

fn date(value: OffsetDateTime) -> Result<String, ApiError> {
    value.format(&Rfc3339).map_err(|_| ApiError::Internal)
}

pub async fn register<P: AuthPorts>(
    State(s): State<AppState<P>>,
    ApiJson(r): ApiJson<RegisterRequest>,
) -> Result<StatusCode, ApiError> {
    s.auth
        .register(
            Handle::parse(&r.handle).map_err(|_| ApiError::InvalidRequest)?,
            Email::parse(&r.email).map_err(|_| ApiError::InvalidRequest)?,
            Password::parse(&r.password).map_err(|_| ApiError::InvalidRequest)?,
        )
        .await?;
    Ok(StatusCode::ACCEPTED)
}
pub async fn verify<P: AuthPorts>(
    State(s): State<AppState<P>>,
    ApiJson(r): ApiJson<VerifyEmailRequest>,
) -> Result<StatusCode, ApiError> {
    s.auth.verify_email(&r.token).await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn login<P: AuthPorts>(
    State(s): State<AppState<P>>,
    ApiJson(r): ApiJson<LoginRequest>,
) -> Result<Json<LoginResponse>, ApiError> {
    let v = s
        .auth
        .login(
            Handle::parse(&r.handle).map_err(|_| ApiError::InvalidRequest)?,
            Password::parse(&r.password).map_err(|_| ApiError::InvalidRequest)?,
            r.device
                .platform
                .parse::<Platform>()
                .map_err(|_| ApiError::InvalidRequest)?,
            DeviceName::parse(r.device.name.as_deref()).map_err(|_| ApiError::InvalidRequest)?,
        )
        .await?;
    Ok(Json(LoginResponse {
        access_token: v.access_token,
        refresh_token: v.refresh_token,
        user_id: v.user_id,
        device_id: v.device_id,
        session_id: v.session_id,
        access_expires_at: date(v.access_expires_at)?,
    }))
}
pub async fn refresh<P: AuthPorts>(
    State(s): State<AppState<P>>,
    ApiJson(r): ApiJson<RefreshRequest>,
) -> Result<Json<RefreshResponse>, ApiError> {
    let v = s.auth.refresh(&r.refresh_token).await?;
    Ok(Json(RefreshResponse {
        access_token: v.access_token,
        refresh_token: v.refresh_token,
        access_expires_at: date(v.access_expires_at)?,
    }))
}
pub async fn logout<P: AuthPorts>(
    State(s): State<AppState<P>>,
    caller: AuthenticatedCaller,
) -> Result<StatusCode, ApiError> {
    s.auth.logout(caller).await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn reset_request<P: AuthPorts>(
    State(s): State<AppState<P>>,
    ApiJson(r): ApiJson<PasswordResetRequest>,
) -> Result<StatusCode, ApiError> {
    s.auth.request_password_reset(&r.email).await?;
    Ok(StatusCode::ACCEPTED)
}
pub async fn reset_confirm<P: AuthPorts>(
    State(s): State<AppState<P>>,
    ApiJson(r): ApiJson<PasswordResetConfirm>,
) -> Result<StatusCode, ApiError> {
    s.auth
        .confirm_password_reset(
            &r.token,
            Password::parse(&r.new_password).map_err(|_| ApiError::InvalidRequest)?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

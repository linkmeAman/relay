use super::{error::ApiError, extract::ApiJson, rate_limit::PeerIp, state::AppState};
use crate::modules::{
    auth::{AuthPorts, AuthServiceError, AuthenticatedCaller},
    devices::{DeviceName, Platform},
    users::{Email, Handle, Password},
};
use axum::{Json, extract::State, http::StatusCode};
use relay_protocol::http::*;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

fn date(value: OffsetDateTime) -> Result<String, ApiError> {
    value.format(&Rfc3339).map_err(|_| ApiError::Internal)
}

/// `SEC-019` is enforced by `rate_limit::registration_limit`, a route layer that runs
/// before this handler reads the body.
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
    s.auth
        .verify_email(&r.email, &r.code, &r.new_password, r.handle.as_deref())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn verify_resend<P: AuthPorts>(
    State(s): State<AppState<P>>,
    ApiJson(r): ApiJson<VerifyEmailResendRequest>,
) -> Result<StatusCode, ApiError> {
    // Always `202`, whether or not the account exists or is verified (ADR-031).
    s.auth.resend_verification(&r.email).await?;
    Ok(StatusCode::ACCEPTED)
}
pub async fn me<P: AuthPorts>(
    State(s): State<AppState<P>>,
    caller: AuthenticatedCaller,
) -> Result<Json<MeResponse>, ApiError> {
    let profile = s.auth.me(caller).await?;
    Ok(Json(MeResponse {
        user_id: profile.id,
        handle: profile.handle.as_str().to_owned(),
        email: profile.email.as_str().to_owned(),
        email_verified_at: profile.email_verified_at.map(date).transpose()?,
        created_at: date(profile.created_at)?,
    }))
}
pub async fn login<P: AuthPorts>(
    State(s): State<AppState<P>>,
    peer: PeerIp,
    ApiJson(r): ApiJson<LoginRequest>,
) -> Result<Json<LoginResponse>, ApiError> {
    let handle = Handle::parse(&r.handle).map_err(|_| ApiError::InvalidRequest)?;
    // Count before any lookup or password work, for known and unknown handles alike,
    // so the limit is no account-existence signal (SEC-018, SEC-003).
    let attempt = s.rate_limits.check_login(&handle, peer)?;
    let result = s
        .auth
        .login(
            handle,
            Password::parse(&r.password).map_err(|_| ApiError::InvalidRequest)?,
            r.device
                .platform
                .parse::<Platform>()
                .map_err(|_| ApiError::InvalidRequest)?,
            DeviceName::parse(r.device.name.as_deref()).map_err(|_| ApiError::InvalidRequest)?,
        )
        .await;
    // ADR-047: a credential failure gates the next attempt; a success ends the streak.
    // Unknown handles fail exactly like wrong passwords (SEC-003). Any other path,
    // including a dropped request, ends the attempt when `attempt` drops.
    match &result {
        Ok(_) => attempt.succeed(),
        Err(AuthServiceError::InvalidCredentials) => attempt.fail(),
        Err(_) => drop(attempt),
    }
    let v = result?;
    Ok(Json(LoginResponse {
        access_token: v.access_token,
        refresh_token: v.refresh_token,
        user_id: v.user_id,
        device_id: v.device_id,
        session_id: v.session_id,
        access_expires_at: date(v.access_expires_at)?,
        push_enabled: false,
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
            &r.email,
            &r.code,
            Password::parse(&r.new_password).map_err(|_| ApiError::InvalidRequest)?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

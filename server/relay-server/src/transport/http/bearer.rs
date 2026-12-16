use super::{error::ApiError, state::AppState};
use crate::modules::auth::{AccessClaims, AuthPorts, AuthenticatedCaller};
use axum::{
    extract::FromRequestParts,
    http::{header::AUTHORIZATION, request::Parts},
};

impl<P: AuthPorts> FromRequestParts<AppState<P>> for AuthenticatedCaller {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState<P>,
    ) -> Result<Self, Self::Rejection> {
        let claims = AccessClaims::from_request_parts(parts, state).await?;
        Ok(Self {
            user_id: claims.user_id,
            device_id: claims.device_id,
            session_id: claims.session_id,
        })
    }
}

impl<P: AuthPorts> FromRequestParts<AppState<P>> for AccessClaims {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState<P>,
    ) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "))
            .filter(|s| !s.is_empty())
            .ok_or(ApiError::Unauthorized)?;
        state.auth.authenticate_access(token).await.map_err(|err| {
            let error = ApiError::from(err);
            if error == ApiError::Internal {
                // The storage cause is logged under `relay::storage`; never the token (SEC-001).
                tracing::warn!(
                    target: "relay::auth",
                    stage = "access_session_check",
                    error = error.code(),
                    "request authentication failed"
                );
            }
            error
        })
    }
}

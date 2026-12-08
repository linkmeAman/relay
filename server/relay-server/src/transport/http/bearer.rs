use super::{error::ApiError, state::AppState};
use crate::modules::auth::{AuthPorts, AuthenticatedCaller};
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
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "))
            .filter(|s| !s.is_empty())
            .ok_or(ApiError::Unauthorized)?;
        state
            .auth
            .authenticate_bearer(token)
            .await
            .map_err(ApiError::from)
    }
}

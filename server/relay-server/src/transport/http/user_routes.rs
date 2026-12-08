use super::{error::ApiError, state::AppState};
use crate::modules::{
    auth::{AuthPorts, AuthenticatedCaller},
    users::Handle,
};
use axum::{
    Json,
    extract::{Path, State},
};
use relay_protocol::http::UserLookupResponse;

pub async fn lookup<P: AuthPorts>(
    State(s): State<AppState<P>>,
    _caller: AuthenticatedCaller,
    Path(handle): Path<String>,
) -> Result<Json<UserLookupResponse>, ApiError> {
    let handle = Handle::parse(&handle).map_err(|_| ApiError::InvalidRequest)?;
    let (user_id, handle) = s
        .auth
        .lookup_user(&handle)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(Json(UserLookupResponse {
        user_id,
        handle: handle.as_str().to_owned(),
    }))
}

use super::{error::ApiError, extract::ApiJson, state::AppState};
use crate::modules::{
    auth::{AuthPorts, AuthenticatedCaller},
    devices::DevicesError,
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use relay_domain::DeviceId;
use relay_protocol::http::{DeviceListResponse, DeviceSummary, PushAddressRequest};
use time::format_description::well_known::Rfc3339;

pub async fn push_address<P: AuthPorts>(
    State(s): State<AppState<P>>,
    caller: AuthenticatedCaller,
    ApiJson(body): ApiJson<PushAddressRequest>,
) -> Result<StatusCode, ApiError> {
    let address = match (&body.provider, &body.address_type, &body.address) {
        (Some(provider), Some(kind), Some(address)) => {
            s.rate_limits.check_push_registration(caller.device_id)?;
            Some((provider.as_str(), kind.as_str(), address.as_str()))
        }
        (None, None, None) => None,
        _ => return Err(ApiError::InvalidRequest),
    };
    s.auth
        .register_push_address(caller, address)
        .await
        .map_err(|error| match error {
            DevicesError::Inactive => ApiError::Unauthorized,
            DevicesError::PushCollision => ApiError::Stale,
            _ => ApiError::Internal,
        })?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list<P: AuthPorts>(
    State(s): State<AppState<P>>,
    caller: AuthenticatedCaller,
) -> Result<Json<DeviceListResponse>, ApiError> {
    let devices = s
        .auth
        .list_devices(caller)
        .await
        .map_err(|_| ApiError::Internal)?
        .into_iter()
        .map(|v| {
            Ok(DeviceSummary {
                id: v.id,
                platform: v.platform.as_str().to_owned(),
                name: v.name,
                created_at: v
                    .created_at
                    .format(&Rfc3339)
                    .map_err(|_| ApiError::Internal)?,
                last_seen_at: v
                    .last_seen_at
                    .map(|t| t.format(&Rfc3339))
                    .transpose()
                    .map_err(|_| ApiError::Internal)?,
                current: v.current,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(Json(DeviceListResponse { devices }))
}
pub async fn revoke<P: AuthPorts>(
    State(s): State<AppState<P>>,
    caller: AuthenticatedCaller,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = DeviceId(id.parse().map_err(|_| ApiError::InvalidRequest)?);
    s.auth.revoke_device(caller, id).await.map_err(|e| {
        if e == DevicesError::NotFound {
            ApiError::NotFound
        } else {
            ApiError::Internal
        }
    })?;
    Ok(StatusCode::NO_CONTENT)
}

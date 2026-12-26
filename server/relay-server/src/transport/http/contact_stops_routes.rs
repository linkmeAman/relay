use std::{future::Future, sync::Arc};

use axum::{
    Extension, Router,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    routing::put,
};
use relay_domain::UserId;

use super::{error::ApiError, state::AppState};
use crate::infrastructure::outbox::OutboxWriter;
use crate::modules::{
    auth::{AuthPorts, AuthenticatedCaller},
    conversations::{
        ContactStopReason, ContactStopRepository, ContactStopsService, ConversationRepository,
        ConversationsError,
    },
    sync::SyncRepository,
    uow::UnitOfWork,
    users::UserRepository,
};

pub trait ContactStopsApi: Send + Sync + 'static {
    fn change(
        &self,
        owner: UserId,
        other: UserId,
        block: bool,
    ) -> impl Future<Output = Result<bool, ConversationsError>> + Send;
}

impl<U, R, US, S, O> ContactStopsApi for ContactStopsService<U, R, US, S, O>
where
    U: UnitOfWork + 'static,
    U::Tx: 'static,
    R: ConversationRepository<U::Tx> + ContactStopRepository<U::Tx> + 'static,
    US: UserRepository<U::Tx> + 'static,
    S: SyncRepository<U::Tx> + 'static,
    O: OutboxWriter<U::Tx> + 'static,
{
    async fn change(
        &self,
        owner: UserId,
        other: UserId,
        block: bool,
    ) -> Result<bool, ConversationsError> {
        if block {
            self.create(owner, other, ContactStopReason::Block).await
        } else {
            self.remove(owner, other, ContactStopReason::Block).await
        }
    }
}

pub(super) fn router<P: AuthPorts, C: ContactStopsApi>(
    state: AppState<P>,
    service: Arc<C>,
) -> Router {
    Router::new()
        .route(
            "/v1/contacts/{user_id}/block",
            put(block::<P, C>).delete(unblock::<P, C>),
        )
        .layer(Extension(service))
        .layer(axum::middleware::from_fn(super::trace_route))
        .with_state(state)
}

async fn block<P: AuthPorts, C: ContactStopsApi>(
    State(state): State<AppState<P>>,
    Extension(service): Extension<Arc<C>>,
    caller: AuthenticatedCaller,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    change(state, service, caller, id, body, true).await
}

async fn unblock<P: AuthPorts, C: ContactStopsApi>(
    State(state): State<AppState<P>>,
    Extension(service): Extension<Arc<C>>,
    caller: AuthenticatedCaller,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    change(state, service, caller, id, body, false).await
}

async fn change<P: AuthPorts, C: ContactStopsApi>(
    state: AppState<P>,
    service: Arc<C>,
    caller: AuthenticatedCaller,
    id: String,
    body: Bytes,
    block: bool,
) -> Result<StatusCode, ApiError> {
    state.rate_limits.check_contact_stop(caller.user_id)?;
    if block && !state.contact_stops_enabled {
        return Err(ApiError::NotFound);
    }
    if !body.is_empty() {
        return Err(ApiError::InvalidRequest);
    }
    let other = UserId(id.parse().map_err(|_| ApiError::InvalidRequest)?);
    if other == caller.user_id {
        return Err(ApiError::InvalidRequest);
    }
    service
        .change(caller.user_id, other, block)
        .await
        .map_err(|error| match error {
            ConversationsError::SelfPair | ConversationsError::InvalidRequest => {
                ApiError::InvalidRequest
            }
            ConversationsError::NotFound => ApiError::NotFound,
            ConversationsError::Storage(_) => {
                tracing::error!("contact stop storage operation failed");
                ApiError::Internal
            }
        })?;
    Ok(StatusCode::NO_CONTENT)
}

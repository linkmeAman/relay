use super::{error::ApiError, extract::ApiJson, state::AppState};
use crate::modules::{
    auth::{
        AuthPorts, AuthServiceError, AuthenticatedCaller, DeletionPorts,
        ports::{DeletionCodeRepository, DeletionSessionRepository},
    },
    deletion::{AccountDeletionService, DeletionJobs, DeletionOutcome},
    devices::DeviceDeletionRepository,
    uow::UnitOfWork,
    users::{CleanupUsers, Password, UserDeletionRepository},
};
use axum::{
    Extension, Json, Router,
    extract::{FromRequest, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::post,
};
use relay_protocol::http::{
    AccountDeletionRequest, AccountDeletionResponse, AccountDeletionStatus, paths,
};
use std::{future::Future, sync::Arc};

type Tx<P> = <<P as AuthPorts>::Uow as UnitOfWork>::Tx;

pub trait AccountDeletionApi: Send + Sync + 'static {
    fn delete(
        &self,
        caller: AuthenticatedCaller,
        password: Password,
    ) -> impl Future<Output = Result<DeletionOutcome, AuthServiceError>> + Send;
}
impl<P, U, US, J, K> AccountDeletionApi for AccountDeletionService<P, U, US, J, K>
where
    P: DeletionPorts,
    P::Users: UserDeletionRepository<Tx<P>>,
    P::Devices: DeviceDeletionRepository<Tx<P>>,
    P::Sessions: DeletionSessionRepository<Tx<P>>,
    P::EmailCodes: DeletionCodeRepository<Tx<P>>,
    U: UnitOfWork<Tx = Tx<P>> + 'static,
    US: CleanupUsers<Tx<P>> + 'static,
    J: DeletionJobs<Tx<P>> + 'static,
    K: crate::modules::auth::SessionKicker + 'static,
{
    async fn delete(
        &self,
        caller: AuthenticatedCaller,
        password: Password,
    ) -> Result<DeletionOutcome, AuthServiceError> {
        self.delete_account(caller, password).await
    }
}

pub fn router<P: AuthPorts, D: AccountDeletionApi>(
    state: AppState<P>,
    service: Arc<D>,
    enabled: bool,
) -> Router {
    Router::new()
        .route(paths::ACCOUNT_DELETION, post(delete::<P, D>))
        .layer(Extension(service))
        .layer(Extension(enabled))
        .layer(axum::middleware::from_fn(no_store))
        .with_state(state)
}

async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    tracing::info!(outcome = response.status().as_u16(), "account deletion");
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn delete<P: AuthPorts, D: AccountDeletionApi>(
    State(state): State<AppState<P>>,
    Extension(service): Extension<Arc<D>>,
    Extension(enabled): Extension<bool>,
    caller: AuthenticatedCaller,
    request: Request,
) -> Result<Response, ApiError> {
    if !enabled {
        return Err(ApiError::DeletionUnavailable);
    }
    state.rate_limits.check_deletion(caller.user_id)?;
    let ApiJson(body) = ApiJson::<AccountDeletionRequest>::from_request(request, &state).await?;
    let password = Password::parse(&body.password).map_err(|_| ApiError::InvalidRequest)?;
    let outcome = tokio::spawn(async move { service.delete(caller, password).await })
        .await
        .map_err(|_| ApiError::Internal)?
        .map_err(ApiError::from)?;
    let (status, result) = match outcome {
        DeletionOutcome::Deleted => (StatusCode::OK, AccountDeletionStatus::Deleted),
        DeletionOutcome::InProgress => (StatusCode::ACCEPTED, AccountDeletionStatus::InProgress),
    };
    Ok((status, Json(AccountDeletionResponse { status: result })).into_response())
}

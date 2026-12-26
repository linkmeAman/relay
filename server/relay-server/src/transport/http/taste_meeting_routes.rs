//! Reading, answering and reporting an introduction (`ADR-065`, `ADR-069`).
use std::{future::Future, pin::Pin, sync::Arc};

use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, rejection::PathRejection},
    http::StatusCode,
    middleware,
    routing::{get, post, put},
};
use relay_domain::{IdGenerator, UserId};
use relay_protocol::taste::{
    self as wire, IntroductionResponse, Reply, ReplyRequest, ReplyResponse, ReportRequest, paths,
};
use sqlx::types::Uuid;
use time::format_description::well_known::Rfc3339;

use super::{
    error::ApiError,
    extract::ApiJson,
    state::{AppState, IntroductionStatusLookup},
    taste_routes::{
        self, BODY_LIMIT_BYTES, LIMIT_INTRODUCTION, LIMIT_REPLY, LIMIT_REPORT, limit_route,
        parse_id, wire_card,
    },
};
use crate::{
    infrastructure::outbox::OutboxWriter,
    modules::{
        auth::{AuthPorts, AuthenticatedCaller},
        conversations::{ContactStopRepository, ContactStopsService, ConversationRepository},
        sync::SyncRepository,
        taste::{
            Current, Introduction, IntroductionRepository, IntroductionService, ReplyOutcome,
            ReportReason, ReportService, TasteError, TasteReportsRepository,
        },
        uow::{EligibilityBarrier, UnitOfWork},
        users::UserRepository,
    },
};

pub trait IntroductionApi: Send + Sync + 'static {
    fn current(&self, user: UserId) -> impl Future<Output = Result<Current, TasteError>> + Send;

    fn reply(
        &self,
        user: UserId,
        introduction: Uuid,
        reply: Reply,
    ) -> impl Future<Output = Result<ReplyOutcome, TasteError>> + Send;
}

impl<U, R, C, US, I, S, O> IntroductionApi for IntroductionService<U, R, C, US, I, S, O>
where
    U: UnitOfWork + 'static,
    U::Tx: 'static,
    R: IntroductionRepository<U::Tx> + 'static,
    C: ConversationRepository<U::Tx>
        + ContactStopRepository<U::Tx>
        + EligibilityBarrier<U::Tx>
        + 'static,
    US: UserRepository<U::Tx> + 'static,
    I: IdGenerator + Send + Sync + 'static,
    S: SyncRepository<U::Tx> + 'static,
    O: OutboxWriter<U::Tx> + 'static,
{
    async fn current(&self, user: UserId) -> Result<Current, TasteError> {
        self.current(user).await
    }

    async fn reply(
        &self,
        user: UserId,
        introduction: Uuid,
        reply: Reply,
    ) -> Result<ReplyOutcome, TasteError> {
        self.reply(user, introduction, reply).await
    }
}

pub trait ReportApi: Send + Sync + 'static {
    fn report(
        &self,
        user: UserId,
        introduction: Uuid,
        reason: ReportReason,
    ) -> impl Future<Output = Result<(), TasteError>> + Send;
}

impl<U, R, B, C, US, S, O, I> ReportApi
    for ReportService<U, R, B, Arc<ContactStopsService<U, C, US, S, O>>, I>
where
    U: UnitOfWork + 'static,
    U::Tx: 'static,
    R: TasteReportsRepository<U::Tx> + 'static,
    B: EligibilityBarrier<U::Tx> + 'static,
    C: ConversationRepository<U::Tx>
        + ContactStopRepository<U::Tx>
        + EligibilityBarrier<U::Tx>
        + 'static,
    US: UserRepository<U::Tx> + 'static,
    S: SyncRepository<U::Tx> + 'static,
    O: OutboxWriter<U::Tx> + 'static,
    I: IdGenerator + Send + Sync + 'static,
{
    async fn report(
        &self,
        user: UserId,
        introduction: Uuid,
        reason: ReportReason,
    ) -> Result<(), TasteError> {
        self.report(user, introduction, reason).await
    }
}

impl<T: IntroductionApi> IntroductionStatusLookup for T {
    fn open_introduction_id(
        &self,
        user: UserId,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Uuid>, TasteError>> + Send + '_>> {
        Box::pin(async move {
            match self.current(user).await {
                Ok(Current::Introduction(introduction)) => Ok(Some(introduction.id)),
                Ok(Current::Reason(_)) | Err(TasteError::NotMember) => Ok(None),
                Err(error) => Err(error),
            }
        })
    }
}

/// `reads` may use the small matching pool; `changes` and `reports` write ordinary chats and
/// blocks and wait for locks, so they belong on the ordinary pool (`ADR-065`).
pub fn meeting_router<P: AuthPorts, I: IntroductionApi, R: ReportApi>(
    state: AppState<P>,
    reads: Arc<I>,
    changes: Arc<I>,
    reports: Arc<R>,
) -> Router {
    let reading = Router::new()
        .route(paths::INTRODUCTION, get(get_introduction::<I>))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            limit_route::<P, LIMIT_INTRODUCTION>,
        ))
        .layer(Extension(reads));
    let replying = Router::new()
        .route(paths::REPLY, put(put_reply::<I>))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            limit_route::<P, LIMIT_REPLY>,
        ))
        .layer(Extension(changes));
    let reporting = Router::new()
        .route(paths::REPORT, post(post_report::<R>))
        .route_layer(middleware::from_fn_with_state(
            state,
            limit_route::<P, LIMIT_REPORT>,
        ))
        .layer(Extension(reports));

    reading
        .merge(replying)
        .merge(reporting)
        .layer(DefaultBodyLimit::max(BODY_LIMIT_BYTES))
        .layer(middleware::from_fn(super::trace_route))
}

/// For a named introduction `NotFound` means that it is not open for the caller, whether it is
/// foreign, closed or unknown.
fn map_error(error: TasteError) -> ApiError {
    match error {
        TasteError::NotFound => ApiError::NotFound,
        other => taste_routes::map_error(other),
    }
}

fn wire_introduction(introduction: Introduction) -> Result<wire::Introduction, ApiError> {
    Ok(wire::Introduction {
        id: introduction.id,
        nickname: introduction.nickname,
        shared: introduction.shared.into_iter().map(wire_card).collect(),
        closes_at: introduction
            .closes_at
            .format(&Rfc3339)
            .map_err(|_| ApiError::Internal)?,
        reply: introduction.reply,
        conversation_id: introduction.conversation,
    })
}

async fn get_introduction<I: IntroductionApi>(
    Extension(service): Extension<Arc<I>>,
    Extension(caller): Extension<AuthenticatedCaller>,
) -> Result<Json<IntroductionResponse>, ApiError> {
    let current = service
        .current(caller.user_id)
        .await
        .map_err(taste_routes::map_error)?;
    Ok(Json(match current {
        Current::Introduction(introduction) => IntroductionResponse {
            introduction: Some(wire_introduction(introduction)?),
            reason: None,
        },
        Current::Reason(reason) => IntroductionResponse {
            introduction: None,
            reason: Some(reason),
        },
    }))
}

async fn put_reply<I: IntroductionApi>(
    Extension(service): Extension<Arc<I>>,
    Extension(caller): Extension<AuthenticatedCaller>,
    id: Result<Path<String>, PathRejection>,
    ApiJson(body): ApiJson<ReplyRequest>,
) -> Result<Json<ReplyResponse>, ApiError> {
    let id = parse_id(id)?;
    let outcome = service
        .reply(caller.user_id, id, body.reply)
        .await
        .map_err(map_error)?;
    Ok(Json(ReplyResponse {
        matched: outcome.matched,
        conversation_id: outcome.conversation,
    }))
}

async fn post_report<R: ReportApi>(
    Extension(service): Extension<Arc<R>>,
    Extension(caller): Extension<AuthenticatedCaller>,
    id: Result<Path<String>, PathRejection>,
    ApiJson(body): ApiJson<ReportRequest>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(id)?;
    let reason = ReportReason::try_from(body.reason).map_err(map_error)?;
    service
        .report(caller.user_id, id, reason)
        .await
        .map_err(map_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::uow::StorageError;

    #[test]
    fn an_introduction_that_is_not_open_is_404_and_storage_stays_retryable() {
        for (error, expected) in [
            (TasteError::NotFound, ApiError::NotFound),
            (TasteError::NotMember, ApiError::NotFound),
            (TasteError::InvalidInput, ApiError::InvalidRequest),
            (TasteError::Storage(StorageError), ApiError::Internal),
        ] {
            assert_eq!(map_error(error), expected);
        }
    }
}

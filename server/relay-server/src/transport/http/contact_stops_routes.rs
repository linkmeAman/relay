use std::{future::Future, sync::Arc};

use axum::{
    Extension, Json, Router,
    body::{Body, to_bytes},
    extract::{
        Path, Query, State,
        rejection::{PathRejection, QueryRejection},
    },
    http::StatusCode,
    routing::{get, post, put},
};
use relay_domain::{ConversationId, UserId};
use relay_protocol::http::{
    BLOCKED_CONTACTS_DEFAULT_LIMIT, BLOCKED_CONTACTS_MAX_LIMIT, BlockedPeopleResponse,
    BlockedPerson, paths,
};
use serde::Deserialize;

use super::{error::ApiError, state::AppState};
use crate::infrastructure::outbox::OutboxWriter;
use crate::modules::{
    auth::{AuthPorts, AuthenticatedCaller},
    conversations::{
        BlockedPeoplePage, BlockedPeopleReader, BlockedPersonCursor, ChatReportsRepository,
        ContactStopReason, ContactStopRepository, ContactStopsService, ConversationListing,
        ConversationRepository, ConversationsError,
    },
    sync::SyncRepository,
    uow::{EligibilityBarrier, UnitOfWork},
    users::UserRepository,
};

pub trait ContactStopsApi: Send + Sync + 'static {
    fn report_chat(
        &self,
        owner: UserId,
        chat: ConversationId,
        reason: relay_protocol::taste::ReportReason,
    ) -> impl Future<Output = Result<bool, ConversationsError>> + Send;

    fn change(
        &self,
        owner: UserId,
        other: UserId,
        block: bool,
    ) -> impl Future<Output = Result<bool, ConversationsError>> + Send;

    fn blocked_people(
        &self,
        caller: UserId,
        limit: usize,
        cursor: Option<BlockedPersonCursor>,
    ) -> impl Future<Output = Result<BlockedPeoplePage, ConversationsError>> + Send;
}

impl<U, R, US, S, O> ContactStopsApi for ContactStopsService<U, R, US, S, O>
where
    U: UnitOfWork + 'static,
    U::Tx: 'static,
    R: ConversationRepository<U::Tx>
        + ConversationListing<U::Tx>
        + ContactStopRepository<U::Tx>
        + ChatReportsRepository<U::Tx>
        + BlockedPeopleReader<U::Tx>
        + EligibilityBarrier<U::Tx>
        + 'static,
    US: UserRepository<U::Tx> + 'static,
    S: SyncRepository<U::Tx> + 'static,
    O: OutboxWriter<U::Tx> + 'static,
{
    async fn report_chat(
        &self,
        owner: UserId,
        chat: ConversationId,
        reason: relay_protocol::taste::ReportReason,
    ) -> Result<bool, ConversationsError> {
        self.report_chat(owner, chat, reason).await
    }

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

    async fn blocked_people(
        &self,
        caller: UserId,
        limit: usize,
        cursor: Option<BlockedPersonCursor>,
    ) -> Result<BlockedPeoplePage, ConversationsError> {
        self.blocked_people(caller, limit, cursor).await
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
        .route(paths::BLOCKED_CONTACTS, get(blocked_people::<C>))
        .route(paths::CONVERSATION_REPORT, post(report_chat::<P, C>))
        .layer(Extension(service))
        .layer(axum::middleware::from_fn(super::trace_route))
        .with_state(state)
}

async fn report_chat<P: AuthPorts, C: ContactStopsApi>(
    State(state): State<AppState<P>>,
    Extension(service): Extension<Arc<C>>,
    caller: AuthenticatedCaller,
    id: Result<Path<String>, PathRejection>,
    body: Body,
) -> Result<Json<relay_protocol::http::ChatReportResponse>, ApiError> {
    state.rate_limits.check_chat_report(caller.user_id)?;
    if !state.contact_stops_enabled {
        return Err(ApiError::NotFound);
    }
    let Path(id) = id.map_err(|_| ApiError::InvalidRequest)?;
    let chat = ConversationId(id.parse().map_err(|_| ApiError::InvalidRequest)?);
    let bytes = to_bytes(body, 32 * 1024)
        .await
        .map_err(|_| ApiError::InvalidRequest)?;
    let request: relay_protocol::taste::ReportRequest =
        serde_json::from_slice(&bytes).map_err(|_| ApiError::InvalidRequest)?;
    let blocked = service
        .report_chat(caller.user_id, chat, request.reason)
        .await
        .map_err(map_error)?;
    Ok(Json(relay_protocol::http::ChatReportResponse { blocked }))
}

#[derive(Default, Deserialize)]
struct BlockedPageQuery {
    limit: Option<usize>,
    cursor: Option<String>,
}

struct BlockedPageParams {
    limit: usize,
    cursor: Option<BlockedPersonCursor>,
}

impl BlockedPageQuery {
    fn validate(self) -> Result<BlockedPageParams, ApiError> {
        let limit = self
            .limit
            .unwrap_or(BLOCKED_CONTACTS_DEFAULT_LIMIT as usize);
        if !(1..=(BLOCKED_CONTACTS_MAX_LIMIT as usize)).contains(&limit) {
            return Err(ApiError::InvalidRequest);
        }
        Ok(BlockedPageParams {
            limit,
            cursor: self
                .cursor
                .as_deref()
                .map(BlockedPersonCursor::decode)
                .transpose()
                .map_err(map_error)?,
        })
    }
}

fn map_error(error: ConversationsError) -> ApiError {
    match error {
        ConversationsError::SelfPair | ConversationsError::InvalidRequest => {
            ApiError::InvalidRequest
        }
        ConversationsError::NotFound => ApiError::NotFound,
        ConversationsError::Storage(_) => {
            tracing::error!("contact stop storage operation failed");
            ApiError::Internal
        }
    }
}

async fn blocked_people<C: ContactStopsApi>(
    Extension(service): Extension<Arc<C>>,
    caller: AuthenticatedCaller,
    query: Result<Query<BlockedPageQuery>, QueryRejection>,
) -> Result<Json<BlockedPeopleResponse>, ApiError> {
    let page = query.map_err(|_| ApiError::InvalidRequest)?.0.validate()?;
    let rows = service
        .blocked_people(caller.user_id, page.limit, page.cursor)
        .await
        .map_err(map_error)?;
    Ok(Json(BlockedPeopleResponse {
        people: rows
            .people
            .into_iter()
            .map(|person| BlockedPerson {
                user_id: person.user_id,
                handle: person.handle,
                name_hidden: person.name_hidden,
            })
            .collect(),
        next_cursor: rows.next_cursor.map(BlockedPersonCursor::encode),
    }))
}

async fn block<P: AuthPorts, C: ContactStopsApi>(
    State(state): State<AppState<P>>,
    Extension(service): Extension<Arc<C>>,
    caller: AuthenticatedCaller,
    id: Result<Path<String>, PathRejection>,
    body: Body,
) -> Result<StatusCode, ApiError> {
    change(state, service, caller, id, body, true).await
}

async fn unblock<P: AuthPorts, C: ContactStopsApi>(
    State(state): State<AppState<P>>,
    Extension(service): Extension<Arc<C>>,
    caller: AuthenticatedCaller,
    id: Result<Path<String>, PathRejection>,
    body: Body,
) -> Result<StatusCode, ApiError> {
    change(state, service, caller, id, body, false).await
}

async fn change<P: AuthPorts, C: ContactStopsApi>(
    state: AppState<P>,
    service: Arc<C>,
    caller: AuthenticatedCaller,
    id: Result<Path<String>, PathRejection>,
    body: Body,
    block: bool,
) -> Result<StatusCode, ApiError> {
    state.rate_limits.check_contact_stop(caller.user_id)?;
    if block && !state.contact_stops_enabled {
        return Err(ApiError::NotFound);
    }
    let Path(id) = id.map_err(|_| ApiError::InvalidRequest)?;
    let other = UserId(id.parse().map_err(|_| ApiError::InvalidRequest)?);
    if other == caller.user_id {
        return Err(ApiError::InvalidRequest);
    }
    to_bytes(body, 0)
        .await
        .map_err(|_| ApiError::InvalidRequest)?;
    service
        .change(caller.user_id, other, block)
        .await
        .map_err(|error| match error {
            // DELETE has no not-found response when the caller disappears.
            ConversationsError::NotFound if !block => ApiError::Unauthorized,
            other => map_error(other),
        })?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::modules::conversations::ConversationCursor;
    use time::OffsetDateTime;

    fn parse(query: &str) -> Result<BlockedPageParams, ApiError> {
        let uri = format!("/v1/contacts/blocked?{query}")
            .parse()
            .map_err(|_| ApiError::InvalidRequest)?;
        Query::<BlockedPageQuery>::try_from_uri(&uri)
            .map_err(|_| ApiError::InvalidRequest)?
            .0
            .validate()
    }

    #[test]
    fn query_bounds_and_cursor_validation() {
        assert_eq!(parse("").unwrap().limit, 50);
        assert_eq!(parse("limit=1").unwrap().limit, 1);
        assert_eq!(parse("limit=100").unwrap().limit, 100);
        let foreign = ConversationCursor {
            activity_at: OffsetDateTime::UNIX_EPOCH,
            conversation_id: relay_domain::ConversationId(uuid::Uuid::nil()),
        }
        .encode();
        for bad in [
            "limit=0".to_owned(),
            "limit=101".to_owned(),
            "limit=abc".to_owned(),
            "limit=-1".to_owned(),
            "cursor=bad".to_owned(),
            format!("cursor={}", "a".repeat(129)),
            format!("cursor={foreign}"),
        ] {
            assert!(
                matches!(parse(&bad), Err(ApiError::InvalidRequest)),
                "{bad}"
            );
        }
    }
}

use std::{fmt::Write, future::Future, pin::Pin, sync::Arc};

use axum::{
    Extension, Json, Router,
    body::{Body, to_bytes},
    extract::{
        DefaultBodyLimit, FromRequestParts, Path, Query, Request, State,
        rejection::{PathRejection, QueryRejection},
    },
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use relay_domain::{DeviceId, IdGenerator, UserId};
use relay_protocol::taste::{
    self as wire, AnswerResult, AnswersRequest, AnswersResponse, CardAnswer, CardsResponse,
    HumourTag, Intent, IntroductionsRequest, JoinOutcome as WireJoinOutcome, JoinRequest,
    JoinResponse, MAX_ITEMS, MembershipResponse, PausedRequest, ProfileRequest,
    SaveAnswersResponse, SavedAnswer, Tone, paths,
};
use serde::Deserialize;
use sqlx::types::Uuid;

use super::{
    error::ApiError,
    extract::ApiJson,
    rate_limit::HttpRateLimits,
    state::{AppState, TasteStatusLookup},
};
use crate::modules::{
    auth::{AuthPorts, AuthenticatedCaller},
    taste::{
        self, AdultAnswer, Answer, AnswerStatus, AnswersPage, CardsPage, JoinOutcome,
        MembershipOverview, TasteAnswersReader, TasteAnswersWriter, TasteError, TasteReader,
        TasteService, TasteWriter,
    },
    uow::{EligibilityBarrier, UnitOfWork},
    users::UserRepository,
};

pub(super) const BODY_LIMIT_BYTES: usize = 32 * 1024;

pub trait TasteApi: Send + Sync + 'static {
    fn membership(
        &self,
        user: UserId,
    ) -> impl Future<Output = Result<Option<taste::Membership>, TasteError>> + Send;

    fn membership_overview(
        &self,
        user: UserId,
    ) -> impl Future<Output = Result<MembershipOverview, TasteError>> + Send;

    fn join(
        &self,
        user: UserId,
        after: Option<Uuid>,
        answer: AdultAnswer,
        consent: &str,
        introductions: bool,
        profile: taste::Profile,
    ) -> impl Future<Output = Result<JoinOutcome, TasteError>> + Send;

    fn update_profile(
        &self,
        user: UserId,
        id: Uuid,
        expected_generation: i64,
        profile: taste::Profile,
    ) -> impl Future<Output = Result<taste::Membership, TasteError>> + Send;

    fn set_paused(
        &self,
        user: UserId,
        id: Uuid,
        expected_generation: i64,
        paused: bool,
    ) -> impl Future<Output = Result<taste::Membership, TasteError>> + Send;

    fn set_introductions(
        &self,
        user: UserId,
        id: Uuid,
        expected_generation: i64,
        introductions: bool,
    ) -> impl Future<Output = Result<taste::Membership, TasteError>> + Send;

    fn leave(&self, user: UserId, id: Uuid) -> impl Future<Output = Result<(), TasteError>> + Send;

    fn deck(
        &self,
        user: UserId,
        id: Uuid,
        after: i32,
        limit: i64,
    ) -> impl Future<Output = Result<CardsPage, TasteError>> + Send;

    fn save_answers(
        &self,
        user: UserId,
        device: DeviceId,
        id: Uuid,
        items: &[Answer],
    ) -> impl Future<Output = Result<Vec<taste::AnswerResult>, TasteError>> + Send;

    fn answers(
        &self,
        user: UserId,
        id: Uuid,
        after: Option<Uuid>,
        limit: i64,
    ) -> impl Future<Output = Result<AnswersPage, TasteError>> + Send;
}

impl<U, R, B, US, I> TasteApi for TasteService<U, R, B, US, I>
where
    U: UnitOfWork + 'static,
    U::Tx: 'static,
    R: TasteReader<U::Tx>
        + TasteWriter<U::Tx>
        + TasteAnswersReader<U::Tx>
        + TasteAnswersWriter<U::Tx>
        + 'static,
    B: EligibilityBarrier<U::Tx> + 'static,
    US: UserRepository<U::Tx> + 'static,
    I: IdGenerator + Send + Sync + 'static,
{
    fn membership(
        &self,
        user: UserId,
    ) -> impl Future<Output = Result<Option<taste::Membership>, TasteError>> + Send {
        self.membership(user)
    }

    fn membership_overview(
        &self,
        user: UserId,
    ) -> impl Future<Output = Result<MembershipOverview, TasteError>> + Send {
        self.membership_overview(user)
    }

    fn join(
        &self,
        user: UserId,
        after: Option<Uuid>,
        answer: AdultAnswer,
        consent: &str,
        introductions: bool,
        profile: taste::Profile,
    ) -> impl Future<Output = Result<JoinOutcome, TasteError>> + Send {
        self.join(user, after, answer, consent, introductions, profile)
    }

    fn update_profile(
        &self,
        user: UserId,
        id: Uuid,
        expected_generation: i64,
        profile: taste::Profile,
    ) -> impl Future<Output = Result<taste::Membership, TasteError>> + Send {
        self.update_profile(user, id, expected_generation, profile)
    }

    fn set_paused(
        &self,
        user: UserId,
        id: Uuid,
        expected_generation: i64,
        paused: bool,
    ) -> impl Future<Output = Result<taste::Membership, TasteError>> + Send {
        self.set_paused(user, id, expected_generation, paused)
    }

    fn set_introductions(
        &self,
        user: UserId,
        id: Uuid,
        expected_generation: i64,
        introductions: bool,
    ) -> impl Future<Output = Result<taste::Membership, TasteError>> + Send {
        self.set_introductions(user, id, expected_generation, introductions)
    }

    fn leave(&self, user: UserId, id: Uuid) -> impl Future<Output = Result<(), TasteError>> + Send {
        self.leave(user, id)
    }

    fn deck(
        &self,
        user: UserId,
        id: Uuid,
        after: i32,
        limit: i64,
    ) -> impl Future<Output = Result<CardsPage, TasteError>> + Send {
        self.deck(user, id, after, limit)
    }

    fn save_answers(
        &self,
        user: UserId,
        device: DeviceId,
        id: Uuid,
        items: &[Answer],
    ) -> impl Future<Output = Result<Vec<taste::AnswerResult>, TasteError>> + Send {
        self.save_answers(user, device, id, items)
    }

    fn answers(
        &self,
        user: UserId,
        id: Uuid,
        after: Option<Uuid>,
        limit: i64,
    ) -> impl Future<Output = Result<AnswersPage, TasteError>> + Send {
        self.answers(user, id, after, limit)
    }
}

impl<T: TasteApi> TasteStatusLookup for T {
    fn open_membership_id(
        &self,
        user: UserId,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Uuid>, TasteError>> + Send + '_>> {
        Box::pin(async move { Ok(self.membership(user).await?.map(|member| member.id)) })
    }
}

const LIMIT_READ: u8 = 0;
const LIMIT_CHANGE: u8 = 1;
const LIMIT_ANSWER: u8 = 2;
const LIMIT_JOIN: u8 = 3;
const LIMIT_LEAVE: u8 = 4;
pub(super) const LIMIT_PICTURE: u8 = 5;
pub(super) const LIMIT_INTRODUCTION: u8 = 6;
pub(super) const LIMIT_REPLY: u8 = 7;
pub(super) const LIMIT_REPORT: u8 = 8;

pub(super) fn router<P: AuthPorts, T: TasteApi>(state: AppState<P>, service: Arc<T>) -> Router {
    let reads = Router::new()
        .route(paths::MEMBERSHIP, get(get_membership::<T>))
        .route(paths::CARDS, get(get_cards::<T>))
        .route(paths::ANSWERS, get(get_answers::<T>))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            limit_route::<P, LIMIT_READ>,
        ));
    let changes = Router::new()
        .route(paths::PROFILE, put(put_profile::<T>))
        .route(paths::PAUSED, put(put_paused::<T>))
        .route(paths::INTRODUCTIONS, put(put_introductions::<T>))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            limit_route::<P, LIMIT_CHANGE>,
        ));
    let leaving = Router::new()
        .route(paths::MEMBERSHIP_BY_ID, delete(delete_membership::<T>))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            limit_route::<P, LIMIT_LEAVE>,
        ));
    let answers = Router::new()
        .route(paths::ANSWERS, put(put_answers::<T>))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            limit_route::<P, LIMIT_ANSWER>,
        ));
    let joining = Router::new()
        .route(paths::MEMBERSHIP, post(post_membership::<T>))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            limit_route::<P, LIMIT_JOIN>,
        ));

    reads
        .merge(changes)
        .merge(leaving)
        .merge(answers)
        .merge(joining)
        .layer(DefaultBodyLimit::max(BODY_LIMIT_BYTES))
        .layer(Extension(service))
        .layer(middleware::from_fn(super::trace_route))
        .with_state(state)
}

pub(super) async fn limit_route<P: AuthPorts, const KIND: u8>(
    State(state): State<AppState<P>>,
    request: Request,
    next: Next,
) -> Response {
    let (mut parts, body) = request.into_parts();
    let caller = match parts.extensions.get::<AuthenticatedCaller>().copied() {
        Some(caller) => caller,
        None => match AuthenticatedCaller::from_request_parts(&mut parts, &state).await {
            Ok(caller) => {
                parts.extensions.insert(caller);
                caller
            }
            Err(error) => return error.into_response(),
        },
    };
    let result = check_limit(&state.rate_limits, KIND, caller.user_id);
    if let Err(error) = result {
        return error.into_response();
    }
    next.run(Request::from_parts(parts, body)).await
}

fn check_limit(limits: &HttpRateLimits, kind: u8, user: UserId) -> Result<(), ApiError> {
    match kind {
        LIMIT_READ => limits.check_taste_read(user),
        LIMIT_CHANGE => limits.check_taste_change(user),
        LIMIT_ANSWER => limits.check_taste_answer(user),
        LIMIT_LEAVE => limits.check_taste_leave(user),
        LIMIT_PICTURE => limits.check_taste_picture(user),
        LIMIT_INTRODUCTION => limits.check_taste_introduction(user),
        LIMIT_REPLY => limits.check_taste_reply(user),
        LIMIT_REPORT => limits.check_taste_report(user),
        _ => limits.check_taste_join(user),
    }
}

pub(super) fn map_error(error: TasteError) -> ApiError {
    match error {
        TasteError::InvalidInput => ApiError::InvalidRequest,
        TasteError::NotFound | TasteError::InvalidDevice => ApiError::Unauthorized,
        TasteError::NotMember => ApiError::NotFound,
        TasteError::Stale => ApiError::Stale,
        TasteError::Storage(_) => {
            tracing::error!("taste storage operation failed");
            ApiError::Internal
        }
    }
}

pub(super) fn parse_id(id: Result<Path<String>, PathRejection>) -> Result<Uuid, ApiError> {
    let Path(raw) = id.map_err(|_| ApiError::InvalidRequest)?;
    raw.parse().map_err(|_| ApiError::InvalidRequest)
}

fn domain_profile(profile: wire::Profile) -> Result<taste::Profile, ApiError> {
    if profile.intent == Intent::Unknown || profile.humour_tags.contains(&HumourTag::Unknown) {
        return Err(ApiError::InvalidRequest);
    }
    Ok(taste::Profile {
        nickname: profile.nickname,
        city: profile.city,
        language: profile.language,
        intent: profile.intent.as_str().to_owned(),
        humour_tags: profile
            .humour_tags
            .into_iter()
            .map(|tag| tag.as_str().to_owned())
            .collect(),
    })
}

fn wire_profile(profile: taste::Profile) -> Result<wire::Profile, ApiError> {
    let intent = Intent::from_wire(&profile.intent).ok_or(ApiError::Internal)?;
    let humour_tags = profile
        .humour_tags
        .iter()
        .map(|tag| HumourTag::from_wire(tag).ok_or(ApiError::Internal))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(wire::Profile {
        nickname: profile.nickname,
        city: profile.city,
        language: profile.language,
        intent,
        humour_tags,
    })
}

fn wire_membership(member: taste::Membership) -> Result<wire::Membership, ApiError> {
    Ok(wire::Membership {
        id: member.id,
        profile: wire_profile(member.profile)?,
        introductions: member.introductions,
        paused: member.paused,
        consent_version: member.consent_version,
        generation: member.generation,
    })
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub(super) fn wire_card(card: taste::Card) -> wire::Card {
    wire::Card {
        id: card.id,
        position: card.position,
        description: card.description,
        picture: hex_lower(&card.picture_hash),
    }
}

async fn get_membership<T: TasteApi>(
    Extension(service): Extension<Arc<T>>,
    Extension(caller): Extension<AuthenticatedCaller>,
) -> Result<Json<MembershipResponse>, ApiError> {
    let overview = service
        .membership_overview(caller.user_id)
        .await
        .map_err(map_error)?;
    Ok(Json(MembershipResponse {
        membership: overview.membership.map(wire_membership).transpose()?,
        newest: overview.newest,
        refused: overview.refused,
        answered: overview.answered,
    }))
}

async fn post_membership<T: TasteApi>(
    Extension(service): Extension<Arc<T>>,
    Extension(caller): Extension<AuthenticatedCaller>,
    ApiJson(body): ApiJson<JoinRequest>,
) -> Result<Json<JoinResponse>, ApiError> {
    let (answer, profile) = if body.adult {
        (
            AdultAnswer::Confirmed,
            domain_profile(body.profile.ok_or(ApiError::InvalidRequest)?)?,
        )
    } else {
        (
            AdultAnswer::Refused,
            taste::Profile {
                nickname: String::new(),
                city: String::new(),
                language: String::new(),
                intent: String::new(),
                humour_tags: Vec::new(),
            },
        )
    };
    let outcome = service
        .join(
            caller.user_id,
            body.after,
            answer,
            &body.consent_version,
            body.introductions,
            profile,
        )
        .await
        .map_err(map_error)?;
    let response = match outcome {
        JoinOutcome::Joined(member) => JoinResponse {
            outcome: WireJoinOutcome::Joined,
            membership: Some(wire_membership(member)?),
            newest: None,
        },
        JoinOutcome::Refused => JoinResponse {
            outcome: WireJoinOutcome::Refused,
            membership: None,
            newest: None,
        },
        JoinOutcome::Stale { newest } => JoinResponse {
            outcome: WireJoinOutcome::Stale,
            membership: None,
            newest,
        },
    };
    Ok(Json(response))
}

async fn put_profile<T: TasteApi>(
    Extension(service): Extension<Arc<T>>,
    Extension(caller): Extension<AuthenticatedCaller>,
    id: Result<Path<String>, PathRejection>,
    ApiJson(body): ApiJson<ProfileRequest>,
) -> Result<Json<wire::Membership>, ApiError> {
    let id = parse_id(id)?;
    let profile = domain_profile(body.profile)?;
    let member = service
        .update_profile(caller.user_id, id, body.generation, profile)
        .await
        .map_err(map_error)?;
    Ok(Json(wire_membership(member)?))
}

async fn put_paused<T: TasteApi>(
    Extension(service): Extension<Arc<T>>,
    Extension(caller): Extension<AuthenticatedCaller>,
    id: Result<Path<String>, PathRejection>,
    ApiJson(body): ApiJson<PausedRequest>,
) -> Result<Json<wire::Membership>, ApiError> {
    let id = parse_id(id)?;
    let member = service
        .set_paused(caller.user_id, id, body.generation, body.paused)
        .await
        .map_err(map_error)?;
    Ok(Json(wire_membership(member)?))
}

async fn put_introductions<T: TasteApi>(
    Extension(service): Extension<Arc<T>>,
    Extension(caller): Extension<AuthenticatedCaller>,
    id: Result<Path<String>, PathRejection>,
    ApiJson(body): ApiJson<IntroductionsRequest>,
) -> Result<Json<wire::Membership>, ApiError> {
    let id = parse_id(id)?;
    let member = service
        .set_introductions(caller.user_id, id, body.generation, body.introductions)
        .await
        .map_err(map_error)?;
    Ok(Json(wire_membership(member)?))
}

async fn delete_membership<T: TasteApi>(
    Extension(service): Extension<Arc<T>>,
    Extension(caller): Extension<AuthenticatedCaller>,
    id: Result<Path<String>, PathRejection>,
    body: Body,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(id)?;
    to_bytes(body, BODY_LIMIT_BYTES)
        .await
        .map_err(|_| ApiError::InvalidRequest)?;
    service.leave(caller.user_id, id).await.map_err(map_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Default, Deserialize)]
struct CardsQuery {
    after: Option<i32>,
    limit: Option<i64>,
}

async fn get_cards<T: TasteApi>(
    Extension(service): Extension<Arc<T>>,
    Extension(caller): Extension<AuthenticatedCaller>,
    id: Result<Path<String>, PathRejection>,
    query: Result<Query<CardsQuery>, QueryRejection>,
) -> Result<Json<CardsResponse>, ApiError> {
    let id = parse_id(id)?;
    let Query(query) = query.map_err(|_| ApiError::InvalidRequest)?;
    let after = query.after.unwrap_or(0);
    let limit = query.limit.unwrap_or(MAX_ITEMS as i64);
    let page = service
        .deck(caller.user_id, id, after, limit)
        .await
        .map_err(map_error)?;
    let cards = page.cards.into_iter().map(wire_card).collect();
    Ok(Json(CardsResponse {
        cards,
        next_after: page.next_after,
    }))
}

#[derive(Default, Deserialize)]
struct AnswersQuery {
    after: Option<Uuid>,
    limit: Option<i64>,
}

async fn get_answers<T: TasteApi>(
    Extension(service): Extension<Arc<T>>,
    Extension(caller): Extension<AuthenticatedCaller>,
    id: Result<Path<String>, PathRejection>,
    query: Result<Query<AnswersQuery>, QueryRejection>,
) -> Result<Json<AnswersResponse>, ApiError> {
    let id = parse_id(id)?;
    let Query(query) = query.map_err(|_| ApiError::InvalidRequest)?;
    let limit = query.limit.unwrap_or(MAX_ITEMS as i64);
    let page = service
        .answers(caller.user_id, id, query.after, limit)
        .await
        .map_err(map_error)?;
    let answers = page
        .answers
        .into_iter()
        .map(|row| {
            let answer = CardAnswer::from_wire(&row.answer).ok_or(ApiError::Internal)?;
            let tone = row
                .tone
                .as_deref()
                .map(|t| Tone::from_wire(t).ok_or(ApiError::Internal))
                .transpose()?;
            Ok(SavedAnswer {
                card_id: row.card_id,
                answer,
                tone,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(Json(AnswersResponse {
        answers,
        next_after: page.next_after,
    }))
}

async fn put_answers<T: TasteApi>(
    Extension(service): Extension<Arc<T>>,
    Extension(caller): Extension<AuthenticatedCaller>,
    id: Result<Path<String>, PathRejection>,
    ApiJson(body): ApiJson<AnswersRequest>,
) -> Result<Json<SaveAnswersResponse>, ApiError> {
    let id = parse_id(id)?;
    let items = body
        .answers
        .into_iter()
        .map(|item| {
            if item.answer == CardAnswer::Unknown || item.tone == Some(Tone::Unknown) {
                return Err(ApiError::InvalidRequest);
            }
            Ok(Answer {
                card_id: item.card_id,
                answer: item.answer.as_str().to_owned(),
                tone: item.tone.map(|t| t.as_str().to_owned()),
                revision: item.revision,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    let results = service
        .save_answers(caller.user_id, caller.device_id, id, &items)
        .await
        .map_err(map_error)?
        .into_iter()
        .map(|result| AnswerResult {
            card_id: result.card_id,
            status: match result.status {
                AnswerStatus::Saved => wire::AnswerStatus::Saved,
                AnswerStatus::Unchanged => wire::AnswerStatus::Unchanged,
                AnswerStatus::Gone => wire::AnswerStatus::Gone,
            },
        })
        .collect();
    Ok(Json(SaveAnswersResponse { results }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::modules::uow::StorageError;

    #[test]
    fn taste_error_maps_to_expected_http_statuses_without_leaking() {
        let cases = [
            (
                TasteError::InvalidInput,
                StatusCode::BAD_REQUEST,
                "invalid_request",
            ),
            (
                TasteError::NotFound,
                StatusCode::UNAUTHORIZED,
                "unauthorized",
            ),
            (
                TasteError::InvalidDevice,
                StatusCode::UNAUTHORIZED,
                "unauthorized",
            ),
            (TasteError::NotMember, StatusCode::NOT_FOUND, "not_found"),
            (TasteError::Stale, StatusCode::CONFLICT, "stale"),
            (
                TasteError::Storage(StorageError),
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
            ),
        ];
        for (err, status, code) in cases {
            let api = map_error(err);
            assert_eq!(api.status(), status);
            assert_eq!(api.code(), code);
        }
    }

    #[test]
    fn unknown_wire_enums_become_invalid_request() {
        let bad_intent: wire::Profile = serde_json::from_str(
            r#"{"nickname":"a","city":"b","language":"en","intent":"secret_intent","humour_tags":[]}"#,
        )
        .unwrap();
        assert_eq!(domain_profile(bad_intent), Err(ApiError::InvalidRequest));
        let bad_tag: wire::Profile = serde_json::from_str(
            r#"{"nickname":"a","city":"b","language":"en","intent":"open","humour_tags":["secret_tag"]}"#,
        )
        .unwrap();
        assert_eq!(domain_profile(bad_tag), Err(ApiError::InvalidRequest));
    }
}

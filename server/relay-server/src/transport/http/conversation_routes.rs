//! ADR-027 authenticated conversation bootstrap, listing and parked-safe history.
use super::{error::ApiError, extract::ApiJson, state::AppState};
use crate::modules::{
    auth::{AuthPorts, AuthenticatedCaller},
    conversations::{ConversationApi, ConversationCursor, ConversationSummary, ConversationsError},
    users::Handle,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, rejection::QueryRejection},
    http::StatusCode,
    routing::{get, post},
};
use relay_domain::{ClientMessageId, ConversationId, DeviceId, MessageId, SequenceNumber, UserId};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

// Local wire DTOs match ADR-027 §6 until the captain integrates CH7.
#[derive(Deserialize)]
struct DirectRequest {
    handle: String,
}
#[derive(Serialize)]
struct Peer {
    user_id: UserId,
    handle: String,
}
#[derive(Serialize)]
struct Summary {
    id: ConversationId,
    kind: &'static str,
    peer: Peer,
    last_sequence: SequenceNumber,
    created_at: String,
}
#[derive(Serialize)]
struct DirectResponse {
    conversation: Summary,
}
#[derive(Serialize)]
struct ListResponse {
    conversations: Vec<Summary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
}
#[derive(Serialize)]
struct MessageSummary {
    id: MessageId,
    sequence_number: SequenceNumber,
    sender_id: UserId,
    sender_device_id: DeviceId,
    client_message_id: ClientMessageId,
    content_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
    created_at: String,
    parked: bool,
}
#[derive(Serialize)]
struct MessagesResponse {
    messages: Vec<MessageSummary>,
    next_before: Option<SequenceNumber>,
}

#[derive(Default, Deserialize)]
struct PageQuery {
    limit: Option<usize>,
    cursor: Option<String>,
    before: Option<u64>,
}
struct PageParams {
    limit: usize,
    cursor: Option<ConversationCursor>,
    before: Option<SequenceNumber>,
}
impl PageQuery {
    fn validate(self) -> Result<PageParams, ApiError> {
        let limit = self.limit.unwrap_or(50);
        if !(1..=100).contains(&limit) || self.before == Some(0) {
            return Err(ApiError::InvalidRequest);
        }
        Ok(PageParams {
            limit,
            before: self.before.map(SequenceNumber),
            cursor: self
                .cursor
                .as_deref()
                .map(ConversationCursor::decode)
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
            tracing::error!("conversation storage operation failed");
            ApiError::Internal
        }
    }
}
fn timestamp(at: OffsetDateTime) -> Result<String, ApiError> {
    at.to_offset(time::UtcOffset::UTC)
        .format(&Rfc3339)
        .map_err(|_| ApiError::Internal)
}
fn summary(row: ConversationSummary) -> Result<Summary, ApiError> {
    Ok(Summary {
        id: row.id,
        kind: "direct",
        peer: Peer {
            user_id: row.peer_user_id,
            handle: row.peer_handle,
        },
        last_sequence: SequenceNumber(
            row.last_sequence
                .try_into()
                .map_err(|_| ApiError::Internal)?,
        ),
        created_at: timestamp(row.created_at)?,
    })
}

pub(super) fn router<P: AuthPorts, C: ConversationApi>(
    state: AppState<P>,
    service: Arc<C>,
) -> Router {
    Router::new()
        .route("/v1/conversations/direct", post(open::<C>))
        .route("/v1/conversations", get(list::<C>))
        .route("/v1/conversations/{id}/messages", get(history::<C>))
        .layer(Extension(service))
        .layer(axum::middleware::from_fn(super::trace_route))
        .with_state(state)
}
async fn open<C: ConversationApi>(
    Extension(service): Extension<Arc<C>>,
    caller: AuthenticatedCaller,
    ApiJson(body): ApiJson<DirectRequest>,
) -> Result<(StatusCode, Json<DirectResponse>), ApiError> {
    let handle = Handle::parse(&body.handle).map_err(|_| ApiError::InvalidRequest)?;
    let (row, created) = service
        .open_direct_by_handle(caller.user_id, handle)
        .await
        .map_err(map_error)?;
    Ok((
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(DirectResponse {
            conversation: summary(row)?,
        }),
    ))
}
async fn list<C: ConversationApi>(
    Extension(service): Extension<Arc<C>>,
    caller: AuthenticatedCaller,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<ListResponse>, ApiError> {
    let page = query.map_err(|_| ApiError::InvalidRequest)?.0.validate()?;
    let rows = service
        .page(caller.user_id, page.limit, page.cursor)
        .await
        .map_err(map_error)?;
    Ok(Json(ListResponse {
        conversations: rows
            .conversations
            .into_iter()
            .map(summary)
            .collect::<Result<_, _>>()?,
        next_cursor: rows.next_cursor.map(ConversationCursor::encode),
    }))
}
async fn history<C: ConversationApi>(
    Extension(service): Extension<Arc<C>>,
    caller: AuthenticatedCaller,
    Path(id): Path<String>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<MessagesResponse>, ApiError> {
    let id = ConversationId(id.parse().map_err(|_| ApiError::InvalidRequest)?);
    let page = query.map_err(|_| ApiError::InvalidRequest)?.0.validate()?;
    let rows = service
        .history(caller.user_id, id, page.before, page.limit)
        .await
        .map_err(map_error)?;
    let messages = rows
        .messages
        .into_iter()
        .map(|row| {
            let parked = row.parked_at.is_some();
            Ok(MessageSummary {
                id: row.id,
                sequence_number: row.sequence_number,
                sender_id: row.sender_id,
                sender_device_id: row.sender_device_id,
                client_message_id: row.client_message_id,
                content_type: row.content_type.as_str(),
                body: if parked {
                    None
                } else {
                    Some(row.body.as_str().to_owned())
                },
                created_at: timestamp(row.created_at)?,
                parked,
            })
        })
        .collect::<Result<_, ApiError>>()?;
    Ok(Json(MessagesResponse {
        messages,
        next_before: rows.next_before,
    }))
}
#[cfg(test)]
fn parse_page(query: &str) -> Result<PageParams, ApiError> {
    let uri = format!("/v1/conversations?{query}")
        .parse()
        .map_err(|_| ApiError::InvalidRequest)?;
    Query::<PageQuery>::try_from_uri(&uri)
        .map_err(|_| ApiError::InvalidRequest)?
        .0
        .validate()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::modules::conversations::ConversationCursor;
    use time::OffsetDateTime;

    #[test]
    fn pagination_rejects_invalid_limits_and_cursors() {
        for query in [
            "limit=0",
            "limit=101",
            "limit=no",
            "cursor=invalid",
            "before=0",
        ] {
            assert!(parse_page(query).is_err(), "{query}");
        }
        let cursor = ConversationCursor {
            activity_at: OffsetDateTime::UNIX_EPOCH,
            conversation_id: relay_domain::ConversationId(uuid::Uuid::nil()),
        };
        assert_eq!(
            ConversationCursor::decode(&cursor.encode()).unwrap(),
            cursor
        );
        assert_eq!(parse_page("").unwrap().limit, 50);
    }
    use crate::modules::{
        auth::{
            self, AccessClaims, AuthError, AuthService, PasswordHasherPool, SessionFamily,
            TokenKeyring,
            email::RecordingEmailSender,
            ports::{NewSession, RotateOutcome, RotatedSession, SessionRepository},
            testing::{Fake as AuthFake, TxFake},
        },
        conversations::ConversationPage,
        devices::DeviceService,
        messaging::{ContentType, HistoryPage, MessageBody, StoredMessage},
        uow::StorageError,
        users::UserService,
    };
    use axum::{
        body::{Body, to_bytes},
        handler::Handler,
        http::Request,
        response::Response,
    };
    use relay_domain::{SessionId, SystemClock, UuidV7Generator};
    use std::sync::atomic::{AtomicBool, Ordering};
    use uuid::Uuid;

    #[derive(Default)]
    struct Sessions {
        revoked: AtomicBool,
        deleted: AtomicBool,
    }
    impl SessionRepository<TxFake> for Arc<Sessions> {
        async fn insert(&self, _: &mut TxFake, _: NewSession) -> Result<(), AuthError> {
            Err(StorageError.into())
        }
        async fn rotate(
            &self,
            _: &mut TxFake,
            _: &[u8; 32],
            _: RotatedSession,
            _: OffsetDateTime,
        ) -> Result<RotateOutcome, AuthError> {
            Err(StorageError.into())
        }
        async fn revoke_session(&self, _: SessionId, _: OffsetDateTime) -> Result<(), AuthError> {
            Err(StorageError.into())
        }
        async fn revoke_all_for_user(
            &self,
            _: &mut TxFake,
            _: UserId,
            _: OffsetDateTime,
        ) -> Result<(), AuthError> {
            Err(StorageError.into())
        }
        async fn is_active(&self, _: SessionId, _: OffsetDateTime) -> Result<bool, AuthError> {
            Ok(!self.revoked.load(Ordering::SeqCst) && !self.deleted.load(Ordering::SeqCst))
        }
        async fn family_of(&self, _: SessionId) -> Result<Option<SessionFamily>, AuthError> {
            Err(StorageError.into())
        }
    }
    struct Ports {
        fake: AuthFake,
        users: UserService<AuthFake, TxFake>,
        devices: DeviceService<AuthFake, AuthFake, AuthFake, SystemClock, UuidV7Generator>,
        sessions: Arc<Sessions>,
        email: RecordingEmailSender,
    }
    impl AuthPorts for Ports {
        type Uow = AuthFake;
        type Users = AuthFake;
        type Devices = AuthFake;
        type Revoker = AuthFake;
        type Sessions = Arc<Sessions>;
        type EmailCodes = AuthFake;
        type Email = RecordingEmailSender;
        type Clock = SystemClock;
        type Ids = UuidV7Generator;
        type Kicker = AuthFake;
        fn uow(&self) -> &AuthFake {
            &self.fake
        }
        fn users(&self) -> &UserService<AuthFake, TxFake> {
            &self.users
        }
        fn devices(
            &self,
        ) -> &DeviceService<AuthFake, AuthFake, AuthFake, SystemClock, UuidV7Generator> {
            &self.devices
        }
        fn sessions(&self) -> &Arc<Sessions> {
            &self.sessions
        }
        fn email_codes(&self) -> &AuthFake {
            &self.fake
        }
        fn email(&self) -> &RecordingEmailSender {
            &self.email
        }
        fn clock(&self) -> &SystemClock {
            &SystemClock
        }
        fn ids(&self) -> &UuidV7Generator {
            &UuidV7Generator
        }
        fn kicker(&self) -> &AuthFake {
            &self.fake
        }
    }
    fn auth_state() -> (AppState<Ports>, String, Arc<Sessions>) {
        use pasetors::{
            keys::{AsymmetricKeyPair, Generate},
            version4::V4,
        };
        let fake = AuthFake::default();
        let sessions = Arc::new(Sessions::default());
        let ports = Ports {
            users: UserService::new(fake.clone()),
            devices: DeviceService::new(
                fake.clone(),
                fake.clone(),
                fake.clone(),
                SystemClock,
                UuidV7Generator,
            ),
            fake,
            sessions: sessions.clone(),
            email: RecordingEmailSender::default(),
        };
        let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
        let keys = TokenKeyring::new("test".into(), vec![("test".into(), pair.secret)]).unwrap();
        let now = OffsetDateTime::now_utc();
        let token = keys
            .issue(&AccessClaims {
                user_id: UserId(Uuid::from_u128(1)),
                device_id: DeviceId(Uuid::from_u128(2)),
                session_id: SessionId(Uuid::from_u128(3)),
                issued_at: now,
                expires_at: now + auth::ACCESS_TOKEN_LIFETIME,
            })
            .unwrap();
        (
            AppState {
                auth: Arc::new(AuthService::new(
                    ports,
                    PasswordHasherPool::new(2),
                    keys,
                    "https://relay.example".into(),
                )),
            },
            token,
            sessions,
        )
    }
    #[derive(Default)]
    struct Chat {
        created: AtomicBool,
    }
    fn row() -> ConversationSummary {
        ConversationSummary {
            id: ConversationId(Uuid::from_u128(10)),
            peer_user_id: UserId(Uuid::from_u128(4)),
            peer_handle: "bob".into(),
            last_sequence: 2,
            created_at: OffsetDateTime::UNIX_EPOCH,
            activity_at: OffsetDateTime::UNIX_EPOCH,
        }
    }
    impl ConversationApi for Chat {
        async fn open_direct_by_handle(
            &self,
            _: UserId,
            handle: Handle,
        ) -> Result<(ConversationSummary, bool), ConversationsError> {
            match handle.as_str() {
                "alice" => Err(ConversationsError::SelfPair),
                "bob" => Ok((row(), !self.created.swap(true, Ordering::SeqCst))),
                "failure" => Err(StorageError.into()),
                _ => Err(ConversationsError::NotFound),
            }
        }
        async fn page(
            &self,
            _: UserId,
            limit: usize,
            cursor: Option<ConversationCursor>,
        ) -> Result<ConversationPage, ConversationsError> {
            assert_eq!(limit, 50);
            assert!(cursor.is_none());
            Ok(ConversationPage {
                conversations: vec![row()],
                next_cursor: None,
            })
        }
        async fn history(
            &self,
            _: UserId,
            id: ConversationId,
            before: Option<SequenceNumber>,
            limit: usize,
        ) -> Result<HistoryPage, ConversationsError> {
            if id != row().id {
                return Err(ConversationsError::NotFound);
            }
            assert_eq!(before, Some(SequenceNumber(3)));
            assert_eq!(limit, 2);
            let messages = [2, 1]
                .into_iter()
                .map(|seq| StoredMessage {
                    id: MessageId(Uuid::from_u128(seq.into())),
                    conversation_id: id,
                    sender_id: row().peer_user_id,
                    sender_device_id: DeviceId(Uuid::from_u128(5)),
                    client_message_id: ClientMessageId(Uuid::from_u128(seq.into())),
                    content_type: ContentType::TextPlain,
                    body: MessageBody::new("private text".into()).unwrap(),
                    sequence_number: SequenceNumber(seq),
                    created_at: OffsetDateTime::UNIX_EPOCH,
                    parked_at: (seq == 2).then_some(OffsetDateTime::UNIX_EPOCH),
                })
                .collect();
            Ok(HistoryPage {
                messages,
                next_before: Some(SequenceNumber(1)),
            })
        }
    }
    fn request(chat: Arc<Chat>, uri: &str, token: Option<&str>, body: &str) -> Request<Body> {
        let mut builder = Request::builder()
            .uri(uri)
            .header("content-type", "application/json");
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        let mut request = builder.body(Body::from(body.to_owned())).unwrap();
        request.extensions_mut().insert(chat);
        request
    }
    async fn json(response: Response) -> serde_json::Value {
        serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap()
    }
    // Handler::call exercises the real Bearer/JSON/query extractors without binding a socket.
    async fn history_request(
        extension: Extension<Arc<Chat>>,
        caller: AuthenticatedCaller,
        uri: axum::http::Uri,
        query: Result<Query<PageQuery>, QueryRejection>,
    ) -> Result<Json<MessagesResponse>, ApiError> {
        let id = uri
            .path()
            .trim_start_matches("/v1/conversations/")
            .trim_end_matches("/messages");
        history(extension, caller, Path(id.to_owned()), query).await
    }
    #[tokio::test]
    async fn http_statuses_peer_visibility_queries_and_parked_history() {
        let (state, token, _) = auth_state();
        let chat = Arc::new(Chat::default());
        for status in [StatusCode::CREATED, StatusCode::OK] {
            let response = open::<Chat>
                .call(
                    request(
                        chat.clone(),
                        "/v1/conversations/direct",
                        Some(&token),
                        r#"{"handle":"BOB","future":true}"#,
                    ),
                    state.clone(),
                )
                .await;
            assert_eq!(response.status(), status);
            let body = json(response).await;
            assert_eq!(body["conversation"]["peer"]["handle"], "bob");
            assert_eq!(body["conversation"]["kind"], "direct");
            assert_eq!(body["conversation"]["created_at"], "1970-01-01T00:00:00Z");
        }
        for (body, status, code) in [
            (r#"{"handle":"alice"}"#, 400, "invalid_request"),
            (r#"{"handle":"!secret"}"#, 400, "invalid_request"),
            (r#"{"handle":"nobody"}"#, 404, "not_found"),
            (r#"{"handle":"deleted"}"#, 404, "not_found"),
            (r#"{"handle":"unverified"}"#, 404, "not_found"),
            (r#"{"handle":"failure"}"#, 500, "internal"),
            (r#"{"handle":1}"#, 400, "invalid_request"),
            ("{", 400, "invalid_request"),
        ] {
            let response = open::<Chat>
                .call(
                    request(chat.clone(), "/v1/conversations/direct", Some(&token), body),
                    state.clone(),
                )
                .await;
            assert_eq!(response.status().as_u16(), status, "{body}");
            let json = json(response).await;
            assert_eq!(json["code"], code);
            assert!(!json.to_string().contains("secret"));
        }
        let response = list::<Chat>
            .call(
                request(chat.clone(), "/v1/conversations", Some(&token), ""),
                state.clone(),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(json(response).await.get("next_cursor").is_none());
        for query in [
            "limit=0",
            "limit=101",
            "limit=abc",
            "cursor=bad",
            "limit=-1",
        ] {
            let response = list::<Chat>
                .call(
                    request(
                        chat.clone(),
                        &format!("/v1/conversations?{query}"),
                        Some(&token),
                        "",
                    ),
                    state.clone(),
                )
                .await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            assert_eq!(json(response).await["code"], "invalid_request");
        }
        let path = format!("/v1/conversations/{}/messages?before=3&limit=2", row().id);
        let response = history_request
            .call(
                request(chat.clone(), &path, Some(&token), ""),
                state.clone(),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = json(response).await;
        assert_eq!(body["next_before"], 1);
        assert!(body["messages"][0].get("body").is_none());
        assert_eq!(body["messages"][0]["parked"], true);
        assert_eq!(body["messages"][1]["body"], "private text");
        for (path, status) in [
            (
                "/v1/conversations/invalid/messages".to_owned(),
                StatusCode::BAD_REQUEST,
            ),
            (
                format!("/v1/conversations/{}/messages?before=0", row().id),
                StatusCode::BAD_REQUEST,
            ),
            (
                format!("/v1/conversations/{}/messages?before=no", row().id),
                StatusCode::BAD_REQUEST,
            ),
            (
                format!("/v1/conversations/{}/messages", Uuid::nil()),
                StatusCode::NOT_FOUND,
            ),
        ] {
            let response = history_request
                .call(
                    request(chat.clone(), &path, Some(&token), ""),
                    state.clone(),
                )
                .await;
            assert_eq!(response.status(), status);
        }
    }
    #[tokio::test]
    async fn every_operation_rejects_missing_invalid_revoked_and_deleted_callers() {
        let (state, token, sessions) = auth_state();
        let chat = Arc::new(Chat::default());
        for case in ["missing", "invalid", "revoked", "deleted"] {
            sessions.revoked.store(case == "revoked", Ordering::SeqCst);
            sessions.deleted.store(case == "deleted", Ordering::SeqCst);
            let token = match case {
                "missing" => None,
                "invalid" => Some("invalid"),
                _ => Some(token.as_str()),
            };
            let responses = [
                open::<Chat>
                    .call(
                        request(
                            chat.clone(),
                            "/v1/conversations/direct",
                            token,
                            r#"{"handle":"bob"}"#,
                        ),
                        state.clone(),
                    )
                    .await,
                list::<Chat>
                    .call(
                        request(chat.clone(), "/v1/conversations", token, ""),
                        state.clone(),
                    )
                    .await,
                history_request
                    .call(
                        request(
                            chat.clone(),
                            "/v1/conversations/invalid/messages",
                            token,
                            "",
                        ),
                        state.clone(),
                    )
                    .await,
            ];
            for response in responses {
                assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{case}");
                assert_eq!(
                    json(response).await,
                    serde_json::json!({"code":"unauthorized", "message":"unauthorized"})
                );
            }
        }
    }
}

use axum::{
    Json, Router,
    extract::{FromRequestParts, MatchedPath, Request, State},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use relay_protocol::{
    http::{MatchingStatusResponse, paths},
    taste::paths as taste_paths,
};

use super::{error::ApiError, state::AppState, taste_routes};
use crate::modules::auth::{AuthPorts, AuthenticatedCaller};

pub(super) fn router<P: AuthPorts>() -> Router<AppState<P>> {
    Router::new().route(paths::MATCHING_STATUS, get(status::<P>))
}

pub fn apply_gate<P: AuthPorts>(router: Router, state: AppState<P>) -> Router {
    router.layer(middleware::from_fn_with_state(state, gate::<P>))
}

// Leaving, taste-data deletion and reporting routes must be named here (ADR-069).
fn taste_data_route(method: &axum::http::Method, path: &str) -> bool {
    #[cfg(test)]
    if *method == axum::http::Method::GET && path == "/v1/matching/test-taste/{id}" {
        return true;
    }
    (*method == axum::http::Method::DELETE && path == taste_paths::MEMBERSHIP_BY_ID)
        || (*method == axum::http::Method::POST && path == taste_paths::REPORT)
}

async fn gate<P: AuthPorts>(
    State(state): State<AppState<P>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if path != "/v1/matching" && !path.starts_with("/v1/matching/") {
        return next.run(request).await;
    }
    let (mut parts, body) = request.into_parts();
    let caller = match AuthenticatedCaller::from_request_parts(&mut parts, &state).await {
        Ok(caller) => caller,
        Err(error) => return error.into_response(),
    };
    let matched = parts
        .extensions
        .get::<MatchedPath>()
        .map(MatchedPath::as_str);
    let is_status =
        parts.method == axum::http::Method::GET && matched == Some(paths::MATCHING_STATUS);
    if !is_status
        && !(if matched.is_some_and(|path| taste_data_route(&parts.method, path)) {
            state.matching.enabled()
        } else {
            state.matching.may_use_memes(caller.user_id)
        })
    {
        return ApiError::MatchingUnavailable.into_response();
    }
    parts.extensions.insert(caller);
    next.run(Request::from_parts(parts, body)).await
}

async fn status<P: AuthPorts>(
    State(state): State<AppState<P>>,
    axum::Extension(caller): axum::Extension<AuthenticatedCaller>,
) -> Result<Json<MatchingStatusResponse>, ApiError> {
    state.rate_limits.check_matching_status(caller.user_id)?;
    let membership_id = if state.matching.enabled() {
        match &state.taste {
            Some(taste) => taste
                .open_membership_id(caller.user_id)
                .await
                .map_err(taste_routes::map_error)?,
            None => None,
        }
    } else {
        None
    };
    // An introduction is open only within an open membership.
    let introduction_id = match (&state.introductions, membership_id) {
        (Some(introductions), Some(_)) => introductions
            .open_introduction_id(caller.user_id)
            .await
            .map_err(taste_routes::map_error)?,
        _ => None,
    };
    Ok(Json(MatchingStatusResponse {
        available: state.matching.may_use_memes(caller.user_id),
        membership_id,
        introduction_id,
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[test]
    fn only_report_is_a_taste_data_route_for_introductions() {
        use axum::http::Method;
        assert!(taste_data_route(&Method::POST, taste_paths::REPORT));
        assert!(!taste_data_route(&Method::PUT, taste_paths::REPORT));
        assert!(!taste_data_route(&Method::PUT, taste_paths::REPLY));
    }
    use crate::{
        config::MatchingAccess,
        modules::{
            auth::testing::harness,
            devices::Platform,
            taste::TasteError,
            uow::StorageError,
            users::{Email, Handle, Password},
        },
        transport::http::{
            rate_limit::tests::serve_as,
            router,
            state::{IntroductionStatusLookup, TasteStatusLookup},
        },
    };
    use relay_domain::UserId;
    use sqlx::types::Uuid;
    use std::{future::Future, net::SocketAddr, pin::Pin, sync::Arc};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_util::sync::CancellationToken;

    struct StubTaste(Result<Option<Uuid>, TasteError>);
    impl TasteStatusLookup for StubTaste {
        fn open_membership_id(
            &self,
            _: UserId,
        ) -> Pin<Box<dyn Future<Output = Result<Option<Uuid>, TasteError>> + Send + '_>> {
            let result = self.0;
            Box::pin(async move { result })
        }
    }

    struct StubIntroduction(Result<Option<Uuid>, TasteError>);
    impl IntroductionStatusLookup for StubIntroduction {
        fn open_introduction_id(
            &self,
            _: UserId,
        ) -> Pin<Box<dyn Future<Output = Result<Option<Uuid>, TasteError>> + Send + '_>> {
            let result = self.0;
            Box::pin(async move { result })
        }
    }

    async fn request(
        address: SocketAddr,
        method: &str,
        path: &str,
        token: Option<&str>,
    ) -> (u16, String, String) {
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let auth = token
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        stream
            .write_all(
                format!(
                    "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{auth}Connection: close\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut wire = String::new();
        stream.read_to_string(&mut wire).await.unwrap();
        let (head, body) = wire.split_once("\r\n\r\n").unwrap();
        (
            head.split_whitespace().nth(1).unwrap().parse().unwrap(),
            head.to_owned(),
            body.to_owned(),
        )
    }

    async fn serve_status(state: AppState<impl AuthPorts>, stop: &CancellationToken) -> SocketAddr {
        serve_as(
            apply_gate(router(state.clone()), state),
            [127, 0, 0, 1],
            stop,
        )
        .await
    }

    fn access(enabled: bool, own: &str, tester: &str) -> MatchingAccess {
        MatchingAccess::from_env(|key| match key {
            "RELAY_MATCHING" => Some(enabled.to_string()),
            "RELAY_MATCHING_OWN_ACCOUNTS" => Some(own.to_owned()),
            "RELAY_MATCHING_TESTERS" => Some(tester.to_owned()),
            _ => None,
        })
        .unwrap()
    }

    #[tokio::test]
    async fn status_gate_and_limit_are_authenticated_and_per_account() {
        let (auth, email, _) = harness();
        let mut logins = Vec::new();
        for name in ["owner", "tester", "other"] {
            let address = format!("{name}@example.com");
            auth.register(
                Handle::parse(name).unwrap(),
                Email::parse(&address).unwrap(),
                Password::parse("valid password").unwrap(),
            )
            .await
            .unwrap();
            auth.flush_email().await;
            let messages = email.messages().await;
            let code = messages
                .last()
                .unwrap()
                .subject
                .split_whitespace()
                .next()
                .unwrap();
            auth.verify_email(&address, code, "valid password", None)
                .await
                .unwrap();
            logins.push(
                auth.login(
                    Handle::parse(name).unwrap(),
                    Password::parse("valid password").unwrap(),
                    Platform::Ios,
                    None,
                )
                .await
                .unwrap(),
            );
        }
        let owner = logins[0].user_id.to_string();
        let tester = logins[1].user_id.to_string();
        let open_id = Uuid::from_u128(99);
        let mut state = AppState::new(Arc::new(auth));
        state.matching = access(true, &owner, &tester);
        let stop = CancellationToken::new();
        let routes = |state| {
            router(state)
                .merge(Router::new().route(
                    "/v1/matching/test-ordinary",
                    get(|| async { "ok" }).post(|| async { "ok" }),
                ))
                .merge(Router::new().route(
                    "/v1/matching/test-taste/{id}",
                    get(|| async { "ok" }).post(|| async { "ok" }),
                ))
                .merge(Router::new().route("/v1/matching/later", get(|| async { "ok" })))
        };
        let active = serve_as(
            apply_gate(routes(state.clone()), state.clone()),
            [127, 0, 0, 1],
            &stop,
        )
        .await;
        let active_with_id = serve_as(
            apply_gate(
                routes(
                    state
                        .clone()
                        .with_taste(Arc::new(StubTaste(Ok(Some(open_id))))),
                ),
                state
                    .clone()
                    .with_taste(Arc::new(StubTaste(Ok(Some(open_id))))),
            ),
            [127, 0, 0, 1],
            &stop,
        )
        .await;
        let failing_status = serve_as(
            apply_gate(
                routes(
                    state
                        .clone()
                        .with_taste(Arc::new(StubTaste(Err(TasteError::Storage(StorageError))))),
                ),
                state
                    .clone()
                    .with_taste(Arc::new(StubTaste(Err(TasteError::Storage(StorageError))))),
            ),
            [127, 0, 0, 1],
            &stop,
        )
        .await;
        let with_introduction = |taste, introduction| {
            state
                .clone()
                .with_taste(Arc::new(StubTaste(Ok(taste))))
                .with_introductions(Arc::new(StubIntroduction(introduction)))
        };
        let introduction_id = Uuid::from_u128(98);
        let introduced = serve_status(
            with_introduction(Some(open_id), Ok(Some(introduction_id))),
            &stop,
        )
        .await;
        let not_introduced = serve_status(with_introduction(Some(open_id), Ok(None)), &stop).await;
        let no_member =
            serve_status(with_introduction(None, Ok(Some(introduction_id))), &stop).await;
        let failing_introduction = serve_status(
            with_introduction(Some(open_id), Err(TasteError::Storage(StorageError))),
            &stop,
        )
        .await;
        let mut switched_off = with_introduction(Some(open_id), Ok(Some(introduction_id)));
        switched_off.matching = access(false, &owner, &tester);
        let introduced_off = serve_status(switched_off, &stop).await;
        state.matching = access(false, &owner, &tester);
        let off = serve_as(
            apply_gate(
                routes(
                    state
                        .clone()
                        .with_taste(Arc::new(StubTaste(Ok(Some(open_id))))),
                ),
                state
                    .clone()
                    .with_taste(Arc::new(StubTaste(Ok(Some(open_id))))),
            ),
            [127, 0, 0, 1],
            &stop,
        )
        .await;
        state.matching = access(true, "", "");
        let removed = serve_as(
            apply_gate(
                routes(
                    state
                        .clone()
                        .with_taste(Arc::new(StubTaste(Ok(Some(open_id))))),
                ),
                state.with_taste(Arc::new(StubTaste(Ok(Some(open_id))))),
            ),
            [127, 0, 0, 1],
            &stop,
        )
        .await;
        let token = |i: usize| Some(logins[i].access_token.as_str());
        for (addr, index, expected) in [
            (active, 0, serde_json::json!({"available": true})),
            (active, 1, serde_json::json!({"available": true})),
            (active, 2, serde_json::json!({"available": false})),
            (off, 0, serde_json::json!({"available": false})),
            (
                removed,
                0,
                serde_json::json!({"available": false, "membership_id": open_id}),
            ),
            (
                active_with_id,
                2,
                serde_json::json!({"available": false, "membership_id": open_id}),
            ),
            (
                introduced,
                2,
                serde_json::json!({"available": false, "membership_id": open_id,
                    "introduction_id": introduction_id}),
            ),
            (
                introduced,
                1,
                serde_json::json!({"available": true, "membership_id": open_id,
                    "introduction_id": introduction_id}),
            ),
            (
                not_introduced,
                2,
                serde_json::json!({"available": false, "membership_id": open_id}),
            ),
            (no_member, 2, serde_json::json!({"available": false})),
            (introduced_off, 1, serde_json::json!({"available": false})),
        ] {
            let (status, _, body) =
                request(addr, "GET", paths::MATCHING_STATUS, token(index)).await;
            assert_eq!(status, 200);
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&body).unwrap(),
                expected
            );
        }
        let (status, _, body) =
            request(failing_status, "GET", paths::MATCHING_STATUS, token(0)).await;
        assert_eq!(status, 500);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["code"],
            "internal"
        );
        let (status, _, body) = request(
            failing_introduction,
            "GET",
            paths::MATCHING_STATUS,
            token(2),
        )
        .await;
        assert_eq!(status, 500);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["code"],
            "internal"
        );
        for path in [
            paths::MATCHING_STATUS,
            "/v1/matching/test-ordinary",
            "/v1/matching/test-taste/123",
            "/v1/matching/not-yet",
            "/v1/matching",
            "/v1/matching/",
        ] {
            assert_eq!(request(active, "GET", path, None).await.0, 401);
            assert_eq!(request(active, "GET", path, Some("invalid")).await.0, 401);
        }
        for path in [
            "/v1/matching/test-ordinary",
            "/v1/matching/not-yet",
            "/v1/matching",
            "/v1/matching/",
            "/v1/matching/later",
        ] {
            let (status, _, body) = request(active, "GET", path, token(2)).await;
            assert_eq!(status, 403);
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&body).unwrap()["code"],
                "matching_unavailable"
            );
            assert_eq!(request(off, "GET", path, token(0)).await.0, 403);
        }
        for path in ["/v1/matching/test-ordinary", "/v1/matching/test-taste/123"] {
            assert_eq!(request(active, "POST", path, None).await.0, 401);
            assert_eq!(request(active, "POST", path, token(2)).await.0, 403);
        }
        assert_eq!(request(active, "GET", "/unrelated", None).await.0, 404);
        assert_eq!(
            request(active, "GET", "/v1/matching/test-ordinary", token(0))
                .await
                .0,
            200
        );
        assert_eq!(
            request(active, "GET", "/v1/matching/not-yet", token(0))
                .await
                .0,
            404
        );
        assert_eq!(
            request(active, "GET", "/v1/matching/test-taste/123", token(2))
                .await
                .0,
            200
        );
        assert_eq!(
            request(removed, "GET", "/v1/matching/test-taste/123", token(0))
                .await
                .0,
            200
        );
        assert_eq!(
            request(off, "GET", "/v1/matching/test-taste/123", token(0))
                .await
                .0,
            403
        );
        // The active, off and removed routers share the same per-account limiter.
        for _ in 0..56 {
            assert_eq!(
                request(active, "GET", paths::MATCHING_STATUS, token(0))
                    .await
                    .0,
                200
            );
        }
        let (status, headers, body) =
            request(active, "GET", paths::MATCHING_STATUS, token(0)).await;
        assert_eq!(status, 429);
        assert!(headers.to_ascii_lowercase().contains("retry-after:"));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["code"],
            "rate_limited"
        );
        assert_eq!(
            request(active, "GET", paths::MATCHING_STATUS, token(1))
                .await
                .0,
            200
        );
        stop.cancel();
    }
}

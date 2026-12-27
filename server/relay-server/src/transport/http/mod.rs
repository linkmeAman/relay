mod account_timing;
mod auth_routes;
mod bearer;
mod device_routes;
pub mod error;
pub mod extract;
mod matching_routes;
pub use matching_routes::apply_gate as apply_matching_gate;
pub mod rate_limit;
pub mod state;
mod user_routes;

use crate::modules::auth::AuthPorts;
use axum::{
    Router,
    routing::{delete, get, post, put},
};
use relay_protocol::http::paths;
use state::AppState;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

/// Shared PostgreSQL and drain readiness state for `/readyz` (`OPS-016`, `OPS-018`).
#[derive(Clone)]
pub struct ReadinessState {
    pool: sqlx::PgPool,
    ready: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl ReadinessState {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self {
            pool,
            ready: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        }
    }

    pub fn set_ready(&self, ready: bool) {
        self.ready
            .store(ready, std::sync::atomic::Ordering::Release);
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// PostgreSQL readiness probe for the production server.
pub fn readiness_router(pool: sqlx::PgPool) -> Router {
    readiness_router_with_state(ReadinessState::new(pool))
}

/// Readiness probe sharing a controllable [`ReadinessState`] for ordered drain (`OPS-018`).
pub fn readiness_router_with_state(state: ReadinessState) -> Router {
    Router::new()
        .route("/readyz", get(readiness))
        .layer(axum::middleware::from_fn(trace_route))
        .with_state(state)
}

/// Whole-probe PostgreSQL readiness deadline (`ADR-044`).
pub const READINESS_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

async fn readiness(
    axum::extract::State(state): axum::extract::State<ReadinessState>,
) -> axum::http::StatusCode {
    readiness_after_probe(&state, async {
        sqlx::query("SELECT 1")
            .execute(&state.pool)
            .await
            .map(|_| ())
    })
    .await
}

async fn readiness_after_probe(
    state: &ReadinessState,
    probe: impl std::future::Future<Output = Result<(), sqlx::Error>>,
) -> axum::http::StatusCode {
    if !state.is_ready() {
        return axum::http::StatusCode::SERVICE_UNAVAILABLE;
    }
    match tokio::time::timeout(READINESS_PROBE_TIMEOUT, probe).await {
        Ok(Ok(())) if state.is_ready() => axum::http::StatusCode::OK,
        Ok(Ok(())) => axum::http::StatusCode::SERVICE_UNAVAILABLE,
        Ok(Err(err)) => {
            crate::infrastructure::postgres::failure::log_storage_failure("readiness_probe", &err);
            axum::http::StatusCode::SERVICE_UNAVAILABLE
        }
        Err(_elapsed) => {
            tracing::warn!(
                target: crate::infrastructure::postgres::failure::TARGET,
                operation = "readiness_probe",
                kind = "probe_timeout",
                "readiness probe timed out"
            );
            axum::http::StatusCode::SERVICE_UNAVAILABLE
        }
    }
}

pub fn router<P: AuthPorts>(state: AppState<P>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .merge(matching_routes::router::<P>())
        .route(
            paths::REGISTER,
            post(auth_routes::register::<P>)
                .route_layer(axum::middleware::from_fn_with_state(
                    state.metrics.clone(),
                    account_timing::schedule,
                ))
                .route_layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    rate_limit::registration_limit::<P>,
                )),
        )
        .route(
            paths::VERIFY_EMAIL,
            post(auth_routes::verify::<P>).route_layer(axum::middleware::from_fn_with_state(
                state.metrics.clone(),
                account_timing::schedule,
            )),
        )
        .route(
            paths::VERIFY_EMAIL_RESEND,
            post(auth_routes::verify_resend::<P>).route_layer(
                axum::middleware::from_fn_with_state(
                    state.metrics.clone(),
                    account_timing::schedule,
                ),
            ),
        )
        .route(paths::ME, get(auth_routes::me::<P>))
        .route(paths::LOGIN, post(auth_routes::login::<P>))
        .route(paths::REFRESH, post(auth_routes::refresh::<P>))
        .route(paths::LOGOUT, post(auth_routes::logout::<P>))
        .route(
            paths::PASSWORD_RESET_REQUEST,
            post(auth_routes::reset_request::<P>).route_layer(
                axum::middleware::from_fn_with_state(
                    state.metrics.clone(),
                    account_timing::schedule,
                ),
            ),
        )
        .route(
            paths::PASSWORD_RESET_CONFIRM,
            post(auth_routes::reset_confirm::<P>).route_layer(
                axum::middleware::from_fn_with_state(
                    state.metrics.clone(),
                    account_timing::schedule,
                ),
            ),
        )
        .route(paths::DEVICES, get(device_routes::list::<P>))
        .route(
            paths::CURRENT_PUSH_ADDRESS,
            put(device_routes::push_address::<P>)
                .layer(axum::extract::DefaultBodyLimit::max(8 * 1024)),
        )
        .route(
            &format!("{}{{id}}", paths::DEVICE_PREFIX),
            delete(device_routes::revoke::<P>),
        )
        .route(
            &format!("{}{{handle}}", paths::USER_BY_HANDLE),
            get(user_routes::lookup::<P>),
        )
        .layer(axum::middleware::from_fn(trace_route))
        .with_state(state)
}

async fn trace_route(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let route = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map(|p| p.as_str().to_owned());
    let response = next.run(request).await;
    tracing::info!(
        route = route.as_deref().unwrap_or("unmatched"),
        status = response.status().as_u16(),
        "http request"
    );
    response
}

/// Serves `router` with each connection's peer address, which the rate limits key on
/// (`SEC-018`, `SEC-019`, `SEC-021`; see [`rate_limit::PeerIp`]).
pub async fn serve(
    listener: TcpListener,
    router: Router,
    token: CancellationToken,
) -> std::io::Result<()> {
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(token.cancelled_owned())
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{
        modules::auth::{AuthenticatedCaller, testing::harness},
        transport::http::{error::ApiError, extract::ApiJson, rate_limit::PeerIp},
    };
    use axum::{
        extract::{FromRequestParts, Path, State},
        http::{Request, StatusCode},
    };
    use relay_protocol::http::*;
    use std::sync::Arc;

    #[tokio::test]
    async fn readiness_probe_crossing_shutdown_returns_503() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/relay")
            .unwrap();
        let state = ReadinessState::new(pool);
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let probe = readiness_after_probe(&state, async {
            entered_tx.send(()).unwrap();
            release_rx.await.unwrap();
            Ok(())
        });
        tokio::pin!(probe);
        assert!(futures_util::poll!(&mut probe).is_pending());
        entered_rx.await.unwrap();
        state.set_ready(false);
        release_tx.send(()).unwrap();
        assert_eq!(probe.await, StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn readiness_rejects_closed_pool() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/relay")
            .unwrap();
        pool.close().await;
        assert_eq!(
            readiness(State(ReadinessState::new(pool))).await,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn readiness_returns_503_when_marked_not_ready() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/relay")
            .unwrap();
        let state = ReadinessState::new(pool);
        state.set_ready(false);
        assert_eq!(
            readiness(State(state)).await,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn readiness_logs_sanitized_storage_failure_and_returns_503() {
        if crate::telemetry::passed_in_own_process(
            module_path!(),
            "readiness_logs_sanitized_storage_failure_and_returns_503",
        ) {
            return;
        }
        let (buf, _guard) = crate::telemetry::capture_logs();

        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://relay:secret_db_pw@localhost/relay")
            .unwrap();
        pool.close().await;

        assert_eq!(
            readiness(State(ReadinessState::new(pool))).await,
            StatusCode::SERVICE_UNAVAILABLE
        );

        let captured = String::from_utf8(buf.lock().unwrap().clone()).unwrap();
        let events: Vec<serde_json::Value> = captured
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|e| {
                e["target"] == crate::infrastructure::postgres::failure::TARGET
                    && e["fields"]["message"] == "storage operation failed"
            })
            .collect();
        assert_eq!(
            events.len(),
            1,
            "expected one sanitized storage failure log; captured: {captured}"
        );
        assert_eq!(events[0]["fields"]["operation"], "readiness_probe");
        assert_eq!(events[0]["fields"]["kind"], "pool_closed");
        assert!(!captured.contains("secret_db_pw"));
        assert!(!captured.contains("SELECT 1"));
    }

    #[tokio::test(start_paused = true)]
    async fn readiness_probe_pending_times_out_at_two_seconds_and_drops_future() {
        use std::{
            sync::atomic::{AtomicBool, Ordering},
            task::Poll,
            time::Duration,
        };

        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let (buf, guard) = crate::telemetry::capture_logs();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://relay:secret_db_pw@localhost/relay")
            .unwrap();
        let state = ReadinessState::new(pool);
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = DropFlag(Arc::clone(&dropped));

        let fut = readiness_after_probe(&state, async move {
            let _guard = flag;
            std::future::pending::<()>().await;
            Ok(())
        });
        tokio::pin!(fut);

        assert!(matches!(futures_util::poll!(&mut fut), Poll::Pending));
        assert!(!dropped.load(Ordering::SeqCst));

        tokio::time::advance(READINESS_PROBE_TIMEOUT - Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
        assert!(matches!(futures_util::poll!(&mut fut), Poll::Pending));
        assert!(!dropped.load(Ordering::SeqCst));

        tokio::time::advance(Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(
            futures_util::poll!(&mut fut),
            Poll::Ready(StatusCode::SERVICE_UNAVAILABLE)
        );
        assert!(
            dropped.load(Ordering::SeqCst),
            "timed-out probe future must be dropped"
        );
        drop(guard);

        let captured = String::from_utf8(buf.lock().unwrap().clone()).unwrap();
        let events: Vec<serde_json::Value> = captured
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|e| {
                e["target"] == crate::infrastructure::postgres::failure::TARGET
                    && e["fields"]["operation"] == "readiness_probe"
            })
            .collect();
        assert_eq!(events.len(), 1, "captured: {captured}");
        assert_eq!(events[0]["fields"]["kind"], "probe_timeout");
        assert_eq!(events[0]["fields"]["message"], "readiness probe timed out");
        assert!(!captured.contains("secret_db_pw"));
        assert!(!captured.contains("SELECT 1"));
    }

    #[tokio::test(start_paused = true)]
    async fn readiness_probe_prompt_success_returns_200() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/relay")
            .unwrap();
        let state = ReadinessState::new(pool);

        let status = readiness_after_probe(&state, async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            Ok(())
        })
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test(start_paused = true)]
    async fn readiness_probe_prompt_db_error_returns_503_with_sanitized_log() {
        if crate::telemetry::passed_in_own_process(
            module_path!(),
            "readiness_probe_prompt_db_error_returns_503_with_sanitized_log",
        ) {
            return;
        }
        let (buf, guard) = crate::telemetry::capture_logs();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/relay")
            .unwrap();
        let state = ReadinessState::new(pool);

        let status = readiness_after_probe(&state, async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            Err(sqlx::Error::Protocol(
                "postgres://relay:secret_db_pw@db.internal/relay SELECT 1 failed".into(),
            ))
        })
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        drop(guard);

        let captured = String::from_utf8(buf.lock().unwrap().clone()).unwrap();
        let events: Vec<serde_json::Value> = captured
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|e| {
                e["target"] == crate::infrastructure::postgres::failure::TARGET
                    && e["fields"]["message"] == "storage operation failed"
            })
            .collect();
        assert_eq!(events.len(), 1, "captured: {captured}");
        assert_eq!(events[0]["fields"]["operation"], "readiness_probe");
        assert_eq!(events[0]["fields"]["kind"], "protocol");
        assert!(!captured.contains("secret_db_pw"));
        assert!(!captured.contains("db.internal"));
        assert!(!captured.contains("SELECT 1"));
    }

    #[tokio::test(start_paused = true)]
    async fn readiness_drain_before_and_during_probe_returns_503() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/relay")
            .unwrap();
        let state = ReadinessState::new(pool);

        // Drain before probe: returns 503 immediately without polling the probe.
        state.set_ready(false);
        let polled = Arc::new(AtomicBool::new(false));
        let polled_flag = Arc::clone(&polled);
        let before = readiness_after_probe(&state, async move {
            polled_flag.store(true, Ordering::SeqCst);
            Ok(())
        })
        .await;
        assert_eq!(before, StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            !polled.load(Ordering::SeqCst),
            "draining server must return 503 without starting the probe"
        );

        // Drain during probe: returns 503 even when the probe succeeds before 2 s.
        state.set_ready(true);
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let fut = readiness_after_probe(&state, async move {
            entered_tx.send(()).unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            Ok(())
        });
        tokio::pin!(fut);
        assert!(futures_util::poll!(&mut fut).is_pending());
        entered_rx.await.unwrap();
        state.set_ready(false);
        tokio::time::advance(std::time::Duration::from_millis(100)).await;
        assert_eq!(fut.await, StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test(start_paused = true)]
    async fn account_timing_applies_only_after_registration_admission() {
        use axum::body::Body;
        use std::time::Duration;

        async fn post<S: axum::ServiceExt<axum::extract::Request>>(
            mut app: S,
            path: &str,
        ) -> S::Response
        where
            S::Error: std::fmt::Debug,
        {
            app.call(
                Request::post(path)
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap()
        }

        let (auth, _, _) = harness();
        let app = router(state::AppState::new(Arc::new(auth)));
        for path in [
            paths::REGISTER,
            paths::VERIFY_EMAIL,
            paths::VERIFY_EMAIL_RESEND,
            paths::PASSWORD_RESET_REQUEST,
            paths::PASSWORD_RESET_CONFIRM,
        ] {
            let started = tokio::time::Instant::now();
            let reply = post(app.clone(), path).await;
            assert_eq!(reply.status(), 400, "{path}");
            assert!(started.elapsed() >= Duration::from_millis(500), "{path}");
        }
        let reply =
            tokio::time::timeout(Duration::from_millis(400), post(app.clone(), paths::LOGIN))
                .await
                .unwrap();
        assert_eq!(reply.status(), 400);
        for _ in 0..4 {
            assert_eq!(post(app.clone(), paths::REGISTER).await.status(), 400);
        }
        let reply = tokio::time::timeout(Duration::from_millis(400), post(app, paths::REGISTER))
            .await
            .unwrap();
        assert_eq!(reply.status(), 429);
    }

    async fn reset(email: &crate::modules::auth::testing::TestEmail) -> String {
        email
            .messages()
            .await
            .iter()
            .rev()
            .find(|m| m.subject == "Reset your Relay password")
            .unwrap()
            .text_body
            .lines()
            .next()
            .unwrap()
            .to_owned()
    }

    async fn code(email: &crate::modules::auth::testing::TestEmail) -> String {
        email
            .messages()
            .await
            .last()
            .unwrap()
            .subject
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn login_uniformity() {
        use axum::{body::to_bytes, response::IntoResponse};
        let (auth, email, _) = harness();
        let s = state::AppState::new(Arc::new(auth));
        auth_routes::register(
            State(s.clone()),
            ApiJson(RegisterRequest {
                handle: "alice".into(),
                email: "alice@example.com".into(),
                password: "valid password".into(),
            }),
        )
        .await
        .unwrap();
        s.auth.flush_email().await;
        s.auth
            .verify_email(
                "alice@example.com",
                &code(&email).await,
                "valid password",
                None,
            )
            .await
            .unwrap();
        for (handle, password) in [("missing", "valid password"), ("alice", "wrong password")] {
            let error = auth_routes::login(
                State(s.clone()),
                PeerIp::UNKNOWN,
                ApiJson(LoginRequest {
                    handle: handle.into(),
                    password: password.into(),
                    device: DeviceInfo {
                        platform: "ios".into(),
                        name: None,
                    },
                }),
            )
            .await
            .err()
            .unwrap();
            let response = error.into_response();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            let body = to_bytes(response.into_body(), 1024).await.unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
                serde_json::json!({"code": "invalid_credentials", "message": "invalid credentials"})
            );
        }
    }

    #[tokio::test]
    async fn http_endpoints_and_bearer() {
        let (auth, email, fake) = harness();
        // A manual clock for the limits, so the ADR-047 failure delay can pass.
        let start = tokio::time::Instant::now();
        let offset = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let limits = rate_limit::HttpRateLimits::with_clock(
            rate_limit::LOGIN_RATE,
            rate_limit::REGISTRATION_RATE,
            rate_limit::WS_CONNECT_RATE,
            {
                let offset = offset.clone();
                move || {
                    start
                        + std::time::Duration::from_secs(
                            offset.load(std::sync::atomic::Ordering::SeqCst),
                        )
                }
            },
        );
        let s = state::AppState::new(Arc::new(auth)).with_rate_limits(limits);
        let reg = || RegisterRequest {
            handle: "alice".into(),
            email: "alice@example.com".into(),
            password: "valid password".into(),
        };
        assert_eq!(
            auth_routes::register(State(s.clone()), ApiJson(reg()))
                .await
                .unwrap(),
            StatusCode::ACCEPTED
        );
        // ADR-050: pending handle is not reserved, so repeating before verification still returns 202.
        assert_eq!(
            auth_routes::register(State(s.clone()), ApiJson(reg()))
                .await
                .unwrap(),
            StatusCode::ACCEPTED
        );
        assert!(matches!(
            auth_routes::verify(
                State(s.clone()),
                ApiJson(VerifyEmailRequest {
                    email: "alice@example.com".into(),
                    code: "000000".into(),
                    new_password: "chosen verify password".into(),
                    handle: None,
                })
            )
            .await,
            Err(ApiError::InvalidCode)
        ));
        s.auth.flush_email().await;
        assert_eq!(
            auth_routes::verify(
                State(s.clone()),
                ApiJson(VerifyEmailRequest {
                    email: "alice@example.com".into(),
                    code: code(&email).await,
                    new_password: "chosen verify password".into(),
                    handle: None,
                })
            )
            .await
            .unwrap(),
            StatusCode::NO_CONTENT
        );
        // After verification claims the handle, registration returns 409 handle_taken (ADR-050).
        assert!(matches!(
            auth_routes::register(State(s.clone()), ApiJson(reg())).await,
            Err(ApiError::HandleTaken)
        ));
        let login = |password: &str| LoginRequest {
            handle: "alice".into(),
            password: password.into(),
            device: DeviceInfo {
                platform: "ios".into(),
                name: None,
            },
        };
        assert!(matches!(
            auth_routes::login(
                State(s.clone()),
                PeerIp::UNKNOWN,
                ApiJson(login("wrong password"))
            )
            .await,
            Err(ApiError::InvalidCredentials)
        ));
        // Wait out the 1 s delay after the first failure (ADR-047).
        offset.store(1, std::sync::atomic::Ordering::SeqCst);
        let login = auth_routes::login(
            State(s.clone()),
            PeerIp::UNKNOWN,
            ApiJson(login("chosen verify password")),
        )
        .await
        .unwrap()
        .0;
        // Invalid registration bodies are rejected by the real router before storage.
        {
            use axum::body::Body;
            async fn send<S>(
                mut app: S,
                request: axum::extract::Request,
            ) -> axum::response::Response
            where
                S: axum::ServiceExt<axum::extract::Request, Response = axum::response::Response>,
                S::Error: std::fmt::Debug,
            {
                app.call(request).await.unwrap()
            }
            let app = router(s.clone());
            for body in [
                r#"{"provider":"fcm","type":"token","address":"x","device_id":"other"}"#.to_owned(),
                r#"{"provider":"fcm","type":null,"address":"x"}"#.to_owned(),
                format!(
                    r#"{{"provider":"fcm","type":"token","address":"{}"}}"#,
                    "x".repeat(8192)
                ),
            ] {
                let response = send(
                    app.clone(),
                    Request::put("/v1/devices/current/push-address")
                        .header("authorization", format!("Bearer {}", login.access_token))
                        .header("content-type", "application/json")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await;
                assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            }
        }
        let mut parts = Request::builder().body(()).unwrap().into_parts().0;
        assert!(matches!(
            AuthenticatedCaller::from_request_parts(&mut parts, &s).await,
            Err(ApiError::Unauthorized)
        ));
        parts.headers.insert(
            axum::http::header::AUTHORIZATION,
            "Bearer invalid".parse().unwrap(),
        );
        assert!(matches!(
            AuthenticatedCaller::from_request_parts(&mut parts, &s).await,
            Err(ApiError::Unauthorized)
        ));
        parts.headers.insert(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {}", login.access_token).parse().unwrap(),
        );
        let caller = AuthenticatedCaller::from_request_parts(&mut parts, &s)
            .await
            .unwrap();
        assert_eq!(
            device_routes::list(State(s.clone()), caller)
                .await
                .unwrap()
                .0
                .devices
                .len(),
            1
        );
        fake.fail_reads(true);
        assert!(matches!(
            device_routes::list(State(s.clone()), caller).await,
            Err(ApiError::Internal)
        ));
        assert!(matches!(
            auth_routes::logout(State(s.clone()), caller).await,
            Err(ApiError::Internal)
        ));
        fake.fail_reads(false);
        let foreign = AuthenticatedCaller {
            user_id: relay_domain::UserId(uuid::Uuid::nil()),
            ..caller
        };
        assert!(matches!(
            device_routes::revoke(
                State(s.clone()),
                foreign,
                Path(caller.device_id.0.to_string())
            )
            .await,
            Err(ApiError::NotFound)
        ));
        assert!(fake.kicked_devices().is_empty());
        assert!(matches!(
            user_routes::lookup(State(s.clone()), caller, Path("nobody".into())).await,
            Err(ApiError::NotFound)
        ));
        assert_eq!(
            user_routes::lookup(State(s.clone()), caller, Path("alice".into()))
                .await
                .unwrap()
                .0
                .user_id,
            caller.user_id
        );
        assert!(matches!(
            auth_routes::refresh(
                State(s.clone()),
                ApiJson(RefreshRequest {
                    refresh_token: "invalid".into()
                })
            )
            .await,
            Err(ApiError::Unauthorized)
        ));
        let refresh = auth_routes::refresh(
            State(s.clone()),
            ApiJson(RefreshRequest {
                refresh_token: login.refresh_token,
            }),
        )
        .await
        .unwrap()
        .0;
        assert!(!refresh.access_expires_at.is_empty());
        assert!(matches!(
            device_routes::revoke(
                State(s.clone()),
                caller,
                Path("00000000-0000-0000-0000-000000000000".into())
            )
            .await,
            Err(ApiError::NotFound)
        ));
        assert_eq!(
            device_routes::revoke(
                State(s.clone()),
                caller,
                Path(caller.device_id.0.to_string())
            )
            .await
            .unwrap(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(fake.kicked_devices(), vec![caller.device_id]);
        assert_eq!(
            auth_routes::logout(State(s.clone()), caller).await.unwrap(),
            StatusCode::NO_CONTENT
        );
        assert!(matches!(
            AuthenticatedCaller::from_request_parts(&mut parts, &s).await,
            Err(ApiError::Unauthorized)
        ));
        assert_eq!(
            auth_routes::reset_request(
                State(s.clone()),
                ApiJson(PasswordResetRequest {
                    email: "invalid".into()
                })
            )
            .await
            .unwrap(),
            StatusCode::ACCEPTED
        );
        assert_eq!(
            auth_routes::reset_request(
                State(s.clone()),
                ApiJson(PasswordResetRequest {
                    email: "alice@example.com".into()
                })
            )
            .await
            .unwrap(),
            StatusCode::ACCEPTED
        );
        assert!(matches!(
            auth_routes::reset_confirm(
                State(s.clone()),
                ApiJson(PasswordResetConfirm {
                    email: "alice@example.com".into(),
                    code: "000000".into(),
                    new_password: "another password".into()
                })
            )
            .await,
            Err(ApiError::InvalidCode)
        ));
        s.auth.flush_email().await;
        assert_eq!(
            auth_routes::reset_confirm(
                State(s.clone()),
                ApiJson(PasswordResetConfirm {
                    email: "alice@example.com".into(),
                    code: reset(&email).await,
                    new_password: "another password".into()
                })
            )
            .await
            .unwrap(),
            StatusCode::NO_CONTENT
        );
        // A password reset frees every device slot and kicks the user's
        // connections (ADR-031), so the device is already gone.
        assert!(fake.kicked_users().contains(&caller.user_id));
        assert_eq!(fake.kicked_devices(), vec![caller.device_id]);
        assert!(matches!(
            device_routes::revoke(
                State(s.clone()),
                caller,
                Path(caller.device_id.0.to_string())
            )
            .await,
            Err(ApiError::NotFound)
        ));
        let _ = router(s);
    }

    #[tokio::test]
    async fn verify_short_password_is_rejected_before_proof() {
        let (auth, email, fake) = harness();
        let s = state::AppState::new(Arc::new(auth));
        assert_eq!(
            auth_routes::register(
                State(s.clone()),
                ApiJson(RegisterRequest {
                    handle: "alice".into(),
                    email: "alice@example.com".into(),
                    password: "provisional-password".into(),
                })
            )
            .await
            .unwrap(),
            StatusCode::ACCEPTED
        );
        s.auth.flush_email().await;
        let verify_code = code(&email).await;

        // If verification reads an invalid password, it must reject without consuming the code.
        assert!(matches!(
            auth_routes::verify(
                State(s.clone()),
                ApiJson(VerifyEmailRequest {
                    email: "alice@example.com".into(),
                    code: verify_code.clone(),
                    new_password: "short".into(),
                    handle: None,
                })
            )
            .await,
            Err(ApiError::InvalidRequest)
        ));
        assert_eq!(fake.attempts(), 0);
        // The code was neither consumed nor charged.
        assert_eq!(
            auth_routes::verify(
                State(s.clone()),
                ApiJson(VerifyEmailRequest {
                    email: "alice@example.com".into(),
                    code: verify_code,
                    new_password: "chosen verify password".into(),
                    handle: None,
                })
            )
            .await
            .unwrap(),
            StatusCode::NO_CONTENT
        );
    }

    fn verify_body(email: &str, code: &str, password: &str) -> ApiJson<VerifyEmailRequest> {
        ApiJson(VerifyEmailRequest {
            email: email.into(),
            code: code.into(),
            new_password: password.into(),
            handle: Some("wanted_h".into()),
        })
    }

    fn reset_body(email: &str, code: &str, password: &str) -> ApiJson<PasswordResetConfirm> {
        ApiJson(PasswordResetConfirm {
            email: email.into(),
            code: code.into(),
            new_password: password.into(),
        })
    }

    fn register_body(handle: &str, email: &str, password: &str) -> ApiJson<RegisterRequest> {
        ApiJson(RegisterRequest {
            handle: handle.into(),
            email: email.into(),
            password: password.into(),
        })
    }

    fn wrong_for(code: &str) -> &'static str {
        if code == "000000" { "000001" } else { "000000" }
    }

    /// ADR-051 error precedence on verify and reset: request shape and password
    /// policy, then code proof, then the handle claim.
    #[tokio::test]
    async fn verify_and_reset_order_policy_then_proof_then_claim() {
        let (auth, email, fake) = harness();
        let s = state::AppState::new(Arc::new(auth));
        const PW: &str = "chosen verify password";
        for (handle, address) in [
            ("owner_h", "owner@example.com"),
            ("pending_h", "pending@example.com"),
            ("gone_h", "gone@example.com"),
            ("missing_h", "missing@example.com"),
            ("expired_h", "expired@example.com"),
            ("used_h", "used@example.com"),
        ] {
            auth_routes::register(State(s.clone()), register_body(handle, address, PW))
                .await
                .unwrap();
        }
        s.auth.flush_email().await;
        let messages = email.messages().await;
        let code_for = |address: &str| {
            messages
                .iter()
                .find(|m| m.to == address)
                .unwrap()
                .subject
                .split_whitespace()
                .next()
                .unwrap()
                .to_owned()
        };
        let pending = code_for("pending@example.com");
        auth_routes::verify(
            State(s.clone()),
            verify_body("owner@example.com", &code_for("owner@example.com"), PW),
        )
        .await
        .unwrap();
        fake.delete_user("gone@example.com");
        fake.retire_codes("missing@example.com", false);
        fake.retire_codes("expired@example.com", true);
        fake.retire_codes("used@example.com", false);
        fake.take_trace();

        // Syntax or policy failure: no account query, no attempt, no Argon2 job.
        for (address, code, password) in [
            ("not-an-email", pending.as_str(), PW),
            ("pending@example.com", "12345", PW),
            ("pending@example.com", pending.as_str(), "short"),
            ("absent@example.com", "123456", "short"),
        ] {
            assert!(matches!(
                auth_routes::verify(State(s.clone()), verify_body(address, code, password)).await,
                Err(ApiError::InvalidRequest)
            ));
            assert!(matches!(
                auth_routes::reset_confirm(State(s.clone()), reset_body(address, code, password))
                    .await,
                Err(ApiError::InvalidRequest)
            ));
            assert!(fake.take_trace().is_empty());
        }
        let mut bad_handle = verify_body("pending@example.com", &pending, PW);
        bad_handle.0.handle = Some("Bad Handle".into());
        assert!(matches!(
            auth_routes::verify(State(s.clone()), bad_handle).await,
            Err(ApiError::InvalidRequest)
        ));
        assert!(fake.take_trace().is_empty());
        assert_eq!(fake.attempts(), 0);

        // Valid request, failed proof: exactly one code check (real or dummy),
        // no occupancy query, no claim and no password hash. The whole call
        // sequence is compared, so nothing else can hide in it.
        let unknown: &[&str] = &["snapshot_code", "verify_code_dummy"];
        let no_code: &[&str] = &["snapshot_code", "verify_code_dummy"];
        let wrong: &[&str] = &[
            "snapshot_code",
            "verify_code",
            "begin",
            "lock_user",
            "lock_code",
            "record_failure",
            "commit",
        ];
        for (address, code, expected) in [
            ("absent@example.com", "123456", unknown),
            ("gone@example.com", "123456", unknown),
            // Verified accounts are excluded from the snapshot (SEC-T1a).
            ("owner@example.com", "123456", unknown),
            ("missing@example.com", "123456", no_code),
            ("expired@example.com", "123456", no_code),
            ("used@example.com", "123456", no_code),
            ("pending@example.com", wrong_for(&pending), wrong),
        ] {
            assert!(matches!(
                auth_routes::verify(State(s.clone()), verify_body(address, code, PW)).await,
                Err(ApiError::InvalidCode)
            ));
            assert_eq!(fake.take_trace(), expected, "verify {address}");
        }

        auth_routes::reset_request(
            State(s.clone()),
            ApiJson(PasswordResetRequest {
                email: "pending@example.com".into(),
            }),
        )
        .await
        .unwrap();
        s.auth.flush_email().await;
        let reset_code = reset(&email).await;
        fake.take_trace();
        for (address, code, expected) in [
            ("absent@example.com", "123456", unknown),
            ("gone@example.com", "123456", unknown),
            // Reset accepts verified users; this one has no reset code.
            ("owner@example.com", "123456", no_code),
            ("pending@example.com", wrong_for(&reset_code), wrong),
        ] {
            assert!(matches!(
                auth_routes::reset_confirm(State(s.clone()), reset_body(address, code, PW)).await,
                Err(ApiError::InvalidCode)
            ));
            assert_eq!(fake.take_trace(), expected, "reset {address}");
        }

        // Correct proof, to show the trace would have caught the later steps.
        // Both paths end in the one user kick.
        auth_routes::reset_confirm(
            State(s.clone()),
            reset_body("pending@example.com", &reset_code, PW),
        )
        .await
        .unwrap();
        assert_eq!(
            fake.take_trace(),
            [
                "snapshot_code",
                "verify_code",
                "hash_password",
                "begin",
                "lock_user",
                "lock_code",
                "consume",
                "update_password",
                "revoke_devices",
                "revoke_sessions",
                "commit",
                "kick_user",
            ]
        );
        // Every failed verify above asked for the handle the owner holds, so
        // none of them could answer 409. Success needs a free one.
        let mut free = verify_body("pending@example.com", &pending, PW);
        free.0.handle = Some("free_h".into());
        auth_routes::verify(State(s.clone()), free).await.unwrap();
        assert_eq!(
            fake.take_trace(),
            [
                "snapshot_code",
                "verify_code",
                "hash_password",
                "begin",
                "lock_user",
                "lock_code",
                "claim",
                "consume",
                "invalidate",
                "revoke_devices",
                "revoke_sessions",
                "commit",
                "kick_user",
            ]
        );
    }

    /// Missing, null and wrong-typed fields fail in JSON extraction on the real
    /// router: the fixed `invalid_request` body, no port call and no Argon2 job,
    /// whether or not the account exists (ADR-051).
    #[tokio::test(start_paused = true)]
    async fn verify_and_reset_reject_bad_json_before_any_port_or_argon2_job() {
        use axum::body::Body;
        use serde_json::{Value, json};

        struct Reply {
            status: u16,
            body: Value,
        }

        async fn post<S>(mut app: S, path: &str, body: &str) -> Reply
        where
            S: axum::ServiceExt<axum::extract::Request, Response = axum::response::Response>,
            S::Error: std::fmt::Debug,
        {
            let response = app
                .call(
                    Request::post(path)
                        .header("content-type", "application/json")
                        .body(Body::from(body.to_owned()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = response.status().as_u16();
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            Reply {
                status,
                body: serde_json::from_slice(&body).unwrap_or(Value::Null),
            }
        }
        const PW: &str = "chosen verify password";
        const KNOWN: &str = "pending@example.com";
        let (auth, email, fake) = harness();
        let auth = Arc::new(auth);
        let s = state::AppState::new(auth.clone());
        auth_routes::register(State(s.clone()), register_body("pending_h", KNOWN, PW))
            .await
            .unwrap();
        auth.flush_email().await;
        let verify_code = code(&email).await;
        auth.request_password_reset(KNOWN).await.unwrap();
        auth.flush_email().await;
        let reset_code = reset(&email).await;
        let app = router(s);
        let invalid_request = json!({"code": "invalid_request", "message": "invalid request"});
        fake.take_trace();

        for (path, live_code) in [
            (paths::VERIFY_EMAIL, &verify_code),
            (paths::PASSWORD_RESET_CONFIRM, &reset_code),
        ] {
            for address_in_body in [KNOWN, "absent@example.com"] {
                // Every other field is valid and the code is live, so a lenient
                // extractor would go on to the account lookup.
                let valid = json!({
                    "email": address_in_body,
                    "code": live_code,
                    "new_password": PW,
                });
                let number: u64 = live_code.parse().unwrap();
                let mut bodies = Vec::new();
                for field in ["email", "code", "new_password"] {
                    let mut missing = valid.clone();
                    missing.as_object_mut().unwrap().remove(field);
                    bodies.push((format!("{field} missing"), missing));
                    // A numeric code or password would be accepted if coerced.
                    let numeric = if field == "new_password" {
                        json!(123_456_789_012_u64)
                    } else {
                        json!(number)
                    };
                    for wrong in [
                        Value::Null,
                        numeric,
                        json!(true),
                        json!([valid[field]]),
                        json!({ "value": valid[field] }),
                    ] {
                        let mut body = valid.clone();
                        body[field] = wrong.clone();
                        bodies.push((format!("{field}={wrong}"), body));
                    }
                }
                if path == paths::VERIFY_EMAIL {
                    for wrong in [
                        json!(12_345),
                        json!(true),
                        json!(["free_h"]),
                        json!({"value": "free_h"}),
                    ] {
                        let mut body = valid.clone();
                        body["handle"] = wrong.clone();
                        bodies.push((format!("handle={wrong}"), body));
                    }
                }
                for (case, body) in bodies {
                    let reply = post(app.clone(), path, &body.to_string()).await;
                    let at = format!("{path} {address_in_body} {case}");
                    assert_eq!(reply.status, 400, "{at}");
                    assert_eq!(reply.body, invalid_request, "{at}");
                    assert!(fake.take_trace().is_empty(), "{at}");
                }
            }
        }
        assert_eq!(fake.attempts(), 0);

        // The optional handle may be omitted: the same request shape reaches
        // proof, and succeeds for the account that holds the code. Reset goes
        // first because verification invalidates reset codes.
        for (path, live_code) in [
            (paths::PASSWORD_RESET_CONFIRM, &reset_code),
            (paths::VERIFY_EMAIL, &verify_code),
        ] {
            let mut body = json!({
                "email": "absent@example.com",
                "code": live_code,
                "new_password": PW,
            });
            let reply = post(app.clone(), path, &body.to_string()).await;
            assert_eq!(reply.status, 400, "{path}");
            assert_eq!(reply.body["code"], "invalid_code", "{path}");
            assert_eq!(
                fake.take_trace(),
                ["snapshot_code", "verify_code_dummy"],
                "{path}"
            );
            body["email"] = json!(KNOWN);
            let reply = post(app.clone(), path, &body.to_string()).await;
            assert_eq!(reply.status, 204, "{path}");
            assert!(fake.take_trace().contains(&"commit"), "{path}");
        }
    }

    /// The Argon2 jobs of each step of ADR-050's probe sequence, for one state
    /// of the target email E.
    async fn argon2_jobs_in_world(world: &str) -> Vec<Vec<&'static str>> {
        let (auth, email, fake) = harness();
        let s = state::AppState::new(Arc::new(auth));
        let (e, a) = ("target.e@example.com", "attacker.a@example.com");
        if world != "absent" {
            auth_routes::register(
                State(s.clone()),
                register_body("other_e_h", e, "e-initial-password"),
            )
            .await
            .unwrap();
            s.auth.flush_email().await;
            if world == "verified" {
                let code = code(&email).await;
                auth_routes::verify(
                    State(s.clone()),
                    verify_body(e, &code, "e-verified-password"),
                )
                .await
                .unwrap();
            }
            if world == "deleted" {
                fake.delete_user(e);
            }
        }
        fake.take_trace();
        let mut steps = Vec::new();
        let mut step = || {
            let mut jobs = fake.take_trace();
            jobs.retain(|c| c.starts_with("hash_") || c.starts_with("verify_"));
            steps.push(jobs);
        };
        let login = || {
            s.auth.login(
                crate::modules::users::Handle::parse("probe_h").unwrap(),
                crate::modules::users::Password::parse("probe-password-p").unwrap(),
                crate::modules::devices::Platform::Ios,
                None,
            )
        };

        for (address, password) in [(e, "probe-password-p"), (a, "attacker-password-q")] {
            auth_routes::register(
                State(s.clone()),
                register_body("probe_h", address, password),
            )
            .await
            .unwrap();
            step();
            assert!(login().await.is_err());
            step();
        }
        s.auth.flush_email().await;
        for address in [a, e] {
            s.auth.resend_verification(address).await.unwrap();
            step();
            s.auth.request_password_reset(address).await.unwrap();
            step();
        }
        s.auth.flush_email().await;
        let messages = email.messages().await;
        let a_reset = messages
            .iter()
            .find(|m| m.to == a && m.subject == "Reset your Relay password")
            .unwrap()
            .text_body
            .lines()
            .next()
            .unwrap()
            .to_owned();
        let a_verify = messages
            .iter()
            .find(|m| m.to == a && m.subject.ends_with("is your Relay code"))
            .unwrap()
            .subject
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned();
        auth_routes::reset_confirm(
            State(s.clone()),
            reset_body(a, &a_reset, "a-reset-password"),
        )
        .await
        .unwrap();
        step();
        for _ in 0..2 {
            // The first succeeds, the repeat is refused.
            let mut body = verify_body(a, &a_verify, "a-chosen-password");
            body.0.handle = Some("probe_h".into());
            let _ = auth_routes::verify(State(s.clone()), body).await;
            step();
        }
        steps
    }

    #[tokio::test]
    async fn argon2_work_is_equal_in_every_email_world() {
        let baseline = argon2_jobs_in_world("absent").await;
        assert_eq!(baseline[0], ["hash_password", "hash_code"]);
        assert_eq!(baseline[1], ["verify_password"]);
        for world in ["pending", "verified", "deleted"] {
            assert_eq!(argon2_jobs_in_world(world).await, baseline, "{world}");
        }
    }
}

mod account_deletion_routes;
mod contact_stops_routes;
pub use account_deletion_routes::{AccountDeletionApi, router as account_deletion_router};
mod conversation_routes;
mod taste_meeting_routes;
mod taste_picture_routes;
mod taste_routes;
pub use contact_stops_routes::ContactStopsApi;
pub use taste_meeting_routes::{IntroductionApi, ReportApi, meeting_router};
pub use taste_picture_routes::picture_router;
pub use taste_routes::TasteApi;

pub fn contact_stops_router<P: AuthPorts, C: ContactStopsApi>(
    state: AppState<P>,
    service: std::sync::Arc<C>,
) -> Router {
    contact_stops_routes::router(state, service)
}

pub fn taste_router<P: AuthPorts, T: TasteApi>(
    state: AppState<P>,
    service: std::sync::Arc<T>,
) -> Router {
    taste_routes::router(state, service)
}

/// Adds ADR-027 routes without changing the account-only router's state contract.
pub fn router_with_conversations<
    P: AuthPorts,
    C: crate::modules::conversations::ConversationApi,
>(
    state: AppState<P>,
    service: std::sync::Arc<C>,
) -> Router {
    router(state.clone()).merge(conversation_routes::router(state, service))
}

/// Adds ADR-027 conversation routes and the authenticated `/v1/ws` WebSocket endpoint.
pub fn router_with_chat<
    P: AuthPorts,
    C: crate::modules::conversations::ConversationApi,
    M: crate::transport::ws::MessageSender,
    S: crate::transport::ws::EventSyncer,
    R: crate::transport::ws::ReceiptWriter,
    W: crate::infrastructure::outbox::WakeBus + 'static,
>(
    state: AppState<P>,
    conversations: std::sync::Arc<C>,
    ws: crate::transport::ws::WsState<M, S, R, W>,
) -> Router {
    apply_matching_gate(
        router_with_chat_unchecked(state.clone(), conversations, ws),
        state,
    )
}

pub(crate) fn router_with_chat_unchecked<
    P: AuthPorts,
    C: crate::modules::conversations::ConversationApi,
    M: crate::transport::ws::MessageSender,
    S: crate::transport::ws::EventSyncer,
    R: crate::transport::ws::ReceiptWriter,
    W: crate::infrastructure::outbox::WakeBus + 'static,
>(
    state: AppState<P>,
    conversations: std::sync::Arc<C>,
    ws: crate::transport::ws::WsState<M, S, R, W>,
) -> Router {
    router_with_conversations(state.clone(), conversations).merge(
        crate::transport::ws::router(state, ws).layer(axum::middleware::from_fn(trace_route)),
    )
}

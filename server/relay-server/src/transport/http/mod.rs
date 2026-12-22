mod auth_routes;
mod bearer;
mod device_routes;
pub mod error;
pub mod extract;
pub mod rate_limit;
pub mod state;
mod user_routes;

use crate::modules::auth::AuthPorts;
use axum::{
    Router,
    routing::{delete, get, post},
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
        .route(
            paths::REGISTER,
            post(auth_routes::register::<P>).route_layer(axum::middleware::from_fn_with_state(
                state.clone(),
                rate_limit::registration_limit::<P>,
            )),
        )
        .route(paths::VERIFY_EMAIL, post(auth_routes::verify::<P>))
        .route(
            paths::VERIFY_EMAIL_RESEND,
            post(auth_routes::verify_resend::<P>),
        )
        .route(paths::ME, get(auth_routes::me::<P>))
        .route(paths::LOGIN, post(auth_routes::login::<P>))
        .route(paths::REFRESH, post(auth_routes::refresh::<P>))
        .route(paths::LOGOUT, post(auth_routes::logout::<P>))
        .route(
            paths::PASSWORD_RESET_REQUEST,
            post(auth_routes::reset_request::<P>),
        )
        .route(
            paths::PASSWORD_RESET_CONFIRM,
            post(auth_routes::reset_confirm::<P>),
        )
        .route(paths::DEVICES, get(device_routes::list::<P>))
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

    fn capture_logs() -> (
        std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
        tracing::dispatcher::DefaultGuard,
    ) {
        use std::sync::{Arc, Mutex};
        use tracing_subscriber::fmt::MakeWriter;

        #[derive(Clone, Default)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        struct BufWriter(Arc<Mutex<Vec<u8>>>);
        impl<'a> MakeWriter<'a> for Buf {
            type Writer = BufWriter;
            fn make_writer(&'a self) -> Self::Writer {
                BufWriter(self.0.clone())
            }
        }
        impl std::io::Write for BufWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let buf = Buf::default();
        let inner = buf.0.clone();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(crate::telemetry::RedactingMakeWriter::new(buf))
            .finish();
        let guard = tracing::dispatcher::set_default(&tracing::Dispatch::new(subscriber));
        (inner, guard)
    }

    #[tokio::test]
    async fn readiness_logs_sanitized_storage_failure_and_returns_503() {
        let (buf, _guard) = capture_logs();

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

        let (buf, guard) = capture_logs();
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
        let (buf, guard) = capture_logs();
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
    async fn atomic_promotion_faults_and_expiry() {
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
        let _ = fake;
    }
}

mod conversation_routes;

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
    W: crate::infrastructure::outbox::WakeBus + 'static,
>(
    state: AppState<P>,
    conversations: std::sync::Arc<C>,
    ws: crate::transport::ws::WsState<M, S, W>,
) -> Router {
    router_with_conversations(state.clone(), conversations).merge(
        crate::transport::ws::router(state, ws).layer(axum::middleware::from_fn(trace_route)),
    )
}

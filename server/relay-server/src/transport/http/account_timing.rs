//! Account response scheduling (ADR-071).

use std::{sync::Arc, time::Duration};

use axum::{
    extract::{Request, State},
    middleware::Next,
    response::Response,
};
use rand::{TryRng, rngs::SysRng};
use tokio::time::Instant;

use crate::observability::ServerMetrics;

const STEP: Duration = Duration::from_millis(500);

#[cfg(test)]
#[derive(Clone, Copy)]
struct FixedExtra(Duration);

async fn extra_delay(#[cfg(test)] fixed: Option<FixedExtra>) -> Duration {
    #[cfg(test)]
    if let Some(FixedExtra(extra)) = fixed {
        return extra;
    }
    loop {
        let mut byte = [0];
        if SysRng.try_fill_bytes(&mut byte).is_ok() {
            if byte[0] < 255 {
                return Duration::from_millis(u64::from(byte[0] % 51));
            }
        } else {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

pub(super) async fn schedule(
    State(metrics): State<Arc<ServerMetrics>>,
    request: Request,
    next: Next,
) -> Response {
    let started = Instant::now();
    #[cfg(test)]
    let fixed = request.extensions().get::<FixedExtra>().copied();
    let response = next.run(request).await;
    // Capture completion before drawing the extra delay.
    let completed = Instant::now();
    let extra = extra_delay(
        #[cfg(test)]
        fixed,
    )
    .await;
    finish_at(started, completed, response, &metrics, extra).await
}

async fn finish_at<T>(
    started: Instant,
    completed: Instant,
    response: T,
    metrics: &ServerMetrics,
    extra: Duration,
) -> T {
    let elapsed = completed.duration_since(started);
    if elapsed > STEP {
        metrics.auth_response_boundary_overruns.inc();
    }
    let remainder = elapsed.as_nanos() % STEP.as_nanos();
    let until_boundary = if remainder == 0 && !elapsed.is_zero() {
        Duration::ZERO
    } else {
        Duration::from_nanos((STEP.as_nanos() - remainder) as u64)
    };
    let deadline = completed + until_boundary + extra;
    if deadline > Instant::now() {
        tokio::time::sleep_until(deadline).await;
    }
    response
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::Poll;

    fn call<S: axum::ServiceExt<Request>>(mut service: S, request: Request) -> S::Future {
        service.call(request)
    }

    #[tokio::test(start_paused = true)]
    async fn middleware_measures_handler_and_preserves_response() {
        use axum::{Router, body::Body, routing::get};

        for (elapsed_ms, boundary_ms, status, overruns) in [
            (0, 500, StatusCode::OK, 0),
            (100, 500, StatusCode::OK, 0),
            (500, 500, StatusCode::OK, 0),
            (501, 1000, StatusCode::OK, 1),
            (1200, 1500, StatusCode::OK, 1),
            (100, 500, StatusCode::INTERNAL_SERVER_ERROR, 0),
        ] {
            let metrics = Arc::new(ServerMetrics::new());
            let app = Router::new()
                .route(
                    "/",
                    get(move || async move {
                        if elapsed_ms > 0 {
                            tokio::time::sleep(Duration::from_millis(elapsed_ms)).await;
                        }
                        (status, [("x-test", "preserved")], "response")
                    }),
                )
                .layer(axum::middleware::from_fn_with_state(
                    metrics.clone(),
                    schedule,
                ));
            let future = call(app, Request::new(Body::empty()));
            tokio::pin!(future);
            assert!(matches!(futures_util::poll!(&mut future), Poll::Pending));
            let mut completed = None;
            if elapsed_ms > 0 {
                tokio::time::advance(Duration::from_millis(elapsed_ms)).await;
                match futures_util::poll!(&mut future) {
                    Poll::Ready(response) => {
                        assert_eq!(
                            elapsed_ms, boundary_ms,
                            "response completed before its boundary"
                        );
                        completed = Some(response);
                    }
                    Poll::Pending => {}
                }
            }
            if boundary_ms > elapsed_ms {
                tokio::time::advance(Duration::from_millis(boundary_ms - elapsed_ms - 1)).await;
                assert!(matches!(futures_util::poll!(&mut future), Poll::Pending));
                tokio::time::advance(Duration::from_millis(1)).await;
            }
            let response = match completed {
                Some(response) => response.unwrap(),
                None => {
                    tokio::time::advance(Duration::from_millis(50)).await;
                    let polled = futures_util::poll!(&mut future);
                    assert!(
                        polled.is_ready(),
                        "response missed its boundary and extra delay"
                    );
                    let Poll::Ready(response) = polled else {
                        return;
                    };
                    response.unwrap()
                }
            };
            assert_eq!(response.status(), status);
            assert_eq!(response.headers()["x-test"], "preserved");
            assert_eq!(
                axum::body::to_bytes(response.into_body(), 100)
                    .await
                    .unwrap(),
                "response"
            );
            assert_eq!(metrics.auth_response_boundary_overruns.get(), overruns);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn middleware_adds_fixed_extra_after_boundary() {
        use axum::{Router, body::Body, routing::get};

        let metrics = Arc::new(ServerMetrics::new());
        let app = Router::new()
            .route(
                "/",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(480)).await;
                    StatusCode::OK
                }),
            )
            .layer(axum::middleware::from_fn_with_state(
                metrics.clone(),
                schedule,
            ));
        let mut request = Request::new(Body::empty());
        request
            .extensions_mut()
            .insert(FixedExtra(Duration::from_millis(25)));
        let future = call(app, request);
        tokio::pin!(future);
        assert!(matches!(futures_util::poll!(&mut future), Poll::Pending));
        tokio::time::advance(Duration::from_millis(480)).await;
        assert!(matches!(futures_util::poll!(&mut future), Poll::Pending));
        tokio::time::advance(Duration::from_millis(44)).await;
        assert!(matches!(futures_util::poll!(&mut future), Poll::Pending));
        tokio::time::advance(Duration::from_millis(1)).await;
        let polled = futures_util::poll!(&mut future);
        assert!(
            polled.is_ready(),
            "response missed its boundary and fixed extra delay"
        );
        let Poll::Ready(response) = polled else {
            return;
        };
        assert_eq!(response.unwrap().status(), StatusCode::OK);
        assert_eq!(metrics.auth_response_boundary_overruns.get(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_middleware_drops_waiting_response() {
        use axum::{Router, body::Body, response::IntoResponse, routing::get};

        #[derive(Clone)]
        struct Flag(Arc<AtomicBool>);
        impl Drop for Flag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let handler_flag = dropped.clone();
        let metrics = Arc::new(ServerMetrics::new());
        let app = Router::new()
            .route(
                "/",
                get(move || {
                    let flag = handler_flag.clone();
                    async move {
                        let mut response = StatusCode::OK.into_response();
                        response.extensions_mut().insert(Flag(flag));
                        response
                    }
                }),
            )
            .layer(axum::middleware::from_fn_with_state(
                metrics.clone(),
                schedule,
            ));
        let mut future = Box::pin(call(app, Request::new(Body::empty())));
        assert!(matches!(futures_util::poll!(&mut future), Poll::Pending));
        assert!(!dropped.load(Ordering::SeqCst));
        drop(future);
        assert!(dropped.load(Ordering::SeqCst));
        assert_eq!(metrics.auth_response_boundary_overruns.get(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn boundaries_and_errors() {
        for (elapsed_ms, boundary_ms, extra_ms, status, overruns) in [
            (0, 500, 0, StatusCode::OK, 0),
            (100, 500, 50, StatusCode::OK, 0),
            (500, 500, 0, StatusCode::OK, 0),
            (501, 1000, 50, StatusCode::OK, 1),
            (1200, 1500, 0, StatusCode::OK, 1),
            (100, 500, 50, StatusCode::INTERNAL_SERVER_ERROR, 0),
        ] {
            let metrics = ServerMetrics::new();
            let started = Instant::now();
            tokio::time::advance(Duration::from_millis(elapsed_ms)).await;
            let completed = Instant::now();
            let future = finish_at(
                started,
                completed,
                status,
                &metrics,
                Duration::from_millis(extra_ms),
            );
            tokio::pin!(future);
            let wait = boundary_ms + extra_ms - elapsed_ms;
            if wait > 0 {
                assert!(matches!(futures_util::poll!(&mut future), Poll::Pending));
                tokio::time::advance(Duration::from_millis(wait - 1)).await;
                assert!(matches!(futures_util::poll!(&mut future), Poll::Pending));
                tokio::time::advance(Duration::from_millis(1)).await;
            }
            assert_eq!(future.await, status);
            assert_eq!(metrics.auth_response_boundary_overruns.get(), overruns);
            assert!(metrics.encode_openmetrics().unwrap().contains(&format!(
                "relay_auth_response_boundary_overruns_total {overruns}"
            )));
        }
    }

    #[tokio::test]
    async fn random_extra_is_in_range() {
        for _ in 0..1000 {
            assert!(extra_delay(None).await <= Duration::from_millis(50));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_drops_waiting_response() {
        struct Flag(Arc<AtomicBool>);
        impl Drop for Flag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let metrics = ServerMetrics::new();
        let now = Instant::now();
        let mut future = Box::pin(finish_at(
            now,
            now,
            Flag(dropped.clone()),
            &metrics,
            Duration::ZERO,
        ));
        assert!(matches!(futures_util::poll!(&mut future), Poll::Pending));
        drop(future);
        assert!(dropped.load(Ordering::SeqCst));
        assert_eq!(metrics.auth_response_boundary_overruns.get(), 0);
    }
}

//! Per-IP and per-`(handle, IP)` limits on login (`SEC-018`), registration (`SEC-019`)
//! and WebSocket connects (`SEC-021`).
//!
//! Each limit is a rolling (sliding-log) window from [`crate::rate_limit`]: a key is
//! refused while N admissions fall inside the last window, so no window of that
//! length ever admits more than N, and `Retry-After` is the time until the oldest of
//! them leaves the window.
//!
//! Login also applies the ADR-047 failure delay: after the nth credential failure of
//! a `(handle, IP)` key inside its window, the next attempt is not admitted for
//! `min(2^(n-1), 30)` seconds. An early attempt gets `429` with `Retry-After` instead
//! of a sleep, and is not admitted. A successful login or the failures leaving the
//! window end the streak; success does not restore the 10-attempt budget.
//!
//! The IP is the TCP peer address from [`ConnectInfo`]; forwarded headers are not
//! read. Behind a local tunnel every peer is loopback, so these limits then act per
//! handle (login) or for the whole server (registration, connects). IPs are keys
//! only and are never logged (`SEC-001`).

use std::{
    convert::Infallible,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};

use axum::{
    extract::{ConnectInfo, FromRequestParts, Request, State},
    http::request::Parts,
    middleware::Next,
    response::{IntoResponse, Response},
};
use tokio::time::Instant;

use super::{error::ApiError, state::AppState};
use crate::{
    modules::{auth::AuthPorts, users::Handle},
    rate_limit::{LoginLimiter, Now, Window, WindowLimiter},
};

/// `SEC-018`: 10 login attempts per rolling 15 minutes per `(handle, IP)`.
pub const LOGIN_RATE: Window = Window::new(10, Duration::from_secs(15 * 60));
/// `SEC-019`: 5 registrations per rolling hour per IP.
pub const REGISTRATION_RATE: Window = Window::new(5, Duration::from_secs(60 * 60));
/// `SEC-021`: 20 WebSocket connects per rolling minute per IP.
pub const WS_CONNECT_RATE: Window = Window::new(20, Duration::from_secs(60));

/// Most keys each limit tracks at once; at the bound new keys are refused until a
/// sweep evicts idle (full) buckets, so memory stays bounded under key floods.
const MAX_TRACKED_KEYS: usize = 65_536;

/// The TCP peer IP of a request, read from [`ConnectInfo`] (or axum's
/// `MockConnectInfo` in tests). Forwarded headers are never trusted here.
///
/// A router driven without connection info gets [`PeerIp::UNKNOWN`]: those
/// requests share one bucket, so they are still limited and nothing panics.
/// Production always has the peer: [`super::serve`] serves with connection info.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PeerIp(IpAddr);

impl PeerIp {
    /// The shared key for requests without connection info.
    pub const UNKNOWN: Self = Self(IpAddr::V4(Ipv4Addr::UNSPECIFIED));

    /// Wraps a peer address; IPv4-mapped IPv6 addresses count as their IPv4 form.
    pub fn new(ip: IpAddr) -> Self {
        Self(ip.to_canonical())
    }
}

/// Redacted: a peer IP never reaches logs (`SEC-001`).
impl std::fmt::Debug for PeerIp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PeerIp(<redacted>)")
    }
}

impl<S: Send + Sync> FromRequestParts<S> for PeerIp {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        Ok(
            match ConnectInfo::<SocketAddr>::from_request_parts(parts, state).await {
                Ok(ConnectInfo(addr)) => Self::new(addr.ip()),
                Err(_) => Self::UNKNOWN,
            },
        )
    }
}

/// The process-wide HTTP rate limits held in app state. Clones share their buckets.
#[derive(Clone, Debug)]
pub struct HttpRateLimits {
    login: LoginLimiter<(Handle, PeerIp)>,
    registration: WindowLimiter<PeerIp>,
    ws_connect: WindowLimiter<PeerIp>,
}

/// The production limits: [`LOGIN_RATE`], [`REGISTRATION_RATE`], [`WS_CONNECT_RATE`].
impl Default for HttpRateLimits {
    fn default() -> Self {
        Self::with_rates(LOGIN_RATE, REGISTRATION_RATE, WS_CONNECT_RATE)
    }
}

impl HttpRateLimits {
    /// Limits with other rates, for test setup; production uses [`HttpRateLimits::default`].
    pub fn with_rates(login: Window, registration: Window, ws_connect: Window) -> Self {
        Self::with_clock(login, registration, ws_connect, Instant::now)
    }

    /// Limits reading time from `now`, for tests on a manual clock.
    pub fn with_clock(
        login: Window,
        registration: Window,
        ws_connect: Window,
        now: impl Fn() -> Instant + Send + Sync + 'static,
    ) -> Self {
        let now: Now = std::sync::Arc::new(now);
        Self {
            login: LoginLimiter::new(login, MAX_TRACKED_KEYS, now.clone()),
            registration: WindowLimiter::new(registration, MAX_TRACKED_KEYS, now.clone()),
            ws_connect: WindowLimiter::new(ws_connect, MAX_TRACKED_KEYS, now),
        }
    }

    /// Turns the ADR-047 login failure delay off, so a test can isolate the window
    /// ceiling. Test setup only; production always applies the delay.
    pub fn without_login_failure_delay(mut self) -> Self {
        self.login = self.login.without_delay();
        self
    }

    /// Counts one login attempt for the normalized `handle` from `peer` (`SEC-018`),
    /// unless the failure delay or the window refuses it (ADR-047). Every admitted
    /// attempt counts, whatever its outcome, so the limit reveals nothing about
    /// whether the handle exists.
    pub fn check_login(&self, handle: &Handle, peer: PeerIp) -> Result<(), ApiError> {
        self.login.check((handle.clone(), peer)).map_err(limited)
    }

    /// Records a credential failure (`invalid_credentials`, known or unknown handle)
    /// of an admitted attempt, extending the failure streak (ADR-047).
    pub fn record_login_failure(&self, handle: &Handle, peer: PeerIp) {
        self.login.record_failure(&(handle.clone(), peer));
    }

    /// Records a successful login: the failure streak ends (ADR-047).
    pub fn record_login_success(&self, handle: &Handle, peer: PeerIp) {
        self.login.record_success(&(handle.clone(), peer));
    }

    /// Counts one registration request from `peer` (`SEC-019`).
    pub fn check_registration(&self, peer: PeerIp) -> Result<(), ApiError> {
        self.registration.check(peer).map_err(limited)
    }

    /// Counts one WebSocket connect from `peer`, before any auth work (`SEC-021`).
    pub fn check_ws_connect(&self, peer: PeerIp) -> Result<(), ApiError> {
        self.ws_connect.check(peer).map_err(limited)
    }
}

/// `SEC-019` route layer for `POST /v1/auth/register`: runs before body extraction,
/// so every request from an IP counts, malformed or not, and an exhausted IP gets
/// `429` whatever it sends.
pub(super) async fn registration_limit<P: AuthPorts>(
    State(state): State<AppState<P>>,
    peer: PeerIp,
    request: Request,
    next: Next,
) -> Response {
    match state.rate_limits.check_registration(peer) {
        Ok(()) => next.run(request).await,
        Err(limited) => limited.into_response(),
    }
}

fn limited(wait: Duration) -> ApiError {
    ApiError::RateLimited {
        retry_after_secs: retry_after_secs(wait),
    }
}

/// Converts a wait into a `Retry-After` value: whole seconds, rounded up, at least 1.
pub(super) fn retry_after_secs(wait: Duration) -> u64 {
    u64::try_from(wait.as_nanos().div_ceil(1_000_000_000))
        .unwrap_or(u64::MAX)
        .max(1)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::{
        net::Ipv6Addr,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        },
    };

    fn manual_limits() -> (HttpRateLimits, Arc<AtomicU64>) {
        let start = Instant::now();
        let offset = Arc::new(AtomicU64::new(0));
        let read = Arc::clone(&offset);
        let limits =
            HttpRateLimits::with_clock(LOGIN_RATE, REGISTRATION_RATE, WS_CONNECT_RATE, move || {
                start + Duration::from_secs(read.load(Ordering::SeqCst))
            });
        (limits, offset)
    }

    fn ip(last: u8) -> PeerIp {
        PeerIp::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, last)))
    }

    fn handle(value: &str) -> Handle {
        Handle::parse(value).unwrap()
    }

    fn retry_after(result: Result<(), ApiError>) -> u64 {
        match result.unwrap_err() {
            ApiError::RateLimited { retry_after_secs } => retry_after_secs,
            other => {
                assert_eq!(other.code(), "rate_limited");
                0
            }
        }
    }

    #[test]
    fn rates_match_sec_018_019_and_021() {
        assert_eq!(LOGIN_RATE, Window::new(10, Duration::from_secs(900)));
        assert_eq!(
            REGISTRATION_RATE,
            Window::new(5, Duration::from_secs(3_600))
        );
        assert_eq!(WS_CONNECT_RATE, Window::new(20, Duration::from_secs(60)));
    }

    #[test]
    fn login_rate_limit_is_per_handle_and_ip_and_refills() {
        let (limits, clock) = manual_limits();
        for _ in 0..10 {
            limits.check_login(&handle("alice"), ip(1)).unwrap();
        }
        assert_eq!(
            retry_after(limits.check_login(&handle("alice"), ip(1))),
            900
        );
        // The handle is normalized the way login parses it.
        assert_eq!(
            retry_after(limits.check_login(&handle("ALICE"), ip(1))),
            900
        );
        // Another handle from the same IP, or the same handle from another IP, is unaffected.
        limits.check_login(&handle("bob"), ip(1)).unwrap();
        limits.check_login(&handle("alice"), ip(2)).unwrap();
        // Nothing refills inside the window; all ten return when it has passed.
        clock.store(899, Ordering::SeqCst);
        assert_eq!(retry_after(limits.check_login(&handle("alice"), ip(1))), 1);
        clock.store(900, Ordering::SeqCst);
        for _ in 0..10 {
            limits.check_login(&handle("alice"), ip(1)).unwrap();
        }
        assert!(limits.check_login(&handle("alice"), ip(1)).is_err());
    }

    #[test]
    fn registration_rate_limit_allows_five_per_hour_per_ip() {
        let (limits, clock) = manual_limits();
        for _ in 0..5 {
            limits.check_registration(ip(1)).unwrap();
        }
        assert_eq!(retry_after(limits.check_registration(ip(1))), 3_600);
        limits.check_registration(ip(2)).unwrap();
        clock.store(3_600, Ordering::SeqCst);
        for _ in 0..5 {
            limits.check_registration(ip(1)).unwrap();
        }
        assert!(limits.check_registration(ip(1)).is_err());
    }

    #[test]
    fn websocket_connect_rate_limit_allows_twenty_per_minute_per_ip() {
        let (limits, clock) = manual_limits();
        for _ in 0..20 {
            limits.check_ws_connect(ip(1)).unwrap();
        }
        assert_eq!(retry_after(limits.check_ws_connect(ip(1))), 60);
        limits.check_ws_connect(ip(2)).unwrap();
        clock.store(60, Ordering::SeqCst);
        for _ in 0..20 {
            limits.check_ws_connect(ip(1)).unwrap();
        }
        assert!(limits.check_ws_connect(ip(1)).is_err());
    }

    fn at(clock: &AtomicU64, secs: u64) {
        clock.store(secs, Ordering::SeqCst);
    }

    #[test]
    fn login_failure_delay_doubles_to_thirty_seconds_and_early_attempts_do_not_count() {
        let (limits, clock) = manual_limits();
        let alice = handle("alice");
        let mut t = 0;
        // Nine admitted failures, each followed by early attempts that are refused.
        for delay in [1, 2, 4, 8, 16, 30, 30, 30, 30] {
            at(&clock, t);
            limits.check_login(&alice, ip(1)).unwrap();
            limits.record_login_failure(&alice, ip(1));
            assert_eq!(retry_after(limits.check_login(&alice, ip(1))), delay);
            if delay > 1 {
                at(&clock, t + delay - 1);
                assert_eq!(retry_after(limits.check_login(&alice, ip(1))), 1);
            }
            t += delay;
        }
        // The early rejects were not admitted: the tenth attempt still fits...
        at(&clock, t);
        limits.check_login(&alice, ip(1)).unwrap();
        limits.record_login_failure(&alice, ip(1));
        // ...and then the 10-attempt ceiling holds once the 30 s delay has passed.
        at(&clock, t + 30);
        assert_eq!(
            retry_after(limits.check_login(&alice, ip(1))),
            900 - (t + 30)
        );
        // The delay is per key: another IP or handle is not gated.
        limits.check_login(&alice, ip(2)).unwrap();
        limits.check_login(&handle("bob"), ip(1)).unwrap();
    }

    #[test]
    fn login_success_ends_the_failure_streak_but_keeps_the_budget() {
        let (limits, clock) = manual_limits();
        let alice = handle("alice");
        for t in [0, 1, 3] {
            at(&clock, t);
            limits.check_login(&alice, ip(1)).unwrap();
            limits.record_login_failure(&alice, ip(1));
        }
        at(&clock, 7);
        limits.check_login(&alice, ip(1)).unwrap();
        limits.record_login_success(&alice, ip(1));
        // No delay after the success; the next failure starts again at 1 s.
        limits.check_login(&alice, ip(1)).unwrap();
        limits.record_login_failure(&alice, ip(1));
        assert_eq!(retry_after(limits.check_login(&alice, ip(1))), 1);
        // Five attempts were admitted; five more fit, then the window refuses.
        at(&clock, 8);
        for _ in 0..5 {
            limits.check_login(&alice, ip(1)).unwrap();
            limits.record_login_success(&alice, ip(1));
        }
        assert_eq!(retry_after(limits.check_login(&alice, ip(1))), 892);
    }

    #[test]
    fn login_failure_streak_ends_when_its_failures_leave_the_window() {
        let (limits, clock) = manual_limits();
        let alice = handle("alice");
        for t in [0, 1, 3, 7, 15] {
            at(&clock, t);
            limits.check_login(&alice, ip(1)).unwrap();
            limits.record_login_failure(&alice, ip(1));
        }
        assert_eq!(retry_after(limits.check_login(&alice, ip(1))), 16);
        // Fifteen minutes after the last failure the streak is gone: one failure
        // now gates for 1 s again, not 30 s.
        at(&clock, 15 + 900);
        limits.check_login(&alice, ip(1)).unwrap();
        limits.record_login_failure(&alice, ip(1));
        assert_eq!(retry_after(limits.check_login(&alice, ip(1))), 1);
    }

    #[test]
    fn limits_share_buckets_across_clones_but_not_across_kinds() {
        let (limits, _) = manual_limits();
        let clone = limits.clone();
        for _ in 0..5 {
            clone.check_registration(ip(1)).unwrap();
        }
        assert!(limits.check_registration(ip(1)).is_err());
        limits.check_ws_connect(ip(1)).unwrap();
        limits.check_login(&handle("alice"), ip(1)).unwrap();
    }

    #[test]
    fn retry_after_secs_rounds_up_and_is_never_zero() {
        assert_eq!(retry_after_secs(Duration::ZERO), 1);
        assert_eq!(retry_after_secs(Duration::from_millis(1)), 1);
        assert_eq!(retry_after_secs(Duration::from_millis(1_001)), 2);
        assert_eq!(retry_after_secs(Duration::from_secs(90)), 90);
    }

    #[test]
    fn peer_ip_folds_mapped_ipv6_and_redacts_debug() {
        let mapped = IpAddr::V6(Ipv4Addr::new(192, 0, 2, 1).to_ipv6_mapped());
        assert_eq!(PeerIp::new(mapped), ip(1));
        assert_ne!(PeerIp::new(IpAddr::V6(Ipv6Addr::LOCALHOST)), ip(1));
        assert_eq!(format!("{:?}", ip(1)), "PeerIp(<redacted>)");
    }

    #[tokio::test]
    async fn peer_ip_reads_connect_info_and_falls_back_to_one_shared_key() {
        let addr: SocketAddr = "192.0.2.1:5000".parse().unwrap();
        let mut parts = axum::http::Request::builder()
            .body(())
            .unwrap()
            .into_parts()
            .0;
        assert_eq!(
            PeerIp::from_request_parts(&mut parts, &()).await.unwrap(),
            PeerIp::UNKNOWN
        );
        parts.extensions.insert(ConnectInfo(addr));
        assert_eq!(
            PeerIp::from_request_parts(&mut parts, &()).await.unwrap(),
            ip(1)
        );
    }

    // Router-level tests: real HTTP/1.1 over loopback through the production router.

    use crate::{
        modules::{
            auth::testing::harness,
            users::{Email, Password},
        },
        transport::http::{router, serve, state::AppState},
    };
    use axum::extract::connect_info::MockConnectInfo;
    use relay_protocol::http::paths;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_util::sync::CancellationToken;

    struct Reply {
        status: u16,
        retry_after: Option<u64>,
        body: serde_json::Value,
    }

    async fn post(address: SocketAddr, path: &str, body: &str) -> Reply {
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let wire = format!(
            "POST {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(wire.as_bytes()).await.unwrap();
        let mut response = String::new();
        // Hang detector only; debug Argon2 can be slow under CPU contention.
        tokio::time::timeout(
            Duration::from_secs(60),
            stream.read_to_string(&mut response),
        )
        .await
        .unwrap()
        .unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        let retry_after = head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("retry-after")
                .then(|| value.trim().parse().unwrap())
        });
        Reply {
            status: head.split_whitespace().nth(1).unwrap().parse().unwrap(),
            retry_after,
            body: serde_json::from_str(body).unwrap_or(serde_json::Value::Null),
        }
    }

    fn login_body(handle: &str) -> String {
        serde_json::json!({
            "handle": handle,
            "password": "wrong password",
            "device": {"platform": "ios"}
        })
        .to_string()
    }

    fn register_body(n: usize) -> String {
        serde_json::json!({
            "handle": format!("user{n}"),
            "email": format!("user{n}@example.com"),
            "password": "valid password"
        })
        .to_string()
    }

    fn assert_rate_limited(reply: &Reply, retry_after: u64) {
        assert_eq!(reply.status, 429);
        assert_eq!(reply.retry_after, Some(retry_after));
        assert_eq!(
            reply.body,
            serde_json::json!({"code": "rate_limited", "message": "too many requests"})
        );
    }

    /// Serves `router` without connection info, so `MockConnectInfo` names the peer.
    async fn serve_as(router: axum::Router, peer: [u8; 4], stop: &CancellationToken) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = router.layer(MockConnectInfo(SocketAddr::from((peer, 5000))));
        let stop = stop.clone();
        tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(stop.cancelled_owned())
                .await
        });
        address
    }

    #[tokio::test]
    async fn login_rate_limit_answers_429_for_known_and_unknown_handles_alike() {
        let (auth, _email, _fake) = harness();
        auth.register(
            Handle::parse("alice").unwrap(),
            Email::parse("alice@example.com").unwrap(),
            Password::parse("valid password").unwrap(),
        )
        .await
        .unwrap();
        let (limits, clock) = manual_limits();
        // This test isolates the window ceiling; the ADR-047 delay has its own tests.
        let limits = limits.without_login_failure_delay();
        let app = router(AppState::new(std::sync::Arc::new(auth)).with_rate_limits(limits));
        let stop = CancellationToken::new();
        let first = serve_as(app.clone(), [192, 0, 2, 1], &stop).await;
        let second = serve_as(app, [192, 0, 2, 2], &stop).await;

        // A registered and an unknown handle: ten 401s each, then the same 429.
        for handle in ["alice", "ghost"] {
            for _ in 0..10 {
                let reply = post(first, paths::LOGIN, &login_body(handle)).await;
                assert_eq!(reply.status, 401, "{handle}");
                assert_eq!(reply.retry_after, None);
            }
            let reply = post(first, paths::LOGIN, &login_body(handle)).await;
            assert_rate_limited(&reply, 900);
        }
        // The limit is per normalized handle: a case variant is the same key.
        assert_rate_limited(&post(first, paths::LOGIN, &login_body("ALICE")).await, 900);
        // Same handle from another IP, and another handle from the same IP, still reach login.
        assert_eq!(
            post(second, paths::LOGIN, &login_body("alice"))
                .await
                .status,
            401
        );
        assert_eq!(
            post(first, paths::LOGIN, &login_body("bob")).await.status,
            401
        );
        // Refused until the window has passed since the first attempt, then admitted.
        clock.store(899, Ordering::SeqCst);
        assert_rate_limited(&post(first, paths::LOGIN, &login_body("alice")).await, 1);
        clock.store(900, Ordering::SeqCst);
        assert_eq!(
            post(first, paths::LOGIN, &login_body("alice")).await.status,
            401
        );
        stop.cancel();
    }

    #[tokio::test]
    async fn login_failure_delay_is_the_same_for_known_and_unknown_handles() {
        let (auth, _email, _fake) = harness();
        auth.register(
            Handle::parse("alice").unwrap(),
            Email::parse("alice@example.com").unwrap(),
            Password::parse("valid password").unwrap(),
        )
        .await
        .unwrap();
        let (limits, clock) = manual_limits();
        let app = router(AppState::new(std::sync::Arc::new(auth)).with_rate_limits(limits));
        let stop = CancellationToken::new();
        let address = serve_as(app, [192, 0, 2, 1], &stop).await;
        let mut replies = Vec::new();
        for (t, delay) in [(0, 1), (1, 2), (3, 4)] {
            clock.store(t, Ordering::SeqCst);
            for handle in ["alice", "ghost"] {
                let failed = post(address, paths::LOGIN, &login_body(handle)).await;
                assert_eq!(failed.status, 401);
                let early = post(address, paths::LOGIN, &login_body(handle)).await;
                assert_rate_limited(&early, delay);
                replies.push((handle, failed.status, failed.body, early.retry_after));
            }
        }
        // Every reply pair matches: the delay says nothing about the handle existing.
        for pair in replies.chunks(2) {
            assert_eq!(
                (pair[0].1, &pair[0].2, pair[0].3),
                (pair[1].1, &pair[1].2, pair[1].3)
            );
        }
        stop.cancel();
    }

    #[tokio::test]
    async fn registration_rate_limit_counts_every_request_and_refuses_the_sixth_through_serve() {
        let (auth, _email, _fake) = harness();
        let (limits, clock) = manual_limits();
        let app = router(AppState::new(std::sync::Arc::new(auth)).with_rate_limits(limits));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let stop = CancellationToken::new();
        // The production `serve` supplies the real peer address (loopback here).
        let server = tokio::spawn(serve(listener, app, stop.clone()));
        for n in 0..3 {
            let reply = post(address, paths::REGISTER, &register_body(n)).await;
            assert_eq!(reply.status, 202);
        }
        // Malformed JSON and an invalid field are refused with 400, and both count:
        // the limit runs in a route layer before the body is read.
        let invalid = r#"{"handle":"x","email":"x@example.com","password":"valid password"}"#;
        assert_eq!(post(address, paths::REGISTER, "{").await.status, 400);
        assert_eq!(post(address, paths::REGISTER, invalid).await.status, 400);
        // The budget of five is spent: every body now gets 429, malformed or valid.
        assert_rate_limited(&post(address, paths::REGISTER, "{").await, 3_600);
        assert_rate_limited(
            &post(address, paths::REGISTER, &register_body(5)).await,
            3_600,
        );
        clock.store(3_599, Ordering::SeqCst);
        assert_rate_limited(&post(address, paths::REGISTER, &register_body(5)).await, 1);
        clock.store(3_600, Ordering::SeqCst);
        let reply = post(address, paths::REGISTER, &register_body(5)).await;
        assert_eq!(reply.status, 202);
        stop.cancel();
        server.await.unwrap().unwrap();
    }
}

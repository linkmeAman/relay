//! Connection-bound in-band access refresh (`PRO-032`, `SEC-010`, `SEC-011`).

use std::{io, sync::Arc, time::Duration};

use relay_protocol::{
    AuthRefresh, CloseCode, Envelope, ErrorCode, FrameType, is_supported_version,
    limits::MAX_FRAME_BYTES,
};
use time::OffsetDateTime;
use tokio::time::Instant;

use crate::modules::auth::{AccessClaims, AuthPorts, AuthService, SessionFamily};

use super::{InboundHandler, WsFrame, handler::error_frame};

pub(super) const REFRESH_GRACE: Duration = Duration::from_secs(30);

pub(super) struct AuthenticatedHandler<H, P: AuthPorts> {
    inner: H,
    auth: Arc<AuthService<P>>,
    claims: AccessClaims,
    family: SessionFamily,
    grace: Duration,
    deadline: Instant,
}

impl<H, P: AuthPorts> AuthenticatedHandler<H, P> {
    pub(super) fn new(
        inner: H,
        auth: Arc<AuthService<P>>,
        claims: AccessClaims,
        family: SessionFamily,
        grace: Duration,
    ) -> Self {
        let deadline = deadline(claims.expires_at, grace);
        Self {
            inner,
            auth,
            claims,
            family,
            grace,
            deadline,
        }
    }
}

fn deadline(expiry: OffsetDateTime, grace: Duration) -> Instant {
    let remaining = expiry + grace - OffsetDateTime::now_utc();
    Instant::now() + remaining.max(time::Duration::ZERO).unsigned_abs()
}

impl<H: InboundHandler, P: AuthPorts> InboundHandler for AuthenticatedHandler<H, P> {
    async fn handle(&mut self, text: String) -> io::Result<Option<WsFrame>> {
        // Preserve the dispatcher's size/version validation for all other frames.
        if text.len() <= MAX_FRAME_BYTES
            && let Ok(envelope) = serde_json::from_str::<Envelope<serde_json::Value>>(&text)
            && is_supported_version(envelope.version)
            && envelope.frame_type == FrameType::AuthRefresh
        {
            // `PRO-007`: an in-band refresh carries `request_id` and a JSON object payload.
            if envelope.request_id.is_none() || !envelope.payload.is_object() {
                return Ok(Some(error_frame(
                    envelope.request_id,
                    ErrorCode::InvalidFrame,
                    "invalid client envelope",
                )?));
            }
            let unauthorized = Some(WsFrame::Close(Some(CloseCode::Unauthorized.as_u16())));
            let Ok(refresh) = serde_json::from_value::<AuthRefresh>(envelope.payload) else {
                return Ok(unauthorized);
            };
            // A rotated refresh names a new session of the same family (ADR-017); the
            // service checks user, device and family from the signed token alone.
            let Ok(claims) = self
                .auth
                .authenticate_in_band(&refresh.access_token, &self.claims, self.family)
                .await
            else {
                return Ok(unauthorized);
            };
            self.deadline = deadline(claims.expires_at, self.grace);
            self.claims = claims;
            return Ok(None);
        }
        self.inner.handle(text).await
    }

    fn auth_deadline(&self) -> Option<Instant> {
        Some(self.deadline)
    }

    fn poll_phase(&self) -> Duration {
        self.inner.poll_phase()
    }

    fn poll_pending(&self) -> bool {
        self.inner.poll_pending()
    }

    async fn safety_poll(&mut self, start: bool) -> io::Result<()> {
        self.inner.safety_poll(start).await
    }

    async fn next_wake(&mut self) -> io::Result<()> {
        self.inner.next_wake().await
    }

    async fn catch_up(&mut self) -> io::Result<()> {
        self.inner.catch_up().await
    }
}

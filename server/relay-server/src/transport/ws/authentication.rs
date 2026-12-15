//! Connection-bound in-band access refresh (`PRO-032`, `SEC-010`, `SEC-011`).

use std::{io, sync::Arc, time::Duration};

use relay_protocol::{
    AuthRefresh, CloseCode, Envelope, ErrorCode, FrameType, is_supported_version,
    limits::MAX_FRAME_BYTES,
};
use time::OffsetDateTime;
use tokio::time::Instant;

use crate::modules::auth::{AccessClaims, AuthPorts, AuthService};

use super::{InboundHandler, WsFrame, handler::error_frame};

pub(super) const REFRESH_GRACE: Duration = Duration::from_secs(30);

pub(super) struct AuthenticatedHandler<H, P: AuthPorts> {
    inner: H,
    auth: Arc<AuthService<P>>,
    claims: AccessClaims,
    grace: Duration,
    deadline: Instant,
}

impl<H, P: AuthPorts> AuthenticatedHandler<H, P> {
    pub(super) fn new(
        inner: H,
        auth: Arc<AuthService<P>>,
        claims: AccessClaims,
        grace: Duration,
    ) -> Self {
        let deadline = deadline(claims.expires_at, grace);
        Self {
            inner,
            auth,
            claims,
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
            let Ok(claims) = self.auth.authenticate_access(&refresh.access_token).await else {
                return Ok(unauthorized);
            };
            if claims.user_id != self.claims.user_id
                || claims.device_id != self.claims.device_id
                || claims.session_id != self.claims.session_id
            {
                return Ok(unauthorized);
            }
            self.deadline = deadline(claims.expires_at, self.grace);
            self.claims = claims;
            return Ok(None);
        }
        self.inner.handle(text).await
    }

    fn auth_deadline(&self) -> Option<Instant> {
        Some(self.deadline)
    }

    async fn next_wake(&mut self) -> io::Result<()> {
        self.inner.next_wake().await
    }
}

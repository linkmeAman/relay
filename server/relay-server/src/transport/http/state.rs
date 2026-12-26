use super::rate_limit::HttpRateLimits;
use crate::config::MatchingAccess;
use crate::modules::auth::{AuthPorts, AuthService};
use std::sync::Arc;

pub struct AppState<P: AuthPorts> {
    pub auth: Arc<AuthService<P>>,
    /// Login, registration and WebSocket-connect limits (`SEC-018`, `SEC-019`, `SEC-021`).
    pub rate_limits: HttpRateLimits,
    pub contact_stops_enabled: bool,
    pub matching: MatchingAccess,
}

impl<P: AuthPorts> AppState<P> {
    /// State with the production rate limits ([`HttpRateLimits::default`]).
    pub fn new(auth: Arc<AuthService<P>>) -> Self {
        Self {
            auth,
            rate_limits: HttpRateLimits::default(),
            contact_stops_enabled: false,
            matching: MatchingAccess::default(),
        }
    }

    /// Replaces the rate limits, e.g. with other rates or a test clock in test setup.
    pub fn with_rate_limits(mut self, rate_limits: HttpRateLimits) -> Self {
        self.rate_limits = rate_limits;
        self
    }
}

impl<P: AuthPorts> Clone for AppState<P> {
    fn clone(&self) -> Self {
        Self {
            auth: Arc::clone(&self.auth),
            rate_limits: self.rate_limits.clone(),
            contact_stops_enabled: self.contact_stops_enabled,
            matching: self.matching.clone(),
        }
    }
}

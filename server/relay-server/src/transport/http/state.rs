use super::rate_limit::HttpRateLimits;
use crate::config::MatchingAccess;
use crate::modules::{
    auth::{AuthPorts, AuthService},
    taste::TasteError,
};
use relay_domain::UserId;
use sqlx::types::Uuid;
use std::{future::Future, pin::Pin, sync::Arc};

pub trait TasteStatusLookup: Send + Sync {
    fn open_membership_id(
        &self,
        user: UserId,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Uuid>, TasteError>> + Send + '_>>;
}

/// The caller's open introduction, so that it can be reported after leaving the list (`ADR-069`).
pub trait IntroductionStatusLookup: Send + Sync {
    fn open_introduction_id(
        &self,
        user: UserId,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Uuid>, TasteError>> + Send + '_>>;
}

pub struct AppState<P: AuthPorts> {
    pub auth: Arc<AuthService<P>>,
    pub(crate) metrics: Arc<crate::observability::ServerMetrics>,
    /// Login, registration and WebSocket-connect limits (`SEC-018`, `SEC-019`, `SEC-021`).
    pub rate_limits: HttpRateLimits,
    pub contact_stops_enabled: bool,
    pub matching: MatchingAccess,
    pub taste: Option<Arc<dyn TasteStatusLookup>>,
    pub introductions: Option<Arc<dyn IntroductionStatusLookup>>,
}

impl<P: AuthPorts> AppState<P> {
    /// State with the production rate limits ([`HttpRateLimits::default`]).
    pub fn new(auth: Arc<AuthService<P>>) -> Self {
        Self {
            auth,
            metrics: Arc::new(crate::observability::ServerMetrics::new()),
            rate_limits: HttpRateLimits::default(),
            contact_stops_enabled: false,
            matching: MatchingAccess::default(),
            taste: None,
            introductions: None,
        }
    }

    /// Replaces the rate limits, e.g. with other rates or a test clock in test setup.
    pub fn with_rate_limits(mut self, rate_limits: HttpRateLimits) -> Self {
        self.rate_limits = rate_limits;
        self
    }

    /// Sets the taste lookup used by `GET /v1/matching/status`.
    pub fn with_taste(mut self, taste: Arc<dyn TasteStatusLookup>) -> Self {
        self.taste = Some(taste);
        self
    }

    /// Sets the introduction lookup used by `GET /v1/matching/status`.
    pub fn with_introductions(mut self, introductions: Arc<dyn IntroductionStatusLookup>) -> Self {
        self.introductions = Some(introductions);
        self
    }
}

impl<P: AuthPorts> Clone for AppState<P> {
    fn clone(&self) -> Self {
        Self {
            auth: Arc::clone(&self.auth),
            metrics: Arc::clone(&self.metrics),
            rate_limits: self.rate_limits.clone(),
            contact_stops_enabled: self.contact_stops_enabled,
            matching: self.matching.clone(),
            taste: self.taste.clone(),
            introductions: self.introductions.clone(),
        }
    }
}

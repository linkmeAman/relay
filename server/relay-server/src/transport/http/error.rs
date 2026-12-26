//! HTTP error catalogue: fixed codes, HTTP statuses and fixed messages (CONTEXT §8).
//! Messages never echo user input (SEC-001, SEC-003).
//!
//! `ApiError` carries exactly the error codes of CONTEXT §8 plus `invalid_code`
//! (ADR-031) and `rate_limited` (doc 03 §3 error codes; `SEC-018`, `SEC-019`,
//! `SEC-021`). `Internal` carries no payload and its message is \"internal error\".

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::json;

/// Application-level HTTP errors with a fixed `code`, HTTP status and fixed `message`.
/// Clients branch on `code`; messages are fixed strings and never contain user input.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum ApiError {
    InvalidRequest,
    InvalidToken,
    InvalidCode,
    InvalidCredentials,
    Unauthorized,
    TokenReused,
    EmailNotVerified,
    MatchingUnavailable,
    DeletionUnavailable,
    NotFound,
    HandleTaken,
    DeviceLimit,
    Stale,
    /// Too many requests: `429` with a `Retry-After` header in whole seconds, the
    /// HTTP carrier of the WebSocket `retry_after_ms` hint.
    RateLimited {
        retry_after_secs: u64,
    },
    Internal,
}

impl From<crate::modules::auth::AuthServiceError> for ApiError {
    fn from(error: crate::modules::auth::AuthServiceError) -> Self {
        use crate::modules::auth::AuthServiceError as E;
        match error {
            E::InvalidRequest => Self::InvalidRequest,
            E::InvalidCode => Self::InvalidCode,
            E::InvalidCredentials => Self::InvalidCredentials,
            E::Unauthorized => Self::Unauthorized,
            E::TokenReused => Self::TokenReused,
            E::HandleTaken => Self::HandleTaken,
            E::DeviceLimit => Self::DeviceLimit,
            E::Internal => Self::Internal,
        }
    }
}

impl ApiError {
    /// Stable machine-readable code. This is what clients branch on (CONTEXT §8).
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::InvalidToken => "invalid_token",
            Self::InvalidCode => "invalid_code",
            Self::InvalidCredentials => "invalid_credentials",
            Self::Unauthorized => "unauthorized",
            Self::TokenReused => "token_reused",
            Self::EmailNotVerified => "email_not_verified",
            Self::MatchingUnavailable => "matching_unavailable",
            Self::DeletionUnavailable => "deletion_unavailable",
            Self::NotFound => "not_found",
            Self::HandleTaken => "handle_taken",
            Self::DeviceLimit => "device_limit",
            Self::Stale => "stale",
            Self::RateLimited { .. } => "rate_limited",
            Self::Internal => "internal",
        }
    }

    pub const fn status(&self) -> StatusCode {
        match self {
            Self::InvalidRequest | Self::InvalidToken | Self::InvalidCode => {
                StatusCode::BAD_REQUEST
            }
            Self::InvalidCredentials | Self::Unauthorized | Self::TokenReused => {
                StatusCode::UNAUTHORIZED
            }
            Self::EmailNotVerified | Self::MatchingUnavailable | Self::DeletionUnavailable => {
                StatusCode::FORBIDDEN
            }
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::HandleTaken | Self::DeviceLimit | Self::Stale => StatusCode::CONFLICT,
            Self::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Fixed client-safe message. Never contains user input.
    pub const fn message(&self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid request",
            Self::InvalidToken => "invalid token",
            Self::InvalidCode => "invalid code",
            Self::InvalidCredentials => "invalid credentials",
            Self::Unauthorized => "unauthorized",
            Self::TokenReused => "token reused",
            Self::EmailNotVerified => "email not verified",
            Self::MatchingUnavailable => "matching unavailable",
            Self::DeletionUnavailable => "deletion unavailable",
            Self::NotFound => "not found",
            Self::HandleTaken => "handle taken",
            Self::DeviceLimit => "device limit",
            Self::Stale => "stale",
            Self::RateLimited { .. } => "too many requests",
            Self::Internal => "internal error",
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (
            self.status(),
            Json(json!({
                "code": self.code(),
                "message": self.message(),
            })),
        )
            .into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        if let Self::RateLimited { retry_after_secs } = self {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(retry_after_secs));
        }
        response
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use axum::body::to_bytes;

    #[test]
    fn http_auth_errors_map_to_catalog() {
        use crate::modules::auth::AuthServiceError;
        assert_eq!(
            ApiError::from(AuthServiceError::InvalidCode),
            ApiError::InvalidCode
        );
        assert_eq!(
            ApiError::from(AuthServiceError::Unauthorized),
            ApiError::Unauthorized
        );
    }

    const CASES: &[(ApiError, &str, StatusCode, &str)] = &[
        (
            ApiError::InvalidRequest,
            "invalid_request",
            StatusCode::BAD_REQUEST,
            "invalid request",
        ),
        (
            ApiError::InvalidToken,
            "invalid_token",
            StatusCode::BAD_REQUEST,
            "invalid token",
        ),
        (
            ApiError::InvalidCode,
            "invalid_code",
            StatusCode::BAD_REQUEST,
            "invalid code",
        ),
        (
            ApiError::InvalidCredentials,
            "invalid_credentials",
            StatusCode::UNAUTHORIZED,
            "invalid credentials",
        ),
        (
            ApiError::Unauthorized,
            "unauthorized",
            StatusCode::UNAUTHORIZED,
            "unauthorized",
        ),
        (
            ApiError::TokenReused,
            "token_reused",
            StatusCode::UNAUTHORIZED,
            "token reused",
        ),
        (
            ApiError::EmailNotVerified,
            "email_not_verified",
            StatusCode::FORBIDDEN,
            "email not verified",
        ),
        (
            ApiError::MatchingUnavailable,
            "matching_unavailable",
            StatusCode::FORBIDDEN,
            "matching unavailable",
        ),
        (
            ApiError::NotFound,
            "not_found",
            StatusCode::NOT_FOUND,
            "not found",
        ),
        (
            ApiError::HandleTaken,
            "handle_taken",
            StatusCode::CONFLICT,
            "handle taken",
        ),
        (
            ApiError::DeviceLimit,
            "device_limit",
            StatusCode::CONFLICT,
            "device limit",
        ),
        (ApiError::Stale, "stale", StatusCode::CONFLICT, "stale"),
        (
            ApiError::RateLimited {
                retry_after_secs: 90,
            },
            "rate_limited",
            StatusCode::TOO_MANY_REQUESTS,
            "too many requests",
        ),
        (
            ApiError::Internal,
            "internal",
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal error",
        ),
    ];

    #[tokio::test]
    async fn http_error_catalog_has_exact_code_status_and_body() {
        for (error, code, status, message) in CASES {
            let response = (*error).into_response();
            assert_eq!(response.status(), *status, "{:?}", error);
            assert_eq!(
                response
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok()),
                Some("application/json"),
                "{:?}",
                error
            );
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            let expected = format!("{{\"code\":\"{}\",\"message\":\"{}\"}}", code, message);
            assert_eq!(body.as_ref(), expected.as_bytes(), "{:?}", error);
        }
    }

    #[test]
    fn http_error_codes_are_the_shared_protocol_catalog() {
        for (error, code, status, _) in CASES {
            let shared = relay_protocol::http::HttpErrorCode::from_code(code).unwrap();
            assert_eq!(shared.as_str(), error.code());
            assert_eq!(error.status(), *status);
        }
    }

    #[test]
    fn http_rate_limited_sets_retry_after_in_whole_seconds() {
        let response = ApiError::RateLimited {
            retry_after_secs: 90,
        }
        .into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers().get(header::RETRY_AFTER).unwrap(), "90");
        for other in [ApiError::Internal, ApiError::InvalidCredentials] {
            assert!(
                other
                    .into_response()
                    .headers()
                    .get(header::RETRY_AFTER)
                    .is_none()
            );
        }
    }

    #[tokio::test]
    async fn http_error_messages_are_fixed_and_never_echo_input() {
        let response = ApiError::InvalidRequest.into_response();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(
            body.as_ref(),
            br#"{"code":"invalid_request","message":"invalid request"}"#
        );
        assert!(
            !body
                .as_ref()
                .windows(b"<script>alert(1)</script>".len())
                .any(|window| window == b"<script>alert(1)</script>")
        );
        assert_eq!(ApiError::Internal.message(), "internal error");
        assert_eq!(ApiError::Internal.code(), "internal");
    }
}

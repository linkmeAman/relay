//! Shared HTTP API wire types, path constants, and error codes (CONTEXT §6, §8, §11h).

use std::fmt;

use relay_domain::{DeviceId, SessionId, UserId};
use serde::{Deserialize, Serialize};

const REDACTED: &str = "[REDACTED]";

/// HTTP and WebSocket endpoint paths for API v1.
pub mod paths {
    pub const REGISTER: &str = "/v1/auth/register";
    pub const VERIFY_EMAIL: &str = "/v1/auth/verify-email";
    pub const LOGIN: &str = "/v1/auth/login";
    pub const REFRESH: &str = "/v1/auth/refresh";
    pub const LOGOUT: &str = "/v1/auth/logout";
    pub const PASSWORD_RESET_REQUEST: &str = "/v1/auth/password-reset/request";
    pub const PASSWORD_RESET_CONFIRM: &str = "/v1/auth/password-reset/confirm";
    pub const DEVICES: &str = "/v1/devices";
    pub const DEVICE_PREFIX: &str = "/v1/devices/";
    pub const USER_BY_HANDLE: &str = "/v1/users/by-handle/";
    pub const WS: &str = "/v1/ws";
}

/// Request body for `POST /v1/auth/register`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterRequest {
    pub handle: String,
    pub email: String,
    pub password: String,
}

impl fmt::Debug for RegisterRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegisterRequest")
            .field("handle", &self.handle)
            .field("email", &REDACTED)
            .field("password", &REDACTED)
            .finish()
    }
}

/// Request body for `POST /v1/auth/verify-email`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyEmailRequest {
    pub token: String,
}

impl fmt::Debug for VerifyEmailRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifyEmailRequest")
            .field("token", &REDACTED)
            .finish()
    }
}

/// Device metadata supplied during login.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub platform: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Request body for `POST /v1/auth/login`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginRequest {
    pub handle: String,
    pub password: String,
    pub device: DeviceInfo,
}

impl fmt::Debug for LoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginRequest")
            .field("handle", &self.handle)
            .field("password", &REDACTED)
            .field("device", &self.device)
            .finish()
    }
}

/// Response body for `POST /v1/auth/login`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginResponse {
    pub access_token: String,
    pub refresh_token: String,
    pub user_id: UserId,
    pub device_id: DeviceId,
    pub session_id: SessionId,
    pub access_expires_at: String,
}

impl fmt::Debug for LoginResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginResponse")
            .field("access_token", &REDACTED)
            .field("refresh_token", &REDACTED)
            .field("user_id", &self.user_id)
            .field("device_id", &self.device_id)
            .field("session_id", &self.session_id)
            .field("access_expires_at", &self.access_expires_at)
            .finish()
    }
}

/// Request body for `POST /v1/auth/refresh`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

impl fmt::Debug for RefreshRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RefreshRequest")
            .field("refresh_token", &REDACTED)
            .finish()
    }
}

/// Response body for `POST /v1/auth/refresh`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshResponse {
    pub access_token: String,
    pub refresh_token: String,
    pub access_expires_at: String,
}

impl fmt::Debug for RefreshResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RefreshResponse")
            .field("access_token", &REDACTED)
            .field("refresh_token", &REDACTED)
            .field("access_expires_at", &self.access_expires_at)
            .finish()
    }
}

/// Request body for `POST /v1/auth/password-reset/request`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordResetRequest {
    pub email: String,
}

impl fmt::Debug for PasswordResetRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordResetRequest")
            .field("email", &REDACTED)
            .finish()
    }
}

/// Request body for `POST /v1/auth/password-reset/confirm`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordResetConfirm {
    pub token: String,
    pub new_password: String,
}

impl fmt::Debug for PasswordResetConfirm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordResetConfirm")
            .field("token", &REDACTED)
            .field("new_password", &REDACTED)
            .finish()
    }
}

/// Summary of an active device returned by `GET /v1/devices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSummary {
    pub id: DeviceId,
    pub platform: String,
    #[serde(default)]
    pub name: Option<String>,
    pub created_at: String,
    #[serde(default)]
    pub last_seen_at: Option<String>,
    pub current: bool,
}

/// Response body for `GET /v1/devices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceListResponse {
    pub devices: Vec<DeviceSummary>,
}

/// Response body for `GET /v1/users/by-handle/{handle}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserLookupResponse {
    pub user_id: UserId,
    pub handle: String,
}

/// Machine-readable HTTP error codes documented in `docs/protocol/http-errors.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum HttpErrorCode {
    InvalidRequest,
    InvalidToken,
    InvalidCredentials,
    Unauthorized,
    TokenReused,
    EmailNotVerified,
    NotFound,
    HandleTaken,
    DeviceLimit,
    Internal,
}

impl HttpErrorCode {
    /// Returns the stable `snake_case` wire string for this error code.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::InvalidToken => "invalid_token",
            Self::InvalidCredentials => "invalid_credentials",
            Self::Unauthorized => "unauthorized",
            Self::TokenReused => "token_reused",
            Self::EmailNotVerified => "email_not_verified",
            Self::NotFound => "not_found",
            Self::HandleTaken => "handle_taken",
            Self::DeviceLimit => "device_limit",
            Self::Internal => "internal",
        }
    }

    /// Parses a known `snake_case` wire code into `HttpErrorCode`.
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "invalid_request" => Some(Self::InvalidRequest),
            "invalid_token" => Some(Self::InvalidToken),
            "invalid_credentials" => Some(Self::InvalidCredentials),
            "unauthorized" => Some(Self::Unauthorized),
            "token_reused" => Some(Self::TokenReused),
            "email_not_verified" => Some(Self::EmailNotVerified),
            "not_found" => Some(Self::NotFound),
            "handle_taken" => Some(Self::HandleTaken),
            "device_limit" => Some(Self::DeviceLimit),
            "internal" => Some(Self::Internal),
            _ => None,
        }
    }
}

/// Standard JSON HTTP error response body (`{ "code", "message" }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

impl ErrorBody {
    /// Returns the typed `HttpErrorCode` if `code` matches a known catalog entry.
    pub fn error_code(&self) -> Option<HttpErrorCode> {
        HttpErrorCode::from_code(&self.code)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use serde::{Serialize, de::DeserializeOwned};
    use serde_json::{Value, json};

    fn round_trip<T: DeserializeOwned + Serialize>(fixture: &str) -> T {
        let expected: Value = serde_json::from_str(fixture).unwrap();
        let parsed: T = serde_json::from_value(expected.clone()).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), expected);
        parsed
    }

    fn parse_with_extra_field<T: DeserializeOwned>(fixture: &str) -> T {
        let mut value: Value = serde_json::from_str(fixture).unwrap();
        value["extra_future_field"] = json!({"nested": true});
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn golden_http_fixtures_round_trip() {
        round_trip::<RegisterRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/register_request.json"
        ));
        round_trip::<VerifyEmailRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/verify_email_request.json"
        ));
        round_trip::<LoginRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/login_request.json"
        ));
        round_trip::<LoginResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/login_response.json"
        ));
        round_trip::<RefreshRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/refresh_request.json"
        ));
        round_trip::<RefreshResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/refresh_response.json"
        ));
        round_trip::<PasswordResetRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/password_reset_request.json"
        ));
        round_trip::<PasswordResetConfirm>(include_str!(
            "../../../docs/protocol/fixtures/http/password_reset_confirm.json"
        ));
        round_trip::<DeviceListResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/device_list_response.json"
        ));
        round_trip::<UserLookupResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/user_lookup_response.json"
        ));
        round_trip::<ErrorBody>(include_str!(
            "../../../docs/protocol/fixtures/http/error_body.json"
        ));
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let _: RegisterRequest = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/register_request.json"
        ));
        let _: VerifyEmailRequest = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/verify_email_request.json"
        ));
        let mut login_val: Value = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/login_request.json"
        ))
        .unwrap();
        login_val["extra"] = json!(1);
        login_val["device"]["extra"] = json!("ignored");
        let _: LoginRequest = serde_json::from_value(login_val).unwrap();

        let no_name: LoginRequest = serde_json::from_value(json!({
            "handle": "alice_1",
            "password": "correct-horse-battery-staple",
            "device": { "platform": "android" }
        }))
        .unwrap();
        assert_eq!(no_name.device.name, None);

        let _: LoginResponse = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/login_response.json"
        ));
        let _: RefreshRequest = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/refresh_request.json"
        ));
        let _: RefreshResponse = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/refresh_response.json"
        ));
        let _: PasswordResetRequest = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/password_reset_request.json"
        ));
        let _: PasswordResetConfirm = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/password_reset_confirm.json"
        ));
        let mut devices_val: Value = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/device_list_response.json"
        ))
        .unwrap();
        devices_val["extra"] = json!(true);
        devices_val["devices"][0]["extra"] = json!("ignored");
        let _: DeviceListResponse = serde_json::from_value(devices_val).unwrap();

        let _: UserLookupResponse = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/user_lookup_response.json"
        ));
        let future_err: ErrorBody = serde_json::from_value(json!({
            "code": "future_server_error",
            "message": "something new",
            "extra": 42
        }))
        .unwrap();
        assert_eq!(HttpErrorCode::from_code(&future_err.code), None);
    }

    #[test]
    fn http_error_code_catalog_round_trips() {
        let cases = [
            (HttpErrorCode::InvalidRequest, "invalid_request"),
            (HttpErrorCode::InvalidToken, "invalid_token"),
            (HttpErrorCode::InvalidCredentials, "invalid_credentials"),
            (HttpErrorCode::Unauthorized, "unauthorized"),
            (HttpErrorCode::TokenReused, "token_reused"),
            (HttpErrorCode::EmailNotVerified, "email_not_verified"),
            (HttpErrorCode::NotFound, "not_found"),
            (HttpErrorCode::HandleTaken, "handle_taken"),
            (HttpErrorCode::DeviceLimit, "device_limit"),
            (HttpErrorCode::Internal, "internal"),
        ];
        for (variant, wire) in cases {
            assert_eq!(variant.as_str(), wire);
            assert_eq!(HttpErrorCode::from_code(wire), Some(variant));
            assert_eq!(serde_json::to_value(variant).unwrap(), json!(wire));
            assert_eq!(
                serde_json::from_value::<HttpErrorCode>(json!(wire)).unwrap(),
                variant
            );
        }
        assert_eq!(HttpErrorCode::from_code("not_a_real_code"), None);
    }

    #[test]
    fn debug_redacts_passwords_tokens_and_emails() {
        let reg: RegisterRequest = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/register_request.json"
        ))
        .unwrap();
        let reg_dbg = format!("{reg:?}");
        assert!(!reg_dbg.contains("alice@example.com"));
        assert!(!reg_dbg.contains("correct-horse-battery-staple"));
        assert!(reg_dbg.contains("[REDACTED]"));

        let verify: VerifyEmailRequest = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/verify_email_request.json"
        ))
        .unwrap();
        let verify_dbg = format!("{verify:?}");
        assert!(!verify_dbg.contains("opaque-verify-email-token-example"));
        assert!(verify_dbg.contains("[REDACTED]"));

        let login_req: LoginRequest = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/login_request.json"
        ))
        .unwrap();
        let login_req_dbg = format!("{login_req:?}");
        assert!(!login_req_dbg.contains("correct-horse-battery-staple"));
        assert!(login_req_dbg.contains("[REDACTED]"));

        let login_res: LoginResponse = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/login_response.json"
        ))
        .unwrap();
        let login_res_dbg = format!("{login_res:?}");
        assert!(!login_res_dbg.contains("v4.public.example-access-token"));
        assert!(!login_res_dbg.contains("opaque-refresh-token-example"));
        assert!(login_res_dbg.contains("[REDACTED]"));

        let refresh_req: RefreshRequest = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/refresh_request.json"
        ))
        .unwrap();
        let refresh_req_dbg = format!("{refresh_req:?}");
        assert!(!refresh_req_dbg.contains("opaque-refresh-token-example"));
        assert!(refresh_req_dbg.contains("[REDACTED]"));

        let refresh_res: RefreshResponse = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/refresh_response.json"
        ))
        .unwrap();
        let refresh_res_dbg = format!("{refresh_res:?}");
        assert!(!refresh_res_dbg.contains("v4.public.example-rotated-access-token"));
        assert!(!refresh_res_dbg.contains("opaque-rotated-refresh-token-example"));
        assert!(refresh_res_dbg.contains("[REDACTED]"));

        let reset_req: PasswordResetRequest = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/password_reset_request.json"
        ))
        .unwrap();
        let reset_req_dbg = format!("{reset_req:?}");
        assert!(!reset_req_dbg.contains("alice@example.com"));
        assert!(reset_req_dbg.contains("[REDACTED]"));

        let reset_confirm: PasswordResetConfirm = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/password_reset_confirm.json"
        ))
        .unwrap();
        let reset_confirm_dbg = format!("{reset_confirm:?}");
        assert!(!reset_confirm_dbg.contains("opaque-reset-password-token-example"));
        assert!(!reset_confirm_dbg.contains("new-correct-horse-battery-staple"));
        assert!(reset_confirm_dbg.contains("[REDACTED]"));
    }

    #[test]
    fn path_constants_match_contract() {
        assert_eq!(paths::REGISTER, "/v1/auth/register");
        assert_eq!(paths::VERIFY_EMAIL, "/v1/auth/verify-email");
        assert_eq!(paths::LOGIN, "/v1/auth/login");
        assert_eq!(paths::REFRESH, "/v1/auth/refresh");
        assert_eq!(paths::LOGOUT, "/v1/auth/logout");
        assert_eq!(
            paths::PASSWORD_RESET_REQUEST,
            "/v1/auth/password-reset/request"
        );
        assert_eq!(
            paths::PASSWORD_RESET_CONFIRM,
            "/v1/auth/password-reset/confirm"
        );
        assert_eq!(paths::DEVICES, "/v1/devices");
        assert_eq!(paths::DEVICE_PREFIX, "/v1/devices/");
        assert_eq!(paths::USER_BY_HANDLE, "/v1/users/by-handle/");
        assert_eq!(paths::WS, "/v1/ws");
    }
}

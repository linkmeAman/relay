//! Shared HTTP API wire types, path constants, and error codes (CONTEXT §6, §8, §11h; ADR-027).

use std::fmt;

use relay_domain::{
    ClientMessageId, ConversationId, DeviceId, MessageId, SequenceNumber, SessionId, UserId,
};
use serde::{Deserialize, Serialize};

const REDACTED: &str = "[REDACTED]";

/// HTTP and WebSocket endpoint paths for API v1.
pub mod paths {
    use relay_domain::ConversationId;

    /// Registration: creates the account and sends a verification code.
    pub const REGISTER: &str = "/v1/auth/register";
    /// Verification: confirms the email with the mailed code.
    pub const VERIFY_EMAIL: &str = "/v1/auth/verify-email";
    /// Verification resend: always answers `202`.
    pub const VERIFY_EMAIL_RESEND: &str = "/v1/auth/verify-email/resend";
    /// Login: exchanges a password for access and refresh tokens.
    pub const LOGIN: &str = "/v1/auth/login";
    /// Refresh: rotates the refresh token family.
    pub const REFRESH: &str = "/v1/auth/refresh";
    /// Logout: revokes the calling session.
    pub const LOGOUT: &str = "/v1/auth/logout";
    /// Password reset request: sends a reset code.
    pub const PASSWORD_RESET_REQUEST: &str = "/v1/auth/password-reset/request";
    /// Password reset confirm: sets a new password with the code.
    pub const PASSWORD_RESET_CONFIRM: &str = "/v1/auth/password-reset/confirm";
    /// Own identity of the bearer.
    pub const ME: &str = "/v1/me";
    /// Deletes the bearer's account after its password was entered again (ADR-062, ADR-070).
    pub const ACCOUNT_DELETION: &str = "/v1/me/deletion";
    /// Active devices of the bearer.
    pub const DEVICES: &str = "/v1/devices";
    /// Push address of the authenticated device.
    pub const CURRENT_PUSH_ADDRESS: &str = "/v1/devices/current/push-address";
    /// Device prefix; revoking is `DELETE {prefix}{id}`.
    pub const DEVICE_PREFIX: &str = "/v1/devices/";
    /// Verified handle lookup; emails are never returned.
    pub const USER_BY_HANDLE: &str = "/v1/users/by-handle/";
    /// Opens or reuses a direct conversation.
    pub const DIRECT_CONVERSATIONS: &str = "/v1/conversations/direct";
    /// Conversation list with cursors.
    pub const CONVERSATIONS: &str = "/v1/conversations";
    /// Caller's blocked people list with cursors.
    pub const BLOCKED_CONTACTS: &str = "/v1/contacts/blocked";
    /// Conversation prefix for per-conversation routes.
    pub const CONVERSATION_PREFIX: &str = "/v1/conversations/";
    /// History suffix appended to a conversation path.
    pub const CONVERSATION_MESSAGES_SUFFIX: &str = "/messages";
    /// Reports the other member of a direct conversation.
    pub const CONVERSATION_REPORT: &str = "/v1/conversations/{id}/report";
    /// Authenticated Memes availability.
    pub const MATCHING_STATUS: &str = "/v1/matching/status";
    /// Authenticated WebSocket upgrade.
    pub const WS: &str = "/v1/ws";

    /// Builds the history path `/v1/conversations/{id}/messages`.
    pub fn conversation_messages_path(id: ConversationId) -> String {
        format!("{CONVERSATION_PREFIX}{id}{CONVERSATION_MESSAGES_SUFFIX}")
    }

    /// Builds the report path for a conversation.
    pub fn conversation_report_path(id: ConversationId) -> String {
        CONVERSATION_REPORT.replace("{id}", &id.to_string())
    }

    /// Builds the conversation path `/v1/conversations/{id}`.
    pub fn conversation_path(id: ConversationId) -> String {
        format!("{CONVERSATION_PREFIX}{id}")
    }
}

/// Request body for `POST /v1/auth/register`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterRequest {
    /// Requested handle; unique and lowercased by the server.
    pub handle: String,
    /// Account email; the verification code is sent here.
    pub email: String,
    /// Chosen password; only its Argon2 hash is stored.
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

/// Request body for `POST /v1/auth/verify-email` (ADR-050, ADR-051: `{email, code, new_password, handle?}`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyEmailRequest {
    /// Email the code was sent to.
    pub email: String,
    /// Code from the verification message.
    pub code: String,
    /// Sign-in password chosen by the mailbox holder at verification.
    pub new_password: String,
    /// Optional replacement handle if the requested handle is taken at promotion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
}

impl fmt::Debug for VerifyEmailRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifyEmailRequest")
            .field("email", &REDACTED)
            .field("code", &REDACTED)
            .field("new_password", &REDACTED)
            .field("handle", &self.handle)
            .finish()
    }
}

/// Request body for `POST /v1/auth/verify-email/resend` (ADR-031).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyEmailResendRequest {
    /// Email to send a fresh code to.
    pub email: String,
}

impl fmt::Debug for VerifyEmailResendRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifyEmailResendRequest")
            .field("email", &REDACTED)
            .finish()
    }
}

/// Device metadata supplied during login.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// `android` or `ios`.
    pub platform: String,
    /// Human-readable device name, when the platform supplies one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Request body for `POST /v1/auth/login`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginRequest {
    /// Handle being signed in.
    pub handle: String,
    /// Password being verified.
    pub password: String,
    /// Device metadata registered for this login.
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
    /// Bearer token for HTTP and WebSocket calls.
    pub access_token: String,
    /// Opaque rotating token for `POST /v1/auth/refresh`.
    pub refresh_token: String,
    /// Account the session belongs to.
    pub user_id: UserId,
    /// Device the session was issued for.
    pub device_id: DeviceId,
    /// Session the refresh token is bound to.
    pub session_id: SessionId,
    /// Expiry of the access token, as RFC 3339.
    pub access_expires_at: String,
    /// Whether this server can send alerts; absent on older servers.
    #[serde(default)]
    pub push_enabled: bool,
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
            .field("push_enabled", &self.push_enabled)
            .finish()
    }
}

/// Current-device push address. Three explicit nulls clear it.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct PushAddressRequest {
    /// Push provider, or null when clearing the registration.
    pub provider: Option<String>,
    /// Provider address type, or null when clearing the registration.
    #[serde(rename = "type")]
    pub address_type: Option<String>,
    /// Opaque provider address, or null when clearing the registration.
    pub address: Option<String>,
}

impl fmt::Debug for PushAddressRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PushAddressRequest")
            .field("provider", &self.provider)
            .field("address_type", &self.address_type)
            .field("address", &REDACTED)
            .finish()
    }
}

impl<'de> Deserialize<'de> for PushAddressRequest {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = PushAddressRequest;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a push address request object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                const FIELDS: &[&str] = &["provider", "type", "address"];
                let mut provider: Option<Option<String>> = None;
                let mut address_type: Option<Option<String>> = None;
                let mut address: Option<Option<String>> = None;

                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "provider" => {
                            if provider.is_some() {
                                return Err(serde::de::Error::duplicate_field("provider"));
                            }
                            provider = Some(map.next_value()?);
                        }
                        "type" => {
                            if address_type.is_some() {
                                return Err(serde::de::Error::duplicate_field("type"));
                            }
                            address_type = Some(map.next_value()?);
                        }
                        "address" => {
                            if address.is_some() {
                                return Err(serde::de::Error::duplicate_field("address"));
                            }
                            address = Some(map.next_value()?);
                        }
                        other => return Err(serde::de::Error::unknown_field(other, FIELDS)),
                    }
                }

                let provider =
                    provider.ok_or_else(|| serde::de::Error::missing_field("provider"))?;
                let address_type =
                    address_type.ok_or_else(|| serde::de::Error::missing_field("type"))?;
                let address = address.ok_or_else(|| serde::de::Error::missing_field("address"))?;

                match (&provider, &address_type, &address) {
                    (None, None, None) => {}
                    (Some(provider), Some(kind), Some(address))
                        if provider == "fcm"
                            && kind == "token"
                            && (1..=4096).contains(&address.len())
                            && !address.contains('\0') => {}
                    _ => return Err(serde::de::Error::custom("invalid push address")),
                }

                Ok(PushAddressRequest {
                    provider,
                    address_type,
                    address,
                })
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

/// Request body for `POST /v1/auth/refresh`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshRequest {
    /// Refresh token from the previous login or refresh.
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
    /// Replacement bearer token.
    pub access_token: String,
    /// New rotating refresh token; the previous one is now invalid.
    pub refresh_token: String,
    /// Expiry of the replacement access token, as RFC 3339.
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
    /// Email to send the password reset code to.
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
    /// Email the reset code was sent to.
    pub email: String,
    /// Code from the reset message.
    pub code: String,
    /// Replacement password.
    pub new_password: String,
}

impl fmt::Debug for PasswordResetConfirm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordResetConfirm")
            .field("email", &REDACTED)
            .field("code", &REDACTED)
            .field("new_password", &REDACTED)
            .finish()
    }
}

/// Request body for `POST /v1/me/deletion` (ADR-062); it always concerns the bearer's account.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountDeletionRequest {
    /// Current password, entered again as the confirmation.
    pub password: String,
}

impl fmt::Debug for AccountDeletionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountDeletionRequest")
            .field("password", &REDACTED)
            .finish()
    }
}

/// Outcome in the answer to `POST /v1/me/deletion`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountDeletionStatus {
    /// `200`: the account is deleted; cleaning up goes on in the background.
    Deleted,
    /// `202`: the server could not confirm the outcome; the account may be deleted.
    InProgress,
}

/// Response body for `POST /v1/me/deletion`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountDeletionResponse {
    /// Outcome of the request.
    pub status: AccountDeletionStatus,
}

/// Response body for `GET /v1/me` (ADR-031), read with the bearer's own identity.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeResponse {
    /// Account UUID.
    pub user_id: UserId,
    /// Verified handle.
    pub handle: String,
    /// Verified email address.
    pub email: String,
    /// Verification time, as RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email_verified_at: Option<String>,
    /// Registration time, as RFC 3339.
    pub created_at: String,
}

impl fmt::Debug for MeResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MeResponse")
            .field("user_id", &self.user_id)
            .field("handle", &self.handle)
            .field("email", &REDACTED)
            .field("email_verified_at", &self.email_verified_at)
            .field("created_at", &self.created_at)
            .finish()
    }
}

/// Summary of an active device returned by `GET /v1/devices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSummary {
    /// Device UUID.
    pub id: DeviceId,
    /// `android` or `ios`.
    pub platform: String,
    /// Human-readable device name, when one was supplied.
    #[serde(default)]
    pub name: Option<String>,
    /// Registration time, as RFC 3339.
    pub created_at: String,
    /// Latest successful login or refresh timestamp for the device, as RFC 3339.
    #[serde(default)]
    pub last_seen_at: Option<String>,
    /// Whether this device is the caller.
    pub current: bool,
}

/// Response body for `GET /v1/devices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceListResponse {
    /// Active devices of the signed-in user.
    pub devices: Vec<DeviceSummary>,
}

/// Response body for `GET /v1/users/by-handle/{handle}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserLookupResponse {
    /// Matched account UUID.
    pub user_id: UserId,
    /// Verified handle the lookup matched.
    pub handle: String,
}

/// Default page size for `GET /v1/conversations`.
pub const CONVERSATION_LIST_DEFAULT_LIMIT: u32 = 50;

/// Maximum page size for `GET /v1/conversations`.
pub const CONVERSATION_LIST_MAX_LIMIT: u32 = 100;

/// Default page size for `GET /v1/conversations/{id}/messages`.
pub const HISTORY_DEFAULT_LIMIT: u32 = 50;

/// Maximum page size for `GET /v1/conversations/{id}/messages`.
pub const HISTORY_MAX_LIMIT: u32 = 100;

/// Default page size for `GET /v1/contacts/blocked`.
pub const BLOCKED_CONTACTS_DEFAULT_LIMIT: u32 = 50;

/// Maximum page size for `GET /v1/contacts/blocked`.
pub const BLOCKED_CONTACTS_MAX_LIMIT: u32 = 100;

/// Query parameters for `GET /v1/conversations`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationListQuery {
    /// Page size, capped at [`CONVERSATION_LIST_MAX_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Opaque cursor from the previous page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

/// Query parameters for `GET /v1/conversations/{id}/messages`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryQuery {
    /// Return messages older than this sequence number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<SequenceNumber>,
    /// Page size, capped at [`HISTORY_MAX_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Conversation kind discriminant (ADR-027 §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ConversationKind {
    /// One-to-one conversation between two users.
    Direct,
    /// Kind this version does not model, tolerated for compatibility.
    #[serde(other)]
    Unknown,
}

/// Request body for `POST /v1/conversations/direct`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectConversationRequest {
    /// Verified handle to open a direct conversation with.
    pub handle: String,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// Peer identity summary embedded in a direct `ConversationSummary`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationPeer {
    /// Peer account UUID.
    pub user_id: UserId,
    /// Peer handle, or a placeholder when the account is deleted.
    pub handle: String,
    /// Whether the peer is known to be deleted.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
}

/// The caller's contact stops and whether new blocks are available.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactState {
    /// The caller blocked the peer.
    pub blocked_by_me: bool,
    /// The caller ended the introduction.
    pub ended_by_me: bool,
    /// New blocks are available.
    pub can_block: bool,
    /// Reporting is available for this chat.
    #[serde(default, skip_serializing_if = "is_false")]
    pub can_report: bool,
}

/// Result of reporting a direct chat (ADR-072).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatReportResponse {
    /// Whether the caller's block exists.
    pub blocked: bool,
}

/// Conversation summary returned by direct-open and list endpoints (ADR-027 §6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationSummary {
    /// Conversation UUID.
    pub id: ConversationId,
    /// Conversation kind; only direct conversations exist in the MVP.
    pub kind: ConversationKind,
    /// Identity of the other participant.
    pub peer: ConversationPeer,
    /// Newest sequence number committed in this conversation.
    pub last_sequence: SequenceNumber,
    /// Caller's confirmed read cursor in this conversation, when reported (`ADR-053`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_read_sequence: Option<SequenceNumber>,
    /// Peer's delivery cursor in a direct conversation, when reported (`ADR-053`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_delivered_sequence: Option<SequenceNumber>,
    /// Peer's read cursor in a direct conversation, when reported (`ADR-053`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_read_sequence: Option<SequenceNumber>,
    /// Caller-only contact state, absent on older servers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_state: Option<ContactState>,
    /// Creation time, as RFC 3339.
    pub created_at: String,
}

/// Response body for `POST /v1/conversations/direct` (`200` and `201`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectConversationResponse {
    /// The existing or newly created direct conversation.
    pub conversation: ConversationSummary,
}

/// Response body for `GET /v1/conversations`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationListResponse {
    /// One page of summaries, newest activity first.
    pub conversations: Vec<ConversationSummary>,
    /// Cursor for the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// One person in the caller's blocked list (`GET /v1/contacts/blocked`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedPerson {
    /// Blocked account UUID.
    pub user_id: UserId,
    /// Blocked account handle, empty when the name is hidden.
    pub handle: String,
    /// Whether the name is hidden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub name_hidden: bool,
}

/// Response body for `GET /v1/contacts/blocked`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedPeopleResponse {
    /// One page of blocked people, newest block first.
    pub people: Vec<BlockedPerson>,
    /// Cursor for the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// Response body for `GET /v1/matching/status`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchingStatusResponse {
    /// Whether matching is available to the authenticated account.
    pub available: bool,
    /// The caller's open Memes membership, also while `available` is false, so that somebody
    /// who was taken off the list can still leave (`ADR-069`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub membership_id: Option<uuid::Uuid>,
    /// The caller's open introduction, so that it can still be reported then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub introduction_id: Option<uuid::Uuid>,
}

impl fmt::Debug for MatchingStatusResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MatchingStatusResponse")
            .field("available", &self.available)
            .field(
                "membership_id",
                &self.membership_id.as_ref().map(|_| REDACTED),
            )
            .field(
                "introduction_id",
                &self.introduction_id.as_ref().map(|_| REDACTED),
            )
            .finish()
    }
}

/// Message history entry returned by `GET /v1/conversations/{id}/messages` (ADR-027 §6).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageSummary {
    /// Server message UUID.
    pub id: MessageId,
    /// Per-conversation sequence number.
    pub sequence_number: SequenceNumber,
    /// Author account UUID.
    pub sender_id: UserId,
    /// Device the author sent from.
    pub sender_device_id: DeviceId,
    /// Idempotency key the author generated.
    pub client_message_id: ClientMessageId,
    /// Media type of the body.
    pub content_type: String,
    /// Message text; absent when the body is parked (ADR-022).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Acceptance time, as RFC 3339.
    pub created_at: String,
    /// Whether this message is parked, so the body is withheld (ADR-022).
    pub parked: bool,
}

impl fmt::Debug for MessageSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MessageSummary")
            .field("id", &self.id)
            .field("sequence_number", &self.sequence_number)
            .field("sender_id", &self.sender_id)
            .field("sender_device_id", &self.sender_device_id)
            .field("client_message_id", &self.client_message_id)
            .field("content_type", &self.content_type)
            .field("body", &self.body.as_ref().map(|_| REDACTED))
            .field("created_at", &self.created_at)
            .field("parked", &self.parked)
            .finish()
    }
}

/// Response body for `GET /v1/conversations/{id}/messages`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationMessagesResponse {
    /// One page of confirmed messages, newest first.
    pub messages: Vec<MessageSummary>,
    /// Pass as `before` to fetch the next page; absent at the oldest message.
    #[serde(default)]
    pub next_before: Option<SequenceNumber>,
}

/// Machine-readable HTTP error codes documented in `docs/protocol/http-errors.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum HttpErrorCode {
    /// Generic malformed or invalid request; returns a fixed sanitized message.
    InvalidRequest,
    /// The bearer token is malformed, expired or revoked.
    InvalidToken,
    /// The email or reset code is wrong or expired.
    InvalidCode,
    /// The handle and password pair does not match.
    InvalidCredentials,
    /// Authentication is required or no longer valid.
    Unauthorized,
    /// A rotated refresh token was replayed; the family is revoked.
    TokenReused,
    /// The account exists but the email is not verified yet.
    EmailNotVerified,
    /// The addressed resource does not exist or is not visible to the caller.
    NotFound,
    /// The requested handle is already registered.
    HandleTaken,
    /// The account already has the maximum active devices.
    DeviceLimit,
    /// Too many requests; the `Retry-After` header gives the wait in seconds.
    RateLimited,
    /// Memes is unavailable to this account.
    MatchingUnavailable,
    /// This server does not offer account deletion.
    DeletionUnavailable,
    /// The change was made for an older state; read the state again.
    Stale,
    /// An unexpected server failure; details stay in server logs.
    Internal,
}

impl HttpErrorCode {
    /// Returns the stable `snake_case` wire string for this error code.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::InvalidToken => "invalid_token",
            Self::InvalidCode => "invalid_code",
            Self::InvalidCredentials => "invalid_credentials",
            Self::Unauthorized => "unauthorized",
            Self::TokenReused => "token_reused",
            Self::EmailNotVerified => "email_not_verified",
            Self::NotFound => "not_found",
            Self::HandleTaken => "handle_taken",
            Self::DeviceLimit => "device_limit",
            Self::RateLimited => "rate_limited",
            Self::MatchingUnavailable => "matching_unavailable",
            Self::DeletionUnavailable => "deletion_unavailable",
            Self::Stale => "stale",
            Self::Internal => "internal",
        }
    }

    /// Parses a known `snake_case` wire code into `HttpErrorCode`.
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "invalid_request" => Some(Self::InvalidRequest),
            "invalid_token" => Some(Self::InvalidToken),
            "invalid_code" => Some(Self::InvalidCode),
            "invalid_credentials" => Some(Self::InvalidCredentials),
            "unauthorized" => Some(Self::Unauthorized),
            "token_reused" => Some(Self::TokenReused),
            "email_not_verified" => Some(Self::EmailNotVerified),
            "not_found" => Some(Self::NotFound),
            "handle_taken" => Some(Self::HandleTaken),
            "device_limit" => Some(Self::DeviceLimit),
            "rate_limited" => Some(Self::RateLimited),
            "matching_unavailable" => Some(Self::MatchingUnavailable),
            "deletion_unavailable" => Some(Self::DeletionUnavailable),
            "stale" => Some(Self::Stale),
            "internal" => Some(Self::Internal),
            _ => None,
        }
    }
}

/// Standard JSON HTTP error response body (`{ "code", "message" }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    /// Catalogued `snake_case` code from `docs/protocol/http-errors.md`.
    pub code: String,
    /// User-safe diagnostic text; never a stack trace or secret.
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
        round_trip::<PushAddressRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/push_address_request.json"
        ));
        round_trip::<PushAddressRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/push_address_clear.json"
        ));
        round_trip::<RegisterRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/register_request.json"
        ));
        round_trip::<VerifyEmailRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/verify_email_request.json"
        ));
        let verify_without_handle = serde_json::json!({
            "email": "alice@example.com",
            "code": "483920",
            "new_password": "new-correct-horse-battery-staple"
        });
        let parsed_no_handle: VerifyEmailRequest =
            serde_json::from_value(verify_without_handle.clone()).unwrap();
        assert_eq!(parsed_no_handle.handle, None);
        assert_eq!(
            serde_json::to_value(&parsed_no_handle).unwrap(),
            verify_without_handle
        );
        round_trip::<VerifyEmailResendRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/verify_email_resend_request.json"
        ));
        round_trip::<MeResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/me_response.json"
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
        round_trip::<AccountDeletionRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/account_deletion_request.json"
        ));
        round_trip::<AccountDeletionResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/account_deletion_deleted.json"
        ));
        round_trip::<AccountDeletionResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/account_deletion_in_progress.json"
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
    fn push_address_contract_and_old_login() {
        let parse = |value| serde_json::from_value::<PushAddressRequest>(value);
        assert!(parse(json!({"provider": null, "type": null, "address": null})).is_ok());
        assert!(parse(json!({"provider": null, "type": null})).is_err());
        assert!(parse(json!({"provider": "fcm", "type": null, "address": null})).is_err());
        assert!(
            parse(json!({"provider": "fcm", "type": "token", "address": "x", "device_id": "x"}))
                .is_err()
        );
        assert!(parse(json!({"provider": "fcm", "type": "fid", "address": "x"})).is_err());
        assert!(parse(json!({"provider": "fcm", "type": "token", "address": "ab\0cd"})).is_err());
        for len in [0, 1, 4096, 4097] {
            let result =
                parse(json!({"provider": "fcm", "type": "token", "address": "x".repeat(len)}));
            assert_eq!(result.is_ok(), (1..=4096).contains(&len));
        }
        let request =
            parse(json!({"provider": "fcm", "type": "token", "address": "secret-address"}))
                .unwrap();
        assert!(!format!("{request:?}").contains("secret-address"));
        let mut login: Value = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/login_response.json"
        ))
        .unwrap();
        login.as_object_mut().unwrap().remove("push_enabled");
        assert!(
            !serde_json::from_value::<LoginResponse>(login)
                .unwrap()
                .push_enabled
        );
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let _: RegisterRequest = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/register_request.json"
        ));
        let _: VerifyEmailRequest = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/verify_email_request.json"
        ));
        let _: VerifyEmailResendRequest = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/verify_email_resend_request.json"
        ));
        let _: MeResponse = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/me_response.json"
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
        let _: AccountDeletionRequest = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/account_deletion_request.json"
        ));
        let _: AccountDeletionResponse = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/account_deletion_deleted.json"
        ));
        let _: AccountDeletionResponse = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/account_deletion_in_progress.json"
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
            (HttpErrorCode::InvalidCode, "invalid_code"),
            (HttpErrorCode::InvalidCredentials, "invalid_credentials"),
            (HttpErrorCode::Unauthorized, "unauthorized"),
            (HttpErrorCode::TokenReused, "token_reused"),
            (HttpErrorCode::EmailNotVerified, "email_not_verified"),
            (HttpErrorCode::NotFound, "not_found"),
            (HttpErrorCode::HandleTaken, "handle_taken"),
            (HttpErrorCode::DeviceLimit, "device_limit"),
            (HttpErrorCode::RateLimited, "rate_limited"),
            (HttpErrorCode::MatchingUnavailable, "matching_unavailable"),
            (HttpErrorCode::DeletionUnavailable, "deletion_unavailable"),
            (HttpErrorCode::Stale, "stale"),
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
        // An older client reads unknown codes from ErrorBody as strings.
        let legacy: ErrorBody = serde_json::from_str(
            r#"{"code":"matching_unavailable","message":"matching unavailable"}"#,
        )
        .unwrap();
        assert_eq!(legacy.code, "matching_unavailable");
    }

    #[test]
    fn debug_redacts_passwords_tokens_and_emails() {
        let deletion: AccountDeletionRequest = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/account_deletion_request.json"
        ))
        .unwrap();
        assert!(!format!("{deletion:?}").contains("correct-horse-battery-staple"));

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
        assert!(!verify_dbg.contains("483920"));
        assert!(!verify_dbg.contains("alice@example.com"));
        assert!(!verify_dbg.contains("new-correct-horse-battery-staple"));
        assert!(verify_dbg.contains("alice_1"));
        assert!(verify_dbg.contains("[REDACTED]"));

        let resend: VerifyEmailResendRequest = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/verify_email_resend_request.json"
        ))
        .unwrap();
        assert!(!format!("{resend:?}").contains("alice@example.com"));

        let me: MeResponse = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/me_response.json"
        ))
        .unwrap();
        let me_dbg = format!("{me:?}");
        assert!(!me_dbg.contains("alice@example.com"));
        assert!(me_dbg.contains("alice_1"));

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
        assert!(!reset_confirm_dbg.contains("720145"));
        assert!(!reset_confirm_dbg.contains("bob@example.com"));
        assert!(!reset_confirm_dbg.contains("new-correct-horse-battery-staple"));
        assert!(reset_confirm_dbg.contains("[REDACTED]"));
    }

    #[test]
    fn path_constants_match_contract() {
        assert_eq!(paths::REGISTER, "/v1/auth/register");
        assert_eq!(paths::VERIFY_EMAIL, "/v1/auth/verify-email");
        assert_eq!(paths::VERIFY_EMAIL_RESEND, "/v1/auth/verify-email/resend");
        assert_eq!(paths::ME, "/v1/me");
        assert_eq!(paths::MATCHING_STATUS, "/v1/matching/status");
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

    #[test]
    fn chat_golden_fixtures_round_trip() {
        round_trip::<DirectConversationRequest>(include_str!(
            "../../../docs/protocol/fixtures/http/direct_conversation_request.json"
        ));
        round_trip::<DirectConversationResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/direct_conversation_response.json"
        ));
        round_trip::<DirectConversationResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/conversation_single_response.json"
        ));
        round_trip::<ConversationListResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/conversation_list_response.json"
        ));
        round_trip::<ConversationListResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/conversation_list_response_with_cursors.json"
        ));
        round_trip::<DirectConversationResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/conversation_deleted_peer_response.json"
        ));
        round_trip::<ConversationMessagesResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/conversation_messages_response.json"
        ));
        round_trip::<MatchingStatusResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/matching_status_response.json"
        ));
        let status: MatchingStatusResponse = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/matching_status_response.json"
        ));
        assert!(status.available);
        assert!(status.membership_id.is_some());
        assert!(!format!("{status:?}").contains("019b0000"));
        let without_id: MatchingStatusResponse =
            serde_json::from_value(json!({"available": false})).unwrap();
        assert_eq!(without_id.membership_id, None);
        assert_eq!(
            serde_json::to_value(&without_id).unwrap(),
            json!({"available": false})
        );
        round_trip::<BlockedPeopleResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/blocked_people_response.json"
        ));
        round_trip::<BlockedPeopleResponse>(include_str!(
            "../../../docs/protocol/fixtures/http/blocked_people_response_with_cursor.json"
        ));
    }

    #[test]
    fn blocked_person_defaults_to_visible_for_old_answers() {
        let person: super::BlockedPerson = serde_json::from_value(json!({
            "user_id": "019b0000-0000-7000-8000-000000000010", "handle": "alice"
        }))
        .unwrap();
        assert!(!person.name_hidden);
    }

    #[test]
    fn legacy_blocked_person_ignores_name_hidden() {
        #[derive(Deserialize)]
        struct LegacyBlockedPerson {
            user_id: UserId,
            handle: String,
        }

        let person: LegacyBlockedPerson = serde_json::from_value(json!({
            "user_id": "019b0000-0000-7000-8000-000000000010",
            "handle": "",
            "name_hidden": true
        }))
        .unwrap();
        assert_eq!(
            person.user_id.to_string(),
            "019b0000-0000-7000-8000-000000000010"
        );
        assert!(person.handle.is_empty());
    }

    #[test]
    fn summary_live_peer_and_old_wire() {
        #[derive(Deserialize)]
        struct LegacyPeer {
            user_id: UserId,
            handle: String,
        }
        let fixture = include_str!(
            "../../../docs/protocol/fixtures/http/conversation_deleted_peer_response.json"
        );
        let mut value: Value = serde_json::from_str(fixture).unwrap();
        let legacy: LegacyPeer =
            serde_json::from_value(value["conversation"]["peer"].clone()).unwrap();
        assert_eq!(legacy.user_id.to_string().replace('-', ""), legacy.handle);
        let deleted: DirectConversationResponse = serde_json::from_value(value.clone()).unwrap();
        assert!(deleted.conversation.peer.deleted);
        value["conversation"]["peer"]["deleted"] = json!(false);
        let live: DirectConversationResponse = serde_json::from_value(value.clone()).unwrap();
        assert!(!live.conversation.peer.deleted);
        assert!(
            serde_json::to_value(&live).unwrap()["conversation"]["peer"]
                .get("deleted")
                .is_none()
        );
        value["conversation"]["peer"]
            .as_object_mut()
            .unwrap()
            .remove("deleted");
        let old: DirectConversationResponse = serde_json::from_value(value).unwrap();
        assert!(!old.conversation.peer.deleted);
    }

    #[test]
    fn contact_report_capability_is_compatible_in_both_directions() {
        #[derive(Deserialize)]
        struct OldContactState {
            blocked_by_me: bool,
            ended_by_me: bool,
            can_block: bool,
        }
        let old = json!({"blocked_by_me": false, "ended_by_me": false, "can_block": true});
        let state: ContactState = serde_json::from_value(old.clone()).unwrap();
        assert!(!state.can_report);
        assert_eq!(serde_json::to_value(&state).unwrap(), old);
        let mut new = state;
        new.can_report = true;
        let value = serde_json::to_value(new).unwrap();
        let legacy: OldContactState = serde_json::from_value(value.clone()).unwrap();
        assert!(!legacy.blocked_by_me && !legacy.ended_by_me && legacy.can_block);
        assert_eq!(value["can_report"], true);
    }

    #[test]
    fn conversation_summary_cursors_n_minus_one_and_none_omission() {
        #[derive(Debug, Deserialize)]
        struct LegacyConversationSummary {
            id: ConversationId,
            kind: ConversationKind,
            peer: ConversationPeer,
            last_sequence: SequenceNumber,
            created_at: String,
        }
        #[derive(Debug, Deserialize)]
        struct LegacyConversationListResponse {
            conversations: Vec<LegacyConversationSummary>,
        }

        // Older client ignores the added cursor fields (PRO-014).
        let with_cursors_str = include_str!(
            "../../../docs/protocol/fixtures/http/conversation_list_response_with_cursors.json"
        );
        let legacy: LegacyConversationListResponse =
            serde_json::from_str(with_cursors_str).unwrap();
        assert_eq!(legacy.conversations.len(), 1);
        assert_eq!(
            legacy.conversations[0].id,
            "019b0000-0000-7000-8000-000000000100".parse().unwrap()
        );
        assert_eq!(legacy.conversations[0].kind, ConversationKind::Direct);
        assert_eq!(legacy.conversations[0].peer.handle, "bob_1");
        assert_eq!(legacy.conversations[0].last_sequence, SequenceNumber(42));
        assert_eq!(legacy.conversations[0].created_at, "2026-12-08T12:00:00Z");

        let mut with_extra: Value = serde_json::from_str(with_cursors_str).unwrap();
        with_extra["conversations"][0]["extra"] = json!(true);
        let parsed_with_cursors: ConversationListResponse =
            serde_json::from_value(with_extra).unwrap();
        let summary = &parsed_with_cursors.conversations[0];
        assert_eq!(summary.contact_state, None);
        assert!(
            serde_json::to_value(summary)
                .unwrap()
                .get("contact_state")
                .is_none()
        );
        assert_eq!(summary.last_read_sequence, Some(SequenceNumber(40)));
        assert_eq!(summary.peer_delivered_sequence, Some(SequenceNumber(42)));
        assert_eq!(summary.peer_read_sequence, Some(SequenceNumber(39)));

        // New client accepts absence or null as None and omits None when serializing.
        let legacy_list_str =
            include_str!("../../../docs/protocol/fixtures/http/conversation_list_response.json");
        let parsed_list: ConversationListResponse = serde_json::from_str(legacy_list_str).unwrap();
        assert_eq!(parsed_list.conversations[0].contact_state, None);
        assert_eq!(parsed_list.conversations[0].last_read_sequence, None);
        assert_eq!(parsed_list.conversations[0].peer_delivered_sequence, None);
        assert_eq!(parsed_list.conversations[0].peer_read_sequence, None);
        let list_json = serde_json::to_value(&parsed_list).unwrap();
        assert!(
            list_json["conversations"][0]
                .get("last_read_sequence")
                .is_none()
        );
        assert!(
            list_json["conversations"][0]
                .get("peer_delivered_sequence")
                .is_none()
        );
        assert!(
            list_json["conversations"][0]
                .get("peer_read_sequence")
                .is_none()
        );
        assert_eq!(
            list_json,
            serde_json::from_str::<Value>(legacy_list_str).unwrap()
        );

        let legacy_direct_str =
            include_str!("../../../docs/protocol/fixtures/http/direct_conversation_response.json");
        let parsed_direct: DirectConversationResponse =
            serde_json::from_str(legacy_direct_str).unwrap();
        assert_eq!(parsed_direct.conversation.contact_state, None);
        assert_eq!(parsed_direct.conversation.last_read_sequence, None);
        assert_eq!(parsed_direct.conversation.peer_delivered_sequence, None);
        assert_eq!(parsed_direct.conversation.peer_read_sequence, None);
        assert_eq!(
            serde_json::to_value(&parsed_direct).unwrap(),
            serde_json::from_str::<Value>(legacy_direct_str).unwrap()
        );

        let mut with_nulls: Value = serde_json::from_str(legacy_direct_str).unwrap();
        with_nulls["conversation"]["last_read_sequence"] = Value::Null;
        with_nulls["conversation"]["peer_delivered_sequence"] = Value::Null;
        with_nulls["conversation"]["peer_read_sequence"] = Value::Null;
        let parsed_nulls: DirectConversationResponse = serde_json::from_value(with_nulls).unwrap();
        assert_eq!(parsed_nulls.conversation.last_read_sequence, None);
        assert_eq!(parsed_nulls.conversation.peer_delivered_sequence, None);
        assert_eq!(parsed_nulls.conversation.peer_read_sequence, None);
        assert_eq!(
            serde_json::to_value(&parsed_nulls).unwrap(),
            serde_json::from_str::<Value>(legacy_direct_str).unwrap()
        );
    }

    #[test]
    fn chat_forward_compat_and_optional_fields() {
        let _: DirectConversationRequest = parse_with_extra_field(include_str!(
            "../../../docs/protocol/fixtures/http/direct_conversation_request.json"
        ));

        let mut direct_val: Value = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/direct_conversation_response.json"
        ))
        .unwrap();
        direct_val["extra"] = json!(true);
        direct_val["conversation"]["extra"] = json!(1);
        direct_val["conversation"]["peer"]["extra"] = json!("ignored");
        direct_val["conversation"]["kind"] = json!("future_group");
        let parsed_direct: DirectConversationResponse = serde_json::from_value(direct_val).unwrap();
        assert_eq!(parsed_direct.conversation.kind, ConversationKind::Unknown);

        let mut list_val: Value = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/conversation_list_response.json"
        ))
        .unwrap();
        list_val["extra"] = json!(true);
        list_val["conversations"][0]["extra"] = json!(1);
        let parsed_list: ConversationListResponse = serde_json::from_value(list_val).unwrap();
        assert_eq!(parsed_list.next_cursor, None);
        assert!(
            serde_json::to_value(&parsed_list)
                .unwrap()
                .get("next_cursor")
                .is_none()
        );

        let paged_list = ConversationListResponse {
            conversations: parsed_list.conversations,
            next_cursor: Some("cursor-abc".into()),
        };
        let paged_json = serde_json::to_value(&paged_list).unwrap();
        assert_eq!(paged_json["next_cursor"], json!("cursor-abc"));
        assert_eq!(
            serde_json::from_value::<ConversationListResponse>(paged_json).unwrap(),
            paged_list
        );

        let mut msgs_val: Value = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/conversation_messages_response.json"
        ))
        .unwrap();
        msgs_val["extra"] = json!(true);
        msgs_val["messages"][0]["extra"] = json!("ignored");
        let parsed_msgs: ConversationMessagesResponse = serde_json::from_value(msgs_val).unwrap();
        assert_eq!(parsed_msgs.next_before, Some(SequenceNumber(41)));

        let parked_msg: MessageSummary = serde_json::from_value(json!({
            "id": "019b0000-0000-7000-8000-000000000201",
            "sequence_number": 40,
            "sender_id": "019b0000-0000-7000-8000-000000000010",
            "sender_device_id": "019b0000-0000-7000-8000-000000000020",
            "client_message_id": "019b0000-0000-7000-8000-000000000031",
            "content_type": "text/plain",
            "created_at": "2026-12-08T12:00:01Z",
            "parked": true
        }))
        .unwrap();
        assert!(parked_msg.parked);
        assert_eq!(parked_msg.body, None);
        let parked_json = serde_json::to_value(&parked_msg).unwrap();
        assert!(parked_json.get("body").is_none());

        let end_page = ConversationMessagesResponse {
            messages: vec![parked_msg],
            next_before: None,
        };
        let end_json = serde_json::to_value(&end_page).unwrap();
        assert_eq!(end_json["next_before"], Value::Null);
        assert_eq!(
            serde_json::from_value::<ConversationMessagesResponse>(end_json).unwrap(),
            end_page
        );

        let mut blocked_val: Value = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/blocked_people_response.json"
        ))
        .unwrap();
        blocked_val["extra"] = json!(true);
        blocked_val["people"][0]["extra"] = json!("ignored");
        let parsed_blocked: BlockedPeopleResponse = serde_json::from_value(blocked_val).unwrap();
        assert_eq!(parsed_blocked.next_cursor, None);
        assert!(
            serde_json::to_value(&parsed_blocked)
                .unwrap()
                .get("next_cursor")
                .is_none()
        );
    }

    #[test]
    fn debug_redacts_message_summary_body() {
        let msgs: ConversationMessagesResponse = serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/conversation_messages_response.json"
        ))
        .unwrap();
        let dbg = format!("{:?}", msgs.messages[0]);
        assert!(!dbg.contains("Hello"));
        assert!(dbg.contains("[REDACTED]"));

        let mut parked = msgs.messages[0].clone();
        parked.body = None;
        parked.parked = true;
        let parked_dbg = format!("{parked:?}");
        assert!(!parked_dbg.contains("Hello"));
    }

    #[test]
    fn chat_paths_and_query_bounds_match_contract() {
        assert_eq!(paths::DIRECT_CONVERSATIONS, "/v1/conversations/direct");
        assert_eq!(paths::CONVERSATIONS, "/v1/conversations");
        assert_eq!(paths::BLOCKED_CONTACTS, "/v1/contacts/blocked");
        assert_eq!(paths::CONVERSATION_PREFIX, "/v1/conversations/");
        assert_eq!(paths::CONVERSATION_MESSAGES_SUFFIX, "/messages");
        let id: relay_domain::ConversationId =
            "019b0000-0000-7000-8000-000000000100".parse().unwrap();
        assert_eq!(
            paths::conversation_messages_path(id),
            "/v1/conversations/019b0000-0000-7000-8000-000000000100/messages"
        );
        assert_eq!(
            paths::conversation_path(id),
            "/v1/conversations/019b0000-0000-7000-8000-000000000100"
        );

        assert_eq!(CONVERSATION_LIST_DEFAULT_LIMIT, 50);
        assert_eq!(CONVERSATION_LIST_MAX_LIMIT, 100);
        assert_eq!(HISTORY_DEFAULT_LIMIT, 50);
        assert_eq!(HISTORY_MAX_LIMIT, 100);
        assert_eq!(BLOCKED_CONTACTS_DEFAULT_LIMIT, 50);
        assert_eq!(BLOCKED_CONTACTS_MAX_LIMIT, 100);

        let empty_list = ConversationListQuery::default();
        assert_eq!(serde_json::to_value(&empty_list).unwrap(), json!({}));
        assert_eq!(
            serde_json::from_value::<ConversationListQuery>(json!({"extra": 1})).unwrap(),
            empty_list
        );
        let full_list = ConversationListQuery {
            limit: Some(25),
            cursor: Some("cur-1".into()),
        };
        assert_eq!(
            serde_json::to_value(&full_list).unwrap(),
            json!({"limit": 25, "cursor": "cur-1"})
        );

        let empty_history = HistoryQuery::default();
        assert_eq!(serde_json::to_value(&empty_history).unwrap(), json!({}));
        assert_eq!(
            serde_json::from_value::<HistoryQuery>(json!({"extra": 1})).unwrap(),
            empty_history
        );
        let full_history = HistoryQuery {
            before: Some(SequenceNumber(42)),
            limit: Some(10),
        };
        assert_eq!(
            serde_json::to_value(&full_history).unwrap(),
            json!({"before": 42, "limit": 10})
        );
    }
}

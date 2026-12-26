use crate::CoreError;
use relay_domain::DeviceId;
use relay_protocol::http::*;
use std::future::Future;

/// Account HTTP boundary. One call is one attempt, with no implicit retries.
/// Implementations preserve catalogued server codes and redact transport errors.
/// Secrets are owned request values, never diagnostics; authorization is server-owned.
pub trait AccountApi: Send + Sync + 'static {
    /// Requests deletion once; an ambiguous answer is returned as in progress.
    fn delete_account(
        &self,
        access: String,
        body: AccountDeletionRequest,
    ) -> impl Future<Output = Result<AccountDeletionStatus, CoreError>> + Send;
    /// Registers a handle, email and password; a verification email follows.
    fn register(&self, body: RegisterRequest)
    -> impl Future<Output = Result<(), CoreError>> + Send;
    /// Confirms the email with the code from the verification message.
    fn verify_email(
        &self,
        body: VerifyEmailRequest,
    ) -> impl Future<Output = Result<(), CoreError>> + Send;
    /// Requests a fresh verification code; always answers `202`.
    fn resend_verification(
        &self,
        body: VerifyEmailResendRequest,
    ) -> impl Future<Output = Result<(), CoreError>> + Send;
    /// Returns the signed-in identity for `access`.
    fn me(&self, access: String) -> impl Future<Output = Result<MeResponse, CoreError>> + Send;
    /// Exchanges a password for an access and refresh token pair.
    fn login(
        &self,
        body: LoginRequest,
    ) -> impl Future<Output = Result<LoginResponse, CoreError>> + Send;
    /// Rotates the refresh token and issues a new access token.
    fn refresh(
        &self,
        body: RefreshRequest,
    ) -> impl Future<Output = Result<RefreshResponse, CoreError>> + Send;
    /// Lists the active devices of the signed-in user.
    fn list_devices(
        &self,
        access: String,
    ) -> impl Future<Output = Result<DeviceListResponse, CoreError>> + Send;
    /// Revokes one device of the signed-in user and its sessions.
    fn revoke_device(
        &self,
        access: String,
        id: DeviceId,
    ) -> impl Future<Output = Result<(), CoreError>> + Send;
    /// Resolves a verified handle to its user; emails are never returned.
    fn lookup(
        &self,
        access: String,
        handle: String,
    ) -> impl Future<Output = Result<UserLookupResponse, CoreError>> + Send;
    /// Requests a password reset code by email.
    fn forgot_password(
        &self,
        body: PasswordResetRequest,
    ) -> impl Future<Output = Result<(), CoreError>> + Send;
    /// Sets a new password with the code from the reset message.
    fn reset_password(
        &self,
        body: PasswordResetConfirm,
    ) -> impl Future<Output = Result<(), CoreError>> + Send;
}

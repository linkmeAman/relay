use crate::CoreError;
use relay_domain::DeviceId;
use relay_protocol::http::*;
use std::future::Future;

/// Account HTTP boundary. One call is one attempt, with no implicit retries.
/// Implementations preserve catalogued server codes and redact transport errors.
/// Secrets are owned request values, never diagnostics; authorization is server-owned.
pub trait AccountApi: Send + Sync + 'static {
    fn register(&self, body: RegisterRequest)
    -> impl Future<Output = Result<(), CoreError>> + Send;
    fn verify_email(
        &self,
        body: VerifyEmailRequest,
    ) -> impl Future<Output = Result<(), CoreError>> + Send;
    fn resend_verification(
        &self,
        body: VerifyEmailResendRequest,
    ) -> impl Future<Output = Result<(), CoreError>> + Send;
    fn me(&self, access: String) -> impl Future<Output = Result<MeResponse, CoreError>> + Send;
    fn login(
        &self,
        body: LoginRequest,
    ) -> impl Future<Output = Result<LoginResponse, CoreError>> + Send;
    fn refresh(
        &self,
        body: RefreshRequest,
    ) -> impl Future<Output = Result<RefreshResponse, CoreError>> + Send;
    fn list_devices(
        &self,
        access: String,
    ) -> impl Future<Output = Result<DeviceListResponse, CoreError>> + Send;
    fn revoke_device(
        &self,
        access: String,
        id: DeviceId,
    ) -> impl Future<Output = Result<(), CoreError>> + Send;
    fn lookup(
        &self,
        access: String,
        handle: String,
    ) -> impl Future<Output = Result<UserLookupResponse, CoreError>> + Send;
    fn forgot_password(
        &self,
        body: PasswordResetRequest,
    ) -> impl Future<Output = Result<(), CoreError>> + Send;
    fn reset_password(
        &self,
        body: PasswordResetConfirm,
    ) -> impl Future<Output = Result<(), CoreError>> + Send;
}

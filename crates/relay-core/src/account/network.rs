use super::ports::AccountApi;
use crate::CoreError;
use relay_domain::DeviceId;
use relay_network::{ApiClient, Error};
use relay_protocol::http::*;

/// Thin adapter to the shared client; owns no retries or session state.
pub struct NetworkAccountApi(pub(crate) ApiClient);

impl From<Error> for CoreError {
    fn from(error: Error) -> Self {
        match error {
            Error::Api(error) if error.code == HttpErrorCode::Stale => Self::Stale,
            Error::Api(error) => Self::Api(error.code),
            Error::Transport | Error::Connect => Self::Network,
            Error::Forbidden => Self::Forbidden,
            _ => Self::Internal,
        }
    }
}

impl AccountApi for NetworkAccountApi {
    async fn delete_account(
        &self,
        access: String,
        body: AccountDeletionRequest,
    ) -> Result<AccountDeletionStatus, CoreError> {
        match self.0.delete_account(&access, &body).await {
            Ok(status) => Ok(status),
            Err(Error::Transport | Error::Decode) => Ok(AccountDeletionStatus::InProgress),
            Err(error) => Err(error.into()),
        }
    }
    async fn register(&self, body: RegisterRequest) -> Result<(), CoreError> {
        Ok(self.0.register(&body).await?)
    }
    async fn verify_email(&self, body: VerifyEmailRequest) -> Result<(), CoreError> {
        Ok(self.0.verify_email(&body).await?)
    }
    async fn resend_verification(&self, body: VerifyEmailResendRequest) -> Result<(), CoreError> {
        Ok(self.0.resend_verification(&body).await?)
    }
    async fn me(&self, access: String) -> Result<MeResponse, CoreError> {
        Ok(self.0.me(&access).await?)
    }
    async fn login(&self, body: LoginRequest) -> Result<LoginResponse, CoreError> {
        Ok(self.0.login(&body).await?)
    }
    async fn refresh(&self, body: RefreshRequest) -> Result<RefreshResponse, CoreError> {
        Ok(self.0.refresh(&body).await?)
    }
    async fn list_devices(&self, access: String) -> Result<DeviceListResponse, CoreError> {
        Ok(self.0.list_devices(&access).await?)
    }
    async fn revoke_device(&self, access: String, id: DeviceId) -> Result<(), CoreError> {
        Ok(self.0.revoke_device(&access, id).await?)
    }
    async fn lookup(
        &self,
        access: String,
        handle: String,
    ) -> Result<UserLookupResponse, CoreError> {
        Ok(self.0.lookup_user(&access, &handle).await?)
    }
    async fn forgot_password(&self, body: PasswordResetRequest) -> Result<(), CoreError> {
        Ok(self.0.request_password_reset(&body).await?)
    }
    async fn reset_password(&self, body: PasswordResetConfirm) -> Result<(), CoreError> {
        Ok(self.0.confirm_password_reset(&body).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn deletion_connection_failure_maps_to_network() -> Result<(), Box<dyn std::error::Error>>
    {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        drop(listener);
        let api = NetworkAccountApi(ApiClient::new(url)?);
        let result = api
            .delete_account(
                "test-access".into(),
                AccountDeletionRequest {
                    password: "password".into(),
                },
            )
            .await;
        assert!(matches!(result, Err(CoreError::Network)));
        Ok(())
    }
}

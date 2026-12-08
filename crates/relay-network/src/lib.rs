//! Shared client HTTP and WebSocket transport (ADR-025).
#![forbid(unsafe_code)]

pub mod ws;

use std::{borrow::Cow, time::Duration};

use relay_domain::{ConversationId, DeviceId};
use relay_protocol::http::{paths, *};
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, Url};
use serde::{Serialize, de::DeserializeOwned};

/// A server error containing only its status and catalogued code, never its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("HTTP {status}: {}", code.as_str())]
pub struct ApiError {
    pub status: u16,
    pub code: HttpErrorCode,
}

/// Redacted failures: underlying URLs, headers and response bodies are discarded.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Api(#[from] ApiError),
    #[error("could not contact the server; check the server URL and connection")]
    Transport,
    #[error("the server returned an invalid response")]
    Decode,
}

/// Install the workspace-mandated `ring` rustls crypto provider once (`CONTEXT` §12).
pub(crate) fn ensure_rustls_provider() {
    // CONTEXT §12 requires ring; rustls 0.23.48 deprecates it in favor of aws-lc-rs.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Reusable account API client with a ten-second timeout and no redirects.
#[derive(Clone)]
pub struct ApiClient {
    base_url: Url,
    http: Client,
}

impl ApiClient {
    /// Construct a client for an HTTP(S) server origin.
    pub fn new(base_url: String) -> Result<Self, Error> {
        let base_url = Url::parse(&base_url).map_err(|_| Error::Transport)?;
        if !matches!(base_url.scheme(), "http" | "https")
            || base_url.host_str().is_none()
            || !base_url.username().is_empty()
            || base_url.password().is_some()
            || base_url.query().is_some()
            || base_url.fragment().is_some()
            || base_url.path() != "/"
        {
            return Err(Error::Transport);
        }
        ensure_rustls_provider();
        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            // Refresh tokens are single-use; never automatically replay a request.
            .retry(reqwest::retry::never())
            .build()
            .map_err(|_| Error::Transport)?;
        Ok(Self { base_url, http })
    }

    /// Register an account; success means the verification request was accepted.
    pub async fn register(&self, body: &RegisterRequest) -> Result<(), Error> {
        self.post_empty(paths::REGISTER, body).await
    }

    /// Consume an email-verification token.
    pub async fn verify_email(&self, body: &VerifyEmailRequest) -> Result<(), Error> {
        self.post_empty(paths::VERIFY_EMAIL, body).await
    }

    /// Authenticate and create a device session.
    pub async fn login(&self, body: &LoginRequest) -> Result<LoginResponse, Error> {
        self.post_json(paths::LOGIN, body).await
    }

    /// Rotate a single-use refresh token; callers must persist the returned pair.
    pub async fn refresh(&self, body: &RefreshRequest) -> Result<RefreshResponse, Error> {
        self.post_json(paths::REFRESH, body).await
    }

    /// Revoke the session identified by the access token.
    pub async fn logout(&self, access: &str) -> Result<(), Error> {
        Self::send(
            self.request(Method::POST, paths::LOGOUT)?
                .bearer_auth(access),
        )
        .await?;
        Ok(())
    }

    /// Request a password-reset email without revealing whether an account exists.
    pub async fn request_password_reset(&self, body: &PasswordResetRequest) -> Result<(), Error> {
        self.post_empty(paths::PASSWORD_RESET_REQUEST, body).await
    }

    /// Set a new password with a single-use reset token.
    pub async fn confirm_password_reset(&self, body: &PasswordResetConfirm) -> Result<(), Error> {
        self.post_empty(paths::PASSWORD_RESET_CONFIRM, body).await
    }

    /// List the authenticated user's active devices.
    pub async fn list_devices(&self, access: &str) -> Result<DeviceListResponse, Error> {
        Self::json(
            self.request(Method::GET, paths::DEVICES)?
                .bearer_auth(access),
        )
        .await
    }

    /// Revoke one of the authenticated user's devices.
    pub async fn revoke_device(&self, access: &str, id: DeviceId) -> Result<(), Error> {
        let path = format!("{}{id}", paths::DEVICE_PREFIX);
        Self::send(self.request(Method::DELETE, &path)?.bearer_auth(access)).await?;
        Ok(())
    }

    /// Look up a handle, encoded as one path segment, using the shared response type.
    pub async fn lookup_user(
        &self,
        access: &str,
        handle: &str,
    ) -> Result<UserLookupResponse, Error> {
        let mut url = self
            .base_url
            .join(paths::USER_BY_HANDLE)
            .map_err(|_| Error::Transport)?;
        url.path_segments_mut()
            .map_err(|_| Error::Transport)?
            .pop_if_empty()
            .push(handle);
        Self::json(self.http.get(url).bearer_auth(access)).await
    }

    /// Open or retrieve a 1:1 conversation by peer handle; returns `(summary, created)`.
    pub async fn open_direct(
        &self,
        access: &str,
        handle: &str,
    ) -> Result<(ConversationSummary, bool), Error> {
        let body = DirectConversationRequest {
            handle: handle.to_owned(),
        };
        let response = Self::send(
            self.request(Method::POST, paths::DIRECT_CONVERSATIONS)?
                .bearer_auth(access)
                .json(&body),
        )
        .await?;
        let created = match response.status() {
            StatusCode::CREATED => true,
            StatusCode::OK => false,
            _ => return Err(Error::Decode),
        };
        let payload: DirectConversationResponse =
            response.json().await.map_err(|_| Error::Decode)?;
        Ok((payload.conversation, created))
    }

    /// List the authenticated user's conversations with optional keyset pagination.
    pub async fn list_conversations(
        &self,
        access: &str,
        query: &ConversationListQuery,
    ) -> Result<ConversationListResponse, Error> {
        let req = self.get_with_query(
            access,
            paths::CONVERSATIONS,
            &[
                ("limit", query.limit.map(|v| Cow::Owned(v.to_string()))),
                ("cursor", query.cursor.as_deref().map(Cow::Borrowed)),
            ],
        )?;
        Self::json(req).await
    }

    /// Page backward through a conversation's message history.
    pub async fn history(
        &self,
        access: &str,
        conversation_id: ConversationId,
        query: &HistoryQuery,
    ) -> Result<ConversationMessagesResponse, Error> {
        let path = paths::conversation_messages_path(conversation_id);
        let req = self.get_with_query(
            access,
            &path,
            &[
                ("before", query.before.map(|v| Cow::Owned(v.0.to_string()))),
                ("limit", query.limit.map(|v| Cow::Owned(v.to_string()))),
            ],
        )?;
        Self::json(req).await
    }

    fn get_with_query(
        &self,
        access: &str,
        path: &str,
        params: &[(&str, Option<Cow<'_, str>>)],
    ) -> Result<RequestBuilder, Error> {
        let mut url = self.base_url.join(path).map_err(|_| Error::Transport)?;
        if params.iter().any(|(_, value)| value.is_some()) {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in params {
                if let Some(value) = value {
                    pairs.append_pair(key, value);
                }
            }
        }
        Ok(self.http.get(url).bearer_auth(access))
    }

    fn request(&self, method: Method, path: &str) -> Result<RequestBuilder, Error> {
        let url = self.base_url.join(path).map_err(|_| Error::Transport)?;
        Ok(self.http.request(method, url))
    }

    async fn post_empty(&self, path: &str, body: &impl Serialize) -> Result<(), Error> {
        Self::send(self.request(Method::POST, path)?.json(body)).await?;
        Ok(())
    }

    async fn post_json<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, Error> {
        Self::json(self.request(Method::POST, path)?.json(body)).await
    }

    async fn json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, Error> {
        Self::send(request)
            .await?
            .json()
            .await
            .map_err(|_| Error::Decode)
    }

    async fn send(request: RequestBuilder) -> Result<Response, Error> {
        let response = request.send().await.map_err(|_| Error::Transport)?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let body: ErrorBody = response.json().await.map_err(|_| Error::Decode)?;
        let code = body.error_code().ok_or(Error::Decode)?;
        Err(ApiError {
            status: status.as_u16(),
            code,
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_origins_and_credentials() {
        for url in [
            "invalid",
            "file:///tmp/server",
            "http://user:password@localhost",
            "http://localhost/?token=secret",
            "http://localhost/#secret",
            "http://localhost/prefix",
        ] {
            assert!(
                ApiClient::new(url.into()).is_err(),
                "accepted invalid origin"
            );
        }
    }
}

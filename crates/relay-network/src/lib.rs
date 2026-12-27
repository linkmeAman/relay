//! Shared client HTTP and WebSocket transport (ADR-025).
#![warn(missing_docs)]
#![forbid(unsafe_code)]

pub mod taste;
/// Update announcement checks.
pub mod update;
/// UUID type used by taste wire objects.
pub use uuid::Uuid;
pub mod ws;

use std::{
    borrow::Cow,
    sync::{Arc, OnceLock},
    time::Duration,
};

use relay_domain::{ConversationId, DeviceId, UserId};
use relay_protocol::http::{paths, *};
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, Url};
use serde::{Serialize, de::DeserializeOwned};

/// A server error containing only its status and catalogued code, never its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("HTTP {status}: {}", code.as_str())]
pub struct ApiError {
    /// HTTP status code the server returned.
    pub status: u16,
    /// Catalogued client-visible code from the error body.
    pub code: HttpErrorCode,
}

/// Redacted failures: underlying URLs, headers and response bodies are discarded.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The server answered with a catalogued error status.
    #[error(transparent)]
    Api(#[from] ApiError),
    /// No HTTP response: DNS, TLS, timeout or connection failure.
    #[error("could not contact the server; check the server URL and connection")]
    Transport,
    /// Account deletion could not connect to the server.
    #[error("could not contact the server; check the server URL and connection")]
    Connect,
    /// The server refused the operation without exposing its reason.
    #[error("the server refused the operation")]
    Forbidden,
    /// A response did not match the expected wire shape.
    #[error("the server returned an invalid response")]
    Decode,
}

/// Install the workspace-mandated `ring` rustls crypto provider once (`CONTEXT` §12).
pub(crate) fn ensure_rustls_provider() {
    // CONTEXT §12 requires ring; rustls 0.23.48 deprecates it in favor of aws-lc-rs.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// The one client TLS configuration with bundled Mozilla roots, shared by HTTP
/// and WebSockets so every platform trusts the same anchors (`ADR-033` §1,
/// `SEC-023`, `CE-048`). Certificate validation is never disabled.
pub(crate) fn tls_config() -> Arc<rustls::ClientConfig> {
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            ensure_rustls_provider();
            let roots = rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            Arc::new(
                rustls::ClientConfig::builder()
                    .with_root_certificates(roots)
                    .with_no_client_auth(),
            )
        })
        .clone()
}

/// Reusable account API client with a ten-second timeout and no redirects.
#[derive(Clone)]
pub struct ApiClient {
    base_url: Url,
    http: Client,
    image_http: Client,
    image_limit: Arc<tokio::sync::Semaphore>,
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
            // The bundled roots from `tls_config`, never the platform verifier.
            // reqwest matches the concrete `ClientConfig`, not the `Arc` around it.
            .use_preconfigured_tls(rustls::ClientConfig::clone(&tls_config()))
            .build()
            .map_err(|_| Error::Transport)?;
        let image_http = Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .use_preconfigured_tls(rustls::ClientConfig::clone(&tls_config()))
            .build()
            .map_err(|_| Error::Transport)?;
        Ok(Self {
            base_url,
            http,
            image_http,
            image_limit: Arc::new(tokio::sync::Semaphore::new(2)),
        })
    }

    /// Register an account; success means the verification request was accepted.
    pub async fn register(&self, body: &RegisterRequest) -> Result<(), Error> {
        self.post_empty(paths::REGISTER, body).await
    }

    /// Verify an email with a six-digit code (ADR-031).
    pub async fn verify_email(&self, body: &VerifyEmailRequest) -> Result<(), Error> {
        self.post_empty(paths::VERIFY_EMAIL, body).await
    }

    /// Ask for a new verification code; the server always answers `202`.
    pub async fn resend_verification(&self, body: &VerifyEmailResendRequest) -> Result<(), Error> {
        self.post_empty(paths::VERIFY_EMAIL_RESEND, body).await
    }

    /// Read the signed-in user's own handle and email (`GET /v1/me`).
    pub async fn me(&self, access: &str) -> Result<MeResponse, Error> {
        Self::json(self.request(Method::GET, paths::ME)?.bearer_auth(access)).await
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

    /// Request deletion once; only a failed connection establishes that nothing was sent.
    pub async fn delete_account(
        &self,
        access: &str,
        body: &AccountDeletionRequest,
    ) -> Result<AccountDeletionStatus, Error> {
        let response = self
            .request(Method::POST, paths::ACCOUNT_DELETION)?
            .bearer_auth(access)
            .json(body)
            .send()
            .await
            .map_err(|error| {
                if error.is_connect() {
                    Error::Connect
                } else {
                    Error::Transport
                }
            })?;
        // A server from before this route answers 404 without a Relay error body.
        if response.status() == StatusCode::NOT_FOUND {
            return Err(ApiError {
                status: StatusCode::NOT_FOUND.as_u16(),
                code: HttpErrorCode::DeletionUnavailable,
            }
            .into());
        }
        let response = Self::check_response(response).await?;
        let status = response.status();
        let body: AccountDeletionResponse = response.json().await.map_err(|_| Error::Decode)?;
        match (status, body.status) {
            (StatusCode::OK, AccountDeletionStatus::Deleted)
            | (StatusCode::ACCEPTED, AccountDeletionStatus::InProgress) => Ok(body.status),
            _ => Err(Error::Decode),
        }
    }

    /// Request a password-reset email without revealing whether an account exists.
    pub async fn request_password_reset(&self, body: &PasswordResetRequest) -> Result<(), Error> {
        self.post_empty(paths::PASSWORD_RESET_REQUEST, body).await
    }

    /// Set a new password with a single-use six-digit code.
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

    /// Read one conversation summary by ID.
    pub async fn conversation(
        &self,
        access: &str,
        conversation_id: ConversationId,
    ) -> Result<ConversationSummary, Error> {
        let path = paths::conversation_path(conversation_id);
        let payload: DirectConversationResponse =
            Self::json(self.request(Method::GET, &path)?.bearer_auth(access)).await?;
        Ok(payload.conversation)
    }

    /// Set or remove the caller's block on a person.
    pub async fn set_blocked(&self, access: &str, id: UserId, blocked: bool) -> Result<(), Error> {
        let path = format!("/v1/contacts/{id}/block");
        let method = if blocked { Method::PUT } else { Method::DELETE };
        let response = Self::send(self.request(method, &path)?.bearer_auth(access)).await?;
        if response.status() != StatusCode::NO_CONTENT {
            return Err(Error::Decode);
        }
        Ok(())
    }

    /// Send one chat report; failures do not retry this request.
    pub async fn report_chat(
        &self,
        access: &str,
        id: ConversationId,
        reason: relay_protocol::taste::ReportReason,
    ) -> Result<ChatReportResponse, Error> {
        let path = format!("/v1/conversations/{id}/report");
        let response = self
            .request(Method::POST, &path)?
            .bearer_auth(access)
            .json(&relay_protocol::taste::ReportRequest { reason })
            .send()
            .await
            .map_err(|_| Error::Transport)?;
        let code = match response.status() {
            StatusCode::NOT_FOUND => Some(HttpErrorCode::NotFound),
            StatusCode::TOO_MANY_REQUESTS => Some(HttpErrorCode::RateLimited),
            _ => None,
        };
        if let Some(code) = code {
            return Err(ApiError {
                status: response.status().as_u16(),
                code,
            }
            .into());
        }
        Self::check_response(response)
            .await?
            .json()
            .await
            .map_err(|_| Error::Decode)
    }

    /// Read one page of the caller's blocked people.
    pub async fn blocked_people(
        &self,
        access: &str,
        cursor: Option<&str>,
    ) -> Result<BlockedPeopleResponse, Error> {
        let request = self.get_with_query(
            access,
            paths::BLOCKED_CONTACTS,
            &[("cursor", cursor.map(Cow::Borrowed))],
        )?;
        Self::json(request).await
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
        Self::check_response(response).await
    }

    async fn check_response(response: Response) -> Result<Response, Error> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let body: ErrorBody = response.json().await.map_err(|_| Error::Decode)?;
        if body.code == "forbidden" {
            return Err(Error::Forbidden);
        }
        let code = body.error_code().ok_or(Error::Decode)?;
        Err(ApiError {
            status: status.as_u16(),
            code,
        }
        .into())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tls_tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    /// Serves one TLS handshake from a certificate generated at runtime, then one
    /// HTTP response, so a client that accepted the certificate would get a
    /// status back (`ADR-033` §1: no key file is ever committed). The returned
    /// counter rises as soon as a client is accepted, so a refused connection
    /// cannot pass for a rejected certificate.
    fn spawn_self_signed_server() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        ensure_rustls_provider();
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()]).unwrap();
        let config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![cert.der().clone()], signing_key.into())
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = accepted.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Ok(mut connection) = rustls::ServerConnection::new(Arc::new(config.clone()))
                else {
                    return;
                };
                while connection.is_handshaking() {
                    if connection.complete_io(&mut stream).is_err() {
                        return;
                    }
                }
                let mut request = [0_u8; 1024];
                let _ = connection.reader().read(&mut request);
                let response = b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n";
                let _ = connection.writer().write_all(response);
                let _ = connection.complete_io(&mut stream);
            }
        });
        (port, accepted)
    }

    #[tokio::test]
    async fn https_rejects_a_certificate_the_bundled_roots_do_not_know() {
        let (port, accepted) = spawn_self_signed_server();
        let client = ApiClient::new(format!("https://127.0.0.1:{port}")).expect("client");
        let error = client
            .register(&RegisterRequest {
                handle: "alice".to_owned(),
                email: "a@example.org".to_owned(),
                password: "password123".to_owned(),
            })
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::Transport),
            "validation must reject the self-signed certificate"
        );
        assert!(
            accepted.load(std::sync::atomic::Ordering::SeqCst) > 0,
            "the client must reach the TLS server before validation fails"
        );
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

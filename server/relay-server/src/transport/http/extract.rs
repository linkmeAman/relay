//! `ApiJson<T>` JSON body extractor (PRO-014: unknown fields are accepted).
//! Every `JsonRejection` maps to `ApiError::InvalidRequest` with a fixed message,
//! so serde error text - which can contain user input - is never echoed (SEC-001).

use crate::transport::http::error::ApiError;
use axum::extract::{FromRequest, Json, Request};
use serde::de::DeserializeOwned;

#[cfg(test)]
use axum::body::Body;
#[cfg(test)]
use axum::http::header;

/// Extracted JSON body. Unknown fields are accepted (PRO-014). Every rejection from
/// `axum::Json` maps to `ApiError::InvalidRequest` with a fixed message, so serde's
/// error text (which can echo user input) never reaches the client (SEC-001).
pub struct ApiJson<T>(pub T);

impl<T, S> FromRequest<S> for ApiJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(ApiJson(value)),
            Err(_) => Err(ApiError::InvalidRequest),
        }
    }
}

/// Builds a test request with an optional JSON content type and body.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn request_with(json: Option<&'static str>, content_type: bool) -> Request {
    let mut builder = Request::builder().uri("/v1/auth/login");
    if content_type {
        builder = builder.header(header::CONTENT_TYPE, "application/json")
    }
    let body = match json {
        Some(text) => Body::from(text.as_bytes().to_vec()),
        None => Body::empty(),
    };
    builder.body(body).unwrap()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use super::*;
    use axum::body::to_bytes;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use serde::Deserialize;

    #[derive(Deserialize, Debug, PartialEq, Eq)]
    struct Credentials {
        handle: String,
        password: String,
    }

    #[tokio::test]
    async fn http_api_json_valid_body_extracts() {
        let req = request_with(Some(r#"{"handle":"alice","password":"secret"}"#), true);
        let Ok(ApiJson(value)) = ApiJson::<Credentials>::from_request(req, &()).await else {
            panic!("expected valid extraction");
        };
        assert_eq!(
            value,
            Credentials {
                handle: "alice".to_string(),
                password: "secret".to_string()
            }
        );
    }

    #[tokio::test]
    async fn http_api_json_unknown_fields_are_accepted() {
        let req = request_with(
            Some(r#"{"handle":"alice","password":"secret","extra":1}"#),
            true,
        );
        assert!(ApiJson::<Credentials>::from_request(req, &()).await.is_ok());
    }

    #[tokio::test]
    async fn http_api_json_rejections_become_invalid_request_with_fixed_body() {
        let cases: &[(&'static str, bool, &'static str)] = &[
            (r#"{"handle":"alice""#, true, r#"{"handle":"alice""#), // malformed JSON
            (
                r#"{"handle":"alice","password":"secret"}"#,
                false,
                r#"{"handle":"alice","password":"secret"}"#,
            ), // missing content type
            (r#"{"handle":"alice","password":1}"#, true, "1"),      // wrong field type
            (r#"{"handle":"alice"}"#, true, "missing password"),    // missing field
        ];
        for (body, content_type, offending_input) in cases {
            let req = request_with(Some(body), *content_type);
            let Err(err) = ApiJson::<Credentials>::from_request(req, &()).await else {
                panic!("expected rejection");
            };
            assert_eq!(err.code(), "invalid_request", "{:?}", body);
            assert_eq!(err.status(), StatusCode::BAD_REQUEST, "{:?}", body);
            let response = err.into_response();
            let response_body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            assert_eq!(
                response_body.as_ref(),
                br#"{"code":"invalid_request","message":"invalid request"}"#
            );
            assert!(
                !response_body
                    .windows(offending_input.len())
                    .any(|window| window == offending_input.as_bytes()),
                "{:?}",
                body
            );
        }
    }
}

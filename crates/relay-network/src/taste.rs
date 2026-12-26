//! Authenticated transport for the Memes area.

use super::{ApiClient, Error, Method, StatusCode};
use relay_protocol::{
    http::{MatchingStatusResponse, paths as http_paths},
    taste::{self, *},
};
use std::borrow::Cow;
use uuid::Uuid;

/// The right to run one picture download; dropping it gives the place back.
pub struct PicturePlace(#[allow(dead_code)] tokio::sync::OwnedSemaphorePermit);

impl ApiClient {
    /// Reads availability; `None` when an older server does not have the route.
    pub async fn taste_status(
        &self,
        access: &str,
    ) -> Result<Option<MatchingStatusResponse>, Error> {
        let response = self
            .request(Method::GET, http_paths::MATCHING_STATUS)?
            .bearer_auth(access)
            .send()
            .await
            .map_err(|_| Error::Transport)?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if response.status().is_success() {
            return response.json().await.map(Some).map_err(|_| Error::Decode);
        }
        let status = response.status();
        let body: relay_protocol::http::ErrorBody =
            response.json().await.map_err(|_| Error::Decode)?;
        if body.code == "forbidden" {
            return Err(Error::Forbidden);
        }
        Err(super::ApiError {
            status: status.as_u16(),
            code: body.error_code().ok_or(Error::Decode)?,
        }
        .into())
    }

    /// Reads the caller's membership.
    pub async fn taste_membership(&self, access: &str) -> Result<MembershipResponse, Error> {
        Self::json(
            self.request(Method::GET, taste::paths::MEMBERSHIP)?
                .bearer_auth(access),
        )
        .await
    }
    /// Joins the area.
    pub async fn taste_join(
        &self,
        access: &str,
        body: &JoinRequest,
    ) -> Result<JoinResponse, Error> {
        Self::json(
            self.request(Method::POST, taste::paths::MEMBERSHIP)?
                .bearer_auth(access)
                .json(body),
        )
        .await
    }
    /// Updates a membership profile.
    pub async fn taste_profile(
        &self,
        access: &str,
        id: Uuid,
        body: &ProfileRequest,
    ) -> Result<Membership, Error> {
        Self::json(
            self.request(
                Method::PUT,
                &taste::paths::with_id(taste::paths::PROFILE, id),
            )?
            .bearer_auth(access)
            .json(body),
        )
        .await
    }
    /// Sets whether a membership is paused.
    pub async fn taste_paused(
        &self,
        access: &str,
        id: Uuid,
        body: &PausedRequest,
    ) -> Result<Membership, Error> {
        Self::json(
            self.request(
                Method::PUT,
                &taste::paths::with_id(taste::paths::PAUSED, id),
            )?
            .bearer_auth(access)
            .json(body),
        )
        .await
    }
    /// Sets whether introductions are enabled.
    pub async fn taste_introductions(
        &self,
        access: &str,
        id: Uuid,
        body: &IntroductionsRequest,
    ) -> Result<Membership, Error> {
        Self::json(
            self.request(
                Method::PUT,
                &taste::paths::with_id(taste::paths::INTRODUCTIONS, id),
            )?
            .bearer_auth(access)
            .json(body),
        )
        .await
    }
    /// Leaves a membership.
    pub async fn taste_leave(&self, access: &str, id: Uuid) -> Result<(), Error> {
        let response = Self::send(
            self.request(
                Method::DELETE,
                &taste::paths::with_id(taste::paths::MEMBERSHIP_BY_ID, id),
            )?
            .bearer_auth(access),
        )
        .await?;
        if response.status() != StatusCode::NO_CONTENT {
            return Err(Error::Decode);
        }
        Ok(())
    }
    /// Reads one deck page.
    pub async fn taste_cards(
        &self,
        access: &str,
        id: Uuid,
        after: Option<i32>,
    ) -> Result<CardsResponse, Error> {
        let path = taste::paths::with_id(taste::paths::CARDS, id);
        Self::json(self.get_with_query(
            access,
            &path,
            &[
                ("after", after.map(|v| Cow::Owned(v.to_string()))),
                ("limit", Some(Cow::Borrowed("50"))),
            ],
        )?)
        .await
    }
    /// Reads one page of the caller's answers.
    pub async fn taste_answers(
        &self,
        access: &str,
        id: Uuid,
        after: Option<Uuid>,
    ) -> Result<AnswersResponse, Error> {
        let path = taste::paths::with_id(taste::paths::ANSWERS, id);
        Self::json(self.get_with_query(
            access,
            &path,
            &[
                ("after", after.map(|v| Cow::Owned(v.to_string()))),
                ("limit", Some(Cow::Borrowed("50"))),
            ],
        )?)
        .await
    }
    /// Saves one batch of answers.
    pub async fn taste_save_answers(
        &self,
        access: &str,
        id: Uuid,
        body: &AnswersRequest,
    ) -> Result<SaveAnswersResponse, Error> {
        Self::json(
            self.request(
                Method::PUT,
                &taste::paths::with_id(taste::paths::ANSWERS, id),
            )?
            .bearer_auth(access)
            .json(body),
        )
        .await
    }
    /// Reads the current introduction.
    pub async fn taste_introduction(&self, access: &str) -> Result<IntroductionResponse, Error> {
        Self::json(
            self.request(Method::GET, taste::paths::INTRODUCTION)?
                .bearer_auth(access),
        )
        .await
    }
    /// Replies to an introduction.
    pub async fn taste_reply(
        &self,
        access: &str,
        id: Uuid,
        body: &ReplyRequest,
    ) -> Result<ReplyResponse, Error> {
        Self::json(
            self.request(Method::PUT, &taste::paths::with_id(taste::paths::REPLY, id))?
                .bearer_auth(access)
                .json(body),
        )
        .await
    }
    /// Reports an introduction.
    pub async fn taste_report(
        &self,
        access: &str,
        id: Uuid,
        body: &ReportRequest,
    ) -> Result<(), Error> {
        let response = Self::send(
            self.request(
                Method::POST,
                &taste::paths::with_id(taste::paths::REPORT, id),
            )?
            .bearer_auth(access)
            .json(body),
        )
        .await?;
        if response.status() != StatusCode::NO_CONTENT {
            return Err(Error::Decode);
        }
        Ok(())
    }
    /// Waits for one of the two places for a picture download. Take it before reading the
    /// access token, which could be outdated after the wait.
    pub async fn picture_place(&self) -> Result<PicturePlace, Error> {
        let permit = self.image_limit.clone().acquire_owned().await;
        permit.map(PicturePlace).map_err(|_| Error::Transport)
    }
    /// Downloads a bounded JPEG or WebP picture using the separate image client.
    pub async fn taste_picture(
        &self,
        _place: &PicturePlace,
        access: &str,
        hash: &str,
    ) -> Result<Vec<u8>, Error> {
        if hash.len() != 64
            || !hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(Error::Decode);
        }
        let url = self
            .base_url
            .join(&taste::paths::picture(hash))
            .map_err(|_| Error::Transport)?;
        let mut response = Self::send(self.image_http.get(url).bearer_auth(access)).await?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Transport)? {
            if bytes.len() + chunk.len() > 300 * 1024 {
                return Err(Error::Decode);
            }
            bytes.extend_from_slice(&chunk);
        }
        if !(bytes.starts_with(&[0xff, 0xd8, 0xff])
            || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")))
        {
            return Err(Error::Decode);
        }
        Ok(bytes)
    }
}

/// Computes the SHA-256 name used by a card picture.
#[allow(deprecated)]
pub fn picture_hash(bytes: &[u8]) -> String {
    let suite = rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256;
    let rustls::SupportedCipherSuite::Tls13(suite) = suite else {
        return String::new();
    };
    suite
        .common
        .hash_provider
        .hash(bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

//! Private, bounded update announcement checks (ADR-074).
use reqwest::{Client, Url};
use serde::Deserialize;
use std::{collections::HashMap, time::Duration};

const LIMIT: usize = 16 * 1024;
const TYPES: [&str; 3] = ["arm64-v8a", "armeabi-v7a", "x86_64"];

/// A failed update check, with no server details.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckError;

/// A validated announcement.
#[derive(Debug)]
pub struct Announcement {
    offer: Option<CheckedDetails>,
}

#[derive(Debug, Deserialize)]
struct RawAnnouncement {
    format: u32,
    offer: serde_json::Value,
}

#[derive(Debug)]
struct CheckedDetails {
    version: String,
    build: u16,
    min_sdk: u8,
    news: Vec<String>,
    universal: File,
    files: HashMap<String, File>,
}

#[derive(Debug, Deserialize)]
struct Details {
    version: String,
    build: u16,
    min_sdk: u8,
    news: Vec<String>,
    files: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct File {
    name: String,
    size: u64,
    sha256: String,
}

/// The result of comparing a validated announcement with this installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    /// No higher build is offered.
    NothingNewer,
    /// The higher build needs a newer Android version.
    AndroidTooOld,
    /// A compatible build is available.
    Offer(Offer),
}

/// Details needed to present and download an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// Release version.
    pub version: String,
    /// Android build number.
    pub build: u16,
    /// Plain-text release notes.
    pub news: Vec<String>,
    /// Release file name.
    pub name: String,
    /// File size in bytes.
    pub size: u64,
    /// Lowercase SHA-256 digest.
    pub sha256: String,
    /// Path to append to the configured release prefix.
    pub download_path: String,
}

fn version_ok(version: &str) -> bool {
    if version.len() > 32 {
        return false;
    }
    let (base, suffix) = version
        .split_once('-')
        .map_or((version, None), |(a, b)| (a, Some(b)));
    let parts: Vec<_> = base.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && suffix.is_none_or(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        })
}

fn details(value: &serde_json::Value) -> Result<Option<CheckedDetails>, CheckError> {
    if value.is_null() {
        return Ok(None);
    }
    let data: Details = serde_json::from_value(value.clone()).map_err(|_| CheckError)?;
    if !version_ok(&data.version)
        || !(1..=999).contains(&data.build)
        || !(24..=99).contains(&data.min_sdk)
        || data.news.len() > 2
        || data.news.iter().any(|line| {
            !(1..=120).contains(&line.chars().count())
                || line.chars().any(|c| {
                    c.is_control()
                        || ('\u{202a}'..='\u{202e}').contains(&c)
                        || ('\u{2066}'..='\u{2069}').contains(&c)
                })
        })
        || !data.files.contains_key("universal")
    {
        return Err(CheckError);
    }
    let mut files = HashMap::new();
    for kind in ["universal"].into_iter().chain(TYPES) {
        if let Some(value) = data.files.get(kind) {
            let file: File = serde_json::from_value(value.clone()).map_err(|_| CheckError)?;
            let suffix = if kind == "universal" {
                String::new()
            } else {
                format!("-{kind}")
            };
            if file.name != format!("relay-v{}-android{suffix}.apk", data.version)
                || !(1..=314_572_800).contains(&file.size)
                || file.sha256.len() != 64
                || !file
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(CheckError);
            }
            files.insert(kind.to_owned(), file);
        }
    }
    let universal = files.remove("universal").ok_or(CheckError)?;
    Ok(Some(CheckedDetails {
        version: data.version,
        build: data.build,
        min_sdk: data.min_sdk,
        news: data.news,
        universal,
        files,
    }))
}

fn parse_announcement(body: &[u8]) -> Result<Announcement, CheckError> {
    if body.len() > LIMIT {
        return Err(CheckError);
    }
    let announcement: RawAnnouncement = serde_json::from_slice(body).map_err(|_| CheckError)?;
    if announcement.format != 1 {
        return Err(CheckError);
    }
    Ok(Announcement {
        offer: details(&announcement.offer)?,
    })
}

/// Fetch and validate the announcement without sending account or device data.
pub async fn check(address: &str) -> Result<Announcement, CheckError> {
    let client = client(Duration::from_secs(10), None)?;
    fetch(address, &client).await
}

fn client(timeout: Duration, roots: Option<rustls::RootCertStore>) -> Result<Client, CheckError> {
    let tls = match roots {
        Some(roots) => {
            crate::ensure_rustls_provider();
            rustls::ClientConfig::builder()
                .with_root_certificates(roots)
                .with_no_client_auth()
        }
        None => rustls::ClientConfig::clone(&crate::tls_config()),
    };
    Client::builder()
        .timeout(timeout)
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .use_preconfigured_tls(tls)
        .build()
        .map_err(|_| CheckError)
}

async fn fetch(address: &str, client: &Client) -> Result<Announcement, CheckError> {
    let authority = address
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default())
        .ok_or(CheckError)?;
    let url = Url::parse(address).map_err(|_| CheckError)?;
    if authority.contains('@')
        || url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(CheckError);
    }
    let mut response = client.get(url).send().await.map_err(|_| CheckError)?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(CheckError);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| CheckError)? {
        if chunk.len() > LIMIT - body.len() {
            return Err(CheckError);
        }
        body.extend_from_slice(&chunk);
    }
    parse_announcement(&body)
}

/// Select the first supported file for a higher build, or the universal file.
pub fn select(announcement: &Announcement, installed: u32, sdk: u32, types: &[String]) -> Update {
    let Some(data) = &announcement.offer else {
        return Update::NothingNewer;
    };
    if u32::from(data.build) <= installed {
        return Update::NothingNewer;
    }
    if u32::from(data.min_sdk) > sdk {
        return Update::AndroidTooOld;
    }
    let file = types
        .iter()
        .filter(|kind| TYPES.contains(&kind.as_str()))
        .find_map(|kind| data.files.get(kind))
        .unwrap_or(&data.universal);
    Update::Offer(Offer {
        version: data.version.clone(),
        build: data.build,
        news: data.news.clone(),
        name: file.name.clone(),
        size: file.size,
        sha256: file.sha256.clone(),
        download_path: format!("v{}/{}", data.version, file.name),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
#[path = "update_tests.rs"]
mod tests;

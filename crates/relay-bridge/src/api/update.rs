//! Update checks that work before the engine is opened.
use flutter_rust_bridge::for_generated::futures::FutureExt;
use relay_core::update::{self, Update};
use std::{future::Future, panic::AssertUnwindSafe};

/// The outcome of checking for an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateResultKind {
    /// This build has no update address.
    Unavailable,
    /// There is no newer build.
    NothingNewer,
    /// A newer build needs a newer Android version.
    AndroidTooOld,
    /// An update is available.
    Offer,
    /// The announcement could not be checked.
    CouldNotCheck,
}

/// The outcome and, when available, the release to offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateResult {
    /// The result of the check.
    pub kind: UpdateResultKind,
    /// Present only when an update can be offered.
    pub offer: Option<UpdateOffer>,
}

impl UpdateResult {
    fn without_offer(kind: UpdateResultKind) -> Self {
        Self { kind, offer: None }
    }
}

/// A validated release file and its release notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateOffer {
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

async fn guard_async(future: impl Future<Output = UpdateResult>) -> UpdateResult {
    AssertUnwindSafe(future)
        .catch_unwind()
        .await
        .unwrap_or_else(|_| UpdateResult::without_offer(UpdateResultKind::CouldNotCheck))
}

/// Check for a newer Android build without an engine, database or session.
pub async fn check_for_update(
    address: String,
    installed: u32,
    sdk: u32,
    types: Vec<String>,
) -> UpdateResult {
    guard_async(async {
        if address.is_empty() {
            return UpdateResult::without_offer(UpdateResultKind::Unavailable);
        }
        match update::check(&address).await {
            Err(_) => UpdateResult::without_offer(UpdateResultKind::CouldNotCheck),
            Ok(announcement) => match update::select(&announcement, installed, sdk, &types) {
                Update::NothingNewer => UpdateResult::without_offer(UpdateResultKind::NothingNewer),
                Update::AndroidTooOld => {
                    UpdateResult::without_offer(UpdateResultKind::AndroidTooOld)
                }
                Update::Offer(offer) => UpdateResult {
                    kind: UpdateResultKind::Offer,
                    offer: Some(UpdateOffer {
                        version: offer.version,
                        build: offer.build,
                        news: offer.news,
                        name: offer.name,
                        size: offer.size,
                        sha256: offer.sha256,
                        download_path: offer.download_path,
                    }),
                },
            },
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn empty_address_needs_no_engine() {
        assert_eq!(
            check_for_update(String::new(), 1, 24, vec![]).await,
            UpdateResult::without_offer(UpdateResultKind::Unavailable)
        );
    }
}

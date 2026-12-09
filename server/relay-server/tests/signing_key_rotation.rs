#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Integration tests for SEC-007 signing key rotation (`TokenKeyring`).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use pasetors::{
    Public,
    keys::{AsymmetricKeyPair, Generate},
    paserk::FormatAsPaserk,
    token::UntrustedToken,
    version4::{PublicToken, V4},
};
use relay_domain::{DeviceId, SessionId, UserId};
use relay_server::modules::auth::{ACCESS_TOKEN_LIFETIME, AccessClaims, AuthError, TokenKeyring};
use serde_json::{Value, json};
use time::OffsetDateTime;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempKeyFile {
    path: PathBuf,
}

impl TempKeyFile {
    fn new(label: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "relay-sec7-{label}-{}-{id}.json",
            std::process::id()
        ));
        Self { path }
    }

    fn write_json(&self, value: &Value) {
        fs::write(&self.path, value.to_string()).unwrap();
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempKeyFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn sample_claims(now: OffsetDateTime) -> AccessClaims {
    AccessClaims {
        user_id: UserId("00000000-0000-0000-0000-000000000001".parse().unwrap()),
        device_id: DeviceId("00000000-0000-0000-0000-000000000002".parse().unwrap()),
        session_id: SessionId("00000000-0000-0000-0000-000000000003".parse().unwrap()),
        issued_at: now,
        expires_at: now + ACCESS_TOKEN_LIFETIME,
    }
}

fn paserk_secret(pair: &AsymmetricKeyPair<V4>) -> String {
    let mut encoded = String::new();
    pair.secret.fmt(&mut encoded).unwrap();
    encoded
}

fn footer_kid(token: &str) -> String {
    let untrusted = UntrustedToken::<Public, V4>::try_from(token).unwrap();
    let footer: Value = serde_json::from_slice(untrusted.untrusted_footer()).unwrap();
    footer["kid"].as_str().unwrap().to_owned()
}

#[test]
fn signing_key_rotation_verifies_retained_kid_and_issues_active_kid() {
    let pair_a = AsymmetricKeyPair::<V4>::generate().unwrap();
    let pair_b = AsymmetricKeyPair::<V4>::generate().unwrap();
    let secret_a = paserk_secret(&pair_a);
    let secret_b = paserk_secret(&pair_b);
    let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    let claims = sample_claims(now);

    let file = TempKeyFile::new("rotate-overlap");
    file.write_json(&json!({
        "active_kid": "kid-a",
        "keys": [{"kid": "kid-a", "secret": secret_a}]
    }));
    let ring_a = TokenKeyring::from_file(file.path()).unwrap();
    let token_a = ring_a.issue(&claims).unwrap();
    assert_eq!(footer_kid(&token_a), "kid-a");

    // Step 1: add B as non-active while A stays active.
    file.write_json(&json!({
        "active_kid": "kid-a",
        "keys": [
            {"kid": "kid-a", "secret": secret_a},
            {"kid": "kid-b", "secret": secret_b}
        ]
    }));
    let ring_a_plus_b = TokenKeyring::from_file(file.path()).unwrap();
    assert_eq!(ring_a_plus_b.verify(&token_a, now).unwrap(), claims);

    // Step 2: switch active_kid to B while retaining A.
    file.write_json(&json!({
        "active_kid": "kid-b",
        "keys": [
            {"kid": "kid-a", "secret": secret_a},
            {"kid": "kid-b", "secret": secret_b}
        ]
    }));
    let rotated = TokenKeyring::from_file(file.path()).unwrap();
    assert_eq!(rotated.verify(&token_a, now).unwrap(), claims);

    let token_b = rotated.issue(&claims).unwrap();
    assert_eq!(footer_kid(&token_b), "kid-b");
    assert_eq!(rotated.verify(&token_b, now).unwrap(), claims);
}

#[test]
fn signing_key_rotation_rejects_tokens_after_old_kid_removed() {
    let pair_a = AsymmetricKeyPair::<V4>::generate().unwrap();
    let pair_b = AsymmetricKeyPair::<V4>::generate().unwrap();
    let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    let claims = sample_claims(now);

    let ring_a = TokenKeyring::new("kid-a".into(), vec![("kid-a".into(), pair_a.secret)]).unwrap();
    let token_a = ring_a.issue(&claims).unwrap();

    let ring_b_only =
        TokenKeyring::new("kid-b".into(), vec![("kid-b".into(), pair_b.secret)]).unwrap();
    assert!(matches!(
        ring_b_only.verify(&token_a, now),
        Err(AuthError::InvalidToken)
    ));

    let token_b = ring_b_only.issue(&claims).unwrap();
    assert_eq!(ring_b_only.verify(&token_b, now).unwrap(), claims);
}

#[test]
fn signing_key_rotation_rejects_unknown_footer_kid() {
    let pair_a = AsymmetricKeyPair::<V4>::generate().unwrap();
    let pair_other = AsymmetricKeyPair::<V4>::generate().unwrap();
    let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    let claims = sample_claims(now);

    let ring_a = TokenKeyring::new(
        "kid-a".into(),
        vec![("kid-a".into(), pair_a.secret.clone())],
    )
    .unwrap();

    // Token signed with another key and an unknown kid.
    let other_ring = TokenKeyring::new(
        "kid-unknown".into(),
        vec![("kid-unknown".into(), pair_other.secret)],
    )
    .unwrap();
    let unknown_token = other_ring.issue(&claims).unwrap();
    assert!(matches!(
        ring_a.verify(&unknown_token, now),
        Err(AuthError::InvalidToken)
    ));

    // Token signed with A's key material but claiming an unknown kid in the footer.
    let payload = serde_json::to_vec(&claims).unwrap();
    let unknown_footer = serde_json::to_vec(&json!({"kid": "kid-unknown"})).unwrap();
    let forged_footer_token =
        PublicToken::sign(&pair_a.secret, &payload, Some(&unknown_footer), None).unwrap();
    assert!(matches!(
        ring_a.verify(&forged_footer_token, now),
        Err(AuthError::InvalidToken)
    ));
}

#[test]
fn signing_key_rotation_refuses_key_file_with_missing_active_kid() {
    let pair_a = AsymmetricKeyPair::<V4>::generate().unwrap();
    let secret_a = paserk_secret(&pair_a);

    let file = TempKeyFile::new("missing-active");
    file.write_json(&json!({
        "active_kid": "kid-missing",
        "keys": [{"kid": "kid-a", "secret": secret_a}]
    }));
    assert!(matches!(
        TokenKeyring::from_file(file.path()),
        Err(AuthError::KeyConfig)
    ));
}

#[test]
fn signing_key_rotation_refuses_key_file_with_duplicate_kid() {
    let pair_a = AsymmetricKeyPair::<V4>::generate().unwrap();
    let pair_b = AsymmetricKeyPair::<V4>::generate().unwrap();
    let secret_a = paserk_secret(&pair_a);
    let secret_b = paserk_secret(&pair_b);

    let file = TempKeyFile::new("duplicate-kid");
    file.write_json(&json!({
        "active_kid": "kid-dup",
        "keys": [
            {"kid": "kid-dup", "secret": secret_a},
            {"kid": "kid-dup", "secret": secret_b}
        ]
    }));
    assert!(matches!(
        TokenKeyring::from_file(file.path()),
        Err(AuthError::KeyConfig)
    ));
}

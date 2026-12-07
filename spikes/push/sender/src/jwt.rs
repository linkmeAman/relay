//! Minimal RS256 (Google OAuth2) and ES256 (Apple APNs) JWT signing via `aws-lc-rs`.

use aws_lc_rs::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, RSA_PKCS1_SHA256, RsaKeyPair},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rustls_pki_types::{PrivateKeyDer, pem::PemObject};
use serde::Serialize;
use thiserror::Error;

/// Errors returned when loading PEM keys or signing JWT assertions.
#[derive(Debug, Error)]
pub enum JwtError {
    /// Failed to decode PEM bytes into a PKCS#8 private key.
    #[error("invalid PEM private key: {0}")]
    Pem(String),
    /// Key was not PKCS#8 (`.p8` and GCP service-account keys use PKCS#8).
    #[error("expected PKCS#8 private key")]
    ExpectedPkcs8,
    /// Key rejected by `aws-lc-rs`.
    #[error("rejected private key")]
    KeyRejected,
    /// Signing failed.
    #[error("JWT signing failed")]
    SigningFailed,
    /// Failed to serialize JWT header or claims.
    #[error("JWT JSON serialization failed: {0}")]
    Json(#[from] serde_json::Error),
}

fn parse_pkcs8_pem(pem_bytes: &[u8]) -> Result<Vec<u8>, JwtError> {
    let key = PrivateKeyDer::from_pem_slice(pem_bytes).map_err(|e| JwtError::Pem(e.to_string()))?;
    match key {
        PrivateKeyDer::Pkcs8(pkcs8) => Ok(pkcs8.secret_pkcs8_der().to_vec()),
        _ => Err(JwtError::ExpectedPkcs8),
    }
}

fn encode_signing_input<H: Serialize, C: Serialize>(
    header: &H,
    claims: &C,
) -> Result<String, JwtError> {
    let header_json = serde_json::to_vec(header)?;
    let claims_json = serde_json::to_vec(claims)?;
    Ok(format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header_json),
        URL_SAFE_NO_PAD.encode(claims_json)
    ))
}

/// Signs an Apple APNs provider JWT (`ES256`, `kid` in header, `iss` + `iat` in claims).
pub fn sign_apns_jwt(
    p8_pem: &[u8],
    key_id: &str,
    team_id: &str,
    issued_at_unix: i64,
) -> Result<String, JwtError> {
    #[derive(Serialize)]
    struct Header<'a> {
        alg: &'static str,
        kid: &'a str,
    }
    #[derive(Serialize)]
    struct Claims<'a> {
        iss: &'a str,
        iat: i64,
    }

    let pkcs8_der = parse_pkcs8_pem(p8_pem)?;
    let key_pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8_der)
        .map_err(|_| JwtError::KeyRejected)?;
    let signing_input = encode_signing_input(
        &Header {
            alg: "ES256",
            kid: key_id,
        },
        &Claims {
            iss: team_id,
            iat: issued_at_unix,
        },
    )?;

    let rng = SystemRandom::new();
    let sig = key_pair
        .sign(&rng, signing_input.as_bytes())
        .map_err(|_| JwtError::SigningFailed)?;

    Ok(format!(
        "{}.{}",
        signing_input,
        URL_SAFE_NO_PAD.encode(sig.as_ref())
    ))
}

/// Signs a Google OAuth2 service-account JWT assertion (`RS256`) for FCM HTTP v1.
pub fn sign_google_oauth_jwt(
    private_key_pem: &[u8],
    client_email: &str,
    audience_token_uri: &str,
    scope: &str,
    issued_at_unix: i64,
    expires_at_unix: i64,
) -> Result<String, JwtError> {
    #[derive(Serialize)]
    struct Header {
        alg: &'static str,
        typ: &'static str,
    }
    #[derive(Serialize)]
    struct Claims<'a> {
        iss: &'a str,
        scope: &'a str,
        aud: &'a str,
        iat: i64,
        exp: i64,
    }

    let pkcs8_der = parse_pkcs8_pem(private_key_pem)?;
    let key_pair = RsaKeyPair::from_pkcs8(&pkcs8_der).map_err(|_| JwtError::KeyRejected)?;
    let signing_input = encode_signing_input(
        &Header {
            alg: "RS256",
            typ: "JWT",
        },
        &Claims {
            iss: client_email,
            scope,
            aud: audience_token_uri,
            iat: issued_at_unix,
            exp: expires_at_unix,
        },
    )?;

    let rng = SystemRandom::new();
    let mut sig = vec![0u8; key_pair.public_modulus_len()];
    key_pair
        .sign(&RSA_PKCS1_SHA256, &rng, signing_input.as_bytes(), &mut sig)
        .map_err(|_| JwtError::SigningFailed)?;

    Ok(format!("{}.{}", signing_input, URL_SAFE_NO_PAD.encode(sig)))
}

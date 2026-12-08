use std::{collections::HashMap, path::Path};

use pasetors::{
    Public,
    keys::{AsymmetricPublicKey, AsymmetricSecretKey},
    token::UntrustedToken,
    version4::{PublicToken, V4},
};
use relay_domain::{DeviceId, SessionId, UserId};
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};

use super::AuthError;

pub const ACCESS_TOKEN_LIFETIME: Duration = Duration::minutes(15);
pub const ACCESS_TOKEN_LEEWAY: Duration = Duration::seconds(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessClaims {
    #[serde(rename = "sub")]
    pub user_id: UserId,
    #[serde(rename = "did")]
    pub device_id: DeviceId,
    #[serde(rename = "sid")]
    pub session_id: SessionId,
    #[serde(rename = "iat", with = "time::serde::rfc3339")]
    pub issued_at: OffsetDateTime,
    #[serde(rename = "exp", with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

#[derive(Serialize, Deserialize)]
struct Footer {
    kid: String,
}

#[derive(Deserialize)]
struct KeyFile {
    active_kid: String,
    keys: Vec<KeyFileEntry>,
}

#[derive(Deserialize)]
struct KeyFileEntry {
    kid: String,
    secret: String,
}

pub struct TokenKeyring {
    active_kid: String,
    keys: HashMap<String, (AsymmetricSecretKey<V4>, AsymmetricPublicKey<V4>)>,
}

impl TokenKeyring {
    pub fn new(
        active_kid: String,
        keys: Vec<(String, AsymmetricSecretKey<V4>)>,
    ) -> Result<Self, AuthError> {
        let mut ring = HashMap::new();
        for (kid, secret) in keys {
            let public =
                AsymmetricPublicKey::<V4>::try_from(&secret).map_err(|_| AuthError::KeyConfig)?;
            if kid.is_empty() || ring.insert(kid, (secret, public)).is_some() {
                return Err(AuthError::KeyConfig);
            }
        }
        if !ring.contains_key(&active_kid) {
            return Err(AuthError::KeyConfig);
        }
        Ok(Self {
            active_kid,
            keys: ring,
        })
    }

    pub fn from_paserk(active_kid: String, keys: &[(&str, &str)]) -> Result<Self, AuthError> {
        let keys = keys
            .iter()
            .map(|(kid, key)| {
                Ok((
                    (*kid).to_owned(),
                    AsymmetricSecretKey::<V4>::try_from(*key).map_err(|_| AuthError::KeyConfig)?,
                ))
            })
            .collect::<Result<Vec<_>, AuthError>>()?;
        Self::new(active_kid, keys)
    }

    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, AuthError> {
        let contents = std::fs::read(path).map_err(|_| AuthError::KeyConfig)?;
        let file: KeyFile = serde_json::from_slice(&contents).map_err(|_| AuthError::KeyConfig)?;
        let keys: Vec<_> = file
            .keys
            .iter()
            .map(|key| (key.kid.as_str(), key.secret.as_str()))
            .collect();
        Self::from_paserk(file.active_kid, &keys)
    }

    pub fn issue(&self, claims: &AccessClaims) -> Result<String, AuthError> {
        if claims.expires_at - claims.issued_at != ACCESS_TOKEN_LIFETIME {
            return Err(AuthError::InvalidToken);
        }
        let payload = serde_json::to_vec(claims).map_err(|_| AuthError::InvalidToken)?;
        let footer = serde_json::to_vec(&Footer {
            kid: self.active_kid.clone(),
        })
        .map_err(|_| AuthError::InvalidToken)?;
        let (secret, _) = self
            .keys
            .get(&self.active_kid)
            .ok_or(AuthError::InvalidToken)?;
        PublicToken::sign(secret, &payload, Some(&footer), None)
            .map_err(|_| AuthError::InvalidToken)
    }

    pub fn verify(&self, token: &str, now: OffsetDateTime) -> Result<AccessClaims, AuthError> {
        let token =
            UntrustedToken::<Public, V4>::try_from(token).map_err(|_| AuthError::InvalidToken)?;
        let footer: Footer = serde_json::from_slice(token.untrusted_footer())
            .map_err(|_| AuthError::InvalidToken)?;
        let (_, public) = self.keys.get(&footer.kid).ok_or(AuthError::InvalidToken)?;
        let token =
            PublicToken::verify(public, &token, None, None).map_err(|_| AuthError::InvalidToken)?;
        let claims: AccessClaims =
            serde_json::from_str(token.payload()).map_err(|_| AuthError::InvalidToken)?;
        if now - claims.expires_at > ACCESS_TOKEN_LEEWAY
            || claims.issued_at - now > ACCESS_TOKEN_LEEWAY
            || claims.expires_at - claims.issued_at != ACCESS_TOKEN_LIFETIME
        {
            return Err(AuthError::InvalidToken);
        }
        Ok(claims)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use pasetors::{
        keys::{AsymmetricKeyPair, Generate},
        paserk::FormatAsPaserk,
    };

    #[test]
    fn access_token_clock_leeway() {
        let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
        let ring = TokenKeyring::new("key".into(), vec![("key".into(), pair.secret)]).unwrap();
        let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let claims = AccessClaims {
            user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
            device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
            issued_at: now,
            expires_at: now + ACCESS_TOKEN_LIFETIME,
        };
        let token = ring.issue(&claims).unwrap();
        assert!(
            ring.verify(&token, claims.expires_at + Duration::seconds(29))
                .is_ok()
        );
        assert!(
            ring.verify(&token, claims.expires_at + Duration::seconds(31))
                .is_err()
        );
        assert!(ring.verify(&token, now - Duration::seconds(31)).is_err());
    }

    #[test]
    fn key_file_loading() {
        let pair = AsymmetricKeyPair::<V4>::generate().unwrap();
        let mut encoded = String::new();
        pair.secret.fmt(&mut encoded).unwrap();
        let path = std::env::temp_dir().join(format!(
            "relay-keys-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert!(matches!(
            TokenKeyring::from_file(&path),
            Err(AuthError::KeyConfig)
        ));
        std::fs::write(&path, "invalid secret json").unwrap();
        assert!(matches!(
            TokenKeyring::from_file(&path),
            Err(AuthError::KeyConfig)
        ));
        let mut json =
            serde_json::json!({"active_kid": "key", "keys": [{"kid": "key", "secret": encoded}]});
        std::fs::write(&path, json.to_string()).unwrap();
        assert!(TokenKeyring::from_file(&path).is_ok());
        json["active_kid"] = "missing".into();
        std::fs::write(&path, json.to_string()).unwrap();
        assert!(matches!(
            TokenKeyring::from_file(&path),
            Err(AuthError::KeyConfig)
        ));
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            AuthError::KeyConfig.to_string(),
            "invalid token key configuration"
        );
        assert!(matches!(
            TokenKeyring::from_paserk("bad".into(), &[("bad", "invalid")]),
            Err(AuthError::KeyConfig)
        ));
    }

    #[test]
    fn access_tokens_rotation_and_validation() {
        let old = AsymmetricKeyPair::<V4>::generate().unwrap();
        let new = AsymmetricKeyPair::<V4>::generate().unwrap();
        let mut encoded = String::new();
        old.secret.fmt(&mut encoded).unwrap();
        let old_ring = TokenKeyring::from_paserk("old".into(), &[("old", &encoded)]).unwrap();
        let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let claims = AccessClaims {
            user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
            device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
            issued_at: now,
            expires_at: now + ACCESS_TOKEN_LIFETIME,
        };
        let token = old_ring.issue(&claims).unwrap();
        let rotated = TokenKeyring::new(
            "new".into(),
            vec![("old".into(), old.secret), ("new".into(), new.secret)],
        )
        .unwrap();
        assert_eq!(rotated.verify(&token, now).unwrap(), claims);
        assert!(rotated.verify(&token, claims.expires_at).is_err());
        let mut tampered = token.clone().into_bytes();
        tampered[12] = if tampered[12] == b'A' { b'B' } else { b'A' };
        assert!(
            rotated
                .verify(&String::from_utf8(tampered).unwrap(), now)
                .is_err()
        );
        assert_eq!(
            rotated
                .verify(&rotated.issue(&claims).unwrap(), now)
                .unwrap(),
            claims
        );
        assert!(rotated.verify(&token, now - Duration::seconds(1)).is_err());
        let mut invalid = claims.clone();
        invalid.expires_at += Duration::seconds(1);
        assert!(rotated.issue(&invalid).is_err());
        let other = AsymmetricKeyPair::<V4>::generate().unwrap();
        let wrong =
            TokenKeyring::new("other".into(), vec![("other".into(), other.secret)]).unwrap();
        assert!(wrong.verify(&token, now).is_err());
        assert!(TokenKeyring::new("missing".into(), vec![]).is_err());
        assert!(TokenKeyring::from_paserk("bad".into(), &[("bad", "invalid")]).is_err());
    }
}

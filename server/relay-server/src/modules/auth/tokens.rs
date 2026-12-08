use std::collections::HashMap;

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
            let public = AsymmetricPublicKey::<V4>::try_from(&secret)
                .map_err(|_| AuthError::InvalidToken)?;
            if kid.is_empty() || ring.insert(kid, (secret, public)).is_some() {
                return Err(AuthError::InvalidToken);
            }
        }
        if !ring.contains_key(&active_kid) {
            return Err(AuthError::InvalidToken);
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
                    AsymmetricSecretKey::<V4>::try_from(*key)
                        .map_err(|_| AuthError::InvalidToken)?,
                ))
            })
            .collect::<Result<Vec<_>, AuthError>>()?;
        Self::new(active_kid, keys)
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
        if claims.expires_at <= now
            || claims.issued_at > now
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

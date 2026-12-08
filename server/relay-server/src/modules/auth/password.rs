use super::AuthError;
use argon2::{
    Algorithm, Argon2, Params, Version,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};

pub fn validate_password(password: &str) -> Result<(), AuthError> {
    if (10..=128).contains(&password.chars().count()) {
        Ok(())
    } else {
        Err(AuthError::PasswordPolicy)
    }
}

pub fn hash_password(password: &str) -> Result<String, AuthError> {
    let params = Params::new(19456, 2, 1, None).map_err(|_| AuthError::PasswordHash)?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|_| AuthError::PasswordHash)
}

pub fn verify_password(password: &str, hash: &str) -> Result<bool, AuthError> {
    let hash = PasswordHash::new(hash).map_err(|_| AuthError::PasswordHash)?;
    match Argon2::default().verify_password(password.as_bytes(), &hash) {
        Ok(()) => Ok(true),
        Err(argon2::password_hash::Error::PasswordInvalid) => Ok(false),
        Err(_) => Err(AuthError::PasswordHash),
    }
}

pub async fn hash_password_blocking(password: String) -> Result<String, AuthError> {
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|_| AuthError::PasswordHash)?
}

pub async fn verify_password_blocking(password: String, hash: String) -> Result<bool, AuthError> {
    tokio::task::spawn_blocking(move || verify_password(&password, &hash))
        .await
        .map_err(|_| AuthError::PasswordHash)?
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn password_hashing_and_policy() {
        assert!(validate_password(&"é".repeat(10)).is_ok());
        assert!(validate_password(&"x".repeat(128)).is_ok());
        assert!(validate_password(&"x".repeat(9)).is_err());
        assert!(validate_password(&"x".repeat(129)).is_err());
        let hash = hash_password_blocking("a valid password".into())
            .await
            .unwrap();
        assert!(hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
        assert!(
            verify_password_blocking("a valid password".into(), hash.clone())
                .await
                .unwrap()
        );
        assert!(
            !verify_password_blocking("wrong password".into(), hash)
                .await
                .unwrap()
        );
    }
}

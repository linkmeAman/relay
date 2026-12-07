use std::net::SocketAddr;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("RELAY_BIND_ADDR is required")]
    MissingBindAddress,
    #[error("RELAY_BIND_ADDR must be a valid socket address")]
    InvalidBindAddress,
}

pub struct Config {
    pub bind_addr: SocketAddr,
}

impl Config {
    pub fn from_env(get: impl FnOnce(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let bind_addr = get("RELAY_BIND_ADDR")
            .ok_or(ConfigError::MissingBindAddress)?
            .parse()
            .map_err(|_| ConfigError::InvalidBindAddress)?;
        Ok(Self { bind_addr })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::Config;

    #[test]
    fn validates_bind_address() {
        assert!(Config::from_env(|_| None).is_err());
        assert!(Config::from_env(|_| Some("invalid".into())).is_err());
        assert_eq!(
            Config::from_env(|_| Some("127.0.0.1:8080".into()))
                .unwrap()
                .bind_addr
                .to_string(),
            "127.0.0.1:8080"
        );
    }
}

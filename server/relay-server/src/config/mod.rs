use std::{fmt, net::SocketAddr};

use sqlx::postgres::PgConnectOptions;

pub const DEFAULT_DB_MAX_CONNECTIONS: u32 = 10;
pub const MIN_DB_MAX_CONNECTIONS: u32 = 1;
pub const MAX_DB_MAX_CONNECTIONS: u32 = 200;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("RELAY_BIND_ADDR is required")]
    MissingBindAddress,
    #[error("RELAY_BIND_ADDR must be a valid socket address")]
    InvalidBindAddress,
    #[error("RELAY_DATABASE_URL is required")]
    MissingDatabaseUrl,
    #[error("RELAY_DATABASE_URL must be a valid PostgreSQL connection URL")]
    InvalidDatabaseUrl,
    #[error("RELAY_DB_MAX_CONNECTIONS must be an integer in 1..=200")]
    InvalidDbMaxConnections,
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

/// PostgreSQL configuration validated at startup (BE-047, OPS-024).
#[derive(Clone, PartialEq, Eq)]
pub struct DatabaseConfig {
    url: String,
    pub max_connections: u32,
}

impl DatabaseConfig {
    /// Parses and validates `RELAY_DATABASE_URL` (required) and `RELAY_DB_MAX_CONNECTIONS`
    /// (optional, defaults to 10, valid range `1..=200`).
    pub fn from_env(mut get: impl FnMut(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let url = get("RELAY_DATABASE_URL")
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .ok_or(ConfigError::MissingDatabaseUrl)?;
        url.parse::<PgConnectOptions>()
            .map_err(|_| ConfigError::InvalidDatabaseUrl)?;

        let max_connections = match get("RELAY_DB_MAX_CONNECTIONS") {
            Some(raw) => {
                let parsed: u32 = raw
                    .trim()
                    .parse()
                    .map_err(|_| ConfigError::InvalidDbMaxConnections)?;
                if !(MIN_DB_MAX_CONNECTIONS..=MAX_DB_MAX_CONNECTIONS).contains(&parsed) {
                    return Err(ConfigError::InvalidDbMaxConnections);
                }
                parsed
            }
            None => DEFAULT_DB_MAX_CONNECTIONS,
        };

        Ok(Self {
            url,
            max_connections,
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }
}

impl fmt::Debug for DatabaseConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never emit connection URLs containing credentials into logs or debug output (SEC-001).
        f.debug_struct("DatabaseConfig")
            .field("url", &"<redacted>")
            .field("max_connections", &self.max_connections)
            .finish()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{Config, ConfigError, DEFAULT_DB_MAX_CONNECTIONS, DatabaseConfig};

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

    #[test]
    fn database_config_requires_valid_url_and_defaults_max_connections() {
        assert!(matches!(
            DatabaseConfig::from_env(|_| None),
            Err(ConfigError::MissingDatabaseUrl)
        ));
        assert!(matches!(
            DatabaseConfig::from_env(|key| match key {
                "RELAY_DATABASE_URL" => Some("   ".into()),
                _ => None,
            }),
            Err(ConfigError::MissingDatabaseUrl)
        ));
        assert!(matches!(
            DatabaseConfig::from_env(|key| match key {
                "RELAY_DATABASE_URL" => Some("not-a-postgres-url".into()),
                _ => None,
            }),
            Err(ConfigError::InvalidDatabaseUrl)
        ));

        let cfg = DatabaseConfig::from_env(|key| match key {
            "RELAY_DATABASE_URL" => Some("postgres://relay:secret@127.0.0.1:5432/relay".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(cfg.url(), "postgres://relay:secret@127.0.0.1:5432/relay");
        assert_eq!(cfg.max_connections, DEFAULT_DB_MAX_CONNECTIONS);
        assert!(!format!("{cfg:?}").contains("secret"));
    }

    #[test]
    fn database_config_validates_max_connections_bounds() {
        for invalid in ["0", "201", "-1", "abc", ""] {
            let err = DatabaseConfig::from_env(|key| match key {
                "RELAY_DATABASE_URL" => Some("postgres://relay:secret@127.0.0.1:5432/relay".into()),
                "RELAY_DB_MAX_CONNECTIONS" => Some(invalid.into()),
                _ => None,
            })
            .unwrap_err();
            assert!(
                matches!(err, ConfigError::InvalidDbMaxConnections),
                "expected InvalidDbMaxConnections for {invalid:?}, got {err:?}"
            );
        }

        for valid in [1_u32, 10, 200] {
            let cfg = DatabaseConfig::from_env(|key| match key {
                "RELAY_DATABASE_URL" => Some("postgres://relay:secret@127.0.0.1:5432/relay".into()),
                "RELAY_DB_MAX_CONNECTIONS" => Some(valid.to_string()),
                _ => None,
            })
            .unwrap();
            assert_eq!(cfg.max_connections, valid);
        }
    }
}

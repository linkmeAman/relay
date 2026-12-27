use std::{fmt, net::SocketAddr};

use sqlx::postgres::PgConnectOptions;

mod matching;
pub use matching::MatchingAccess;

pub const DEFAULT_DB_MAX_CONNECTIONS: u32 = 10;
pub const MIN_DB_MAX_CONNECTIONS: u32 = 1;
pub const MAX_DB_MAX_CONNECTIONS: u32 = 200;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("RELAY_BIND_ADDR is required")]
    MissingBindAddress,
    #[error("RELAY_BIND_ADDR must be a valid socket address")]
    InvalidBindAddress,
    #[error("RELAY_METRICS_ADDR must be a valid socket address")]
    InvalidMetricsAddress,
    #[error("RELAY_MATCHING requires RELAY_CONTACT_STOPS to be enabled")]
    MatchingRequiresContactStops,
    #[error("RELAY_CONTACT_STOPS must be true or false")]
    InvalidContactStops,
    #[error("RELAY_DELETION_ON_OWNER_ONLY_SERVER must be true or false")]
    InvalidDeletionSetting,
    #[error("{0} is invalid")]
    InvalidMatchingConfig(&'static str),
    #[error("RELAY_DATABASE_URL is required")]
    MissingDatabaseUrl,
    #[error("RELAY_DATABASE_URL must be a valid PostgreSQL connection URL")]
    InvalidDatabaseUrl,
    #[error("RELAY_DB_MAX_CONNECTIONS must be an integer in 1..=200")]
    InvalidDbMaxConnections,
    #[error("{0} is required")]
    MissingAuthConfig(&'static str),
    #[error("{0} is invalid")]
    InvalidAuthConfig(&'static str),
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

/// Controls whether new contact blocks may be created.
pub fn contact_stops_enabled(
    get: impl FnOnce(&str) -> Option<String>,
) -> Result<bool, ConfigError> {
    match get("RELAY_CONTACT_STOPS").as_deref() {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(ConfigError::InvalidContactStops),
    }
}

pub fn validate_matching_contact_stops(
    matching: bool,
    contact_stops: bool,
) -> Result<(), ConfigError> {
    if matching && !contact_stops {
        return Err(ConfigError::MatchingRequiresContactStops);
    }
    Ok(())
}

/// Allows deletion only on a private server whose owner is its sole user.
pub fn deletion_enabled(get: impl FnOnce(&str) -> Option<String>) -> Result<bool, ConfigError> {
    match get("RELAY_DELETION_ON_OWNER_ONLY_SERVER").as_deref() {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(ConfigError::InvalidDeletionSetting),
    }
}

/// Optional internal Prometheus `/metrics` listener configuration (`OPS-017`, `BE-047`, `ADR-028`).
///
/// Leaving `RELAY_METRICS_ADDR` unset is permitted only for local development and tests;
/// deployments must bind it to loopback or an internal monitoring network interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetricsConfig {
    pub addr: Option<SocketAddr>,
}

impl MetricsConfig {
    /// Parses and validates `RELAY_METRICS_ADDR` if present.
    pub fn from_env(mut get: impl FnMut(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let addr = match get("RELAY_METRICS_ADDR") {
            Some(raw) => Some(
                raw.trim()
                    .parse::<SocketAddr>()
                    .map_err(|_| ConfigError::InvalidMetricsAddress)?,
            ),
            None => None,
        };
        Ok(Self { addr })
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

#[derive(Clone, PartialEq, Eq)]
pub struct AuthConfig {
    pub public_base_url: String,
    pub smtp_url: String,
    pub smtp_from: String,
    pub token_keys_file: String,
}

impl AuthConfig {
    pub fn from_env(mut get: impl FnMut(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let mut required = |name| {
            get(name)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .ok_or(ConfigError::MissingAuthConfig(name))
        };
        let public_base_url = required("RELAY_PUBLIC_BASE_URL")?;
        let uri = public_base_url
            .parse::<axum::http::Uri>()
            .map_err(|_| ConfigError::InvalidAuthConfig("RELAY_PUBLIC_BASE_URL"))?;
        if !matches!(uri.scheme_str(), Some("http" | "https")) || uri.host().is_none() {
            return Err(ConfigError::InvalidAuthConfig("RELAY_PUBLIC_BASE_URL"));
        }
        let smtp_url = required("RELAY_SMTP_URL")?;
        let smtp_from = required("RELAY_SMTP_FROM")?;
        smtp_from
            .parse::<lettre::message::Mailbox>()
            .map_err(|_| ConfigError::InvalidAuthConfig("RELAY_SMTP_FROM"))?;
        let token_keys_file = required("RELAY_TOKEN_KEYS_FILE")?;
        Ok(Self {
            public_base_url: public_base_url.trim_end_matches('/').to_owned(),
            smtp_url,
            smtp_from,
            token_keys_file,
        })
    }
}

impl fmt::Debug for AuthConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthConfig")
            .field("public_base_url", &"<redacted>")
            .field("smtp_url", &"<redacted>")
            .field("smtp_from", &self.smtp_from)
            .field("token_keys_file", &self.token_keys_file)
            .finish()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{
        AuthConfig, Config, ConfigError, DEFAULT_DB_MAX_CONNECTIONS, DatabaseConfig, MetricsConfig,
    };

    #[test]
    fn contact_stops_setting_is_strict_and_defaults_off() {
        assert!(!super::contact_stops_enabled(|_| None).unwrap());
        assert!(!super::contact_stops_enabled(|_| Some("false".into())).unwrap());
        assert!(super::contact_stops_enabled(|_| Some("true".into())).unwrap());
        for invalid in ["", "1", "TRUE", " true "] {
            assert!(super::contact_stops_enabled(|_| Some(invalid.into())).is_err());
        }
    }

    #[test]
    fn matching_requires_contact_stops() {
        for matching in [false, true] {
            for stops in [false, true] {
                let result = super::validate_matching_contact_stops(matching, stops);
                assert_eq!(result.is_err(), matching && !stops);
                if let Err(error) = result {
                    assert_eq!(
                        error.to_string(),
                        "RELAY_MATCHING requires RELAY_CONTACT_STOPS to be enabled"
                    );
                }
            }
        }
    }

    #[test]
    fn deletion_setting_is_strict_and_defaults_off() {
        assert!(!super::deletion_enabled(|_| None).unwrap());
        assert!(!super::deletion_enabled(|_| Some("false".into())).unwrap());
        assert!(super::deletion_enabled(|_| Some("true".into())).unwrap());
        for invalid in ["", "1", "TRUE", " true "] {
            assert!(super::deletion_enabled(|_| Some(invalid.into())).is_err());
        }
    }

    #[test]
    fn auth_config_validates_and_redacts() {
        let values = [
            ("RELAY_PUBLIC_BASE_URL", "https://relay.example/"),
            ("RELAY_SMTP_URL", "smtp://user:secret@localhost:1025"),
            ("RELAY_SMTP_FROM", "Relay <no-reply@localhost>"),
            ("RELAY_TOKEN_KEYS_FILE", "/tmp/keys.json"),
        ];
        let get = |key: &str| {
            values
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, v)| (*v).to_owned())
        };
        let cfg = AuthConfig::from_env(get).unwrap();
        assert_eq!(cfg.public_base_url, "https://relay.example");
        assert!(!format!("{cfg:?}").contains("secret"));
        for (missing, _) in values {
            let err = AuthConfig::from_env(|key| if key == missing { None } else { get(key) })
                .unwrap_err();
            assert!(err.to_string().contains(missing));
        }
        for invalid in [
            "not a url",
            "ftp://example.com",
            "https://",
            "https://exa mple.com",
        ] {
            assert!(
                AuthConfig::from_env(|key| if key == "RELAY_PUBLIC_BASE_URL" {
                    Some(invalid.into())
                } else {
                    get(key)
                })
                .is_err()
            );
        }
        assert!(
            AuthConfig::from_env(|key| if key == "RELAY_SMTP_FROM" {
                Some("not a mailbox".into())
            } else {
                get(key)
            })
            .is_err()
        );
    }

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
    fn validates_metrics_address() {
        assert_eq!(MetricsConfig::from_env(|_| None).unwrap().addr, None);
        assert_eq!(
            MetricsConfig::from_env(|_| Some(" 127.0.0.1:9090 ".into()))
                .unwrap()
                .addr
                .map(|a| a.to_string())
                .as_deref(),
            Some("127.0.0.1:9090")
        );
        for invalid in ["", "   ", "invalid", "localhost:9090", "127.0.0.1"] {
            assert!(matches!(
                MetricsConfig::from_env(|_| Some(invalid.into())),
                Err(ConfigError::InvalidMetricsAddress)
            ));
        }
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

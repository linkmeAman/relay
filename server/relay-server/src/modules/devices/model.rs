//! Devices module value types and device-limit policy.

use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

use super::error::DevicesError;

/// Why a caller may not act, as seen by one authorization statement (`SEC-014`, `SEC-037`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InactiveCause {
    DeviceRevoked,
    /// Also given when the deleted user's device row is revoked or gone.
    UserDeleted,
    /// No such user, or the device does not exist or belongs to someone else.
    UnknownDevice,
}

/// Supported client device platforms matching `devices.platform` CHECK (`'android'`, `'ios'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Android,
    Ios,
}

impl Platform {
    /// Returns the lowercase wire/database representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Android => "android",
            Self::Ios => "ios",
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Platform {
    type Err = DevicesError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "android" => Ok(Self::Android),
            "ios" => Ok(Self::Ios),
            _ => Err(DevicesError::UnknownPlatform),
        }
    }
}

const MAX_DEVICE_NAME_CHARS: usize = 64;

/// Validated, optional user-visible device label (1..=64 scalar chars, no control chars).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct DeviceName(String);

impl DeviceName {
    /// Parses an optional device name: trims surrounding whitespace, maps empty to `None`,
    /// rejects control characters and lengths above 64 Unicode scalar values.
    pub fn parse(raw: Option<&str>) -> Result<Option<Self>, DevicesError> {
        let Some(value) = raw else {
            return Ok(None);
        };
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        if trimmed.chars().any(char::is_control) {
            return Err(DevicesError::InvalidName);
        }
        if trimmed.chars().count() > MAX_DEVICE_NAME_CHARS {
            return Err(DevicesError::InvalidName);
        }
        Ok(Some(Self(trimmed.to_owned())))
    }

    /// Returns the validated device name slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Enforces the maximum active devices limit (`relay_protocol::limits::MAX_ACTIVE_DEVICES`).
pub fn ensure_below_device_limit(active_devices: usize) -> Result<(), DevicesError> {
    if active_devices >= relay_protocol::limits::MAX_ACTIVE_DEVICES {
        return Err(DevicesError::LimitReached);
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    #[test]
    fn platform_round_trips_serde_and_from_str() {
        for (platform, wire) in [(Platform::Android, "android"), (Platform::Ios, "ios")] {
            assert_eq!(platform.as_str(), wire);
            assert_eq!(platform.to_string(), wire);
            assert_eq!(wire.parse::<Platform>().unwrap(), platform);
            assert_eq!(serde_json::to_value(platform).unwrap(), json!(wire));
            assert_eq!(
                serde_json::from_value::<Platform>(json!(wire)).unwrap(),
                platform
            );
        }
    }

    #[test]
    fn platform_rejects_unknown_and_wrong_case() {
        for invalid in ["Android", "IOS", "iOS", "android ", "web", ""] {
            assert_eq!(
                invalid.parse::<Platform>(),
                Err(DevicesError::UnknownPlatform)
            );
            assert!(serde_json::from_value::<Platform>(json!(invalid)).is_err());
        }
    }

    #[test]
    fn device_name_none_and_whitespace_become_none() {
        assert_eq!(DeviceName::parse(None).unwrap(), None);
        assert_eq!(DeviceName::parse(Some("")).unwrap(), None);
        assert_eq!(DeviceName::parse(Some("  ")).unwrap(), None);
        assert_eq!(DeviceName::parse(Some(" \t\n ")).unwrap(), None);
    }

    #[test]
    fn device_name_trims_and_checks_char_boundaries() {
        let trimmed = DeviceName::parse(Some("  Pixel 9 Pro  ")).unwrap().unwrap();
        assert_eq!(trimmed.as_str(), "Pixel 9 Pro");
        assert_eq!(
            serde_json::to_value(&trimmed).unwrap(),
            json!("Pixel 9 Pro")
        );

        let exact_64 = "a".repeat(64);
        assert_eq!(
            DeviceName::parse(Some(&exact_64))
                .unwrap()
                .unwrap()
                .as_str(),
            exact_64
        );

        let over_64 = "a".repeat(65);
        assert_eq!(
            DeviceName::parse(Some(&over_64)),
            Err(DevicesError::InvalidName)
        );

        let multibyte_64 = "é".repeat(64);
        assert_eq!(
            DeviceName::parse(Some(&multibyte_64))
                .unwrap()
                .unwrap()
                .as_str(),
            multibyte_64
        );

        let multibyte_65 = "é".repeat(65);
        assert_eq!(
            DeviceName::parse(Some(&multibyte_65)),
            Err(DevicesError::InvalidName)
        );

        let emoji_64 = "📱".repeat(64);
        assert_eq!(
            DeviceName::parse(Some(&emoji_64))
                .unwrap()
                .unwrap()
                .as_str(),
            emoji_64
        );
    }

    #[test]
    fn device_name_rejects_control_chars_inside() {
        for bad in [
            "My\tPhone",
            "My\nPhone",
            "My\rPhone",
            "My\0Phone",
            "My\x7fPhone",
        ] {
            assert_eq!(DeviceName::parse(Some(bad)), Err(DevicesError::InvalidName));
        }
    }

    #[test]
    fn device_limit_enforces_boundary() {
        assert_eq!(ensure_below_device_limit(0), Ok(()));
        assert_eq!(ensure_below_device_limit(4), Ok(()));
        assert_eq!(
            ensure_below_device_limit(5),
            Err(DevicesError::LimitReached)
        );
        assert_eq!(
            ensure_below_device_limit(6),
            Err(DevicesError::LimitReached)
        );
    }

    #[test]
    fn error_messages_never_echo_input() {
        let secret_like = "untrusted_device_input_xyz";
        let err = DeviceName::parse(Some(&format!("bad\t{secret_like}"))).unwrap_err();
        assert_eq!(err, DevicesError::InvalidName);
        assert!(!err.to_string().contains(secret_like));

        let platform_err = secret_like.parse::<Platform>().unwrap_err();
        assert_eq!(platform_err, DevicesError::UnknownPlatform);
        assert!(!platform_err.to_string().contains(secret_like));
    }

    proptest! {
        #[test]
        fn any_valid_printable_name_without_surrounding_whitespace_parses_unchanged(
            chars in prop::collection::vec(
                any::<char>().prop_filter("non-control", |c| !c.is_control()),
                1..=64
            )
        ) {
            let candidate: String = chars.into_iter().collect();
            prop_assume!(!candidate.is_empty() && candidate == candidate.trim());
            let parsed = DeviceName::parse(Some(&candidate))
                .unwrap()
                .expect("non-empty trimmed valid name");
            prop_assert_eq!(parsed.as_str(), candidate.as_str());
        }
    }
}

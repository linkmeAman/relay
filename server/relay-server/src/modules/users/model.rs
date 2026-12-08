//! Validated value types for user handles, emails, and passwords.

use std::fmt;

use serde::Serialize;

use super::error::UsersError;

/// Validated lowercase user handle matching `^[a-z0-9_]{3,32}$`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct Handle(String);

impl Handle {
    /// Parses and ASCII-lowercases a user handle.
    pub fn parse(input: &str) -> Result<Self, UsersError> {
        if !(3..=32).contains(&input.len())
            || !input
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(UsersError::InvalidHandle);
        }
        Ok(Self(input.to_ascii_lowercase()))
    }

    /// Returns the normalized lowercase handle string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Validated user email address stored trimmed as given.
///
/// Redacted in `Debug` output and without `Display` or `Serialize` (SEC-001).
#[derive(Clone, PartialEq, Eq)]
pub struct Email(String);

impl Email {
    /// Trims surrounding whitespace and validates basic `local@domain` syntax.
    pub fn parse(input: &str) -> Result<Self, UsersError> {
        let trimmed = input.trim();
        if trimmed.len() > 254 || trimmed.chars().any(char::is_whitespace) {
            return Err(UsersError::InvalidEmail);
        }
        let Some((local, domain)) = trimmed.split_once('@') else {
            return Err(UsersError::InvalidEmail);
        };
        if local.is_empty()
            || domain.contains('@')
            || !domain.contains('.')
            || domain.starts_with('.')
            || domain.ends_with('.')
        {
            return Err(UsersError::InvalidEmail);
        }
        Ok(Self(trimmed.to_owned()))
    }

    /// Returns the trimmed email string as given.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the ASCII-lowercased email lookup key.
    pub fn normalized(&self) -> String {
        self.0.to_ascii_lowercase()
    }
}

impl fmt::Debug for Email {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Email(<redacted>)")
    }
}

/// Validated user password holding 10..=128 Unicode scalar values without trimming.
///
/// Redacted in `Debug` output and without `Display` or `Serialize` (SEC-001).
#[derive(Clone)]
pub struct Password(String);

impl Password {
    /// Validates password scalar length without trimming or composition rules.
    pub fn parse(input: &str) -> Result<Self, UsersError> {
        let scalar_count = input.chars().count();
        if scalar_count < 10 {
            return Err(UsersError::PasswordTooShort);
        }
        if scalar_count > 128 {
            return Err(UsersError::PasswordTooLong);
        }
        Ok(Self(input.to_owned()))
    }

    /// Exposes the raw password string for hashing or verification.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(<redacted>)")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn handle_boundaries_and_normalization() {
        assert_eq!(Handle::parse("ab"), Err(UsersError::InvalidHandle));
        assert_eq!(Handle::parse("abc").unwrap().as_str(), "abc");

        let max_len = "a".repeat(32);
        assert_eq!(Handle::parse(&max_len).unwrap().as_str(), max_len);

        let too_long = "a".repeat(33);
        assert_eq!(Handle::parse(&too_long), Err(UsersError::InvalidHandle));

        let mixed = Handle::parse("Alice_09").unwrap();
        assert_eq!(mixed.as_str(), "alice_09");
        assert_eq!(serde_json::to_string(&mixed).unwrap(), "\"alice_09\"");
    }

    #[test]
    fn handle_rejects_non_ascii_and_disallowed_chars() {
        for bad in [
            "", "alíce", "İbc", "🦀bc", "abc-def", "abc.def", " abc", "abc ",
        ] {
            assert_eq!(Handle::parse(bad), Err(UsersError::InvalidHandle), "{bad}");
        }
    }

    #[test]
    fn email_validation_and_normalization() {
        let email = Email::parse(" \t Alice.Bob+1@Example.COM \n ").unwrap();
        assert_eq!(email.as_str(), "Alice.Bob+1@Example.COM");
        assert_eq!(email.normalized(), "alice.bob+1@example.com");

        let non_ascii = Email::parse("Üser@Example.COM").unwrap();
        assert_eq!(non_ascii.as_str(), "Üser@Example.COM");
        assert_eq!(non_ascii.normalized(), "Üser@example.com");

        for bad in [
            "",
            "   ",
            "alice.example.com",
            "a@b@example.com",
            "@example.com",
            "alice@localhost",
            "alice@.example.com",
            "alice@example.com.",
            "alice@.",
            "al ice@example.com",
            "alice@exam ple.com",
            "alice@example.\tcom",
            "alice@example.\ncom",
        ] {
            assert_eq!(Email::parse(bad), Err(UsersError::InvalidEmail), "{bad}");
        }
    }

    #[test]
    fn email_byte_length_boundaries() {
        let suffix = "@example.com";
        let local_254 = "a".repeat(254 - suffix.len());
        let valid_254 = format!("  {local_254}{suffix}  ");
        assert_eq!(Email::parse(&valid_254).unwrap().as_str().len(), 254);

        let local_255 = "a".repeat(255 - suffix.len());
        let too_long_255 = format!("{local_255}{suffix}");
        assert_eq!(too_long_255.len(), 255);
        assert_eq!(Email::parse(&too_long_255), Err(UsersError::InvalidEmail));
    }

    #[test]
    fn password_scalar_boundaries_and_no_trimming() {
        assert!(matches!(
            Password::parse(&"a".repeat(9)),
            Err(UsersError::PasswordTooShort)
        ));
        let p10 = Password::parse(&"a".repeat(10)).unwrap();
        assert_eq!(p10.expose(), "aaaaaaaaaa");

        let p128 = Password::parse(&"a".repeat(128)).unwrap();
        assert_eq!(p128.expose().chars().count(), 128);

        assert!(matches!(
            Password::parse(&"a".repeat(129)),
            Err(UsersError::PasswordTooLong)
        ));

        // Multi-byte Unicode scalar count (not byte length).
        assert!(matches!(
            Password::parse(&"🦀".repeat(9)),
            Err(UsersError::PasswordTooShort)
        ));
        let emoji_10 = Password::parse(&"🦀".repeat(10)).unwrap();
        assert_eq!(emoji_10.expose().chars().count(), 10);

        let accented_128 = Password::parse(&"é".repeat(128)).unwrap();
        assert_eq!(accented_128.expose().chars().count(), 128);
        assert!(matches!(
            Password::parse(&"é".repeat(129)),
            Err(UsersError::PasswordTooLong)
        ));

        // Whitespace is preserved (no trimming) and no composition rules are enforced.
        assert!(matches!(
            Password::parse(&" ".repeat(9)),
            Err(UsersError::PasswordTooShort)
        ));
        let spaces_10 = Password::parse(&" ".repeat(10)).unwrap();
        assert_eq!(spaces_10.expose(), "          ");
    }

    #[test]
    fn debug_and_errors_redact_sensitive_inputs() {
        let email_secret = "SecretUser99@PrivateDomain.org";
        let email = Email::parse(email_secret).unwrap();
        let email_dbg = format!("{email:?}");
        assert_eq!(email_dbg, "Email(<redacted>)");
        assert!(!email_dbg.contains(email_secret));
        assert!(!email_dbg.contains("SecretUser99"));

        let password_secret = "correct-horse-battery-staple";
        let password = Password::parse(password_secret).unwrap();
        let password_dbg = format!("{password:?}");
        assert_eq!(password_dbg, "Password(<redacted>)");
        assert!(!password_dbg.contains(password_secret));
        assert!(!password_dbg.contains("horse"));

        let sentinel = "secret-bad-value!";
        for err in [
            Handle::parse(sentinel).unwrap_err(),
            Email::parse(sentinel).unwrap_err(),
            Password::parse("short_sec").unwrap_err(),
            Password::parse(&"x".repeat(129)).unwrap_err(),
        ] {
            let msg = err.to_string();
            assert!(!msg.contains(sentinel));
            assert!(!msg.contains("short_sec"));
        }
    }

    proptest! {
        #[test]
        fn valid_handles_parse_and_round_trip(s in "[a-z0-9_]{3,32}") {
            let handle = Handle::parse(&s).unwrap();
            prop_assert_eq!(handle.as_str(), s);
        }

        #[test]
        fn valid_passwords_parse_and_round_trip(
            chars in prop::collection::vec(any::<char>(), 10..=128)
        ) {
            let raw: String = chars.into_iter().collect();
            let password = Password::parse(&raw).unwrap();
            prop_assert_eq!(password.expose(), raw);
        }
    }
}

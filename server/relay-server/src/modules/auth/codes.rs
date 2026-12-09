//! Six-digit email codes (ADR-031 "Codes"). Digits come from the OS CSPRNG with
//! rejection sampling, so the distribution is uniform and no modulo bias exists.
//!
//! A code has no `Debug`, `Display` or `Error` path that carries its digits:
//! [`EmailCode::as_str`] is only for the email body, never for a log (SEC-001).

use rand::{TryRng, rngs::SysRng};

use super::AuthError;

/// Number of digits in an email code (ADR-031 "Codes").
pub const CODE_DIGITS: usize = 6;

/// Number of possible codes, `10^6` (ADR-031: at most 25 guesses per hour).
const CODE_SPACE: u32 = 1_000_000;

/// The largest multiple of [`CODE_SPACE`] that fits in 24 random bits. Values at
/// or above it are rejected and drawn again (rejection sampling, no bias).
const REJECTION_BOUND: u32 = 16_000_000;

/// One six-digit email code (`000000`–`999999`).
pub struct EmailCode(String);

impl EmailCode {
    /// Draws a uniform code from the operating system's CSPRNG.
    pub fn generate() -> Result<Self, AuthError> {
        loop {
            let mut bytes = [0; 3];
            SysRng
                .try_fill_bytes(&mut bytes)
                .map_err(|_| AuthError::Random)?;
            let value = u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]);
            if value < REJECTION_BOUND {
                return Ok(Self(format!("{:06}", value % CODE_SPACE)));
            }
        }
    }

    /// Parses a submitted code: exactly six ASCII digits, otherwise `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let digits = trimmed.len() == CODE_DIGITS && trimmed.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| Self(trimmed.to_owned()))
    }

    /// The digits, for the email body only. Never log or trace the result.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn codes_are_six_digits_and_vary() {
        let mut seen = HashSet::new();
        for _ in 0..64 {
            let code = EmailCode::generate().unwrap();
            let digits = code.as_str();
            assert_eq!(digits.len(), CODE_DIGITS);
            assert!(digits.bytes().all(|b| b.is_ascii_digit()));
            seen.insert(digits.to_owned());
        }
        assert!(seen.len() > 1);
    }

    #[test]
    fn parse_accepts_exactly_six_ascii_digits() {
        assert_eq!(EmailCode::parse("483920").unwrap().as_str(), "483920");
        assert_eq!(EmailCode::parse(" 004321 ").unwrap().as_str(), "004321");
        for rejected in ["", "12345", "1234567", "12345a", "٤٨٣٩٢٠", "-12345"] {
            assert!(EmailCode::parse(rejected).is_none(), "{rejected}");
        }
    }
}

use super::TasteError;
use sqlx::types::Uuid;

pub const CONSENT_VERSION: &str = "1";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AdultAnswer {
    Confirmed,
    Refused,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Profile {
    pub nickname: String,
    pub city: String,
    pub language: String,
    pub intent: String,
    pub humour_tags: Vec<String>,
}

impl std::fmt::Debug for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Profile([redacted])")
    }
}

impl Profile {
    pub fn validated(mut self) -> Result<Self, TasteError> {
        if self.nickname.chars().any(char::is_control) || self.city.chars().any(char::is_control) {
            return Err(TasteError::InvalidInput);
        }
        self.nickname = self.nickname.trim().to_owned();
        self.city = self.city.trim().to_owned();
        let valid_text = |s: &str, max| {
            (1..=max).contains(&s.chars().count())
                && !s.chars().any(|c| c.is_control() || is_hidden(c))
                && s.chars().any(is_visible)
        };
        if !valid_text(&self.nickname, 30)
            || !valid_text(&self.city, 60)
            || self.language.len() != 2
            || !self.language.bytes().all(|c| c.is_ascii_lowercase())
            || !["casual_talk", "friendship", "open"].contains(&self.intent.as_str())
            || self.humour_tags.len() > 3
            || self.humour_tags.iter().enumerate().any(|(i, tag)| {
                ![
                    "dry",
                    "absurd",
                    "wholesome",
                    "dark",
                    "puns",
                    "sarcastic",
                    "niche",
                ]
                .contains(&tag.as_str())
                    || self.humour_tags[..i].contains(tag)
            })
        {
            return Err(TasteError::InvalidInput);
        }
        Ok(self)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Membership {
    pub id: Uuid,
    pub profile: Profile,
    pub consent_version: String,
    pub introductions: bool,
    pub paused: bool,
    pub generation: i64,
}
impl std::fmt::Debug for Membership {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Membership([redacted])")
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct MembershipOverview {
    pub membership: Option<Membership>,
    pub newest: Option<Uuid>,
    pub refused: bool,
    pub answered: u32,
}

impl std::fmt::Debug for MembershipOverview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MembershipOverview([redacted])")
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum JoinOutcome {
    Refused,
    Stale { newest: Option<Uuid> },
    Joined(Membership),
}

impl std::fmt::Debug for AdultAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AdultAnswer([redacted])")
    }
}

impl std::fmt::Debug for JoinOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JoinOutcome([redacted])")
    }
}

/// Characters that change how other text looks or runs without showing themselves: never in a name.
fn is_hidden(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
        | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// False for spaces, joiners, selectors, combining marks and blank fillers: a name of only these shows nothing.
fn is_visible(c: char) -> bool {
    !(c.is_whitespace()
        || matches!(c, '\u{300}'..='\u{36f}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
            | '\u{200c}' | '\u{200d}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{ffa0}'
            | '\u{e0000}'..='\u{e0fff}'))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    fn profile() -> Profile {
        Profile {
            nickname: " name ".into(),
            city: " city ".into(),
            language: "en".into(),
            intent: "open".into(),
            humour_tags: vec!["dry".into()],
        }
    }
    #[test]
    fn validates_profile_without_disclosing_values() {
        let valid = profile().validated().unwrap();
        assert_eq!(valid.nickname, "name");
        assert_eq!(valid.city, "city");
        let mut inputs = Vec::new();
        let mut p = profile();
        p.nickname = "x".repeat(31);
        inputs.push(p);
        let mut p = profile();
        p.city = "x\ny".into();
        inputs.push(p);
        let mut p = profile();
        p.language = "EN".into();
        inputs.push(p);
        let mut p = profile();
        p.intent = "private".into();
        inputs.push(p);
        let mut p = profile();
        p.humour_tags = vec!["dry".into(), "dry".into()];
        inputs.push(p);
        for input in inputs {
            assert_eq!(input.validated().unwrap_err(), TasteError::InvalidInput);
        }
        assert!(!format!("{:?}", profile()).contains("name"));
    }
}

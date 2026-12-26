use std::fmt;

use relay_domain::UserId;

use super::ConfigError;

const OWN: &str = "RELAY_MATCHING_OWN_ACCOUNTS";
const TESTERS: &str = "RELAY_MATCHING_TESTERS";

/// The server's account-level Memes and round eligibility policy (ADR-069).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MatchingAccess {
    enabled: bool,
    own: Vec<UserId>,
    testers: Vec<UserId>,
}

impl MatchingAccess {
    pub fn from_env(mut get: impl FnMut(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let enabled = match get("RELAY_MATCHING").as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            Some(_) => return Err(ConfigError::InvalidMatchingConfig("RELAY_MATCHING")),
        };
        let own = parse_list(get(OWN), OWN)?;
        let testers = parse_list(get(TESTERS), TESTERS)?;
        if testers.len() > 5 {
            return Err(ConfigError::InvalidMatchingConfig(TESTERS));
        }
        if own.iter().any(|id| testers.contains(id)) || own.len() + testers.len() > 10 {
            return Err(ConfigError::InvalidMatchingConfig(
                "RELAY_MATCHING_OWN_ACCOUNTS and RELAY_MATCHING_TESTERS",
            ));
        }
        Ok(Self {
            enabled,
            own,
            testers,
        })
    }

    /// Whether the switch permits taste-data safety operations (ADR-069).
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn may_use_memes(&self, user: UserId) -> bool {
        self.enabled && (self.own.contains(&user) || self.testers.contains(&user))
    }

    /// ADR-069 requires legal advice and an owner-approved code change before tester rounds.
    pub fn may_join_round(&self, user: UserId) -> bool {
        self.enabled && self.own.contains(&user)
    }

    /// ADR-069 excludes testers from rounds until legal advice and an owner-approved change.
    pub fn round_accounts(&self) -> &[UserId] {
        if self.enabled { &self.own } else { &[] }
    }
}

fn parse_list(raw: Option<String>, setting: &'static str) -> Result<Vec<UserId>, ConfigError> {
    let mut ids = Vec::new();
    let raw = raw.unwrap_or_default();
    if raw.trim().is_empty() {
        return Ok(ids);
    }
    for item in raw.split(',') {
        let id = item
            .trim()
            .parse::<UserId>()
            .map_err(|_| ConfigError::InvalidMatchingConfig(setting))?;
        if ids.contains(&id) {
            return Err(ConfigError::InvalidMatchingConfig(setting));
        }
        ids.push(id);
    }
    Ok(ids)
}

impl fmt::Debug for MatchingAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MatchingAccess")
            .field("own_count", &self.own.len())
            .field("tester_count", &self.testers.len())
            .finish()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use uuid::Uuid;

    const A: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const B: &str = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
    const ZERO: &str = "00000000-0000-0000-0000-000000000000";

    fn config(
        enabled: Option<&str>,
        own: &str,
        testers: &str,
    ) -> Result<MatchingAccess, ConfigError> {
        MatchingAccess::from_env(|key| match key {
            "RELAY_MATCHING" => enabled.map(str::to_owned),
            OWN => Some(own.to_owned()),
            TESTERS => Some(testers.to_owned()),
            _ => None,
        })
    }

    fn id(raw: &str) -> UserId {
        raw.parse().unwrap()
    }

    #[test]
    fn access_defaults_off_and_rounds_only_take_own_accounts() {
        let default = MatchingAccess::from_env(|_| None).unwrap();
        assert!(!default.may_use_memes(id(A)));
        let empty = config(Some("true"), "  ", "").unwrap();
        assert!(!empty.may_use_memes(id(A)));
        assert!(empty.round_accounts().is_empty());
        let enabled = config(Some("true"), &format!(" {A}, {ZERO} "), B).unwrap();
        assert_eq!(enabled.round_accounts(), &[id(A), id(ZERO)]);
        assert!(enabled.may_use_memes(id(A)));
        assert!(enabled.may_join_round(id(A)));
        assert!(enabled.may_use_memes(id(ZERO)));
        assert!(enabled.may_join_round(id(ZERO)));
        assert!(enabled.may_use_memes(id(B)));
        assert!(!enabled.may_join_round(id(B)));
        let unlisted = id("cccccccc-cccc-cccc-cccc-cccccccccccc");
        assert!(!enabled.may_use_memes(unlisted));
        assert!(!enabled.may_join_round(unlisted));
        let disabled = config(Some("false"), A, B).unwrap();
        assert!(disabled.round_accounts().is_empty());
        for user in [id(A), id(B)] {
            assert!(!disabled.may_use_memes(user));
            assert!(!disabled.may_join_round(user));
        }
        let removed = config(Some("true"), "", "").unwrap();
        assert!(!removed.may_use_memes(id(A)));
        assert!(!removed.may_join_round(id(A)));
    }

    #[test]
    fn malformed_and_duplicate_values_are_rejected_without_disclosure() {
        for invalid in ["", "TRUE", " true ", "1"] {
            let err = config(Some(invalid), "", "").unwrap_err();
            assert!(err.to_string().contains("RELAY_MATCHING"));
        }
        for setting in [OWN, TESTERS] {
            for invalid in ["private-value", ",", " ", "not-a-uuid,"] {
                if invalid.trim().is_empty() {
                    continue;
                }
                let err = MatchingAccess::from_env(|key| (key == setting).then(|| invalid.into()))
                    .unwrap_err();
                assert!(err.to_string().contains(setting));
                assert!(!format!("{err} {err:?}").contains(invalid));
            }
            let duplicate = format!("{A},{}", A.to_uppercase());
            let err = MatchingAccess::from_env(|key| (key == setting).then(|| duplicate.clone()))
                .unwrap_err();
            assert!(err.to_string().contains(setting));
            assert!(!format!("{err} {err:?}").contains(A));
        }
        // Every spelling of one account is the same account; U+FFFD stands for a broken value.
        for same in [
            A.replace('-', ""),
            format!("{{{A}}}"),
            format!("urn:uuid:{A}"),
            format!("\u{2003}{A}\u{a0}"),
        ] {
            assert!(config(Some("true"), &format!("{A},{same}"), "").is_err());
            assert!(config(Some("true"), A, &same).is_err());
        }
        for malformed in [
            format!("{A};{B}"),
            format!("{A}\u{fffd}"),
            format!("{A},,{B}"),
        ] {
            assert!(config(Some("true"), &malformed, "").is_err());
        }
        let err = config(Some("true"), A, &A.to_uppercase()).unwrap_err();
        assert!(err.to_string().contains(OWN));
        assert!(err.to_string().contains(TESTERS));
        assert!(!format!("{err} {err:?}").contains(A));
        let debug = format!("{:?}", config(Some("true"), A, B).unwrap());
        assert!(debug.contains("own_count: 1"));
        assert!(debug.contains("tester_count: 1"));
        assert!(!debug.contains(A) && !debug.contains(B));
    }

    #[test]
    fn list_limits_are_enforced_at_the_boundary() {
        let ids: Vec<String> = (1..=11).map(|n| Uuid::from_u128(n).to_string()).collect();
        assert!(config(Some("true"), &ids[..5].join(","), &ids[5..10].join(",")).is_ok());
        let err = config(Some("true"), "", &ids[..6].join(",")).unwrap_err();
        assert!(err.to_string().contains(TESTERS));
        let err = config(Some("true"), &ids[..6].join(","), &ids[6..11].join(",")).unwrap_err();
        assert!(err.to_string().contains(OWN));
        assert!(err.to_string().contains(TESTERS));
        assert!(!format!("{err} {err:?}").contains(ids[0].as_str()));
    }
}

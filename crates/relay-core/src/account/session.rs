use relay_domain::{DeviceId, SessionId, UserId};
use relay_protocol::http::LoginResponse;
use std::{
    collections::VecDeque,
    fmt,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::Instant;

static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Monotonic process-wide session generation. Changes on every login, restore,
/// replacement, and sign-out, but never on a token rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SessionGeneration(u64);

impl SessionGeneration {
    pub(crate) fn next() -> Self {
        Self(NEXT_GENERATION.fetch_add(1, Ordering::Relaxed))
    }
}

/// Credential-free identity bound to one session generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionStamp {
    /// Identity associated with this session.
    pub identity: SessionIdentity,
    pub(crate) generation: SessionGeneration,
}

/// Internal runtime session state carried on the single identity watch stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionSnapshot {
    Active(SessionStamp),
    SignedOut { generation: SessionGeneration },
}

impl SessionSnapshot {
    pub(crate) fn active(self) -> Option<SessionStamp> {
        match self {
            Self::Active(stamp) => Some(stamp),
            Self::SignedOut { .. } => None,
        }
    }
}

/// The only credential DTO handed to the platform secure-storage service.
/// Never place this value in UI state or logs; access tokens are deliberately absent.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredSession {
    /// Account the credentials belong to.
    pub user_id: UserId,
    /// Device this session was issued for.
    pub device_id: DeviceId,
    /// Session the refresh token is bound to.
    pub session_id: SessionId,
    /// Opaque rotating token; only the secure-storage service may persist it.
    pub refresh_token: String,
}

impl fmt::Debug for StoredSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredSession")
            .field("identity", &self.identity())
            .field("refresh_token", &"[REDACTED]")
            .finish()
    }
}

impl StoredSession {
    /// The credential-free identity derived from these credentials.
    pub(crate) fn identity(&self) -> SessionIdentity {
        SessionIdentity {
            user_id: self.user_id,
            device_id: self.device_id,
            session_id: self.session_id,
        }
    }
}

/// Safe account identity for UI use; carries no credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionIdentity {
    /// Account signed in on this device.
    pub user_id: UserId,
    /// Device the session belongs to.
    pub device_id: DeviceId,
    /// Session being shown to the UI.
    pub session_id: SessionId,
}

/// Latest credential state, coalesced in a capacity-one watch channel (CE-016).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionEvent {
    /// The refresh family rotated; replace the stored credentials.
    Rotated(StoredSession),
    /// The session ended; clear stored credentials.
    SignedOut,
}

/// Refresh tokens this engine has itself used up for the held session, so that a
/// late restore does not present one again (ADR-017). Memory only, dropped with the
/// session. It has no `Debug`, so neither has [`Session`] (SEC-001).
#[derive(Default)]
pub(super) struct SpentTokens(VecDeque<String>);

impl SpentTokens {
    /// A count, not a time guarantee: restores and rejected access tokens can
    /// rotate faster than the schedule.
    const LIMIT: usize = 64;

    /// Remembers `token`, forgetting the oldest one beyond [`Self::LIMIT`].
    pub(super) fn remember(&mut self, token: String) {
        if self.0.len() == Self::LIMIT {
            self.0.pop_front();
        }
        self.0.push_back(token);
    }

    pub(super) fn contains(&self, token: &str) -> bool {
        self.0.iter().any(|spent| spent == token)
    }
}

/// In-memory credentials of the active session; never persisted as a whole.
pub(super) struct Session {
    /// Process-wide generation of this session instance.
    pub generation: SessionGeneration,
    /// Short-lived bearer token for HTTP and WebSocket calls.
    pub access_token: String,
    /// Server-issued UTC access expiry, kept only in memory.
    pub access_expires_at: String,
    /// Monotonic rotation deadline; `None` when the expiry is absent, unparsable,
    /// or not in the future (`<= now`), leaving rotation to the socket's 4001 path.
    pub refresh_at: Option<Instant>,
    /// Durable half of the same credentials.
    pub stored: StoredSession,
    /// Tokens `stored` has replaced, across rotations and same-identity restores.
    pub spent: SpentTokens,
}

impl Session {
    pub fn new(value: LoginResponse, now: SystemTime) -> Self {
        let refresh_at = refresh_deadline(&value.access_expires_at, now);
        Self {
            generation: SessionGeneration::next(),
            access_token: value.access_token,
            access_expires_at: value.access_expires_at,
            refresh_at,
            stored: StoredSession {
                user_id: value.user_id,
                device_id: value.device_id,
                session_id: value.session_id,
                refresh_token: value.refresh_token,
            },
            spent: SpentTokens::default(),
        }
    }

    pub(super) fn stamp(&self) -> SessionStamp {
        SessionStamp {
            identity: self.stored.identity(),
            generation: self.generation,
        }
    }
}

/// Rotate 30 s before expiry (half the remaining lifetime for short tokens).
/// Returns `None` for unparsable or non-future (`<= now`) expiries, leaving
/// rotation to the socket's 4001 path.
pub(super) fn refresh_deadline(expires: &str, now: SystemTime) -> Option<Instant> {
    let expiry = UNIX_EPOCH.checked_add(utc_since_epoch(expires)?)?;
    let remaining = expiry.duration_since(now).ok()?;
    if remaining.is_zero() {
        return None;
    }
    let lead = Duration::from_secs(30).min(remaining / 2);
    Instant::now().checked_add(remaining.saturating_sub(lead))
}

// shortcut: accepts the server's UTC Z timestamps, use a shared RFC3339 parser if wire offsets are introduced.
fn utc_since_epoch(value: &str) -> Option<Duration> {
    let utc = value.strip_suffix('Z')?;
    let (whole, fraction) = utc.split_once('.').unwrap_or((utc, ""));
    if utc.ends_with('.')
        || whole.len() != 19
        || fraction.len() > 9
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let number = |range: std::ops::Range<usize>| whole.get(range)?.parse::<i64>().ok();
    let year = number(0..4)?;
    let month = number(5..7)?;
    let day = number(8..10)?;
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = year - i64::from(month <= 2);
    let era = y / 400;
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let days =
        era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 + day - 1 - 719468;
    let secs = u64::try_from(
        days * 86400 + number(11..13)? * 3600 + number(14..16)? * 60 + number(17..19)?,
    )
    .ok()?;
    let nanos = format!("{fraction:0<9}").parse::<u32>().ok()?;
    let duration = Duration::new(secs, nanos);
    if crate::chat::timestamp::rfc3339_millis(duration).get(..19)? != whole {
        return None;
    }
    Some(duration)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Does not compile once one of these types implements `Debug`: the call is then
    /// ambiguous. Their tokens would reach logs and errors through it (SEC-001).
    #[test]
    fn credential_holders_have_no_debug() {
        trait NoDebug<Marker> {
            fn check() {}
        }
        struct HasDebug;
        impl<T> NoDebug<()> for T {}
        impl<T: fmt::Debug> NoDebug<HasDebug> for T {}

        <SpentTokens as NoDebug<_>>::check();
        <Session as NoDebug<_>>::check();
    }

    #[test]
    fn spent_tokens_keep_only_the_newest() {
        let mut spent = SpentTokens::default();
        for n in 0..=SpentTokens::LIMIT {
            spent.remember(format!("R{n}"));
        }
        assert_eq!(spent.0.len(), SpentTokens::LIMIT);
        assert!(!spent.contains("R0"));
        assert!((1..=SpentTokens::LIMIT).all(|n| spent.contains(&format!("R{n}"))));
    }

    #[test]
    fn expiry_parser_validates_dates_and_fractional_utc() {
        for secs in [0, 951_782_400, 1_798_761_599, 4_070_908_800] {
            let duration = Duration::new(secs, 123_000_000);
            assert_eq!(
                utc_since_epoch(&crate::chat::timestamp::rfc3339_millis(duration)),
                Some(duration)
            );
        }
        assert_eq!(
            utc_since_epoch("1970-01-01T00:00:00Z"),
            Some(Duration::ZERO)
        );
        assert_eq!(
            utc_since_epoch("1970-01-01T00:00:00.123456789Z"),
            Some(Duration::new(0, 123456789))
        );
        for bad in [
            "",
            "2026-02-29T00:00:00Z",
            "2026-01-01T24:00:00Z",
            "2026-01-01T00:60:00Z",
            "2026-01-01T00:00:60Z",
            "2026-01-01T00:00:00.xZ",
            "2026-01-01T00:00:00.Z",
            "2026/01/01T00:00:00Z",
            "2026-01-01T00:00:00+01:00",
            "🦄-01-01T00:00:00Z",
        ] {
            assert_eq!(utc_since_epoch(bad), None, "{bad}");
        }
    }

    #[tokio::test]
    async fn refresh_deadline_returns_none_for_exact_or_past_expiry_and_schedules_future() {
        tokio::time::pause();
        let now = UNIX_EPOCH + Duration::from_secs(100);
        assert_eq!(refresh_deadline("1970-01-01T00:01:40Z", now), None);
        assert_eq!(refresh_deadline("1970-01-01T00:01:39Z", now), None);
        assert_eq!(refresh_deadline("1970-01-01T00:00:00Z", now), None);
        assert_eq!(refresh_deadline("not-an-expiry", now), None);

        let start = Instant::now();
        assert_eq!(
            refresh_deadline("1970-01-01T00:02:40Z", now),
            start.checked_add(Duration::from_secs(30))
        );
        assert_eq!(
            refresh_deadline("1970-01-01T00:01:44Z", now),
            start.checked_add(Duration::from_secs(2))
        );
    }
}

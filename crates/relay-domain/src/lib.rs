//! Shared identifier, sequence and clock primitives for the Relay client and server.
#![warn(missing_docs)]
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr, time::SystemTime};
use uuid::Uuid;

macro_rules! ids {
    ($($name:ident),+ $(,)?) => {$ (
        #[doc = concat!("Strongly typed UUID identifier for a `", stringify!($name), "`.")]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                value.parse().map(Self)
            }
        }
    )+};
}

ids!(
    UserId,
    DeviceId,
    SessionId,
    ConversationId,
    MessageId,
    ClientMessageId
);

/// Violations of a domain invariant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// A sequence number was advanced past `u64::MAX`.
    #[error("sequence number overflow")]
    SequenceOverflow,
}

macro_rules! sequences {
    ($($name:ident),+ $(,)?) => {$ (
        #[doc = concat!("Monotonic `", stringify!($name), "` position in a per-conversation or per-user order.")]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u64);

        impl $name {
            /// Returns the next value, or [`DomainError::SequenceOverflow`] at `u64::MAX`.
            pub fn next(self) -> Result<Self, DomainError> {
                self.0.checked_add(1).map(Self).ok_or(DomainError::SequenceOverflow)
            }
        }
    )+};
}

sequences!(SequenceNumber, EventSeq);

/// Wall-clock reading, injected so time-dependent services stay deterministic in tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp(pub SystemTime);

/// Supplies the current time instead of reading the system clock directly.
pub trait Clock {
    /// Returns the current time.
    fn now(&self) -> Timestamp;
}

/// Supplies entity identifiers instead of generating them inside a use case.
pub trait IdGenerator {
    /// Returns a fresh identifier.
    fn new_id(&self) -> Uuid;
}

/// Production [`Clock`] backed by the system clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp(SystemTime::now())
    }
}

/// Production [`IdGenerator`] issuing time-ordered UUIDv7 values (BE-038).
pub struct UuidV7Generator;

impl IdGenerator for UuidV7Generator {
    fn new_id(&self) -> Uuid {
        Uuid::now_v7()
    }
}

#[cfg(any(test, feature = "testing"))]
/// Deterministic [`Clock`] and [`IdGenerator`] doubles for tests and dev shells.
pub mod testing {
    use super::{Clock, IdGenerator, Timestamp, Uuid};
    use std::sync::atomic::{AtomicU64, Ordering};

    /// [`Clock`] that always reports the same instant.
    pub struct FixedClock(pub Timestamp);

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            self.0
        }
    }

    /// [`IdGenerator`] counting up from a chosen value so tests can assert IDs.
    pub struct SequentialIdGenerator(AtomicU64);

    impl SequentialIdGenerator {
        /// Starts at `first`; the next call returns exactly that value.
        pub fn new(first: u64) -> Self {
            Self(AtomicU64::new(first))
        }
    }

    impl IdGenerator for SequentialIdGenerator {
        fn new_id(&self) -> Uuid {
            // shortcut: wraps after 2^64 IDs, upgrade if tests need more.
            Uuid::from_u128(u128::from(self.0.fetch_add(1, Ordering::Relaxed)))
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn ids_round_trip_as_strings_and_json() {
        macro_rules! check {
            ($($id:ident),+) => {$({
                let value = $id(Uuid::from_u128(42));
                assert_eq!(value.to_string().parse::<$id>().unwrap(), value);
                assert_eq!(serde_json::to_string(&value).unwrap(), format!("\"{}\"", value));
                assert_eq!(serde_json::from_str::<$id>(&serde_json::to_string(&value).unwrap()).unwrap(), value);
                assert!("invalid".parse::<$id>().is_err());
            })+};
        }
        check!(
            UserId,
            DeviceId,
            SessionId,
            ConversationId,
            MessageId,
            ClientMessageId
        );
    }

    #[test]
    fn sequences_increment_and_detect_overflow() {
        assert_eq!(SequenceNumber(0).next().unwrap(), SequenceNumber(1));
        assert_eq!(EventSeq(0).next().unwrap(), EventSeq(1));
        assert_eq!(
            SequenceNumber(u64::MAX).next(),
            Err(DomainError::SequenceOverflow)
        );
        assert_eq!(
            EventSeq(u64::MAX).next(),
            Err(DomainError::SequenceOverflow)
        );
    }

    #[test]
    fn clock_and_id_generators_are_substitutable() {
        let time = Timestamp(UNIX_EPOCH + Duration::from_secs(1));
        let clock = testing::FixedClock(time);
        assert_eq!(clock.now(), time);
        let ids = testing::SequentialIdGenerator::new(42);
        assert_eq!(ids.new_id(), Uuid::from_u128(42));
        assert_eq!(ids.new_id(), Uuid::from_u128(43));
        assert!(SystemClock.now().0 >= UNIX_EPOCH);
        assert_eq!(UuidV7Generator.new_id().get_version_num(), 7);
    }
}

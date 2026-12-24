//! Helpers shared by server integration tests.

use relay_domain::DeviceId;
use std::sync::{
    LazyLock,
    atomic::{AtomicU64, Ordering},
};
use uuid::Uuid;

/// The safety poll interval in nanoseconds. A connection's first poll starts at its device id
/// modulo this interval (`ADR-057`).
const POLL_INTERVAL: u128 = 15_000_000_000;

/// A new device id with a 14-second first poll phase.
///
/// Rounding a new `now_v7` for each id is not enough: ids made in the same millisecond are about
/// 2^32 apart, so they can round to the same value. The base is therefore fixed once per process
/// and each id is a different number of whole intervals above it.
pub fn late_poll_device_id() -> DeviceId {
    static BASE: LazyLock<u128> = LazyLock::new(|| Uuid::now_v7().as_u128() / POLL_INTERVAL);
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let intervals = *BASE + u128::from(NEXT.fetch_add(1, Ordering::Relaxed));
    DeviceId(Uuid::from_u128(intervals * POLL_INTERVAL + 14_000_000_000))
}

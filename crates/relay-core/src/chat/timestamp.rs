//! Pending-send timestamps as RFC3339 UTC with milliseconds (ADR-032 §4).
//!
//! Ordering never depends on these strings: the store keeps pending sends in
//! insertion order on an internal key.
use std::time::Duration;

/// Length of the legacy zero-padded epoch-nanosecond `created_at` strings.
const LEGACY_NANOS_LEN: usize = 39;

/// Formats a time since the Unix epoch as `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn rfc3339_millis(since_epoch: Duration) -> String {
    let secs = since_epoch.as_secs();
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60,
        since_epoch.subsec_millis()
    )
}

/// Returns a stored pending `created_at` as RFC3339: rows written before
/// ADR-032 hold epoch nanoseconds and are converted; anything else is returned
/// unchanged.
pub fn pending_created_at(stored: &str) -> String {
    if stored.len() == LEGACY_NANOS_LEN
        && stored.bytes().all(|b| b.is_ascii_digit())
        && let Ok(nanos) = stored.parse::<u128>()
    {
        let secs = u64::try_from(nanos / 1_000_000_000).unwrap_or(u64::MAX);
        // The remainder is below one billion, so it always fits.
        let sub = u32::try_from(nanos % 1_000_000_000).unwrap_or(0);
        if secs <= MAX_FORMATTED_SECS {
            return rfc3339_millis(Duration::new(secs, sub));
        }
    }
    stored.to_owned()
}

/// The last second of year 9999, the largest four-digit RFC3339 year.
const MAX_FORMATTED_SECS: u64 = 253_402_300_799;

/// Days since 1970-01-01 to a proleptic Gregorian `(year, month, day)`
/// (H. Hinnant's `civil_from_days`, for non-negative day counts).
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_utc_with_milliseconds() {
        assert_eq!(rfc3339_millis(Duration::ZERO), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            rfc3339_millis(Duration::new(1_764_583_204, 987_654_321)),
            "2025-12-01T10:00:04.987Z"
        );
        // Leap day and the last millisecond of a year.
        assert_eq!(
            rfc3339_millis(Duration::new(951_782_400, 0)),
            "2000-02-29T00:00:00.000Z"
        );
        assert_eq!(
            rfc3339_millis(Duration::new(1_798_761_599, 999_999_999)),
            "2026-12-31T23:59:59.999Z"
        );
    }

    #[test]
    fn legacy_nanosecond_rows_are_converted_and_others_kept() {
        assert_eq!(
            pending_created_at("000000000000000000001764583204000000000"),
            "2025-12-01T10:00:04.000Z"
        );
        assert_eq!(
            pending_created_at("2026-12-09T10:00:00.123Z"),
            "2026-12-09T10:00:00.123Z"
        );
        // Not the legacy shape: wrong length, or out of the four-digit year range.
        assert_eq!(pending_created_at("12345"), "12345");
        assert_eq!(
            pending_created_at("999999999999999999999999999999999999999"),
            "999999999999999999999999999999999999999"
        );
    }
}

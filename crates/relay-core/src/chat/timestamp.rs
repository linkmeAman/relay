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

/// Keeps a server timestamp (`PRO-010`) only when it is a complete RFC 3339 UTC time on a
/// day that exists. Any other text is an unknown time: readers would turn it into some
/// other day.
pub(crate) fn known_utc(value: String) -> Option<String> {
    is_utc(&value).then_some(value)
}

/// Whether `value` is `YYYY-MM-DDTHH:MM:SS`, an optional fraction of up to nine digits,
/// then `Z` or `+00:00`.
fn is_utc(value: &str) -> bool {
    const SHAPE: &[u8] = b"dddd-dd-ddTdd:dd:dd";
    let Some((time, rest)) = value.as_bytes().split_at_checked(SHAPE.len()) else {
        return false;
    };
    let in_shape = time.iter().zip(SHAPE).all(|(byte, shape)| match shape {
        b'd' => byte.is_ascii_digit(),
        _ => byte == shape,
    });
    if !in_shape {
        return false;
    }
    let number = |from: usize, len: usize| {
        time[from..from + len]
            .iter()
            .fold(0, |n, byte| n * 10 + u32::from(byte - b'0'))
    };
    let (year, month) = (number(0, 4), number(5, 2));
    let days = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    let zone = match rest.strip_prefix(b".") {
        Some(rest) => {
            let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
            if !(1..=9).contains(&digits) {
                return false;
            }
            &rest[digits..]
        }
        None => rest,
    };
    (1..=days).contains(&number(8, 2))
        && number(11, 2) < 24
        && number(14, 2) < 60
        && number(17, 2) < 60
        && matches!(zone, b"Z" | b"+00:00")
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
    fn only_a_real_utc_time_is_known() {
        for good in [
            "2026-05-03T08:00:00Z",
            "2026-05-03T08:00:00.1Z",
            "2026-05-03T23:59:59.123456789Z",
            "2026-05-03T08:00:00+00:00",
            "2024-02-29T00:00:00Z",
            "2000-02-29T00:00:00Z",
            "2026-12-31T00:00:00Z",
        ] {
            assert_eq!(known_utc(good.into()).as_deref(), Some(good));
        }
        for bad in [
            "",
            "garbage",
            "2026-05-03",
            "2026-05-03T08:00:00",
            "2026-05-03 08:00:00Z",
            "2026-05-03T08:00Z",
            "2026-05-03T08:00:00.Z",
            "2026-05-03T08:00:00.1234567890Z",
            "2026-05-03T08:00:00.12a4Z",
            "2026-05-03T08:00:00z",
            "2026-05-03T08:00:00Z ",
            " 2026-05-03T08:00:00Z",
            "2026-05-03T08:00:00+05:30",
            "2026-5-3T08:00:00Z",
            "2026-00-03T08:00:00Z",
            "2026-13-03T08:00:00Z",
            "2026-05-00T08:00:00Z",
            "2026-04-31T08:00:00Z",
            "2026-02-29T08:00:00Z",
            "1900-02-29T08:00:00Z",
            "2026-05-03T24:00:00Z",
            "2026-05-03T08:60:00Z",
            "2026-05-03T08:00:60Z",
            "+026-05-03T08:00:00Z",
            "2026-05-0\u{663}T08:00:00Z",
            "1764583204",
        ] {
            assert_eq!(known_utc(bad.into()), None, "{bad:?}");
        }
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

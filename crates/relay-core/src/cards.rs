//! Versioned cards embedded in message text.

use std::fmt;

use crate::CoreError;

/// A recognized shared card.
#[derive(Clone, PartialEq, Eq)]
pub enum Card {
    /// A shared reminder.
    Reminder {
        /// Reminder identifier.
        id: String,
        /// Reminder text.
        text: String,
        /// Unix timestamp in seconds.
        due_at: i64,
        /// UTC offset in minutes.
        offset_minutes: i32,
    },
    /// Completion of a shared reminder.
    ReminderDone {
        /// Reminder identifier.
        id: String,
        /// Reminder text.
        text: String,
    },
}

impl fmt::Debug for Card {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reminder {
                id,
                due_at,
                offset_minutes,
                ..
            } => f
                .debug_struct("Reminder")
                .field("id", id)
                .field("text", &"[redacted]")
                .field("due_at", due_at)
                .field("offset_minutes", offset_minutes)
                .finish(),
            Self::ReminderDone { id, .. } => f
                .debug_struct("ReminderDone")
                .field("id", id)
                .field("text", &"[redacted]")
                .finish(),
        }
    }
}

/// One day before the year 2200, so that no offset shows a later year.
const LAST_DUE: i64 = 7_258_118_400 - 86_400;

/// Whether a card can show this time and offset.
pub(crate) fn valid_time(due_at: i64, offset_minutes: i32) -> bool {
    (0..=LAST_DUE).contains(&due_at) && (-1080..=1080).contains(&offset_minutes)
}

fn valid_id(id: &str) -> bool {
    id.len() == 10
        && id
            .bytes()
            .all(|b| b"23456789abcdefghjkmnpqrstuvwxyz".contains(&b))
}

/// Invisible characters that turn the reading direction of what follows.
fn turns_direction(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The text of a reminder as it is stored and sent: one line, single spaces, and nothing
/// that turns the reading direction of the words around it.
pub fn clean_text(text: &str) -> Result<String, CoreError> {
    if text.chars().any(char::is_control) {
        return Err(CoreError::InvalidInput);
    }
    let text = text.replace(turns_direction, "");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() || text.len() > 800 || text.chars().count() > 200 {
        return Err(CoreError::InvalidInput);
    }
    Ok(text)
}

// Gregorian civil date from days since 1970-01-01, using Euclidean division.
fn date_time(timestamp: i64, offset: i32) -> String {
    let local = i128::from(timestamp) + i128::from(offset) * 60;
    let days = local.div_euclid(86_400);
    let seconds = local.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i128::from(month <= 2);
    let sign = if offset < 0 { '-' } else { '+' };
    let absolute = offset.abs();
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC{sign}{:02}:{:02}",
        seconds / 3600,
        seconds % 3600 / 60,
        absolute / 60,
        absolute % 60
    )
}

impl Card {
    /// Render the canonical card body, rejecting invalid fields.
    pub fn body(&self) -> Result<String, CoreError> {
        match self {
            Self::Reminder {
                id,
                text,
                due_at,
                offset_minutes,
            } => {
                if !valid_id(id) || !valid_time(*due_at, *offset_minutes) {
                    return Err(CoreError::InvalidInput);
                }
                let text = clean_text(text)?;
                let date = date_time(*due_at, *offset_minutes);
                Ok(format!(
                    "Reminder for both of us: {text}\n{date}\n[relay reminder 1 {id} {due_at} {offset_minutes}]"
                ))
            }
            Self::ReminderDone { id, text } => {
                if !valid_id(id) {
                    return Err(CoreError::InvalidInput);
                }
                let text = clean_text(text)?;
                Ok(format!("Done: {text}\n[relay reminder-done 1 {id}]"))
            }
        }
    }
}

/// Parse a complete canonical card, or treat the body as plain text.
pub fn parse(body: &str) -> Option<Card> {
    let (human, machine) = body.rsplit_once('\n')?;
    let machine = machine.strip_prefix('[')?.strip_suffix(']')?;
    let fields: Vec<_> = machine.split(' ').collect();
    let card = match fields.as_slice() {
        ["relay", "reminder", "1", id, due_at, offset] => {
            let (line, _) = human.split_once('\n')?;
            Card::Reminder {
                id: (*id).to_owned(),
                text: line.strip_prefix("Reminder for both of us: ")?.to_owned(),
                due_at: due_at.parse().ok()?,
                offset_minutes: offset.parse().ok()?,
            }
        }
        ["relay", "reminder-done", "1", id] => Card::ReminderDone {
            id: (*id).to_owned(),
            text: human.strip_prefix("Done: ")?.to_owned(),
        },
        _ => return None,
    };
    (card.body().ok()?.as_str() == body).then_some(card)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
mod tests {
    use super::{Card, clean_text, parse};

    #[test]
    fn cards_round_trip_and_reject_noncanonical_text() {
        let cards = [
            Card::Reminder {
                id: "23456789ab".into(),
                text: "hello 🌲".into(),
                due_at: 1_798_720_200,
                offset_minutes: 330,
            },
            Card::ReminderDone {
                id: "23456789ab".into(),
                text: "secret text".into(),
            },
        ];
        for card in cards {
            let body = card.body().unwrap();
            assert_eq!(parse(&body), Some(card.clone()));
            assert_eq!(parse(&format!("{body}\n")), None);
            assert_eq!(parse(&body.replace("[relay ", "[relay  ")), None);
            assert_eq!(parse(&body.replace("[relay ", "[relay\r ")), None);
            assert_eq!(parse(&body.replace(" 1 ", " 2 ")), None);
            assert_eq!(parse(&format!("\"{body}\"")), None);
            assert!(!format!("{card:?}").contains("secret text"));
        }
        let card = Card::ReminderDone {
            id: "23456789ab".into(),
            text: "🌲".repeat(200),
        };
        assert_eq!(parse(&card.body().unwrap()), Some(card));
        assert!(
            Card::ReminderDone {
                id: "23456789ab".into(),
                text: "a".repeat(201)
            }
            .body()
            .is_err()
        );
        assert_eq!(parse("Done: x\n[relay reminder-done 1 0000000000]"), None);
        assert_eq!(
            parse("Done: pay \u{202e}123\n[relay reminder-done 1 23456789ab]"),
            None
        );
        assert_eq!(clean_text(" pay \u{202e} 123 ").unwrap(), "pay 123");
    }

    #[test]
    fn cards_have_fixed_texts() {
        let id = || "23456789ab".to_owned();
        for (card, body) in [
            (
                Card::Reminder {
                    id: id(),
                    text: "Buy milk".into(),
                    due_at: 1_798_720_200,
                    offset_minutes: 330,
                },
                "Reminder for both of us: Buy milk\n2026-12-31 18:00 UTC+05:30\n[relay reminder 1 23456789ab 1798720200 330]",
            ),
            (
                Card::ReminderDone {
                    id: id(),
                    text: "Buy milk".into(),
                },
                "Done: Buy milk\n[relay reminder-done 1 23456789ab]",
            ),
        ] {
            assert_eq!(card.body().unwrap(), body);
            assert_eq!(parse(body), Some(card));
        }
    }
}

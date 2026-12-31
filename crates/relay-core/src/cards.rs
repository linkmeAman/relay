//! Versioned cards embedded in message text.

use std::fmt;

use crate::{
    CoreError,
    campfire::PuzzleId,
    questions::{self, Day},
};

/// One of the two answers to a daily fireside question.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Choice {
    /// First choice (`a`).
    First,
    /// Second choice (`b`).
    Second,
}

impl fmt::Debug for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// A recognized shared card.
#[derive(Clone, PartialEq, Eq)]
pub enum Card {
    /// A completed puzzle.
    Campfire {
        /// Puzzle identifier.
        puzzle: PuzzleId,
        /// Solve time in seconds.
        seconds: u32,
        /// Number of hints used.
        hints: u8,
    },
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
    /// Answer to a daily fireside question.
    Pick {
        /// Calendar day of the question.
        day: Day,
        /// Chosen option.
        choice: Choice,
    },
}

impl fmt::Debug for Card {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Campfire {
                puzzle,
                seconds,
                hints,
            } => f
                .debug_struct("Campfire")
                .field("puzzle", puzzle)
                .field("seconds", seconds)
                .field("hints", hints)
                .finish(),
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
            Self::Pick { day, .. } => f
                .debug_struct("Pick")
                .field("day", day)
                .field("choice", &"[redacted]")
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

/// Capitalize the first ASCII character of a choice for the question line.
fn capitalize_ascii(word: &str) -> String {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(word.len());
    out.push(first.to_ascii_uppercase());
    out.push_str(chars.as_str());
    out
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
            Self::Campfire {
                puzzle,
                seconds,
                hints,
            } => {
                if !puzzle.valid() || !(1..=359_999).contains(seconds) {
                    return Err(CoreError::InvalidInput);
                }
                let title = match puzzle {
                    PuzzleId::Daily { year, month, day } => {
                        format!("Campfire {year:04}-{month:02}-{day:02}")
                    }
                    PuzzleId::Practice { number, size } => {
                        format!("Campfire practice {number}-{size}")
                    }
                };
                let time = if *seconds >= 3600 {
                    format!(
                        "{}:{:02}:{:02}",
                        seconds / 3600,
                        seconds % 3600 / 60,
                        seconds % 60
                    )
                } else {
                    format!("{}:{:02}", seconds / 60, seconds % 60)
                };
                let hint_text = match hints {
                    0 => "no hints".to_owned(),
                    1 => "1 hint".to_owned(),
                    n => format!("{n} hints"),
                };
                Ok(format!(
                    "{title}: solved in {time}, {hint_text}.\n[relay campfire 1 {puzzle} {seconds} {hints}]"
                ))
            }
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
            Self::Pick { day, choice } => {
                if !day.valid() {
                    return Err(CoreError::InvalidInput);
                }
                let (first, second) = questions::pair(*day);
                let (chosen, letter) = match choice {
                    Choice::First => (first, 'a'),
                    Choice::Second => (second, 'b'),
                };
                let lead = capitalize_ascii(first);
                Ok(format!(
                    "Fireside question {day}: {lead} or {second}? I choose {chosen}.\n[relay campfire-pick 1 {day} {letter}]"
                ))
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
        ["relay", "campfire", "1", puzzle, seconds, hints] => Card::Campfire {
            puzzle: puzzle.parse().ok()?,
            seconds: seconds.parse().ok()?,
            hints: hints.parse().ok()?,
        },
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
        ["relay", "campfire-pick", "1", day, choice] => Card::Pick {
            day: day.parse().ok()?,
            choice: match *choice {
                "a" => Choice::First,
                "b" => Choice::Second,
                _ => return None,
            },
        },
        _ => return None,
    };
    (card.body().ok()?.as_str() == body).then_some(card)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
mod tests {
    use super::{Card, Choice, clean_text, parse};
    use crate::questions::{self, Day};

    #[test]
    fn choice_debug_does_not_reveal_the_answer() {
        let first = format!("{:?}", Choice::First);
        let second = format!("{:?}", Choice::Second);
        assert_eq!(first, second);
        assert!(!first.to_lowercase().contains("first"));
        assert!(!first.to_lowercase().contains("second"));
    }

    #[test]
    fn cards_round_trip_and_reject_noncanonical_text() {
        let cards = [
            Card::Campfire {
                puzzle: "d-2026-12-31".parse().unwrap(),
                seconds: 222,
                hints: 0,
            },
            Card::Campfire {
                puzzle: "p-48213-7".parse().unwrap(),
                seconds: 3600,
                hints: 1,
            },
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
        assert_eq!(
            parse(
                "Campfire 2026-12-31: solved in 3:43, no hints.\n[relay campfire 1 d-2026-12-31 222 0]"
            ),
            None
        );
        assert_eq!(
            parse(
                "Campfire 2026-12-31: solved in 3:42, no hints.\n[relay campfire 1 d-2026-12-31 0222 0]"
            ),
            None
        );
    }

    #[test]
    fn cards_have_fixed_texts() {
        let id = || "23456789ab".to_owned();
        for (card, body) in [
            (
                Card::Campfire {
                    puzzle: "p-48213-7".parse().unwrap(),
                    seconds: 222,
                    hints: 0,
                },
                "Campfire practice 48213-7: solved in 3:42, no hints.\n[relay campfire 1 p-48213-7 222 0]",
            ),
            (
                Card::Campfire {
                    puzzle: "p-48213-7".parse().unwrap(),
                    seconds: 222,
                    hints: 1,
                },
                "Campfire practice 48213-7: solved in 3:42, 1 hint.\n[relay campfire 1 p-48213-7 222 1]",
            ),
            (
                Card::Campfire {
                    puzzle: "p-48213-7".parse().unwrap(),
                    seconds: 222,
                    hints: 2,
                },
                "Campfire practice 48213-7: solved in 3:42, 2 hints.\n[relay campfire 1 p-48213-7 222 2]",
            ),
            (
                Card::Campfire {
                    puzzle: "d-2026-12-31".parse().unwrap(),
                    seconds: 3661,
                    hints: 0,
                },
                "Campfire 2026-12-31: solved in 1:01:01, no hints.\n[relay campfire 1 d-2026-12-31 3661 0]",
            ),
            (
                Card::Campfire {
                    puzzle: "d-2026-12-31".parse().unwrap(),
                    seconds: 3661,
                    hints: 1,
                },
                "Campfire 2026-12-31: solved in 1:01:01, 1 hint.\n[relay campfire 1 d-2026-12-31 3661 1]",
            ),
            (
                Card::Campfire {
                    puzzle: "d-2026-12-31".parse().unwrap(),
                    seconds: 3661,
                    hints: 2,
                },
                "Campfire 2026-12-31: solved in 1:01:01, 2 hints.\n[relay campfire 1 d-2026-12-31 3661 2]",
            ),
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

    #[test]
    fn pick_cards_fixed_examples_round_trip_and_near_misses() {
        let day = |s: &str| s.parse::<Day>().unwrap();
        let examples = [
            (
                "2026-01-01",
                Choice::First,
                "Fireside question 2026-01-01: Mountains or sea? I choose mountains.\n[relay campfire-pick 1 2026-01-01 a]",
            ),
            (
                "2026-01-01",
                Choice::Second,
                "Fireside question 2026-01-01: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-01-01 b]",
            ),
            (
                "2026-12-31",
                Choice::First,
                "Fireside question 2026-12-31: Quiz or puzzle? I choose quiz.\n[relay campfire-pick 1 2026-12-31 a]",
            ),
            (
                "2026-12-31",
                Choice::Second,
                "Fireside question 2026-12-31: Quiz or puzzle? I choose puzzle.\n[relay campfire-pick 1 2026-12-31 b]",
            ),
            (
                "2026-04-10",
                Choice::First,
                "Fireside question 2026-04-10: Stay up or sleep in? I choose stay up.\n[relay campfire-pick 1 2026-04-10 a]",
            ),
            (
                "2026-04-11",
                Choice::Second,
                "Fireside question 2026-04-11: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-04-11 b]",
            ),
        ];
        for (date, choice, expected) in examples {
            let card = Card::Pick {
                day: day(date),
                choice,
            };
            assert_eq!(card.body().unwrap(), expected);
            assert_eq!(parse(expected), Some(card));
        }

        // Round trip for all 100 pairs (2026-01-01..=2026-04-10) and both choices.
        for (month, max_day) in [(1_u8, 31_u8), (2, 28), (3, 31), (4, 10)] {
            for d in 1..=max_day {
                let current = Day::new(2026, month, d).unwrap();
                let (first, second) = questions::pair(current);
                let first_pick = Card::Pick {
                    day: current,
                    choice: Choice::First,
                };
                let second_pick = Card::Pick {
                    day: current,
                    choice: Choice::Second,
                };
                assert_eq!(format!("{first_pick:?}"), format!("{second_pick:?}"));
                for choice in [Choice::First, Choice::Second] {
                    let card = Card::Pick {
                        day: current,
                        choice,
                    };
                    let body = card.body().unwrap();
                    assert_eq!(parse(&body), Some(card.clone()));
                    let shown = format!("{card:?}");
                    assert!(!shown.contains(first), "{shown}");
                    assert!(!shown.contains(second), "{shown}");
                }
            }
        }

        for near_miss in [
            // Other choice than the machine letter.
            "Fireside question 2026-01-01: Mountains or sea? I choose mountains.\n[relay campfire-pick 1 2026-01-01 b]",
            "Fireside question 2026-01-01: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-01-01 a]",
            "Fireside question 2026-01-01: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-01-01 c]",
            // Wrong capital.
            "Fireside question 2026-01-01: mountains or sea? I choose mountains.\n[relay campfire-pick 1 2026-01-01 a]",
            "Fireside question 2026-01-01: Mountains or Sea? I choose sea.\n[relay campfire-pick 1 2026-01-01 b]",
            "Fireside question 2026-01-01: Mountains or sea? I choose Sea.\n[relay campfire-pick 1 2026-01-01 b]",
            "fireside question 2026-01-01: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-01-01 b]",
            // Another date's pair.
            "Fireside question 2026-12-31: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-12-31 b]",
            "Fireside question 2026-01-02: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-01-02 b]",
            // Spaces.
            " Fireside question 2026-01-01: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-01-01 b]",
            "Fireside question 2026-01-01: Mountains or sea? I choose sea. \n[relay campfire-pick 1 2026-01-01 b]",
            "Fireside question 2026-01-01:  Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-01-01 b]",
            "Fireside question 2026-01-01: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-01-01  b]",
            "Fireside question 2026-01-01: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-01-01 b] ",
            // Missing line break.
            "Fireside question 2026-01-01: Mountains or sea? I choose sea.[relay campfire-pick 1 2026-01-01 b]",
            "Fireside question 2026-01-01: Mountains or sea? I choose sea. [relay campfire-pick 1 2026-01-01 b]",
            // Day out of range.
            "Fireside question 2025-12-31: Stay up or sleep in? I choose stay up.\n[relay campfire-pick 1 2025-12-31 a]",
            "Fireside question 2200-01-01: Stay up or sleep in? I choose stay up.\n[relay campfire-pick 1 2200-01-01 a]",
            "Fireside question 2100-02-29: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2100-02-29 b]",
        ] {
            assert_eq!(parse(near_miss), None, "{near_miss:?}");
        }
    }
}

//! Campfire puzzles (ADR-076), reminders (ADR-077) and the cards that share both in a chat
//! (ADR-075). The rules live in relay-core; no `Debug` output here holds a text (`SEC-001`).
#![forbid(unsafe_code)]
use super::{BridgeError, chat::with_chat, guard, guard_async};
use flutter_rust_bridge::frb;
use relay_core::{
    CoreError,
    campfire::{Night, PuzzleId, Slope},
    cards::{self, Card, Choice},
    chat::together::{
        GameState, NewReminder, PickRefused, ReminderRefused, ReminderRow, question_today,
    },
    questions::Day,
};
use std::fmt;

/// What a message card is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageCardKind {
    /// Somebody solved a Campfire puzzle.
    Campfire,
    /// A reminder for both people.
    Reminder,
    /// A shared reminder is done.
    ReminderDone,
    /// Somebody answered a daily fireside question.
    Pick,
}

/// One of the two choices of a fireside question.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FiresideChoice {
    /// First choice.
    First,
    /// Second choice.
    Second,
}

impl fmt::Debug for FiresideChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

impl From<Choice> for FiresideChoice {
    fn from(choice: Choice) -> Self {
        match choice {
            Choice::First => Self::First,
            Choice::Second => Self::Second,
        }
    }
}

impl From<FiresideChoice> for Choice {
    fn from(choice: FiresideChoice) -> Self {
        match choice {
            FiresideChoice::First => Self::First,
            FiresideChoice::Second => Self::Second,
        }
    }
}

/// The card that a message text stands for. `Debug` leaves the text out (`SEC-001`).
#[derive(Clone, PartialEq, Eq)]
pub struct MessageCard {
    /// Which of the fields below are set.
    pub kind: MessageCardKind,
    /// Puzzle, reminder or fireside day identifier.
    pub id: String,
    /// Reminder text; empty for the other kinds.
    pub text: String,
    /// When the reminder is due, in unix seconds; 0 for the other kinds.
    pub due_at: i64,
    /// Time to solve the puzzle; 0 for the other kinds.
    pub seconds: u32,
    /// Hints used for the puzzle; 0 for the other kinds.
    pub hints: u32,
    /// Chosen fireside option; `None` for the other kinds.
    pub choice: Option<FiresideChoice>,
}

impl fmt::Debug for MessageCard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MessageCard")
            .field("kind", &self.kind)
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// The card of a message body, if it is exactly one.
#[frb(ignore)]
pub(crate) fn message_card(body: &str) -> Option<MessageCard> {
    let empty = |kind, id| MessageCard {
        kind,
        id,
        text: String::new(),
        due_at: 0,
        seconds: 0,
        hints: 0,
        choice: None,
    };
    Some(match cards::parse(body)? {
        Card::Campfire {
            puzzle,
            seconds,
            hints,
        } => MessageCard {
            seconds,
            hints: hints.into(),
            ..empty(MessageCardKind::Campfire, puzzle.to_string())
        },
        Card::Reminder {
            id, text, due_at, ..
        } => MessageCard {
            text,
            due_at,
            ..empty(MessageCardKind::Reminder, id)
        },
        Card::ReminderDone { id, text } => MessageCard {
            text,
            ..empty(MessageCardKind::ReminderDone, id)
        },
        Card::Pick { day, choice } => MessageCard {
            choice: Some(choice.into()),
            ..empty(MessageCardKind::Pick, day.to_string())
        },
    })
}

/// Extra rule for a Campfire puzzle's night.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CampfireNight {
    /// No extra rule.
    Clear,
    /// Wet cells cannot hold a fire.
    Rain,
    /// At most one fire on each top-left to bottom-right diagonal.
    WindFalling,
    /// At most one fire on each bottom-left to top-right diagonal.
    WindRising,
    /// Smoking cells hold no fire and need one fire right next to them.
    Smoke,
}

/// One Campfire puzzle and how far the user is with it.
#[derive(Clone, PartialEq, Eq)]
pub struct CampfireBoard {
    /// Puzzle identifier.
    pub puzzle_id: String,
    /// Cells on one side.
    pub size: u32,
    /// The camp of every cell, row by row, from 0.
    pub areas: Vec<u8>,
    /// One character per cell: `.` empty, `x` mark, `f` fire.
    pub cells: String,
    /// Time spent, in milliseconds.
    pub active_ms: i64,
    /// Hints used.
    pub hints: u32,
    /// When it was solved, in unix seconds.
    pub solved_at: Option<i64>,
    /// Cells with a fire that breaks a rule.
    pub conflicts: Vec<u8>,
    /// Extra rule for this puzzle's night.
    pub night: CampfireNight,
    /// Wet or smoking cells in row-major order; empty for clear and wind nights.
    pub night_cells: Vec<u8>,
    /// Whether a rule of the night is broken right now.
    pub night_broken: bool,
}

impl fmt::Debug for CampfireBoard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CampfireBoard").finish_non_exhaustive()
    }
}

impl From<GameState> for CampfireBoard {
    fn from(state: GameState) -> Self {
        let (night, night_cells) = match &state.puzzle.night {
            Night::Clear => (CampfireNight::Clear, Vec::new()),
            Night::Rain(wet) => (CampfireNight::Rain, wet.clone()),
            Night::Wind(Slope::Falling) => (CampfireNight::WindFalling, Vec::new()),
            Night::Wind(Slope::Rising) => (CampfireNight::WindRising, Vec::new()),
            Night::Smoke(smoking) => (CampfireNight::Smoke, smoking.clone()),
        };
        Self {
            puzzle_id: state.puzzle.id.to_string(),
            size: state.puzzle.size.into(),
            areas: state.puzzle.areas.clone(),
            cells: state.cells,
            active_ms: state.active_ms,
            hints: state.hints.into(),
            solved_at: state.solved_at,
            conflicts: state.conflicts,
            night,
            night_cells,
            night_broken: state.night_broken,
        }
    }
}

#[frb(ignore)]
pub(crate) fn puzzle_id(id: &str) -> Result<PuzzleId, BridgeError> {
    Ok(id.parse()?)
}

/// Open a puzzle with what was done before. An identifier that isn't valid is an error.
pub async fn campfire_open(puzzle_id: String) -> Result<CampfireBoard, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        Ok(chat.game(self::puzzle_id(&puzzle_id)?).await?.into())
    }))
    .await
}

/// Keep the board and check it. A solved game never changes any more.
pub async fn campfire_save(
    puzzle_id: String,
    cells: String,
    active_ms: i64,
) -> Result<CampfireBoard, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let id = self::puzzle_id(&puzzle_id)?;
        Ok(chat.save_game(id, cells, active_ms).await?.into())
    }))
    .await
}

/// Place the next fire or take a wrong one away on the board last saved, and count it.
pub async fn campfire_hint(
    puzzle_id: String,
    active_ms: i64,
) -> Result<CampfireBoard, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let id = self::puzzle_id(&puzzle_id)?;
        Ok(chat.hint_game(id, active_ms).await?.into())
    }))
    .await
}

/// Identifiers of the solved daily puzzles from one to another, both included.
pub async fn campfire_solved_days(
    from_id: String,
    to_id: String,
) -> Result<Vec<String>, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let days = chat
            .solved_days(puzzle_id(&from_id)?, puzzle_id(&to_id)?)
            .await?;
        Ok(days.iter().map(PuzzleId::to_string).collect())
    }))
    .await
}

/// Which of these puzzles the user has solved. Invalid IDs are left out; only the first 200 valid
/// IDs are looked up.
pub async fn campfire_solved(puzzle_ids: Vec<String>) -> Result<Vec<String>, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let ids = puzzle_ids.iter().filter_map(|id| id.parse().ok()).collect();
        let solved = chat.solved_games(ids).await?;
        Ok(solved.iter().map(PuzzleId::to_string).collect())
    }))
    .await
}

/// The message that shares a solved puzzle; send it like any other message.
pub async fn campfire_share_text(puzzle_id: String) -> Result<String, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        Ok(chat.game_card(self::puzzle_id(&puzzle_id)?).await?)
    }))
    .await
}

/// One reminder. Times are unix seconds. `Debug` leaves the text out (`SEC-001`).
#[derive(Clone, PartialEq, Eq)]
pub struct ReminderEntry {
    /// Reminder identifier.
    pub id: String,
    /// What to be reminded of.
    pub text: String,
    /// When it is due.
    pub due_at: i64,
    /// The chat it belongs to.
    pub conversation_id: Option<String>,
    /// Handle of the other person of that chat.
    pub peer_handle: Option<String>,
    /// Whether it is meant for both people of the chat.
    pub shared: bool,
    /// When it was done.
    pub done_at: Option<i64>,
}

impl fmt::Debug for ReminderEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReminderEntry")
            .field("id", &self.id)
            .field("due_at", &self.due_at)
            .field("shared", &self.shared)
            .field("done_at", &self.done_at)
            .finish_non_exhaustive()
    }
}

impl From<ReminderRow> for ReminderEntry {
    fn from(row: ReminderRow) -> Self {
        let reminder = row.reminder;
        Self {
            id: reminder.id,
            text: reminder.text,
            due_at: reminder.due_at,
            conversation_id: reminder.conversation_id.map(|id| id.to_string()),
            peer_handle: row.peer_handle,
            shared: reminder.shared,
            done_at: reminder.done_at,
        }
    }
}

/// What became of a reminder that was to be added or moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReminderResult {
    /// It is stored.
    Stored,
    /// Too many reminders are open.
    Full,
    /// The time is over.
    TimePast,
    /// The text is empty, too long or has characters that are not allowed.
    Text,
    /// The chat takes no message.
    CannotShare,
    /// There is no open reminder with this identifier.
    Gone,
}

impl<T> From<Result<T, ReminderRefused>> for ReminderResult {
    fn from(answer: Result<T, ReminderRefused>) -> Self {
        match answer {
            Ok(_) => Self::Stored,
            Err(ReminderRefused::Full) => Self::Full,
            Err(ReminderRefused::TimePast) => Self::TimePast,
            Err(ReminderRefused::Text) => Self::Text,
            Err(ReminderRefused::CannotShare) => Self::CannotShare,
            Err(ReminderRefused::Gone) => Self::Gone,
        }
    }
}

/// Answer of [`reminder_add`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderAddResult {
    /// What happened.
    pub result: ReminderResult,
    /// The identifier; only with `Stored`.
    pub id: Option<String>,
}

/// All reminders, open ones first. Ones done more than 30 days ago are removed.
pub async fn reminder_list() -> Result<Vec<ReminderEntry>, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let rows = chat.reminders().await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }))
    .await
}

/// Add a reminder. A shared one also sends its card to the chat.
pub async fn reminder_add(
    text: String,
    due_at: i64,
    offset_minutes: i32,
    conversation_id: Option<String>,
    shared: bool,
) -> Result<ReminderAddResult, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let conversation_id = conversation_id
            .map(|id| id.parse().map_err(|_| CoreError::InvalidInput))
            .transpose()?;
        let new = NewReminder {
            text,
            due_at,
            offset_minutes,
            conversation_id,
            shared,
        };
        let added = chat.add_reminder(new).await?;
        let id = added.as_ref().ok().map(|reminder| reminder.id.clone());
        Ok(ReminderAddResult {
            result: added.into(),
            id,
        })
    }))
    .await
}

/// Add the reminder of a card in a chat to the user's own list. Harmless a second time.
pub async fn reminder_accept(
    id: String,
    text: String,
    due_at: i64,
    offset_minutes: i32,
    conversation_id: String,
) -> Result<ReminderResult, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let conversation = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let new = NewReminder {
            text,
            due_at,
            offset_minutes,
            conversation_id: Some(conversation),
            shared: true,
        };
        Ok(chat.accept_reminder(id, new).await?.into())
    }))
    .await
}

/// Give an open reminder another time, only on the user's own list.
pub async fn reminder_move(
    id: String,
    due_at: i64,
    offset_minutes: i32,
) -> Result<ReminderResult, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        Ok(chat.move_reminder(id, due_at, offset_minutes).await?.into())
    }))
    .await
}

/// Mark a reminder as done. The first time for a shared one also queues a message that tells
/// the other person, unless the chat takes no message or says so already.
pub async fn reminder_done(id: String) -> Result<(), BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        Ok(chat.finish_reminder(id).await?)
    }))
    .await
}

/// Remove a reminder from the user's own list.
pub async fn reminder_delete(id: String) -> Result<(), BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        Ok(chat.delete_reminder(id).await?)
    }))
    .await
}

/// Look whether messages of this chat, or of all chats, say that a shared reminder is done.
/// True when the list changed.
pub async fn reminder_refresh(conversation_id: Option<String>) -> Result<bool, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let only = conversation_id
            .map(|id| id.parse().map_err(|_| CoreError::InvalidInput))
            .transpose()?;
        Ok(chat.refresh_reminders(only).await?)
    }))
    .await
}

/// The two choices of a day's fireside question. `Debug` leaves the texts out (`SEC-001`).
#[derive(Clone, PartialEq, Eq)]
pub struct FiresideQuestion {
    /// First choice.
    pub first: String,
    /// Second choice.
    pub second: String,
}

impl fmt::Debug for FiresideQuestion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FiresideQuestion").finish_non_exhaustive()
    }
}

/// What became of sending a fireside answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FiresideResult {
    /// The answer was queued to send.
    Sent,
    /// This user already answered this day's question in this chat.
    AlreadyAnswered,
    /// The chat takes no message.
    CannotShare,
}

impl<T> From<Result<T, PickRefused>> for FiresideResult {
    fn from(answer: Result<T, PickRefused>) -> Self {
        match answer {
            Ok(_) => Self::Sent,
            Err(PickRefused::AlreadyAnswered) => Self::AlreadyAnswered,
            Err(PickRefused::CannotShare) => Self::CannotShare,
        }
    }
}

/// The first fireside answer of each person in a chat for one day.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FiresideAnswers {
    /// This user's first answer (confirmed or waiting), if any.
    pub mine: Option<FiresideChoice>,
    /// The other person's first confirmed answer, if any.
    pub theirs: Option<FiresideChoice>,
}

impl fmt::Debug for FiresideAnswers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FiresideAnswers").finish_non_exhaustive()
    }
}

impl From<(Option<Choice>, Option<Choice>)> for FiresideAnswers {
    fn from((mine, theirs): (Option<Choice>, Option<Choice>)) -> Self {
        Self {
            mine: mine.map(Into::into),
            theirs: theirs.map(Into::into),
        }
    }
}

#[frb(ignore)]
fn parse_day(day: &str) -> Result<Day, BridgeError> {
    Ok(day.parse()?)
}

/// Return the two choices of `day`'s fireside question (`YYYY-MM-DD`). An invalid day is an error.
#[frb(sync)]
pub fn fireside_question(day: String) -> Result<FiresideQuestion, BridgeError> {
    guard(|| {
        let day = parse_day(&day)?;
        let (first, second) = question_today(day);
        Ok(FiresideQuestion {
            first: first.to_owned(),
            second: second.to_owned(),
        })
    })
}

/// Queue this user's answer to `day`'s fireside question in `conversation_id`.
pub async fn fireside_answer(
    conversation_id: String,
    day: String,
    choice: FiresideChoice,
) -> Result<FiresideResult, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let conversation = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let day = parse_day(&day)?;
        Ok(chat
            .pick_send(conversation, day, choice.into())
            .await?
            .into())
    }))
    .await
}

/// Read the first fireside answer of each person in `conversation_id` for `day`.
pub async fn fireside_answers(
    conversation_id: String,
    day: String,
) -> Result<FiresideAnswers, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let conversation = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let day = parse_day(&day)?;
        Ok(chat.picks(conversation, day).await?.into())
    }))
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use relay_core::campfire::Puzzle;
    use std::sync::Arc;

    #[test]
    fn fireside_choice_debug_does_not_reveal_the_answer() {
        let first = format!("{:?}", FiresideChoice::First);
        let second = format!("{:?}", FiresideChoice::Second);
        assert_eq!(first, second);
        assert!(!first.to_lowercase().contains("first"));
        assert!(!first.to_lowercase().contains("second"));
    }

    #[test]
    fn cards_reach_the_app_with_their_fields_and_without_text_in_debug() {
        let body = "Reminder for both of us: buy milk\n2026-12-31 18:00 UTC+05:30\n[relay reminder 1 23456789ab 1798720200 330]";
        let card = message_card(body).unwrap();
        assert_eq!(card.kind, MessageCardKind::Reminder);
        assert_eq!(
            (card.text.as_str(), card.due_at, card.choice),
            ("buy milk", 1_798_720_200, None)
        );
        assert!(!format!("{card:?}").contains("milk"));
        let body =
            "Campfire 2026-12-31: solved in 3:42, 1 hint.\n[relay campfire 1 d-2026-12-31 222 1]";
        let card = message_card(body).unwrap();
        assert_eq!(card.id, "d-2026-12-31");
        assert_eq!((card.seconds, card.hints, card.choice), (222, 1, None));
        let done = message_card("Done: x\n[relay reminder-done 1 23456789ab]").unwrap();
        assert_eq!(done.kind, MessageCardKind::ReminderDone);
        assert_eq!(done.choice, None);
        let pick_first = message_card(
            "Fireside question 2026-12-31: Quiz or puzzle? I choose quiz.\n[relay campfire-pick 1 2026-12-31 a]",
        )
        .unwrap();
        assert_eq!(pick_first.kind, MessageCardKind::Pick);
        assert_eq!(pick_first.id, "2026-12-31");
        assert!(pick_first.text.is_empty());
        assert_eq!(pick_first.choice, Some(FiresideChoice::First));
        assert!(!format!("{pick_first:?}").contains("quiz"));
        let pick = message_card(
            "Fireside question 2026-12-31: Quiz or puzzle? I choose puzzle.\n[relay campfire-pick 1 2026-12-31 b]",
        )
        .unwrap();
        assert_eq!(pick.kind, MessageCardKind::Pick);
        assert_eq!(pick.id, "2026-12-31");
        assert!(pick.text.is_empty());
        assert_eq!(pick.choice, Some(FiresideChoice::Second));
        assert!(!format!("{pick:?}").contains("puzzle"));
        assert_eq!(format!("{pick_first:?}"), format!("{pick:?}"));
        assert_eq!(message_card("buy milk"), None);
    }

    #[test]
    fn every_refusal_has_its_own_result() {
        for (refused, result) in [
            (ReminderRefused::Full, ReminderResult::Full),
            (ReminderRefused::TimePast, ReminderResult::TimePast),
            (ReminderRefused::Text, ReminderResult::Text),
            (ReminderRefused::CannotShare, ReminderResult::CannotShare),
            (ReminderRefused::Gone, ReminderResult::Gone),
        ] {
            assert_eq!(ReminderResult::from(Err::<(), _>(refused)), result);
        }
        assert_eq!(ReminderResult::from(Ok(())), ReminderResult::Stored);

        for (refused, result) in [
            (
                PickRefused::AlreadyAnswered,
                FiresideResult::AlreadyAnswered,
            ),
            (PickRefused::CannotShare, FiresideResult::CannotShare),
        ] {
            assert_eq!(FiresideResult::from(Err::<(), _>(refused)), result);
        }
        assert_eq!(FiresideResult::from(Ok(())), FiresideResult::Sent);
    }

    #[test]
    fn campfire_board_maps_every_night_and_night_broken() {
        let base_puzzle = |night| {
            Arc::new(Puzzle {
                id: "d-2027-01-01".parse().unwrap(),
                size: 6,
                areas: (0..36).collect(),
                night,
            })
        };
        for (night, expected_night, expected_cells, night_broken) in [
            (Night::Clear, CampfireNight::Clear, Vec::new(), false),
            (
                Night::Rain(vec![1, 8]),
                CampfireNight::Rain,
                vec![1, 8],
                true,
            ),
            (
                Night::Wind(Slope::Falling),
                CampfireNight::WindFalling,
                Vec::new(),
                true,
            ),
            (
                Night::Wind(Slope::Rising),
                CampfireNight::WindRising,
                Vec::new(),
                false,
            ),
            (
                Night::Smoke(vec![7, 30]),
                CampfireNight::Smoke,
                vec![7, 30],
                true,
            ),
        ] {
            let state = GameState {
                puzzle: base_puzzle(night),
                cells: ".".repeat(36),
                active_ms: 12_345,
                hints: 2,
                solved_at: Some(99),
                conflicts: vec![1],
                night_broken,
            };
            let board = CampfireBoard::from(state);
            assert_eq!(board.puzzle_id, "d-2027-01-01");
            assert_eq!(board.size, 6);
            assert_eq!(board.areas, (0..36).collect::<Vec<_>>());
            assert_eq!(board.cells, ".".repeat(36));
            assert_eq!(board.active_ms, 12_345);
            assert_eq!(board.hints, 2);
            assert_eq!(board.solved_at, Some(99));
            assert_eq!(board.conflicts, vec![1]);
            assert_eq!(board.night, expected_night);
            assert_eq!(board.night_cells, expected_cells);
            assert_eq!(board.night_broken, night_broken);
        }
    }

    #[test]
    fn fireside_question_and_mappings_cover_valid_and_invalid_inputs() {
        let q = fireside_question("2026-12-31".into()).unwrap();
        assert_eq!(
            q,
            FiresideQuestion {
                first: "quiz".into(),
                second: "puzzle".into(),
            }
        );
        let debug = format!("{q:?}");
        assert!(!debug.contains("quiz"));
        assert!(!debug.contains("puzzle"));

        assert_eq!(
            fireside_question("2026-01-01".into()).unwrap(),
            FiresideQuestion {
                first: "mountains".into(),
                second: "sea".into(),
            }
        );
        for bad in [
            "2025-12-31",
            "2200-01-01",
            "2026-02-29",
            "2100-02-29",
            "2026-2-01",
            "bad",
        ] {
            assert_eq!(
                fireside_question(bad.into()).unwrap_err(),
                BridgeError::from(CoreError::InvalidInput)
            );
        }
        assert!(fireside_question("2028-02-29".into()).is_ok());

        assert_eq!(FiresideChoice::from(Choice::First), FiresideChoice::First);
        assert_eq!(FiresideChoice::from(Choice::Second), FiresideChoice::Second);
        assert_eq!(Choice::from(FiresideChoice::First), Choice::First);
        assert_eq!(Choice::from(FiresideChoice::Second), Choice::Second);

        let answers = FiresideAnswers {
            mine: Some(FiresideChoice::First),
            theirs: Some(FiresideChoice::Second),
        };
        let swapped = FiresideAnswers {
            mine: Some(FiresideChoice::Second),
            theirs: Some(FiresideChoice::First),
        };
        assert_eq!(format!("{answers:?}"), format!("{swapped:?}"));

        for (raw, expected) in [
            ((None, None), (None, None)),
            (
                (Some(Choice::First), None),
                (Some(FiresideChoice::First), None),
            ),
            (
                (None, Some(Choice::Second)),
                (None, Some(FiresideChoice::Second)),
            ),
            (
                (Some(Choice::First), Some(Choice::Second)),
                (Some(FiresideChoice::First), Some(FiresideChoice::Second)),
            ),
            (
                (Some(Choice::Second), Some(Choice::First)),
                (Some(FiresideChoice::Second), Some(FiresideChoice::First)),
            ),
        ] {
            assert_eq!(
                FiresideAnswers::from(raw),
                FiresideAnswers {
                    mine: expected.0,
                    theirs: expected.1,
                }
            );
        }
    }
}

//! Reminders (ADR-077) and the cards that share them in a chat (ADR-075). The rules live
//! in relay-core; no `Debug` output here holds a text (`SEC-001`).
#![forbid(unsafe_code)]
use super::{BridgeError, chat::with_chat, guard_async};
use flutter_rust_bridge::frb;
use relay_core::{
    CoreError,
    cards::{self, Card},
    chat::together::{NewReminder, ReminderRefused, ReminderRow},
};
use std::fmt;

/// What a message card is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageCardKind {
    /// A reminder for both people.
    Reminder,
    /// A shared reminder is done.
    ReminderDone,
}

/// The card that a message text stands for. `Debug` leaves the text out (`SEC-001`).
#[derive(Clone, PartialEq, Eq)]
pub struct MessageCard {
    /// What the card says.
    pub kind: MessageCardKind,
    /// Reminder identifier.
    pub id: String,
    /// Reminder text.
    pub text: String,
    /// When the reminder is due, in unix seconds; 0 for one that is done.
    pub due_at: i64,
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
    Some(match cards::parse(body)? {
        Card::Reminder {
            id, text, due_at, ..
        } => MessageCard {
            kind: MessageCardKind::Reminder,
            id,
            text,
            due_at,
        },
        Card::ReminderDone { id, text } => MessageCard {
            kind: MessageCardKind::ReminderDone,
            id,
            text,
            due_at: 0,
        },
    })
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn cards_reach_the_app_with_their_fields_and_without_text_in_debug() {
        let body = "Reminder for both of us: buy milk\n2026-12-31 18:00 UTC+05:30\n[relay reminder 1 23456789ab 1798720200 330]";
        let card = message_card(body).unwrap();
        assert_eq!(card.kind, MessageCardKind::Reminder);
        assert_eq!(
            (card.text.as_str(), card.due_at),
            ("buy milk", 1_798_720_200)
        );
        assert!(!format!("{card:?}").contains("milk"));
        let done = message_card("Done: x\n[relay reminder-done 1 23456789ab]").unwrap();
        assert_eq!(done.kind, MessageCardKind::ReminderDone);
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
    }
}

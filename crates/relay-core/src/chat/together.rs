//! Reminders (ADR-077) of this store's user.
use super::{ChatService, pending_send};
use crate::{
    AccountApi, CoreError,
    cards::{self, Card},
    chat::ports::ChatApi,
};
use relay_domain::{ClientMessageId, ConversationId, IdGenerator, UuidV7Generator};
use relay_storage::{ConversationOverview, Reminder, ReminderAdded, StorageError, Store};
use std::time::{SystemTime, UNIX_EPOCH};

/// Done reminders are kept this long, in seconds.
const DONE_KEPT: i64 = 30 * 24 * 60 * 60;

/// A reminder with the handle of the other person of its chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReminderRow {
    /// The stored reminder.
    pub reminder: Reminder,
    /// Handle of the other person, when the chat is known and the person still exists.
    pub peer_handle: Option<String>,
}

/// A reminder to be added.
#[derive(Clone)]
pub struct NewReminder {
    /// What to be reminded of.
    pub text: String,
    /// When it is due, in unix seconds.
    pub due_at: i64,
    /// Offset from UTC, in minutes, that the time was chosen in.
    pub offset_minutes: i32,
    /// The chat it belongs to.
    pub conversation_id: Option<ConversationId>,
    /// Whether the other person of the chat gets a card for it.
    pub shared: bool,
}

/// Why a reminder was not added or moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReminderRefused {
    /// Too many are open.
    Full,
    /// The time is over.
    TimePast,
    /// The text is empty, too long or has characters that are not allowed.
    Text,
    /// The chat takes no message.
    CannotShare,
    /// There is no open reminder with this id.
    Gone,
}

fn unix_seconds() -> Result<i64, CoreError> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| CoreError::Internal)?;
    i64::try_from(elapsed.as_secs()).map_err(|_| CoreError::Internal)
}

/// Ten characters that cards accept, from the random part of a new UUID.
fn new_reminder_id() -> String {
    const LETTERS: &[u8; 31] = b"23456789abcdefghjkmnpqrstuvwxyz";
    let mut random = UuidV7Generator.new_id().as_u128() & ((1 << 62) - 1);
    (0..10)
        .map(|_| {
            let letter = LETTERS[usize::try_from(random % 31).unwrap_or_default()];
            random /= 31;
            char::from(letter)
        })
        .collect()
}

/// Whether the user can send a message in this chat.
fn takes_messages(chat: &ConversationOverview) -> bool {
    let row = &chat.conversation;
    !row.peer_deleted
        && !row
            .contact_state
            .is_some_and(|state| state.blocked_by_me || state.ended_by_me)
}

/// Whether the chat has the message that says this shared reminder is done. Both people have
/// the same text, so the message is known exactly and nothing else in the chat can hide it.
fn told_done(s: &Store, chat: ConversationId, reminder: &Reminder) -> Result<bool, StorageError> {
    let card = Card::ReminderDone {
        id: reminder.id.clone(),
        text: reminder.text.clone(),
    };
    card.body()
        .map_or(Ok(false), |body| s.has_message(chat, &body))
}

impl<A: ChatApi, B: AccountApi> ChatService<A, B> {
    /// All reminders, open ones first, each group by due time.
    pub async fn reminders(&self) -> Result<Vec<ReminderRow>, CoreError> {
        let kept_from = unix_seconds()? - DONE_KEPT;
        self.store
            .run(move |s| {
                s.prune_reminders(kept_from)?;
                let chats = s.conversations()?;
                let rows = s.reminders()?.into_iter().map(|reminder| ReminderRow {
                    peer_handle: chats
                        .iter()
                        .find(|chat| Some(chat.id) == reminder.conversation_id)
                        .filter(|chat| !chat.peer_deleted)
                        .map(|chat| chat.peer_handle.clone()),
                    reminder,
                });
                Ok(rows.collect())
            })
            .await
    }

    /// Adds a reminder and, for a shared one, queues its card in the chat.
    pub async fn add_reminder(
        &self,
        new: NewReminder,
    ) -> Result<Result<Reminder, ReminderRefused>, CoreError> {
        let now = unix_seconds()?;
        let Ok(text) = cards::clean_text(&new.text) else {
            return Ok(Err(ReminderRefused::Text));
        };
        if new.due_at <= now {
            return Ok(Err(ReminderRefused::TimePast));
        }
        let reminder = Reminder {
            id: new_reminder_id(),
            text: text.clone(),
            due_at: new.due_at,
            offset_minutes: new.offset_minutes,
            conversation_id: new.conversation_id,
            shared: new.shared,
            done_at: None,
            created_at: now,
        };
        // Also checks the time and the offset, for a reminder that is not shared.
        let body = Card::Reminder {
            id: reminder.id.clone(),
            text,
            due_at: new.due_at,
            offset_minutes: new.offset_minutes,
        }
        .body()?;
        let card = match (new.shared, new.conversation_id) {
            (true, Some(chat)) => Some(pending_send(
                ClientMessageId(UuidV7Generator.new_id()),
                chat,
                body,
            )?),
            (true, None) => return Err(CoreError::InvalidInput),
            (false, _) => None,
        };
        let own = self.self_user_id;
        let shared_in = card.as_ref().map(|card| card.conversation_id);
        let added = self
            .store
            .run(move |s| {
                if let Some(chat) = shared_in
                    && !s
                        .overview(own, None, chat)?
                        .as_ref()
                        .is_some_and(takes_messages)
                {
                    return Ok(Err(ReminderRefused::CannotShare));
                }
                match s.add_reminder(&reminder, card.as_ref())? {
                    ReminderAdded::Stored => {}
                    ReminderAdded::Existing => return Err(StorageError::Database),
                    ReminderAdded::Full => return Ok(Err(ReminderRefused::Full)),
                }
                Ok(Ok(reminder))
            })
            .await?;
        if let (Ok(_), Some(chat)) = (&added, shared_in) {
            self.announce_queued(chat);
        }
        Ok(added)
    }

    /// Adds the reminder of a card in a chat to the user's own list. Harmless when it is
    /// there already.
    pub async fn accept_reminder(
        &self,
        id: String,
        new: NewReminder,
    ) -> Result<Result<(), ReminderRefused>, CoreError> {
        let now = unix_seconds()?;
        let chat = new.conversation_id.ok_or(CoreError::InvalidInput)?;
        let Ok(text) = cards::clean_text(&new.text) else {
            return Ok(Err(ReminderRefused::Text));
        };
        Card::Reminder {
            id: id.clone(),
            text: text.clone(),
            due_at: new.due_at,
            offset_minutes: new.offset_minutes,
        }
        .body()?;
        if new.due_at <= now {
            return Ok(Err(ReminderRefused::TimePast));
        }
        let reminder = Reminder {
            id,
            text,
            due_at: new.due_at,
            offset_minutes: new.offset_minutes,
            conversation_id: Some(chat),
            shared: true,
            done_at: None,
            created_at: now,
        };
        self.store
            .run(move |s| match s.add_reminder(&reminder, None)? {
                ReminderAdded::Full => Ok(Err(ReminderRefused::Full)),
                ReminderAdded::Existing => Ok(Ok(())),
                ReminderAdded::Stored => {
                    // The other person may have finished it before it was added here.
                    if told_done(s, chat, &reminder)? {
                        s.finish_reminder(&reminder.id, now, None)?;
                    }
                    Ok(Ok(()))
                }
            })
            .await
    }

    /// Gives an open reminder another time, only on the user's own list.
    pub async fn move_reminder(
        &self,
        id: String,
        due_at: i64,
        offset_minutes: i32,
    ) -> Result<Result<(), ReminderRefused>, CoreError> {
        if due_at <= unix_seconds()? {
            return Ok(Err(ReminderRefused::TimePast));
        }
        if !cards::valid_time(due_at, offset_minutes) {
            return Err(CoreError::InvalidInput);
        }
        let moved = self
            .store
            .run(move |s| s.move_reminder(&id, due_at, offset_minutes))
            .await?;
        Ok(if moved {
            Ok(())
        } else {
            Err(ReminderRefused::Gone)
        })
    }

    /// Marks a reminder as done. The first time for a shared one also tells the other person,
    /// if the chat takes messages and doesn't say so already.
    pub async fn finish_reminder(&self, id: String) -> Result<(), CoreError> {
        let now = unix_seconds()?;
        let own = self.self_user_id;
        let told = self
            .store
            .run(move |s| {
                let Some(reminder) = s.reminder(&id)? else {
                    return Ok(None);
                };
                let chat = match reminder.conversation_id {
                    Some(chat) if reminder.shared && !told_done(s, chat, &reminder)? => s
                        .overview(own, None, chat)?
                        .as_ref()
                        .is_some_and(takes_messages)
                        .then_some(chat),
                    _ => None,
                };
                // The text was checked when it was stored, so there is always a message.
                let message = chat.and_then(|chat| {
                    let card = Card::ReminderDone {
                        id: id.clone(),
                        text: reminder.text,
                    };
                    let id = ClientMessageId(UuidV7Generator.new_id());
                    card.body()
                        .and_then(|body| pending_send(id, chat, body))
                        .ok()
                });
                let first = s.finish_reminder(&id, now, message.as_ref())?;
                Ok(message.filter(|_| first).map(|m| m.conversation_id))
            })
            .await?;
        if let Some(chat) = told {
            self.announce_queued(chat);
        }
        Ok(())
    }

    /// Removes a reminder from the user's own list.
    pub async fn delete_reminder(&self, id: String) -> Result<(), CoreError> {
        self.store
            .run(move |s| s.delete_reminder(&id))
            .await
            .map(|_| ())
    }

    /// Marks the open shared reminders of a chat, or of all chats, as done when a message
    /// says so. True when one changed.
    pub async fn refresh_reminders(&self, only: Option<ConversationId>) -> Result<bool, CoreError> {
        let now = unix_seconds()?;
        self.store
            .run(move |s| {
                let mut changed = false;
                for reminder in s.open_shared_reminders()? {
                    let Some(chat) = reminder.conversation_id else {
                        continue;
                    };
                    if only.is_none_or(|only| only == chat) && told_done(s, chat, &reminder)? {
                        changed |= s.finish_reminder(&reminder.id, now, None)?;
                    }
                }
                Ok(changed)
            })
            .await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests;

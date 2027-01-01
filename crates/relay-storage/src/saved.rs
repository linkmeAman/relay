//! Session-local bookmarks; message bodies remain only in the messages table (ADR-080).

use crate::{
    ConfirmedMessage, StorageError, Store, decode_id, decode_sequence, drafts::ENDED_SESSION_KEY,
};
use relay_domain::{ConversationId, MessageId, SequenceNumber, SessionId, UserId};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{collections::HashSet, fmt};

const HISTORY_ABSENT_PREFIX: &str = "history_absent:";

/// Result of a save attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveMessageResult {
    /// The entry exists, including when it was already saved.
    Saved,
    /// The session already has 500 entries.
    Full,
    /// The message is missing, parked, or the session has ended.
    NotAvailable,
}

/// A saved entry with its current message, if it can be displayed.
#[derive(Clone, PartialEq, Eq)]
pub struct SavedMessage {
    /// Saved message identifier.
    pub message_id: MessageId,
    /// Conversation identifier.
    pub conversation_id: ConversationId,
    /// Time the entry was first saved.
    pub saved_at: String,
    /// Current display details, absent for missing or parked messages.
    pub available: Option<SavedMessageContent>,
}

/// Display details obtained from the current message, never copied into saved storage.
#[derive(Clone, PartialEq, Eq)]
pub struct SavedMessageContent {
    /// The chat-list name, if the conversation is known.
    pub peer_name: Option<String>,
    /// Whether the peer is known to be deleted.
    pub peer_deleted: bool,
    /// Whether the signed-in user sent the message.
    pub sender_is_me: bool,
    /// Up to 500 Unicode scalar values, around the first search hit when present.
    pub text: String,
    /// Time the message was sent.
    pub sent_at: String,
}

impl fmt::Debug for SavedMessageContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedMessageContent")
            .field("sender_is_me", &self.sender_is_me)
            .field("sent_at", &self.sent_at)
            .finish_non_exhaustive()
    }
}
impl fmt::Debug for SavedMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedMessage")
            .field("message_id", &self.message_id)
            .field("conversation_id", &self.conversation_id)
            .field("saved_at", &self.saved_at)
            .field("available", &self.available)
            .finish()
    }
}

impl Store {
    /// Upserts a message and reports a saved entry's change in readability.
    pub fn upsert_confirmed_saved(
        &mut self,
        message: &ConfirmedMessage,
        own: UserId,
        session: Option<SessionId>,
    ) -> Result<bool, StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before = saved_readable(&tx, message, session)?;
        crate::upsert_message(&tx, message, own)?;
        let changed = before.is_some() && saved_readable(&tx, message, session)? != before;
        tx.commit()?;
        Ok(changed)
    }

    /// Applies a history page and its known absences as one transaction.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_saved_history_page(
        &mut self,
        conversation: ConversationId,
        wanted: MessageId,
        own: UserId,
        session: SessionId,
        before: Option<SequenceNumber>,
        rows: &[ConfirmedMessage],
        reached_start: bool,
    ) -> Result<bool, StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut changed = false;
        for row in rows {
            let readable = saved_readable(&tx, row, Some(session))?;
            crate::upsert_message(&tx, row, own)?;
            changed |= row.id == wanted
                || (readable.is_some() && saved_readable(&tx, row, Some(session))? != readable);
        }
        let sequences: Vec<_> = rows.iter().map(|row| row.sequence_number).collect();
        record_history_absences(&tx, conversation, before, &sequences, reached_start)?;
        tx.commit()?;
        Ok(changed)
    }

    /// The target's parked state and the next history boundary needed to reach it.
    pub fn saved_history_position(
        &self,
        conversation: ConversationId,
        message: MessageId,
    ) -> Result<(Option<bool>, Option<SequenceNumber>), StorageError> {
        let conversation_id = conversation;
        let conversation = conversation.to_string();
        let parked = self
            .conn
            .query_row(
                "SELECT parked FROM messages WHERE conversation_id = ?1 AND id = ?2",
                params![conversation, message.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        let mut stmt = self.conn.prepare("SELECT id, sequence_number FROM messages WHERE conversation_id = ?1 ORDER BY sequence_number DESC")?;
        let rows = stmt
            .query_map([&conversation], |r| {
                Ok((r.get::<_, String>(0)?, decode_sequence(r, 1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let message = message.to_string();
        let end = rows
            .iter()
            .position(|(id, _)| *id == message)
            .map_or(rows.len(), |index| (index + 21).min(rows.len()));
        let absent = history_absences(&self.conn, conversation_id)?;
        for pair in rows[..end].windows(2) {
            let (upper, lower) = (pair[0].1, pair[1].1);
            if upper > lower + 1
                && !absent
                    .iter()
                    .any(|&(start, end)| start <= lower + 1 && end >= upper - 1)
            {
                return Ok((parked, Some(SequenceNumber(upper))));
            }
        }
        Ok((
            parked,
            if parked.is_none() {
                rows.last().map(|row| SequenceNumber(row.1))
            } else {
                None
            },
        ))
    }

    /// Records sequence numbers a completed server history page proved absent.
    pub fn record_history_absences(
        &self,
        conversation: ConversationId,
        before: Option<SequenceNumber>,
        sequences: &[SequenceNumber],
        reached_start: bool,
    ) -> Result<(), StorageError> {
        record_history_absences(&self.conn, conversation, before, sequences, reached_start)
    }

    /// Saves a readable confirmed message, atomically enforcing the limit and session fence.
    pub fn save_message(
        &mut self,
        session: SessionId,
        conversation: ConversationId,
        message: MessageId,
        saved_at: &str,
    ) -> Result<SaveMessageResult, StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (session, conversation, message) = (
            session.to_string(),
            conversation.to_string(),
            message.to_string(),
        );
        let ended: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key = ?1 AND value = ?2)",
            params![ENDED_SESSION_KEY, session],
            |r| r.get(0),
        )?;
        if ended {
            return Ok(SaveMessageResult::NotAvailable);
        }
        let available: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE id = ?1 AND conversation_id = ?2 AND parked = 0)", params![message, conversation], |r| r.get(0))?;
        if !available {
            return Ok(SaveMessageResult::NotAvailable);
        }
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM saved_messages WHERE message_id = ?1 AND session_id = ?2)",
            params![message, session],
            |r| r.get(0),
        )?;
        if exists {
            return Ok(SaveMessageResult::Saved);
        }
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM saved_messages WHERE session_id = ?1",
            [&session],
            |r| r.get(0),
        )?;
        if count >= 500 {
            return Ok(SaveMessageResult::Full);
        }
        tx.execute("INSERT INTO saved_messages (message_id, conversation_id, session_id, saved_at) VALUES (?1, ?2, ?3, ?4)", params![message, conversation, session, saved_at])?;
        tx.commit()?;
        Ok(SaveMessageResult::Saved)
    }

    /// Removes an entry even if its message is no longer available.
    pub fn unsave_message(
        &self,
        session: SessionId,
        message: MessageId,
    ) -> Result<Option<ConversationId>, StorageError> {
        let session = session.to_string();
        let message = message.to_string();
        let conversation = self.conn.query_row("SELECT conversation_id FROM saved_messages WHERE message_id = ?1 AND session_id = ?2 AND NOT EXISTS (SELECT 1 FROM settings WHERE key = ?3 AND value = ?2)", params![message, session, ENDED_SESSION_KEY], |r| decode_id(r, 0)).optional()?;
        self.conn.execute("DELETE FROM saved_messages WHERE message_id = ?1 AND session_id = ?2 AND NOT EXISTS (SELECT 1 FROM settings WHERE key = ?3 AND value = ?2)", params![message, session, ENDED_SESSION_KEY])?;
        Ok(conversation)
    }

    /// IDs saved by the active session, including temporarily unavailable entries.
    pub fn saved_ids(&self, session: SessionId) -> Result<HashSet<MessageId>, StorageError> {
        let mut stmt = self.conn.prepare("SELECT message_id FROM saved_messages WHERE session_id = ?1 AND NOT EXISTS (SELECT 1 FROM settings WHERE key = ?2 AND value = ?1)")?;
        let rows = stmt.query_map(params![session.to_string(), ENDED_SESSION_KEY], |r| {
            decode_id(r, 0)
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Reads and searches at most 500 entries without a separate text index.
    pub fn saved_messages(
        &self,
        session: SessionId,
        own: UserId,
        conversation: Option<ConversationId>,
        query: Option<&str>,
    ) -> Result<Vec<SavedMessage>, StorageError> {
        let mut stmt = self.conn.prepare("SELECT s.message_id, s.conversation_id, s.saved_at, m.body, m.sender_id, m.created_at, c.peer_handle, EXISTS(SELECT 1 FROM deleted_authors a WHERE a.conversation_id = c.id AND a.actor_id = c.peer_user_id) FROM saved_messages s LEFT JOIN messages m ON m.id = s.message_id AND m.conversation_id = s.conversation_id AND m.parked = 0 LEFT JOIN conversations c ON c.id = s.conversation_id WHERE s.session_id = ?1 AND (?2 IS NULL OR s.conversation_id = ?2) AND NOT EXISTS (SELECT 1 FROM settings WHERE key = ?3 AND value = ?1) ORDER BY s.rowid DESC LIMIT 500")?;
        let rows = stmt.query_map(
            params![
                session.to_string(),
                conversation.map(|id| id.to_string()),
                ENDED_SESSION_KEY
            ],
            |r| {
                let body: Option<Vec<u8>> = r.get(3)?;
                Ok((
                    decode_id(r, 0)?,
                    decode_id(r, 1)?,
                    r.get::<_, String>(2)?,
                    body,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, bool>(7)?,
                ))
            },
        )?;
        let needle = query
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(|q| fold_search(q).map(|(_, c)| c).collect::<Vec<_>>());
        let own = own.to_string();
        let mut result = Vec::new();
        for row in rows {
            let (
                message_id,
                conversation_id,
                saved_at,
                body,
                sender,
                sent_at,
                peer_name,
                peer_deleted,
            ) = row?;
            let available = if let Some(body) = body {
                let text = String::from_utf8_lossy(&body);
                let hit = match &needle {
                    Some(needle) => match search_position(&text, needle) {
                        Some(hit) => Some(hit),
                        None => continue,
                    },
                    None => None,
                };
                Some(SavedMessageContent {
                    peer_name,
                    peer_deleted,
                    sender_is_me: sender.as_deref() == Some(own.as_str()),
                    text: excerpt(&text, hit),
                    sent_at: sent_at.ok_or(StorageError::Corrupt)?,
                })
            } else if needle.is_some() {
                continue;
            } else {
                None
            };
            result.push(SavedMessage {
                message_id,
                conversation_id,
                saved_at,
                available,
            });
        }
        Ok(result)
    }

    /// All local messages from the target (plus up to 20 older), newest first.
    pub fn messages_back_to(
        &self,
        conversation: ConversationId,
        message: MessageId,
    ) -> Result<Option<Vec<ConfirmedMessage>>, StorageError> {
        let (parked, gap) = self.saved_history_position(conversation, message)?;
        if parked != Some(false) || gap.is_some() {
            return Ok(None);
        }
        let conversation = conversation.to_string();
        let target: Option<i64> = self.conn.query_row("SELECT sequence_number FROM messages WHERE conversation_id = ?1 AND id = ?2 AND parked = 0", params![conversation, message.to_string()], |r| r.get(0)).optional()?;
        let Some(target) = target else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare("SELECT id, conversation_id, sender_id, client_message_id, sequence_number, body, created_at, parked FROM messages WHERE conversation_id = ?1 AND sequence_number >= coalesce((SELECT min(sequence_number) FROM (SELECT sequence_number FROM messages WHERE conversation_id = ?1 AND sequence_number < ?2 ORDER BY sequence_number DESC LIMIT 20)), ?2) ORDER BY sequence_number DESC")?;
        let rows = stmt.query_map(params![conversation, target], |r| {
            Ok(ConfirmedMessage {
                id: decode_id(r, 0)?,
                conversation_id: decode_id(r, 1)?,
                sender_id: decode_id(r, 2)?,
                client_message_id: decode_id(r, 3)?,
                sequence_number: SequenceNumber(decode_sequence(r, 4)?),
                body: r.get(5)?,
                created_at: r.get(6)?,
                parked: r.get(7)?,
            })
        })?;
        Ok(Some(rows.collect::<Result<_, _>>()?))
    }
}

fn saved_readable(
    conn: &Connection,
    message: &ConfirmedMessage,
    session: Option<SessionId>,
) -> Result<Option<bool>, StorageError> {
    let Some(session) = session else {
        return Ok(None);
    };
    Ok(conn.query_row(
        "SELECT m.id IS NOT NULL FROM saved_messages s LEFT JOIN messages m ON m.id = s.message_id AND m.conversation_id = s.conversation_id AND m.parked = 0 WHERE s.session_id = ?1 AND s.message_id = ?2 AND s.conversation_id = ?3 AND NOT EXISTS (SELECT 1 FROM settings WHERE key = ?4 AND value = ?1)",
        params![session.to_string(), message.id.to_string(), message.conversation_id.to_string(), ENDED_SESSION_KEY],
        |r| r.get(0),
    ).optional()?)
}

fn record_history_absences(
    conn: &Connection,
    conversation: ConversationId,
    before: Option<SequenceNumber>,
    sequences: &[SequenceNumber],
    reached_start: bool,
) -> Result<(), StorageError> {
    let mut ranges = history_absences(conn, conversation)?;
    let mut upper = before.map(|n| n.0);
    for sequence in sequences {
        if let Some(bound) = upper
            && bound > sequence.0 + 1
        {
            ranges.push((sequence.0 + 1, bound - 1));
        }
        upper = Some(sequence.0);
    }
    if reached_start
        && let Some(bound) = upper
        && bound > 1
    {
        ranges.push((1, bound - 1));
    }
    ranges.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for (start, end) in ranges {
        if let Some(last) = merged.last_mut()
            && start <= last.1.saturating_add(1)
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    if merged.is_empty() {
        return Ok(());
    }
    let value = merged
        .iter()
        .map(|(start, end)| format!("{start}:{end}"))
        .collect::<Vec<_>>()
        .join(",");
    conn.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![format!("{HISTORY_ABSENT_PREFIX}{conversation}"), value])?;
    Ok(())
}

fn history_absences(
    conn: &Connection,
    conversation: ConversationId,
) -> Result<Vec<(u64, u64)>, StorageError> {
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [format!("{HISTORY_ABSENT_PREFIX}{conversation}")],
            |r| r.get(0),
        )
        .optional()?;
    let mut ranges = Vec::new();
    for range in value
        .as_deref()
        .unwrap_or("")
        .split(',')
        .filter(|part| !part.is_empty())
    {
        let (start, end) = range.split_once(':').ok_or(StorageError::Corrupt)?;
        let start: u64 = start.parse().map_err(|_| StorageError::Corrupt)?;
        let end: u64 = end.parse().map_err(|_| StorageError::Corrupt)?;
        if start == 0 || start > end {
            return Err(StorageError::Corrupt);
        }
        ranges.push((start, end));
    }
    Ok(ranges)
}

/// The characters a search compares, each with the position of its original.
/// The sigma at the end of a word equals the other one. The dot that `İ` leaves
/// behind its small `i` is dropped, so that a plain `i` finds it.
fn fold_search(text: &str) -> impl Iterator<Item = (usize, char)> {
    let mut previous = None;
    text.chars()
        .enumerate()
        .flat_map(|(position, c)| c.to_lowercase().map(move |lower| (position, lower)))
        .filter_map(move |(position, c)| {
            let dot = c == '\u{307}' && previous == Some('i');
            previous = Some(c);
            (!dot).then_some((position, if c == 'ς' { 'σ' } else { c }))
        })
}

fn search_position(text: &str, needle: &[char]) -> Option<usize> {
    let (positions, folded): (Vec<_>, Vec<_>) = fold_search(text).unzip();
    folded
        .windows(needle.len())
        .position(|part| part == needle)
        .map(|index| positions[index])
}

fn excerpt(text: &str, hit: Option<usize>) -> String {
    let position = hit.unwrap_or(0);
    text.chars()
        .skip(position.saturating_sub(250))
        .take(500)
        .collect()
}

//! Unsent text of the signed-in user, at most one row per conversation (ADR-061).

use crate::{PendingSend, StorageError, Store, decode_id, taste};
use relay_domain::{ClientMessageId, ConversationId, SessionId, UserId};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::fmt;

/// Longest draft in bytes: far more than can be sent, so that a text which is still too
/// long is not cut.
pub const DRAFT_MAX_BYTES: usize = 65_536;

/// Settings key of the session whose sign-out has begun. One value is enough: an older
/// session can't be restored any more once a newer one has signed out.
pub(crate) const ENDED_SESSION_KEY: &str = "signed_out_session";

/// Text that was typed but not sent. `Debug` leaves the text out (`SEC-001`).
#[derive(Clone, PartialEq, Eq)]
pub struct Draft {
    /// Conversation the text was typed in.
    pub conversation_id: ConversationId,
    /// Session that wrote the draft; no other session can read it.
    pub session_id: SessionId,
    /// The text exactly as typed; never interpreted by storage.
    pub body: Vec<u8>,
    /// Idempotency key that every attempt to send this draft uses.
    pub send_id: ClientMessageId,
}

impl fmt::Debug for Draft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Draft")
            .field("conversation_id", &self.conversation_id)
            .field("session_id", &self.session_id)
            .field("send_id", &self.send_id)
            .finish_non_exhaustive()
    }
}

/// Result of [`Store::save_draft`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum DraftSaved {
    /// The draft is committed.
    Stored,
    /// The text is longer than [`DRAFT_MAX_BYTES`]; the draft stored before is unchanged.
    TooLong,
    /// The session has signed out; nothing was stored.
    SessionEnded,
}

/// Result of [`Store::queue_draft`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum DraftSent {
    /// The message is queued.
    Queued,
    /// An earlier attempt had already stored this message; nothing was queued.
    AlreadySent,
    /// The id belongs to a message of this user that is not known to be this one: its text
    /// or conversation differs, or its text is withheld (ADR-022). Nothing changed. The
    /// draft needs a new id, and must be saved with it before the next attempt.
    IdTaken,
    /// The session has signed out; nothing was queued.
    SessionEnded,
}

impl Store {
    /// The draft that `session_id` wrote in this conversation; none once it has ended.
    pub fn draft(
        &self,
        conversation_id: ConversationId,
        session_id: SessionId,
    ) -> Result<Option<Draft>, StorageError> {
        Ok(self
            .conn
            .query_row(
                "SELECT conversation_id, session_id, body, send_id FROM drafts WHERE conversation_id = ?1 AND session_id = ?2 \
                 AND NOT EXISTS (SELECT 1 FROM settings WHERE key = ?3 AND value = ?2)",
                params![
                    conversation_id.to_string(),
                    session_id.to_string(),
                    ENDED_SESSION_KEY
                ],
                |r| {
                    Ok(Draft {
                        conversation_id: decode_id(r, 0)?,
                        session_id: decode_id(r, 1)?,
                        body: r.get(2)?,
                        send_id: decode_id(r, 3)?,
                    })
                },
            )
            .optional()?)
    }
    /// Stores a draft in place of the one the conversation had.
    pub fn save_draft(&self, draft: &Draft) -> Result<DraftSaved, StorageError> {
        if draft.body.len() > DRAFT_MAX_BYTES {
            return Ok(DraftSaved::TooLong);
        }
        let stored = self.conn.execute(
            "INSERT INTO drafts (conversation_id, session_id, body, send_id) SELECT ?1, ?2, ?3, ?4 \
             WHERE NOT EXISTS (SELECT 1 FROM settings WHERE key = ?5 AND value = ?2) \
             ON CONFLICT(conversation_id) DO UPDATE SET session_id = excluded.session_id, body = excluded.body, send_id = excluded.send_id",
            params![
                draft.conversation_id.to_string(),
                draft.session_id.to_string(),
                draft.body,
                draft.send_id.to_string(),
                ENDED_SESSION_KEY
            ],
        )?;
        Ok(if stored == 0 {
            DraftSaved::SessionEnded
        } else {
            DraftSaved::Stored
        })
    }
    /// Removes the draft that `session_id` wrote here; true only when there was one.
    pub fn delete_draft(
        &self,
        conversation_id: ConversationId,
        session_id: SessionId,
    ) -> Result<bool, StorageError> {
        Ok(self.conn.execute(
            "DELETE FROM drafts WHERE conversation_id = ?1 AND session_id = ?2",
            params![conversation_id.to_string(), session_id.to_string()],
        )? > 0)
    }
    /// The first step of a sign-out: deletes the drafts and Memes data of `session_id` and
    /// marks it as ended, in ONE transaction. From then on its draft saves and sends are
    /// refused, also those that already wait on another connection. What belongs to other
    /// sessions stays.
    ///
    /// `still_wanted` is asked right before the commit, while this holds the write lock. If
    /// it says no, nothing changes and the result is `false`.
    pub fn end_session(
        &mut self,
        session_id: SessionId,
        still_wanted: impl FnOnce() -> bool,
    ) -> Result<bool, StorageError> {
        let session_id = session_id.to_string();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM drafts WHERE session_id = ?1", [&session_id])?;
        tx.execute(
            "DELETE FROM saved_messages WHERE session_id = ?1",
            [&session_id],
        )?;
        tx.execute(
            "DELETE FROM taste_membership WHERE session_id = ?1",
            [&session_id],
        )?;
        taste::delete_orphans(&tx)?;
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [ENDED_SESSION_KEY, &session_id],
        )?;
        if !still_wanted() {
            return Ok(false);
        }
        tx.commit()?;
        Ok(true)
    }
    /// Call when `session_id` opens the database, before anything reads a draft or Memes data.
    /// Deletes those of every other session. If the mark names this session, its sign-out was
    /// interrupted: they are deleted once more, and it may save again.
    pub fn begin_session(&mut self, session_id: SessionId) -> Result<(), StorageError> {
        let session_id = session_id.to_string();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM drafts WHERE session_id <> ?2 OR EXISTS (SELECT 1 FROM settings WHERE key = ?1 AND value = ?2)",
            [ENDED_SESSION_KEY, &session_id],
        )?;
        tx.execute(
            "DELETE FROM saved_messages WHERE session_id <> ?2 OR EXISTS (SELECT 1 FROM settings WHERE key = ?1 AND value = ?2)",
            [ENDED_SESSION_KEY, &session_id],
        )?;
        tx.execute(
            "DELETE FROM taste_membership WHERE session_id <> ?2 OR EXISTS (SELECT 1 FROM settings WHERE key = ?1 AND value = ?2)",
            [ENDED_SESSION_KEY, &session_id],
        )?;
        taste::delete_orphans(&tx)?;
        tx.execute(
            "DELETE FROM settings WHERE key = ?1 AND value = ?2",
            [ENDED_SESSION_KEY, &session_id],
        )?;
        Ok(tx.commit()?)
    }
    /// Queues `send` and removes its draft in ONE transaction, so an interruption leaves
    /// either the draft or the message (ADR-061).
    ///
    /// `saved` is the text of the last completed save that this send follows, byte for byte,
    /// or `None` when there was none. The draft is removed only if it still has the id of
    /// `send` and exactly this text. The message itself can't be compared: it is trimmed, and
    /// the user may have typed on since the save. After a save with an unknown result, read
    /// the draft first and pass its text. A repeated send passes the same `saved` again.
    ///
    /// Any other draft stays. Read it afterwards: if it has the id of `send`, which is used
    /// now, save it under a new id before anything else. An interruption can prevent that, so a draft found later with the id
    /// of a stored message gets a new id too. Never drop it, also when its text looks like
    /// that message: the draft a send was made from is already gone, in the same transaction.
    ///
    /// A send whose result is unknown is repeated with the same `client_message_id`: when
    /// that message is already queued or confirmed, no second one is queued (CE-035).
    pub fn queue_draft(
        &mut self,
        session_id: SessionId,
        send: &PendingSend,
        saved: Option<&[u8]>,
        self_user_id: UserId,
    ) -> Result<DraftSent, StorageError> {
        // Takes the write lock before reading, so another connection can't write between.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let session_id = session_id.to_string();
        let ended = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM settings WHERE key = ?1 AND value = ?2)",
            [ENDED_SESSION_KEY, &session_id],
            |r| r.get(0),
        )?;
        if ended {
            return Ok(DraftSent::SessionEnded);
        }
        let already_sent = match stored_send(
            &tx,
            send.client_message_id,
            send.conversation_id,
            &send.body,
            self_user_id,
        )? {
            Some(false) => return Ok(DraftSent::IdTaken),
            Some(true) => true,
            None => {
                crate::insert_pending(&tx, send)?;
                false
            }
        };
        let conversation_id = send.conversation_id.to_string();
        let send_id = send.client_message_id.to_string();
        // Without a known save the comparison is NULL, which removes nothing.
        tx.execute(
            "DELETE FROM drafts WHERE conversation_id = ?1 AND session_id = ?2 AND send_id = ?3 AND body = ?4",
            params![conversation_id, session_id, send_id, saved],
        )?;
        tx.commit()?;
        Ok(if already_sent {
            DraftSent::AlreadySent
        } else {
            DraftSent::Queued
        })
    }
    /// Looks up this user's queued or confirmed message with this id: `None` when there is
    /// none, otherwise whether it is known to be this very message. A parked message has no
    /// text to compare (ADR-022), so it never counts as the same.
    ///
    /// Queueing can report an error after its commit. This tells whether the message is there.
    pub fn own_send(
        &self,
        id: ClientMessageId,
        conversation_id: ConversationId,
        body: &[u8],
        self_user_id: UserId,
    ) -> Result<Option<bool>, StorageError> {
        stored_send(&self.conn, id, conversation_id, body, self_user_id)
    }
}

/// See [`Store::own_send`].
fn stored_send(
    conn: &Connection,
    id: ClientMessageId,
    conversation_id: ConversationId,
    body: &[u8],
    self_user_id: UserId,
) -> Result<Option<bool>, StorageError> {
    Ok(conn
        .query_row(
            "SELECT conversation_id = ?2 AND body = ?3 FROM pending_sends WHERE client_message_id = ?1 \
             UNION ALL \
             SELECT conversation_id = ?2 AND NOT parked AND body = ?3 FROM messages WHERE client_message_id = ?1 AND sender_id = ?4 \
             LIMIT 1",
            params![
                id.to_string(),
                conversation_id.to_string(),
                body,
                self_user_id.to_string()
            ],
            |r| r.get(0),
        )
        .optional()?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::PendingStatus;

    fn id<T: std::str::FromStr<Err: std::fmt::Debug>>(n: u64) -> T {
        format!("00000000-0000-0000-0000-{n:012x}").parse().unwrap()
    }

    /// The page limit gives SQLite's real "database or disk is full" error. It refuses only
    /// new pages, so deleting a draft, which needs none, works under it, as shown here. The
    /// test `refused_writes_change_nothing_and_work_again_later` covers a delete that fails.
    #[test]
    fn full_storage_changes_nothing_and_works_again_later() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path().join("store.db"), &[42; 32]).unwrap();
        let limit = |store: &Store, pages: i64| {
            store
                .conn
                .pragma_update_and_check(None, "max_page_count", pages, |_| Ok(()))
                .unwrap();
        };
        let old = Draft {
            conversation_id: id(1),
            session_id: id(2),
            body: b"old".to_vec(),
            send_id: id(3),
        };
        let long = Draft {
            body: vec![b'n'; 60_000],
            ..old.clone()
        };
        let send = PendingSend {
            client_message_id: old.send_id,
            conversation_id: old.conversation_id,
            body: long.body.clone(),
            created_at: "2026-12-25T10:00:00.000Z".into(),
            attempts: 0,
            last_error: None,
            status: PendingStatus::Pending,
        };
        assert_eq!(store.save_draft(&old).unwrap(), DraftSaved::Stored);
        // SQLite raises a limit below the present size to that size.
        limit(&store, 1);
        assert!(store.save_draft(&long).is_err());
        assert!(
            store
                .queue_draft(id(2), &send, Some(&send.body), id(9))
                .is_err()
        );
        assert_eq!(store.draft(id(1), id(2)).unwrap(), Some(old));
        assert!(store.list_in_creation_order().unwrap().is_empty());
        assert!(store.delete_draft(id(1), id(2)).unwrap());
        limit(&store, 100_000);
        assert_eq!(store.save_draft(&long).unwrap(), DraftSaved::Stored);
        assert_eq!(
            store
                .queue_draft(id(2), &send, Some(&send.body), id(9))
                .unwrap(),
            DraftSent::Queued
        );
        assert_eq!(store.draft(id(1), id(2)).unwrap(), None);
    }
}

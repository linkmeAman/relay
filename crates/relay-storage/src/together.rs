//! Puzzle progress and reminders. They belong to the user of this database, not to a
//! session, so a sign-out keeps them.

use crate::{
    ConversationRow, PendingSend, StorageError, Store, conversation_row_tx, decode_id,
    insert_pending,
};
use relay_domain::{ConversationId, UserId};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use std::fmt;

/// Most reminders that can be open at the same time.
pub const MAX_OPEN_REMINDERS: i64 = 100;

/// Progress of one puzzle. Times are unix seconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    /// Puzzle identifier, `d-2026-12-31` or `p-48213-7`.
    pub puzzle_id: String,
    /// One character per cell, row by row: `.` empty, `x` mark, `f` fire.
    pub cells: String,
    /// Time spent on the puzzle, in milliseconds.
    pub active_ms: i64,
    /// Number of hints used.
    pub hints: u8,
    /// When it was solved.
    pub solved_at: Option<i64>,
    /// When it was last saved.
    pub updated_at: i64,
}

/// One reminder. Times are unix seconds. `Debug` leaves the text out (`SEC-001`).
#[derive(Clone, PartialEq, Eq)]
pub struct Reminder {
    /// Identifier; both people of a shared reminder use the same one.
    pub id: String,
    /// What to be reminded of.
    pub text: String,
    /// When it is due.
    pub due_at: i64,
    /// Offset from UTC, in minutes, that the time was chosen in.
    pub offset_minutes: i32,
    /// Chat the reminder belongs to; a shared one always has it.
    pub conversation_id: Option<ConversationId>,
    /// Whether it is for both people of the chat.
    pub shared: bool,
    /// When it was finished; `None` while it is open.
    pub done_at: Option<i64>,
    /// When it was added on this device.
    pub created_at: i64,
}

impl fmt::Debug for Reminder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reminder")
            .field("id", &self.id)
            .field("due_at", &self.due_at)
            .field("offset_minutes", &self.offset_minutes)
            .field("conversation_id", &self.conversation_id)
            .field("shared", &self.shared)
            .field("done_at", &self.done_at)
            .field("created_at", &self.created_at)
            .finish_non_exhaustive()
    }
}

/// Result of [`Store::add_reminder`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum ReminderAdded {
    /// The reminder is committed.
    Stored,
    /// A reminder with this id is already there, open or done; it is unchanged.
    Existing,
    /// [`MAX_OPEN_REMINDERS`] are open; nothing was stored.
    Full,
}

/// Which of the two exact bodies matched first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BodyMatch {
    /// The first body matched.
    First,
    /// The second body matched.
    Second,
}

impl fmt::Debug for BodyMatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// Outcome of [`Store::queue_pick`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum PickQueued {
    /// The pick was queued in `pending_sends`.
    Queued,
    /// This user already sent or queued either body in this conversation.
    AlreadyAnswered,
    /// The conversation is unknown, blocked, ended, or its peer is deleted.
    CannotShare,
}

impl Store {
    /// The saved progress of one puzzle.
    pub fn game(&self, puzzle_id: &str) -> Result<Option<Game>, StorageError> {
        Ok(self
            .conn
            .query_row(
                "SELECT puzzle_id, cells, active_ms, hints, solved_at, updated_at FROM puzzle_games WHERE puzzle_id = ?1",
                [puzzle_id],
                decode_game,
            )
            .optional()?)
    }

    /// Saves the progress of one puzzle. A solved game is final: then nothing changes and
    /// the result is `false`.
    pub fn save_game(&self, game: &Game) -> Result<bool, StorageError> {
        Ok(write_game(&self.conn, game)?)
    }

    /// All games from one SQLite read snapshot. A damaged row fails the whole read.
    pub fn game_snapshot(&self) -> Result<Vec<Game>, StorageError> {
        let mut stmt = self.conn.prepare("SELECT puzzle_id, cells, active_ms, hints, solved_at, updated_at FROM puzzle_games ORDER BY puzzle_id")?;
        let rows = stmt.query_map([], decode_game)?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Whether merging this snapshot would bring the account's games anything. A later
    /// change time alone is merged too, but is no gain to ask about.
    pub fn games_would_change(&self, games: &[Game]) -> Result<bool, StorageError> {
        let mut changed = false;
        for guest in games.iter().filter(|game| has_progress(game)) {
            let account = self.game(&guest.puzzle_id)?;
            changed |= account
                .as_ref()
                .is_none_or(|a| different(a, &merge_game(a, guest)));
        }
        Ok(changed)
    }

    /// Merge all games atomically, including updates to already solved games.
    pub fn merge_games(&mut self, games: &[Game]) -> Result<(), StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for guest in games.iter().filter(|game| has_progress(game)) {
            let account = tx.query_row(
                "SELECT puzzle_id, cells, active_ms, hints, solved_at, updated_at FROM puzzle_games WHERE puzzle_id = ?1",
                [&guest.puzzle_id], decode_game,
            ).optional()?;
            let merged = account
                .as_ref()
                .map_or_else(|| guest.clone(), |a| merge_game(a, guest));
            if account.as_ref() == Some(&merged) {
                continue;
            }
            tx.execute(
                "INSERT INTO puzzle_games (puzzle_id, cells, active_ms, hints, solved_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(puzzle_id) DO UPDATE SET cells=excluded.cells, active_ms=excluded.active_ms, hints=excluded.hints, solved_at=excluded.solved_at, updated_at=excluded.updated_at",
                params![merged.puzzle_id, merged.cells, merged.active_ms, merged.hints, merged.solved_at, merged.updated_at],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The solved ones of these puzzles, in the given order.
    pub fn solved_games(&self, puzzle_ids: &[String]) -> Result<Vec<Game>, StorageError> {
        let mut solved = Vec::new();
        for id in puzzle_ids {
            solved.extend(self.game(id)?.filter(|game| game.solved_at.is_some()));
        }
        Ok(solved)
    }

    /// Identifiers of the solved daily puzzles from `from_id` to `to_id`, both included and
    /// both of the form `d-2026-12-31`, oldest first.
    pub fn solved_days(&self, from_id: &str, to_id: &str) -> Result<Vec<String>, StorageError> {
        let mut stmt = self.conn.prepare("SELECT puzzle_id FROM puzzle_games WHERE puzzle_id BETWEEN ?1 AND ?2 AND puzzle_id GLOB 'd-*' AND solved_at IS NOT NULL ORDER BY puzzle_id")?;
        let rows = stmt.query_map([from_id, to_id], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// All reminders: open ones first, each group by due time.
    pub fn reminders(&self) -> Result<Vec<Reminder>, StorageError> {
        let mut stmt = self.conn.prepare("SELECT id, text, due_at, offset_minutes, conversation_id, shared, done_at, created_at FROM reminders ORDER BY done_at IS NOT NULL, due_at, id")?;
        let rows = stmt.query_map([], decode_reminder)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The open reminders that are for both people of a chat, by due time.
    pub fn open_shared_reminders(&self) -> Result<Vec<Reminder>, StorageError> {
        let mut stmt = self.conn.prepare("SELECT id, text, due_at, offset_minutes, conversation_id, shared, done_at, created_at FROM reminders WHERE shared = 1 AND done_at IS NULL ORDER BY due_at, id")?;
        let rows = stmt.query_map([], decode_reminder)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// One reminder, open or done.
    pub fn reminder(&self, id: &str) -> Result<Option<Reminder>, StorageError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, text, due_at, offset_minutes, conversation_id, shared, done_at, created_at FROM reminders WHERE id = ?1",
                [id],
                decode_reminder,
            )
            .optional()?)
    }

    /// Adds a reminder and, with it or not at all, queues the message that shares it. Adding
    /// one with a known id again is harmless, also when the list is full; then nothing is
    /// queued.
    pub fn add_reminder(
        &mut self,
        reminder: &Reminder,
        message: Option<&PendingSend>,
    ) -> Result<ReminderAdded, StorageError> {
        // Takes the write lock before counting, so another connection can't add between.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (known, open): (bool, i64) = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM reminders WHERE id = ?1), (SELECT count(*) FROM reminders WHERE done_at IS NULL)",
            [&reminder.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if known {
            return Ok(ReminderAdded::Existing);
        }
        if open >= MAX_OPEN_REMINDERS {
            return Ok(ReminderAdded::Full);
        }
        insert_reminder(&tx, reminder)?;
        if let Some(message) = message {
            insert_pending(&tx, message)?;
        }
        tx.commit()?;
        Ok(ReminderAdded::Stored)
    }

    /// Gives an open reminder another time; `false` when there is no open one with this id.
    pub fn move_reminder(
        &self,
        id: &str,
        due_at: i64,
        offset_minutes: i32,
    ) -> Result<bool, StorageError> {
        Ok(self.conn.execute(
            "UPDATE reminders SET due_at = ?2, offset_minutes = ?3 WHERE id = ?1 AND done_at IS NULL",
            params![id, due_at, offset_minutes],
        )? > 0)
    }

    /// Marks a reminder as done at `at` and, with it or not at all, queues the message that
    /// says so. Only the first call for it changes something and returns `true`; later ones
    /// keep the first time and queue nothing.
    pub fn finish_reminder(
        &self,
        id: &str,
        at: i64,
        message: Option<&PendingSend>,
    ) -> Result<bool, StorageError> {
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE reminders SET done_at = ?2 WHERE id = ?1 AND done_at IS NULL",
            params![id, at],
        )? > 0;
        if changed && let Some(message) = message {
            insert_pending(&tx, message)?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Removes a reminder; true only when there was one.
    pub fn delete_reminder(&self, id: &str) -> Result<bool, StorageError> {
        Ok(self
            .conn
            .execute("DELETE FROM reminders WHERE id = ?1", [id])?
            > 0)
    }

    /// Removes the reminders that were done before this time and returns how many. Open ones
    /// always stay.
    pub fn prune_reminders(&self, before: i64) -> Result<usize, StorageError> {
        Ok(self
            .conn
            .execute("DELETE FROM reminders WHERE done_at < ?1", [before])?)
    }

    /// Whether the chat has a confirmed message, from either person, with exactly this text.
    /// Parked messages have no text and never match.
    pub fn has_message(
        &self,
        conversation_id: ConversationId,
        body: &str,
    ) -> Result<bool, StorageError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE conversation_id = ?1 AND NOT parked AND body = ?2)",
            params![conversation_id.to_string(), body.as_bytes()],
            |r| r.get(0),
        )?)
    }

    /// Finds, for `conversation_id` and two exact bodies, the first message from `own`
    /// (lowest sequence among confirmed messages, then waiting sends in insertion order) and
    /// the first confirmed message from the other person. Deleted or parked messages do not
    /// count. Only messages on this device are seen, so an older answer may be missing after
    /// a snapshot reset.
    pub fn first_messages(
        &self,
        conversation_id: ConversationId,
        own: UserId,
        first: &str,
        second: &str,
    ) -> Result<(Option<BodyMatch>, Option<BodyMatch>), StorageError> {
        first_bodies_tx(
            &self.conn,
            conversation_id,
            own,
            first.as_bytes(),
            second.as_bytes(),
        )
    }

    /// Checks that `message.conversation_id` takes messages and `own` has not yet sent or
    /// queued either body in it, and queues `message`, all in one database transaction.
    pub fn queue_pick(
        &mut self,
        own: UserId,
        first: &str,
        second: &str,
        message: &PendingSend,
    ) -> Result<PickQueued, StorageError> {
        // Takes the write lock before checking, so concurrent taps cannot both queue.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(row) = conversation_row_tx(&tx, message.conversation_id)? else {
            return Ok(PickQueued::CannotShare);
        };
        if !takes_messages(&row) {
            return Ok(PickQueued::CannotShare);
        }
        let (mine, _) = first_bodies_tx(
            &tx,
            message.conversation_id,
            own,
            first.as_bytes(),
            second.as_bytes(),
        )?;
        if mine.is_some() {
            return Ok(PickQueued::AlreadyAnswered);
        }
        insert_pending(&tx, message)?;
        tx.commit()?;
        Ok(PickQueued::Queued)
    }
}

fn has_progress(game: &Game) -> bool {
    game.solved_at.is_some() || game.hints > 0 || game.cells.bytes().any(|c| c != b'.')
}

fn different(a: &Game, b: &Game) -> bool {
    a.cells != b.cells
        || a.active_ms != b.active_ms
        || a.hints != b.hints
        || a.solved_at != b.solved_at
}

fn merge_game(account: &Game, guest: &Game) -> Game {
    let guest_wins = match (account.solved_at, guest.solved_at) {
        (None, Some(_)) => true,
        (Some(a), Some(g)) => g < a,
        (None, None) => match (
            account.cells.bytes().any(|c| c != b'.'),
            guest.cells.bytes().any(|c| c != b'.'),
        ) {
            (false, true) => true,
            (true, false) => false,
            _ => guest.updated_at > account.updated_at,
        },
        (Some(_), None) => false,
    };
    let mut result = if guest_wins {
        guest.clone()
    } else {
        account.clone()
    };
    result.hints = account.hints.max(guest.hints);
    result.updated_at = account.updated_at.max(guest.updated_at);
    result
}

fn takes_messages(row: &ConversationRow) -> bool {
    !row.peer_deleted
        && !row
            .contact_state
            .is_some_and(|state| state.blocked_by_me || state.ended_by_me)
}

fn first_bodies_tx(
    conn: &Connection,
    conversation_id: ConversationId,
    own: UserId,
    first: &[u8],
    second: &[u8],
) -> Result<(Option<BodyMatch>, Option<BodyMatch>), StorageError> {
    let (mine, theirs): (Option<Vec<u8>>, Option<Vec<u8>>) = conn.query_row(
        "SELECT \
         (SELECT body FROM ( \
             SELECT 0 AS waiting, sequence_number AS ord, body \
             FROM messages \
             WHERE conversation_id = ?1 AND sender_id = ?2 AND NOT parked \
               AND NOT EXISTS (SELECT 1 FROM deleted_authors a WHERE a.conversation_id = messages.conversation_id AND a.actor_id = messages.sender_id) \
               AND body IN (?3, ?4) \
             UNION ALL \
             SELECT 1 AS waiting, rowid AS ord, body \
             FROM pending_sends \
             WHERE conversation_id = ?1 AND body IN (?3, ?4) \
         ) ORDER BY waiting, ord LIMIT 1), \
         (SELECT body FROM messages \
          WHERE conversation_id = ?1 AND sender_id != ?2 AND NOT parked \
            AND NOT EXISTS (SELECT 1 FROM deleted_authors a WHERE a.conversation_id = messages.conversation_id AND a.actor_id = messages.sender_id) \
            AND body IN (?3, ?4) \
          ORDER BY sequence_number LIMIT 1)",
        params![conversation_id.to_string(), own.to_string(), first, second],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let match_body = |body: Option<Vec<u8>>| {
        body.and_then(|bytes| {
            if bytes.as_slice() == first {
                Some(BodyMatch::First)
            } else if bytes.as_slice() == second {
                Some(BodyMatch::Second)
            } else {
                None
            }
        })
    };
    Ok((match_body(mine), match_body(theirs)))
}

fn decode_game(row: &Row<'_>) -> rusqlite::Result<Game> {
    Ok(Game {
        puzzle_id: row.get(0)?,
        cells: row.get(1)?,
        active_ms: row.get(2)?,
        hints: row.get(3)?,
        solved_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

fn decode_reminder(row: &Row<'_>) -> rusqlite::Result<Reminder> {
    Ok(Reminder {
        id: row.get(0)?,
        text: row.get(1)?,
        due_at: row.get(2)?,
        offset_minutes: row.get(3)?,
        conversation_id: match row.get_ref(4)? {
            rusqlite::types::ValueRef::Null => None,
            _ => Some(decode_id(row, 4)?),
        },
        shared: row.get(5)?,
        done_at: row.get(6)?,
        created_at: row.get(7)?,
    })
}

fn write_game(conn: &Connection, game: &Game) -> rusqlite::Result<bool> {
    let written = conn.execute(
        "INSERT INTO puzzle_games (puzzle_id, cells, active_ms, hints, solved_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT(puzzle_id) DO UPDATE SET cells = excluded.cells, active_ms = excluded.active_ms, hints = excluded.hints, solved_at = excluded.solved_at, updated_at = excluded.updated_at \
         WHERE puzzle_games.solved_at IS NULL",
        params![
            game.puzzle_id,
            game.cells,
            game.active_ms,
            game.hints,
            game.solved_at,
            game.updated_at
        ],
    )?;
    Ok(written > 0)
}

fn insert_reminder(conn: &Connection, reminder: &Reminder) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO reminders (id, text, due_at, offset_minutes, conversation_id, shared, done_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            reminder.id,
            reminder.text,
            reminder.due_at,
            reminder.offset_minutes,
            reminder.conversation_id.map(|id| id.to_string()),
            reminder.shared,
            reminder.done_at,
            reminder.created_at
        ],
    )?;
    Ok(())
}

/// What a recovery could still read of both tables.
#[derive(Default)]
pub(crate) struct Salvaged {
    games: Vec<Game>,
    reminders: Vec<Reminder>,
}

impl Salvaged {
    /// Reads what is readable and never fails: a damaged row is skipped, and a missing table
    /// (older schema) or an unreadable one gives what came before the damage. `open` is
    /// called once per table, because SQLCipher refuses every further read on a connection
    /// that has met a damaged page.
    pub(crate) fn read(open: impl Fn() -> Result<Connection, StorageError>) -> Self {
        let mut salvaged = Self::default();
        if let Ok(conn) = open() {
            salvaged.reminders = readable(
                &conn,
                "SELECT id, text, due_at, offset_minutes, conversation_id, shared, done_at, created_at FROM reminders",
                decode_reminder,
            );
        }
        if let Ok(conn) = open() {
            salvaged.games = readable(
                &conn,
                "SELECT puzzle_id, cells, active_ms, hints, solved_at, updated_at FROM puzzle_games",
                decode_game,
            );
        }
        salvaged
    }

    /// Writes the rows into a rebuilt store in a transaction of its own and never fails: a
    /// row that breaks a limit of the table is skipped, and a full disk loses only these
    /// rows, not the pending sends committed before.
    pub(crate) fn write(&self, store: &Store) {
        let Ok(tx) = store.conn.unchecked_transaction() else {
            return;
        };
        for reminder in &self.reminders {
            let _ = insert_reminder(&tx, reminder);
        }
        for game in &self.games {
            let _ = write_game(&tx, game);
        }
        let _ = tx.commit();
    }
}

fn readable<T>(
    conn: &Connection,
    sql: &'static str,
    decode: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Vec<T> {
    let mut found = Vec::new();
    let Ok(mut statement) = conn.prepare(sql) else {
        return found;
    };
    let Ok(mut rows) = statement.query([]) else {
        return found;
    };
    while let Ok(Some(row)) = rows.next() {
        found.extend(decode(row));
    }
    found
}

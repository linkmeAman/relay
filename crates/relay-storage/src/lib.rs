#![forbid(unsafe_code)]

use relay_domain::{EventSeq, UserId};
use rusqlite::{Connection, params};
use std::{fmt::Write, path::Path};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    /// wrong key or damaged header; indistinguishable
    #[error("database is unreadable")]
    Unreadable,
    #[error("database schema is newer than supported")]
    NewerSchema,
    #[error("database is corrupt")]
    Corrupt,
    #[error("database migration failed")]
    Migration,
    #[error("storage operation failed")]
    Database,
    #[error("error is retryable")]
    Retryable,
}

impl From<rusqlite::Error> for StorageError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(rusqlite::ErrorCode::DatabaseCorrupt) => Self::Corrupt,
            _ => Self::Database,
        }
    }
}

fn open_error(error: rusqlite::Error) -> StorageError {
    match error.sqlite_error_code() {
        Some(rusqlite::ErrorCode::NotADatabase) => StorageError::Unreadable,
        _ => error.into(),
    }
}

pub struct Store {
    conn: Connection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversationRow {
    pub id: String,
    pub peer_user_id: String,
    pub peer_handle: String,
    pub last_sequence: i64,
    pub last_activity: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmedMessage {
    pub id: String,
    pub conversation_id: String,
    pub sender_id: String,
    pub client_message_id: String,
    pub sequence_number: i64,
    pub body: Vec<u8>,
    pub created_at: String,
    pub parked: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingSend {
    pub client_message_id: String,
    pub conversation_id: String,
    pub body: Vec<u8>,
    pub created_at: String,
    pub attempts: i64,
    pub last_error: Option<String>,
    pub status: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub conversations: Vec<ConversationRow>,
    pub messages: Vec<ConfirmedMessage>,
}

impl Store {
    pub fn open(path: impl AsRef<Path>, key: &[u8; 32]) -> Result<Self, StorageError> {
        let mut conn = Connection::open(path).map_err(open_error)?;
        {
            let mut key_value = String::from("x'");
            for byte in key {
                write!(&mut key_value, "{byte:02x}").map_err(|_| StorageError::Database)?;
            }
            key_value.push('\'');
            // CE-019/CE-021: rusqlite quotes the raw-key value when issuing PRAGMA key.
            conn.pragma_update(None, "key", key_value.as_str())
                .map_err(open_error)?;
        }
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(open_error)?;
        let integrity: String = conn.pragma_query_value(None, "integrity_check", |r| r.get(0))?;
        if integrity != "ok" {
            return Err(StorageError::Corrupt);
        }
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > 1 {
            return Err(StorageError::NewerSchema);
        }
        conn.pragma_update(None, "foreign_keys", true)?;
        if version < 1 {
            let tx = conn.transaction().map_err(|_| StorageError::Migration)?;
            for sql in include_str!("../migrations/0001_init.sql")
                .split(';')
                .filter(|s| !s.trim().is_empty())
            {
                tx.execute(sql, []).map_err(|_| StorageError::Migration)?;
            }
            tx.pragma_update(None, "user_version", 1)
                .map_err(|_| StorageError::Migration)?;
            tx.commit().map_err(|_| StorageError::Migration)?;
        }
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Ok(Self { conn })
    }
    pub fn upsert_conversation(&self, c: &ConversationRow) -> Result<(), StorageError> {
        upsert_conversation(&self.conn, c)
    }
    pub fn conversations(&self) -> Result<Vec<ConversationRow>, StorageError> {
        let mut s = self.conn.prepare("SELECT id, peer_user_id, peer_handle, last_sequence, last_activity FROM conversations ORDER BY last_activity DESC, id")?;
        let rows = s.query_map([], |r| {
            Ok(ConversationRow {
                id: r.get(0)?,
                peer_user_id: r.get(1)?,
                peer_handle: r.get(2)?,
                last_sequence: r.get(3)?,
                last_activity: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    pub fn upsert_confirmed(
        &mut self,
        m: &ConfirmedMessage,
        self_user_id: UserId,
    ) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        upsert_message(&tx, m, self_user_id)?;
        tx.commit()?;
        Ok(())
    }
    pub fn page(
        &self,
        conversation_id: &str,
        before_seq: Option<i64>,
        limit: u32,
    ) -> Result<Vec<ConfirmedMessage>, StorageError> {
        let mut s = self.conn.prepare("SELECT id, conversation_id, sender_id, client_message_id, sequence_number, body, created_at, parked FROM messages WHERE conversation_id = ?1 AND (?2 IS NULL OR sequence_number < ?2) ORDER BY sequence_number DESC LIMIT ?3")?;
        let rows = s.query_map(params![conversation_id, before_seq, limit], |r| {
            Ok(ConfirmedMessage {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                sender_id: r.get(2)?,
                client_message_id: r.get(3)?,
                sequence_number: r.get(4)?,
                body: r.get(5)?,
                created_at: r.get(6)?,
                parked: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    pub fn enqueue(&self, p: &PendingSend) -> Result<(), StorageError> {
        self.conn.execute("INSERT INTO pending_sends (client_message_id, conversation_id, body, created_at, attempts, last_error, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![p.client_message_id, p.conversation_id, p.body, p.created_at, p.attempts, p.last_error, p.status])?;
        Ok(())
    }
    pub fn list_in_creation_order(&self) -> Result<Vec<PendingSend>, StorageError> {
        let mut s = self.conn.prepare("SELECT client_message_id, conversation_id, body, created_at, attempts, last_error, status FROM pending_sends ORDER BY created_at, client_message_id")?;
        let rows = s.query_map([], |r| {
            Ok(PendingSend {
                client_message_id: r.get(0)?,
                conversation_id: r.get(1)?,
                body: r.get(2)?,
                created_at: r.get(3)?,
                attempts: r.get(4)?,
                last_error: r.get(5)?,
                status: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    pub fn mark_failed(&self, id: &str, error: &str) -> Result<(), StorageError> {
        if !matches!(
            error,
            "forbidden" | "idempotency_conflict" | "invalid_frame"
        ) {
            return Err(StorageError::Retryable);
        }
        self.conn.execute("UPDATE pending_sends SET status = 'failed', last_error = ?2 WHERE client_message_id = ?1", params![id, error])?;
        Ok(())
    }
    pub fn bump_attempt(&self, id: &str) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE pending_sends SET attempts = attempts + 1 WHERE client_message_id = ?1",
            [id],
        )?;
        Ok(())
    }
    pub fn cursor(&self) -> Result<i64, StorageError> {
        Ok(self.conn.query_row(
            "SELECT event_cursor FROM sync_state WHERE id = 1",
            [],
            |r| r.get(0),
        )?)
    }
    pub fn apply_batch(
        &mut self,
        batch: &[ConfirmedMessage],
        new_cursor: EventSeq,
        self_user_id: UserId,
    ) -> Result<(), StorageError> {
        let cursor = i64::try_from(new_cursor.0).map_err(|_| StorageError::Database)?;
        let tx = self.conn.transaction()?;
        for message in batch {
            upsert_message(&tx, message, self_user_id)?;
        }
        tx.execute(
            "UPDATE sync_state SET event_cursor = max(event_cursor, ?1) WHERE id = 1",
            [cursor],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn reset_snapshot(
        &mut self,
        snapshot: &Snapshot,
        head: EventSeq,
    ) -> Result<(), StorageError> {
        let cursor = i64::try_from(head.0).map_err(|_| StorageError::Database)?;
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM messages", [])?;
        tx.execute("DELETE FROM conversations", [])?;
        for conversation in &snapshot.conversations {
            upsert_conversation(&tx, conversation)?;
        }
        for message in &snapshot.messages {
            if insert_message(&tx, message)? == 0 {
                return Err(StorageError::Database);
            }
        }
        tx.execute(
            "UPDATE sync_state SET event_cursor = ?1 WHERE id = 1",
            [cursor],
        )?;
        tx.commit()?;
        Ok(())
    }
}
fn upsert_conversation(conn: &Connection, c: &ConversationRow) -> Result<(), StorageError> {
    conn.execute("INSERT INTO conversations (id, peer_user_id, peer_handle, last_sequence, last_activity) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(id) DO UPDATE SET peer_user_id=excluded.peer_user_id, peer_handle=excluded.peer_handle, last_sequence=excluded.last_sequence, last_activity=excluded.last_activity", params![c.id, c.peer_user_id, c.peer_handle, c.last_sequence, c.last_activity])?;
    Ok(())
}
fn upsert_message(
    conn: &Connection,
    m: &ConfirmedMessage,
    self_user_id: UserId,
) -> Result<(), StorageError> {
    insert_message(conn, m)?;
    conn.execute(
        "UPDATE conversations SET last_sequence = max(last_sequence, ?2) WHERE id = ?1",
        params![m.conversation_id, m.sequence_number],
    )?;
    if m.sender_id == self_user_id.to_string() {
        conn.execute(
            "DELETE FROM pending_sends WHERE client_message_id = ?1",
            [&m.client_message_id],
        )?;
    }
    Ok(())
}
fn insert_message(conn: &Connection, m: &ConfirmedMessage) -> Result<usize, StorageError> {
    Ok(conn.execute("INSERT INTO messages (id, conversation_id, sender_id, client_message_id, sequence_number, body, created_at, parked) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT DO NOTHING", params![m.id, m.conversation_id, m.sender_id, m.client_message_id, m.sequence_number, m.body, m.created_at, m.parked])?)
}

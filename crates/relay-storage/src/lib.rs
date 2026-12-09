#![forbid(unsafe_code)]

use rusqlite::{Connection, OptionalExtension, params};
use std::{fmt::Write, path::Path};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database key is incorrect")]
    WrongKey,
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
            Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase) => {
                Self::Corrupt
            }
            _ => Self::Database,
        }
    }
}

pub struct Store {
    conn: Connection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversation {
    pub id: String,
    pub peer_user_id: String,
    pub peer_handle: String,
    pub last_sequence: i64,
    pub last_activity: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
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
pub enum Event {
    Conversation(Conversation),
    Message(Message),
}

impl Store {
    pub fn open(path: impl AsRef<Path>, key: &[u8; 32]) -> Result<Self, StorageError> {
        let mut conn = Connection::open(path)?;
        {
            let mut key_value = String::from("x'");
            for byte in key {
                write!(&mut key_value, "{byte:02x}").map_err(|_| StorageError::Database)?;
            }
            key_value.push('\'');
            // CE-019/CE-021: rusqlite quotes the raw-key value when issuing PRAGMA key.
            conn.pragma_update(None, "key", key_value.as_str())?;
        }
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(|e| match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::NotADatabase) => StorageError::WrongKey,
            _ => e.into(),
        })?;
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
    pub fn upsert_conversation(&self, c: &Conversation) -> Result<(), StorageError> {
        upsert_conversation(&self.conn, c)
    }
    pub fn conversations(&self) -> Result<Vec<Conversation>, StorageError> {
        let mut s = self.conn.prepare("SELECT id, peer_user_id, peer_handle, last_sequence, last_activity FROM conversations ORDER BY last_activity DESC, id")?;
        let rows = s.query_map([], |r| {
            Ok(Conversation {
                id: r.get(0)?,
                peer_user_id: r.get(1)?,
                peer_handle: r.get(2)?,
                last_sequence: r.get(3)?,
                last_activity: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    pub fn upsert_confirmed(&mut self, m: &Message) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        upsert_message(&tx, m)?;
        tx.commit()?;
        Ok(())
    }
    pub fn page(
        &self,
        conversation_id: &str,
        before_seq: Option<i64>,
        limit: u32,
    ) -> Result<Vec<Message>, StorageError> {
        let mut s = self.conn.prepare("SELECT id, conversation_id, sender_id, client_message_id, sequence_number, body, created_at, parked FROM messages WHERE conversation_id = ?1 AND (?2 IS NULL OR sequence_number < ?2) ORDER BY sequence_number DESC LIMIT ?3")?;
        let rows = s.query_map(params![conversation_id, before_seq, limit], |r| {
            Ok(Message {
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
    pub fn apply_batch(&mut self, events: &[Event], new_cursor: i64) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        let cursor: i64 = tx.query_row(
            "SELECT event_cursor FROM sync_state WHERE id = 1",
            [],
            |r| r.get(0),
        )?;
        if new_cursor <= cursor {
            return Ok(());
        }
        for event in events {
            match event {
                Event::Conversation(c) => upsert_conversation(&tx, c)?,
                Event::Message(m) => upsert_message(&tx, m)?,
            }
        }
        tx.execute(
            "UPDATE sync_state SET event_cursor = ?1 WHERE id = 1",
            [new_cursor],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn reset_snapshot(&mut self) -> Result<(), StorageError> {
        self.replace_snapshot(&[], &[], 0)
    }
    pub fn replace_snapshot(
        &mut self,
        conversations: &[Conversation],
        messages: &[Message],
        cursor: i64,
    ) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM messages", [])?;
        tx.execute("DELETE FROM conversations", [])?;
        for conversation in conversations {
            upsert_conversation(&tx, conversation)?;
        }
        for message in messages {
            insert_message(&tx, message)?;
        }
        tx.execute(
            "UPDATE sync_state SET event_cursor = ?1 WHERE id = 1",
            [cursor],
        )?;
        tx.commit()?;
        Ok(())
    }
}
fn upsert_conversation(conn: &Connection, c: &Conversation) -> Result<(), StorageError> {
    conn.execute("INSERT INTO conversations (id, peer_user_id, peer_handle, last_sequence, last_activity) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(id) DO UPDATE SET peer_user_id=excluded.peer_user_id, peer_handle=excluded.peer_handle, last_sequence=excluded.last_sequence, last_activity=excluded.last_activity", params![c.id, c.peer_user_id, c.peer_handle, c.last_sequence, c.last_activity])?;
    Ok(())
}
fn upsert_message(conn: &Connection, m: &Message) -> Result<(), StorageError> {
    insert_message(conn, m)?;
    conn.execute(
        "DELETE FROM pending_sends WHERE client_message_id = ?1",
        [&m.client_message_id],
    )?;
    Ok(())
}
fn insert_message(conn: &Connection, m: &Message) -> Result<(), StorageError> {
    let existing: Option<String> = conn
        .query_row(
            "SELECT id FROM messages WHERE sender_id = ?1 AND client_message_id = ?2",
            params![m.sender_id, m.client_message_id],
            |r| r.get(0),
        )
        .optional()?;
    if existing.as_deref().is_some_and(|id| id != m.id) {
        return Err(StorageError::Database);
    }
    conn.execute("INSERT INTO messages (id, conversation_id, sender_id, client_message_id, sequence_number, body, created_at, parked) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT(id) DO UPDATE SET conversation_id=excluded.conversation_id, sender_id=excluded.sender_id, client_message_id=excluded.client_message_id, sequence_number=excluded.sequence_number, body=excluded.body, created_at=excluded.created_at, parked=excluded.parked", params![m.id, m.conversation_id, m.sender_id, m.client_message_id, m.sequence_number, m.body, m.created_at, m.parked])?;
    Ok(())
}

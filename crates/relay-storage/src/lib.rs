//! Encrypted local SQLite store for the client: chat history, pending sends and cursors.
#![warn(missing_docs)]
#![forbid(unsafe_code)]

mod recovery;
pub use recovery::*;

use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber, UserId};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params, types::Type};
use std::{
    collections::HashMap,
    fmt::Write,
    path::Path,
    str::FromStr,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use thiserror::Error;

/// Local storage failures, all redacted to messages with no SQL or key material.
#[derive(Debug, Error)]
pub enum StorageError {
    /// Wrong key or damaged header; indistinguishable by design.
    #[error("database is unreadable")]
    Unreadable,
    /// The file was written by a newer build.
    #[error("database schema is newer than supported")]
    NewerSchema,
    /// SQLite reported database corruption or stored values failed decoding or validation.
    #[error("database is corrupt")]
    Corrupt,
    /// A schema migration failed.
    #[error("database migration failed")]
    Migration,
    /// Another SQLite operation failed.
    #[error("storage operation failed")]
    Database,
    /// Returned by `mark_failed` for retryable codes so the caller keeps the row pending (CE-037).
    #[error("error is retryable")]
    Retryable,
}

impl From<rusqlite::Error> for StorageError {
    fn from(error: rusqlite::Error) -> Self {
        if matches!(
            error,
            rusqlite::Error::FromSqlConversionFailure(..)
                | rusqlite::Error::InvalidColumnType(..)
                | rusqlite::Error::IntegralValueOutOfRange(..)
        ) {
            return Self::Corrupt;
        }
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

/// Forward-only embedded migrations; step `n` moves `user_version` to `n + 1` (CE-023).
const MIGRATIONS: [&str; 3] = [
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_read_state.sql"),
    include_str!("../migrations/0003_receipt_cursors.sql"),
];

/// The newest `user_version` this build can open (CE-024).
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// One SQLCipher connection; callers serialize access through a mutex.
pub struct Store {
    conn: Connection,
}

/// Local conversation summary row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversationRow {
    /// Conversation UUID.
    pub id: ConversationId,
    /// The other participant's user UUID.
    pub peer_user_id: UserId,
    /// The other participant's verified handle.
    pub peer_handle: String,
    /// Highest confirmed sequence number seen locally.
    pub last_sequence: SequenceNumber,
    /// Local activity time used to order the chat list.
    pub last_activity: String,
    /// Cursors the server reported with this summary; empty on rows read back from the
    /// store, where [`Store::receipt_cursors`] returns the confirmed values.
    pub reported: ReportedCursors,
}
/// Optional receipt cursors of one server summary. `None` means the server did not
/// report the cursor, so the stored value stays as it is (ADR-053 §2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReportedCursors {
    /// The signed-in user's read cursor, as the server knows it.
    pub last_read_sequence: Option<SequenceNumber>,
    /// The peer's delivery cursor.
    pub peer_delivered_sequence: Option<SequenceNumber>,
    /// The peer's read cursor.
    pub peer_read_sequence: Option<SequenceNumber>,
}
impl ReportedCursors {
    /// These cursors, each taken from an `earlier` report where this one omits it.
    pub fn or(self, earlier: Self) -> Self {
        Self {
            last_read_sequence: self.last_read_sequence.or(earlier.last_read_sequence),
            peer_delivered_sequence: self
                .peer_delivered_sequence
                .or(earlier.peer_delivered_sequence),
            peer_read_sequence: self.peer_read_sequence.or(earlier.peer_read_sequence),
        }
    }
}
/// Server-confirmed cursors stored for one conversation; `0` means nothing is confirmed
/// yet (ADR-053 §3). The local read cursor is [`ConversationOverview::last_read_sequence`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiptCursors {
    /// The signed-in user's read cursor that the server has confirmed.
    pub synced_read_sequence: SequenceNumber,
    /// The peer's delivery cursor.
    pub peer_delivered_sequence: SequenceNumber,
    /// The peer's read cursor.
    pub peer_read_sequence: SequenceNumber,
}
/// Receipt kind carried in an event batch (`ADR-053`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiptKind {
    /// A participant device acknowledged delivery up to `sequence_number`.
    Delivered,
    /// A participant read up to `sequence_number`.
    Read,
}
/// One receipt event in an event batch, applied atomically with the event cursor (`CE-029`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiptEvent {
    /// Conversation the receipt refers to.
    pub conversation_id: ConversationId,
    /// Acting user, when supplied on the event (`ADR-053 §1`).
    pub actor_id: Option<UserId>,
    /// Delivery or read receipt.
    pub kind: ReceiptKind,
    /// Sequence number covered by the receipt, when supplied on the event.
    pub sequence_number: Option<SequenceNumber>,
}
/// Committed direct-conversation peer identity and cursors (`ADR-053`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommittedConversation {
    /// Conversation identifier.
    pub id: ConversationId,
    /// Direct peer user id for receipt attribution.
    pub peer_user_id: UserId,
    /// Server-confirmed receipt cursors.
    pub cursors: ReceiptCursors,
    /// Local read cursor.
    pub last_read_sequence: SequenceNumber,
}
/// Outcome of [`Store::apply_batch_with_effects`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchEffects {
    /// Conversations whose messages or receipt cursors changed in the batch.
    pub affected_conversations: Vec<ConversationId>,
    /// Committed state for known conversations referenced by the batch.
    pub conversations: Vec<CommittedConversation>,
}
/// Who wrote the newest item of a conversation (ADR-032 §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewKind {
    /// No message yet.
    None,
    /// The signed-in user sent the newest item.
    Own,
    /// The other participant sent the newest item.
    Peer,
    /// The newest item is parked, so its body is withheld.
    Parked,
}
/// Delivery state of the newest item of a conversation (ADR-032 §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewState {
    /// No message yet.
    None,
    /// The newest send is still queued.
    Pending,
    /// The newest send failed and can be retried or discarded.
    Failed,
    /// The newest item is confirmed by the server.
    Sent,
}
/// A conversation as the chat list shows it: preview, read cursor and unread count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversationOverview {
    /// The underlying conversation row.
    pub conversation: ConversationRow,
    /// Local read cursor of this device.
    pub last_read_sequence: SequenceNumber,
    /// Collapsed text of the newest item, already truncated to [`PREVIEW_SCALARS`] Unicode scalars plus `…` when needed (`ADR-032` §2).
    pub preview: Option<String>,
    /// Who wrote the newest item.
    pub kind: PreviewKind,
    /// Delivery state of the newest item.
    pub state: PreviewState,
    /// Peer messages after the read cursor, capped at [`UNREAD_CAP`].
    pub unread_count: u32,
}
/// Unread counts stop here (ADR-032 §2).
pub const UNREAD_CAP: u32 = 999;
/// Previews keep this many Unicode scalars before the ellipsis (ADR-032 §2).
pub const PREVIEW_SCALARS: usize = 80;

/// Collapse whitespace runs to one space and cut to [`PREVIEW_SCALARS`] plus `…`.
pub fn preview_text(body: &[u8]) -> String {
    let collapsed = String::from_utf8_lossy(body)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match collapsed.char_indices().nth(PREVIEW_SCALARS) {
        Some((cut, _)) => format!("{}…", &collapsed[..cut]),
        None => collapsed,
    }
}

/// A message the server has accepted and sequenced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmedMessage {
    /// Server message UUID, stable across devices.
    pub id: MessageId,
    /// Conversation the message belongs to.
    pub conversation_id: ConversationId,
    /// Author's user UUID.
    pub sender_id: UserId,
    /// Idempotency key the author generated for the send.
    pub client_message_id: ClientMessageId,
    /// Per-conversation sequence number assigned by the server.
    pub sequence_number: SequenceNumber,
    /// Opaque message bytes; never interpreted as text by storage.
    pub body: Vec<u8>,
    /// Local time the server accepted the message.
    pub created_at: String,
    /// Whether this message is parked, so the body is withheld (ADR-022).
    pub parked: bool,
}
/// A send queued locally until the server acknowledges it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingSend {
    /// Idempotency key chosen when the send was queued.
    pub client_message_id: ClientMessageId,
    /// Conversation the send belongs to.
    pub conversation_id: ConversationId,
    /// Opaque message bytes to transmit.
    pub body: Vec<u8>,
    /// Local queue time, formatted as RFC 3339.
    pub created_at: String,
    /// Number of transmission attempts so far.
    pub attempts: i64,
    /// Catalogued code of the last failure, when it failed.
    pub last_error: Option<String>,
    /// Whether the send is still queued or has failed.
    pub status: PendingStatus,
}
/// Whether a queued send is still waiting or has failed terminally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingStatus {
    /// Queued for the sender loop.
    Pending,
    /// Terminal failure the user can retry or discard.
    Failed,
}

fn decode_id<T: FromStr>(row: &Row<'_>, column: usize) -> rusqlite::Result<T>
where
    T::Err: std::error::Error + Send + Sync + 'static,
{
    let value: String = row.get(column)?;
    value.parse().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
    })
}

fn invalid_text(column: usize) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        Type::Text,
        Box::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid stored value",
        )),
    )
}

fn decode_sequence(row: &Row<'_>, column: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(column)?;
    u64::try_from(value).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Integer, Box::new(error))
    })
}

fn encode_sequence(value: u64) -> Result<i64, StorageError> {
    i64::try_from(value).map_err(|_| StorageError::Database)
}

/// Replacement state supplied by the server after `sync.reset_required`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Conversations the server included.
    pub conversations: Vec<ConversationRow>,
    /// Confirmed messages the server included.
    pub messages: Vec<ConfirmedMessage>,
}

static SQLCIPHER_READY: AtomicBool = AtomicBool::new(false);
static SQLCIPHER_INIT_LOCK: Mutex<()> = Mutex::new(());

/// Open a SQLite connection and apply the raw 32-byte SQLCipher key (CE-019, CE-021).
///
/// Serializes the first keyed open in the process: SQLite sets `isInit = 1` and
/// releases `pInitMutex` before running `SQLITE_EXTRA_INIT` (`sqlcipher_extra_init`),
/// so concurrent first `PRAGMA key` calls can otherwise observe `sqlcipher_init == 0`
/// and fail with `SQLITE_ERROR` (`StorageError::Database`).
pub(crate) fn open_keyed_connection(
    path: &Path,
    flags: Option<OpenFlags>,
    key: &[u8; 32],
) -> Result<Connection, StorageError> {
    let mut key_value = String::from("x'");
    for byte in key {
        write!(&mut key_value, "{byte:02x}").map_err(|_| StorageError::Database)?;
    }
    key_value.push('\'');

    let open = || -> Result<Connection, StorageError> {
        let conn = match flags {
            Some(flags) => Connection::open_with_flags(path, flags),
            None => Connection::open(path),
        }
        .map_err(open_error)?;
        // CE-019/CE-021: rusqlite quotes the raw-key value when issuing PRAGMA key.
        conn.pragma_update(None, "key", key_value.as_str())
            .map_err(open_error)?;
        Ok(conn)
    };

    if SQLCIPHER_READY.load(Ordering::Acquire) {
        return open();
    }

    let _guard = SQLCIPHER_INIT_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if SQLCIPHER_READY.load(Ordering::Acquire) {
        drop(_guard);
        return open();
    }
    let conn = open()?;
    SQLCIPHER_READY.store(true, Ordering::Release);
    Ok(conn)
}

impl Store {
    /// Opens or creates the encrypted database at `path` and applies any pending
    /// migrations (CE-019, CE-024).
    pub fn open(path: impl AsRef<Path>, key: &[u8; 32]) -> Result<Self, StorageError> {
        let mut conn = open_keyed_connection(path.as_ref(), None, key)?;
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(open_error)?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(StorageError::NewerSchema);
        }
        conn.pragma_update(None, "foreign_keys", true)?;
        if version < SCHEMA_VERSION {
            // CE-023: every pending step runs in one transaction, then the version moves.
            let tx = conn.transaction().map_err(|_| StorageError::Migration)?;
            let applied = usize::try_from(version).map_err(|_| StorageError::Corrupt)?;
            for (step, sql) in MIGRATIONS.iter().enumerate().skip(applied) {
                // CE-021: embedded migrations are constant SQL with no interpolation.
                tx.execute_batch(sql).map_err(|_| StorageError::Migration)?;
                tx.pragma_update(None, "user_version", step as i64 + 1)
                    .map_err(|_| StorageError::Migration)?;
            }
            tx.commit().map_err(|_| StorageError::Migration)?;
        }
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Ok(Self { conn })
    }
    /// Inserts or updates one conversation row.
    pub fn upsert_conversation(&self, c: &ConversationRow) -> Result<(), StorageError> {
        upsert_conversation(&self.conn, c)
    }
    /// All conversation rows, newest activity first.
    pub fn conversations(&self) -> Result<Vec<ConversationRow>, StorageError> {
        let mut s = self.conn.prepare("SELECT id, peer_user_id, peer_handle, last_sequence, last_activity FROM conversations ORDER BY last_activity DESC, id")?;
        let rows = s.query_map([], |r| {
            Ok(ConversationRow {
                id: decode_id(r, 0)?,
                peer_user_id: decode_id(r, 1)?,
                peer_handle: r.get(2)?,
                last_sequence: SequenceNumber(decode_sequence(r, 3)?),
                last_activity: r.get(4)?,
                reported: ReportedCursors::default(),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    /// Known direct conversations with their peer id and stored receipt cursors (ADR-053 §3).
    pub fn conversation_receipt_states(&self) -> Result<Vec<CommittedConversation>, StorageError> {
        let mut s = self.conn.prepare(
            "SELECT id, peer_user_id, synced_read_sequence, peer_delivered_sequence, peer_read_sequence, last_read_sequence \
             FROM conversations ORDER BY last_activity DESC, id",
        )?;
        let rows = s.query_map([], decode_committed_conversation)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    /// The server-confirmed cursors of one conversation, if it is known (ADR-053 §3).
    pub fn receipt_cursors(
        &self,
        id: ConversationId,
    ) -> Result<Option<ReceiptCursors>, StorageError> {
        Ok(self
            .conn
            .query_row(
                "SELECT synced_read_sequence, peer_delivered_sequence, peer_read_sequence FROM conversations WHERE id = ?1",
                [id.to_string()],
                |r| {
                    Ok(ReceiptCursors {
                        synced_read_sequence: SequenceNumber(decode_sequence(r, 0)?),
                        peer_delivered_sequence: SequenceNumber(decode_sequence(r, 1)?),
                        peer_read_sequence: SequenceNumber(decode_sequence(r, 2)?),
                    })
                },
            )
            .optional()?)
    }
    /// Chat-list rows, newest activity first; `own` is the signed-in user (ADR-032 §2).
    pub fn overviews(&self, own: UserId) -> Result<Vec<ConversationOverview>, StorageError> {
        self.overview_query(own, None)
    }
    /// One chat-list row by id, from local storage only (ADR-032 §3).
    pub fn overview(
        &self,
        own: UserId,
        id: ConversationId,
    ) -> Result<Option<ConversationOverview>, StorageError> {
        Ok(self.overview_query(own, Some(id))?.pop())
    }
    fn overview_query(
        &self,
        own: UserId,
        id: Option<ConversationId>,
    ) -> Result<Vec<ConversationOverview>, StorageError> {
        // The newest pending send wins over the newest confirmed message; pending
        // rows are ordered by their internal insertion key (ADR-032 §4).
        let mut s = self.conn.prepare(
            "SELECT c.id, c.peer_user_id, c.peer_handle, c.last_sequence, c.last_activity, c.last_read_sequence, \
             p.body, p.status, m.id, m.body, m.sender_id, m.parked, \
             (SELECT count(*) FROM (SELECT 1 FROM messages u WHERE u.conversation_id = c.id AND u.sender_id != ?1 AND u.sequence_number > c.last_read_sequence LIMIT ?3)) \
             FROM conversations c \
             LEFT JOIN pending_sends p ON p.rowid = (SELECT rowid FROM pending_sends WHERE conversation_id = c.id ORDER BY rowid DESC LIMIT 1) \
             LEFT JOIN messages m ON m.rowid = (SELECT rowid FROM messages WHERE conversation_id = c.id ORDER BY sequence_number DESC LIMIT 1) \
             WHERE ?2 IS NULL OR c.id = ?2 \
             ORDER BY c.last_activity DESC, c.id",
        )?;
        let own_text = own.to_string();
        let rows = s.query_map(
            params![own_text, id.map(|id| id.to_string()), UNREAD_CAP],
            |r| {
                let conversation = ConversationRow {
                    id: decode_id(r, 0)?,
                    peer_user_id: decode_id(r, 1)?,
                    peer_handle: r.get(2)?,
                    last_sequence: SequenceNumber(decode_sequence(r, 3)?),
                    last_activity: r.get(4)?,
                    reported: ReportedCursors::default(),
                };
                let pending: Option<Vec<u8>> = r.get(6)?;
                let confirmed: Option<String> = r.get(8)?;
                let (preview, kind, state) = if let Some(body) = pending {
                    let state = match r.get::<_, String>(7)?.as_str() {
                        "pending" => PreviewState::Pending,
                        "failed" => PreviewState::Failed,
                        _ => return Err(invalid_text(7)),
                    };
                    (Some(preview_text(&body)), PreviewKind::Own, state)
                } else if confirmed.is_some() {
                    let sender: UserId = decode_id(r, 10)?;
                    if r.get(11)? {
                        (None, PreviewKind::Parked, PreviewState::Sent)
                    } else {
                        let body: Vec<u8> = r.get(9)?;
                        let kind = if sender == own {
                            PreviewKind::Own
                        } else {
                            PreviewKind::Peer
                        };
                        (Some(preview_text(&body)), kind, PreviewState::Sent)
                    }
                } else {
                    (None, PreviewKind::None, PreviewState::None)
                };
                Ok(ConversationOverview {
                    conversation,
                    last_read_sequence: SequenceNumber(decode_sequence(r, 5)?),
                    preview,
                    kind,
                    state,
                    unread_count: r.get(12)?,
                })
            },
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    /// Move the read cursor forward to `min(up_to, last_sequence)`; it never moves
    /// backwards. True only when the cursor changed (ADR-032 §3).
    pub fn mark_read(
        &self,
        id: ConversationId,
        up_to: SequenceNumber,
    ) -> Result<bool, StorageError> {
        let up_to = i64::try_from(up_to.0).unwrap_or(i64::MAX);
        Ok(self.conn.execute("UPDATE conversations SET last_read_sequence = min(?2, last_sequence) WHERE id = ?1 AND last_read_sequence < min(?2, last_sequence)", params![id.to_string(), up_to])? > 0)
    }
    /// Inserts or updates one confirmed message in its own transaction.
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
    /// One page of confirmed messages, newest first, before `before_seq` when given.
    pub fn page(
        &self,
        conversation_id: ConversationId,
        before_seq: Option<SequenceNumber>,
        limit: u32,
    ) -> Result<Vec<ConfirmedMessage>, StorageError> {
        let mut s = self.conn.prepare("SELECT id, conversation_id, sender_id, client_message_id, sequence_number, body, created_at, parked FROM messages WHERE conversation_id = ?1 AND (?2 IS NULL OR sequence_number < ?2) ORDER BY sequence_number DESC LIMIT ?3")?;
        let rows = s.query_map(
            params![
                conversation_id.to_string(),
                before_seq.map(|n| encode_sequence(n.0)).transpose()?,
                limit
            ],
            |r| {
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
            },
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    /// Queues one send; the idempotency key makes duplicates harmless.
    pub fn enqueue(&self, p: &PendingSend) -> Result<(), StorageError> {
        self.conn.execute("INSERT INTO pending_sends (client_message_id, conversation_id, body, created_at, attempts, last_error, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![p.client_message_id.to_string(), p.conversation_id.to_string(), p.body, p.created_at, p.attempts, p.last_error, match p.status { PendingStatus::Pending => "pending", PendingStatus::Failed => "failed" }])?;
        Ok(())
    }
    /// Pending sends in insertion order on the internal rowid key; the
    /// `created_at` text never decides the order (ADR-032 §4).
    pub fn list_in_creation_order(&self) -> Result<Vec<PendingSend>, StorageError> {
        let mut s = self.conn.prepare("SELECT client_message_id, conversation_id, body, created_at, attempts, last_error, status FROM pending_sends ORDER BY rowid")?;
        let rows = s.query_map([], |r| {
            Ok(PendingSend {
                client_message_id: decode_id(r, 0)?,
                conversation_id: decode_id(r, 1)?,
                body: r.get(2)?,
                created_at: r.get(3)?,
                attempts: r.get(4)?,
                last_error: r.get(5)?,
                status: match r.get::<_, String>(6)?.as_str() {
                    "pending" => PendingStatus::Pending,
                    "failed" => PendingStatus::Failed,
                    _ => {
                        return Err(rusqlite::Error::FromSqlConversionFailure(
                            6,
                            Type::Text,
                            Box::new(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                "invalid pending status",
                            )),
                        ));
                    }
                },
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    /// Records a terminal failure; retryable codes are refused with
    /// [`StorageError::Retryable`] so the row stays queued (CE-037).
    pub fn mark_failed(&self, id: ClientMessageId, error: &str) -> Result<(), StorageError> {
        if !matches!(
            error,
            "forbidden" | "idempotency_conflict" | "invalid_frame"
        ) {
            return Err(StorageError::Retryable);
        }
        self.conn.execute("UPDATE pending_sends SET status = 'failed', last_error = ?2 WHERE client_message_id = ?1", params![id.to_string(), error])?;
        Ok(())
    }
    /// Puts a failed send back in the queue; returns its conversation, or
    /// `None` when no failed send has this id (ADR-032 §3 scoped changes).
    pub fn requeue(&self, id: ClientMessageId) -> Result<Option<ConversationId>, StorageError> {
        Ok(self
            .conn
            .query_row("UPDATE pending_sends SET status = 'pending', attempts = 0, last_error = NULL WHERE client_message_id = ?1 AND status = 'failed' RETURNING conversation_id", [id.to_string()], |r| decode_id(r, 0))
            .optional()?)
    }
    /// Deletes a send only while it is failed in `conversation_id`; queued
    /// sends and confirmed messages are never touched (ADR-032 §3, UID-020).
    pub fn discard_failed(
        &self,
        conversation_id: ConversationId,
        id: ClientMessageId,
    ) -> Result<bool, StorageError> {
        Ok(self.conn.execute(
            "DELETE FROM pending_sends WHERE client_message_id = ?1 AND conversation_id = ?2 AND status = 'failed'",
            params![id.to_string(), conversation_id.to_string()],
        )? > 0)
    }
    /// Counts one transmission attempt for a queued send.
    pub fn bump_attempt(&self, id: ClientMessageId) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE pending_sends SET attempts = attempts + 1 WHERE client_message_id = ?1",
            [id.to_string()],
        )?;
        Ok(())
    }
    /// Read one `settings` value (CE-022).
    pub fn setting(&self, key: &str) -> Result<Option<String>, StorageError> {
        let mut s = self
            .conn
            .prepare("SELECT value FROM settings WHERE key = ?1")?;
        let mut rows = s.query([key])?;
        Ok(match rows.next()? {
            Some(row) => Some(row.get(0)?),
            None => None,
        })
    }
    /// Store one `settings` value; true only when the stored value changed.
    pub fn put_setting(&self, key: &str, value: &str) -> Result<bool, StorageError> {
        Ok(self.conn.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE value IS NOT excluded.value", params![key, value])? > 0)
    }
    /// Remove one `settings` value; true only when a value was removed.
    pub fn delete_setting(&self, key: &str) -> Result<bool, StorageError> {
        Ok(self
            .conn
            .execute("DELETE FROM settings WHERE key = ?1", [key])?
            > 0)
    }
    /// The durable event cursor of this device.
    pub fn cursor(&self) -> Result<EventSeq, StorageError> {
        Ok(self.conn.query_row(
            "SELECT event_cursor FROM sync_state WHERE id = 1",
            [],
            |r| decode_sequence(r, 0).map(EventSeq),
        )?)
    }
    /// Applies a batch of events and the new cursor in ONE transaction (CE-025).
    pub fn apply_batch(
        &mut self,
        batch: &[ConfirmedMessage],
        new_cursor: EventSeq,
        self_user_id: UserId,
    ) -> Result<(), StorageError> {
        self.apply_batch_with_effects(&[], batch, &[], new_cursor, self_user_id)?;
        Ok(())
    }
    /// Atomically applies conversations, messages, receipt effects, and `event_cursor`,
    /// returning committed conversation states and affected chats (`CE-029`, `ADR-053`).
    pub fn apply_batch_with_effects(
        &mut self,
        conversations: &[ConversationRow],
        batch: &[ConfirmedMessage],
        receipts: &[ReceiptEvent],
        new_cursor: EventSeq,
        self_user_id: UserId,
    ) -> Result<BatchEffects, StorageError> {
        let cursor = encode_sequence(new_cursor.0)?;
        let tx = self.conn.transaction()?;
        let mut affected_conversations = Vec::new();
        let mut referenced = Vec::new();
        let mut track_ref = |id: ConversationId| {
            if !referenced.contains(&id) {
                referenced.push(id);
            }
        };
        let mut track_affected = |id: ConversationId| {
            if !affected_conversations.contains(&id) {
                affected_conversations.push(id);
            }
        };
        for conversation in conversations {
            track_ref(conversation.id);
            let prev = receipt_cursors_tx(&tx, conversation.id)?;
            upsert_conversation(&tx, conversation)?;
            if let Some(prev) = prev
                && let Some(next) = receipt_cursors_tx(&tx, conversation.id)?
                && next != prev
            {
                track_affected(conversation.id);
            }
        }
        for message in batch {
            track_ref(message.conversation_id);
            track_affected(message.conversation_id);
            upsert_message(&tx, message, self_user_id)?;
        }
        for receipt in receipts {
            track_ref(receipt.conversation_id);
            if apply_receipt(&tx, receipt, self_user_id)? {
                track_affected(receipt.conversation_id);
            }
        }
        tx.execute(
            "UPDATE sync_state SET event_cursor = max(event_cursor, ?1) WHERE id = 1",
            [cursor],
        )?;
        let mut committed = Vec::with_capacity(referenced.len());
        for id in referenced {
            if let Some(state) = committed_conversation_tx(&tx, id)? {
                committed.push(state);
            }
        }
        tx.commit()?;
        Ok(BatchEffects {
            affected_conversations,
            conversations: committed,
        })
    }
    /// Replaces conversations and messages with a snapshot, keeping pending sends.
    pub fn reset_snapshot(
        &mut self,
        snapshot: &Snapshot,
        head: EventSeq,
    ) -> Result<(), StorageError> {
        let cursor = encode_sequence(head.0)?;
        let tx = self.conn.transaction()?;
        // The local read cursor is state the server can't resend (ADR-032 §1), and it may
        // leave out the confirmed cursors (ADR-053 §2).
        let mut known: HashMap<String, StoredCursors> = {
            let mut s = tx.prepare("SELECT id, last_read_sequence, synced_read_sequence, peer_delivered_sequence, peer_read_sequence FROM conversations")?;
            s.query_map([], |r| {
                Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]))
            })?
            .collect::<Result<_, _>>()?
        };
        tx.execute("DELETE FROM messages", [])?;
        tx.execute("DELETE FROM conversations", [])?;
        for conversation in &snapshot.conversations {
            upsert_conversation(&tx, conversation)?;
            // A paged list can return a chat twice; the later entry then builds on the
            // row written here, not on the state from before the reset.
            let id = conversation.id.to_string();
            let written = reset_cursors(&tx, conversation, known.get(&id))?;
            known.insert(id, written);
        }
        for message in &snapshot.messages {
            if insert_message(&tx, message)? == 0 {
                return Err(StorageError::Database);
            }
            update_activity(&tx, message)?;
        }
        tx.execute(
            "UPDATE sync_state SET event_cursor = ?1 WHERE id = 1",
            [cursor],
        )?;
        tx.commit()?;
        Ok(())
    }
}
/// The local read cursor, then the synced read, peer delivery and peer read cursors.
type StoredCursors = [i64; 4];

/// A reported cursor as a SQL value. One too large for SQLite is cut to the largest value
/// it has; every statement then limits it to `last_sequence`.
fn reported_cursor(value: Option<SequenceNumber>) -> Option<i64> {
    value.map(|value| i64::try_from(value.0).unwrap_or(i64::MAX))
}
/// Inserts or updates a summary. It can be older than events already applied, so neither
/// `last_sequence` nor a confirmed cursor moves backwards. The local read cursor is not
/// touched. `min` with an absent (NULL) report is NULL, which counts as 0 here.
fn upsert_conversation(conn: &Connection, c: &ConversationRow) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO conversations (id, peer_user_id, peer_handle, last_sequence, last_activity, synced_read_sequence, peer_delivered_sequence, peer_read_sequence) \
         VALUES (?1, ?2, ?3, ?4, ?5, coalesce(min(?6, ?4), 0), coalesce(min(?7, ?4), 0), coalesce(min(?8, ?4), 0)) \
         ON CONFLICT(id) DO UPDATE SET peer_user_id=excluded.peer_user_id, peer_handle=excluded.peer_handle, \
         last_sequence=max(last_sequence, excluded.last_sequence), last_activity=max(last_activity, excluded.last_activity), \
         synced_read_sequence=max(synced_read_sequence, coalesce(min(?6, max(last_sequence, excluded.last_sequence)), 0)), \
         peer_delivered_sequence=max(peer_delivered_sequence, coalesce(min(?7, max(last_sequence, excluded.last_sequence)), 0)), \
         peer_read_sequence=max(peer_read_sequence, coalesce(min(?8, max(last_sequence, excluded.last_sequence)), 0))",
        params![
            c.id.to_string(),
            c.peer_user_id.to_string(),
            c.peer_handle,
            encode_sequence(c.last_sequence.0)?,
            c.last_activity,
            reported_cursor(c.reported.last_read_sequence),
            reported_cursor(c.reported.peer_delivered_sequence),
            reported_cursor(c.reported.peer_read_sequence),
        ],
    )?;
    Ok(())
}
/// Sets the cursors of a conversation that a snapshot reset has just inserted again, and
/// returns them as written.
///
/// The snapshot is read after the events this device applied, so a reported cursor
/// replaces the stored one even when it is lower: the server lost data. An absent one
/// keeps the stored value exactly (ADR-053 §2). The local read cursor takes the further
/// of both read positions, limited to `last_sequence`: messages above it no longer exist
/// on the server, and a higher cursor would hide the next new ones as read.
///
/// A conversation new to this device (`known` is `None`) starts fully read, so a reset
/// never invents an unread flood (ADR-032 §1); only reported cursors count as confirmed.
fn reset_cursors(
    conn: &Connection,
    c: &ConversationRow,
    known: Option<&StoredCursors>,
) -> Result<StoredCursors, StorageError> {
    let [local_read, synced_read, delivered, peer_read] =
        known.copied().unwrap_or([i64::MAX, 0, 0, 0]);
    Ok(conn.query_row(
        "UPDATE conversations SET \
         last_read_sequence = min(max(?2, coalesce(?3, 0)), last_sequence), \
         synced_read_sequence = coalesce(min(?3, last_sequence), ?4), \
         peer_delivered_sequence = coalesce(min(?5, last_sequence), ?6), \
         peer_read_sequence = coalesce(min(?7, last_sequence), ?8) \
         WHERE id = ?1 \
         RETURNING last_read_sequence, synced_read_sequence, peer_delivered_sequence, peer_read_sequence",
        params![
            c.id.to_string(),
            local_read,
            reported_cursor(c.reported.last_read_sequence),
            synced_read,
            reported_cursor(c.reported.peer_delivered_sequence),
            delivered,
            reported_cursor(c.reported.peer_read_sequence),
            peer_read,
        ],
        |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?]),
    )?)
}
fn upsert_message(
    conn: &Connection,
    m: &ConfirmedMessage,
    self_user_id: UserId,
) -> Result<(), StorageError> {
    insert_message(conn, m)?;
    update_activity(conn, m)?;
    conn.execute(
        "UPDATE conversations SET last_sequence = max(last_sequence, ?2) WHERE id = ?1",
        params![
            m.conversation_id.to_string(),
            encode_sequence(m.sequence_number.0)?
        ],
    )?;
    if m.sender_id == self_user_id {
        conn.execute(
            "DELETE FROM pending_sends WHERE client_message_id = ?1",
            [m.client_message_id.to_string()],
        )?;
    }
    Ok(())
}
fn update_activity(conn: &Connection, m: &ConfirmedMessage) -> Result<(), StorageError> {
    conn.execute(
        "UPDATE conversations SET last_activity = max(last_activity, ?2) WHERE id = ?1",
        params![m.conversation_id.to_string(), m.created_at],
    )?;
    Ok(())
}
fn decode_committed_conversation(r: &Row<'_>) -> rusqlite::Result<CommittedConversation> {
    Ok(CommittedConversation {
        id: decode_id(r, 0)?,
        peer_user_id: decode_id(r, 1)?,
        cursors: ReceiptCursors {
            synced_read_sequence: SequenceNumber(decode_sequence(r, 2)?),
            peer_delivered_sequence: SequenceNumber(decode_sequence(r, 3)?),
            peer_read_sequence: SequenceNumber(decode_sequence(r, 4)?),
        },
        last_read_sequence: SequenceNumber(decode_sequence(r, 5)?),
    })
}
fn receipt_cursors_tx(
    conn: &Connection,
    id: ConversationId,
) -> Result<Option<ReceiptCursors>, StorageError> {
    Ok(conn
        .query_row(
            "SELECT synced_read_sequence, peer_delivered_sequence, peer_read_sequence FROM conversations WHERE id = ?1",
            [id.to_string()],
            |r| {
                Ok(ReceiptCursors {
                    synced_read_sequence: SequenceNumber(decode_sequence(r, 0)?),
                    peer_delivered_sequence: SequenceNumber(decode_sequence(r, 1)?),
                    peer_read_sequence: SequenceNumber(decode_sequence(r, 2)?),
                })
            },
        )
        .optional()?)
}
fn committed_conversation_tx(
    conn: &Connection,
    id: ConversationId,
) -> Result<Option<CommittedConversation>, StorageError> {
    Ok(conn
        .query_row(
            "SELECT id, peer_user_id, synced_read_sequence, peer_delivered_sequence, peer_read_sequence, last_read_sequence \
             FROM conversations WHERE id = ?1",
            [id.to_string()],
            decode_committed_conversation,
        )
        .optional()?)
}
/// Applies one receipt event monotonically inside the batch transaction (ADR-053 §3).
///
/// Only actors unambiguously matching `self_user_id` or the stored direct `peer_user_id`
/// advance cursors; missing or unknown actors, missing sequences, and unknown chats leave
/// receipt state unchanged so the event cursor still advances cleanly.
fn apply_receipt(
    conn: &Connection,
    receipt: &ReceiptEvent,
    self_user_id: UserId,
) -> Result<bool, StorageError> {
    let (Some(actor_id), Some(seq)) = (receipt.actor_id, receipt.sequence_number) else {
        return Ok(false);
    };
    if actor_id == self_user_id && receipt.kind == ReceiptKind::Delivered {
        return Ok(false);
    }
    let cid_str = receipt.conversation_id.to_string();
    let Some(peer_user_id): Option<UserId> = conn
        .query_row(
            "SELECT peer_user_id FROM conversations WHERE id = ?1",
            [&cid_str],
            |r| decode_id(r, 0),
        )
        .optional()?
    else {
        return Ok(false);
    };
    if actor_id != self_user_id && actor_id != peer_user_id {
        return Ok(false);
    }
    let seq_i64 = encode_sequence(seq.0)?;
    if actor_id == self_user_id {
        let changed = conn.execute(
            "UPDATE conversations SET \
             synced_read_sequence = max(synced_read_sequence, ?2), \
             last_read_sequence = max(last_read_sequence, min(?2, last_sequence)) \
             WHERE id = ?1 AND (synced_read_sequence < ?2 OR last_read_sequence < min(?2, last_sequence))",
            params![cid_str, seq_i64],
        )? > 0;
        Ok(changed)
    } else {
        let changed = match receipt.kind {
            ReceiptKind::Delivered => {
                conn.execute(
                    "UPDATE conversations SET peer_delivered_sequence = max(peer_delivered_sequence, ?2) \
                     WHERE id = ?1 AND peer_delivered_sequence < ?2",
                    params![cid_str, seq_i64],
                )? > 0
            }
            ReceiptKind::Read => {
                conn.execute(
                    "UPDATE conversations SET peer_read_sequence = max(peer_read_sequence, ?2) \
                     WHERE id = ?1 AND peer_read_sequence < ?2",
                    params![cid_str, seq_i64],
                )? > 0
            }
        };
        Ok(changed)
    }
}
fn insert_message(conn: &Connection, m: &ConfirmedMessage) -> Result<usize, StorageError> {
    Ok(conn.execute("INSERT INTO messages (id, conversation_id, sender_id, client_message_id, sequence_number, body, created_at, parked) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT DO NOTHING", params![m.id.to_string(), m.conversation_id.to_string(), m.sender_id.to_string(), m.client_message_id.to_string(), encode_sequence(m.sequence_number.0)?, m.body, m.created_at, m.parked])?)
}

//! Encrypted local SQLite store for the client: chat history, pending sends and cursors.
#![warn(missing_docs)]
#![forbid(unsafe_code)]

mod drafts;
#[cfg(test)]
mod lock_tests;
mod recovery;
mod saved;
mod taste;
mod together;
pub use drafts::*;
pub use recovery::*;
pub use saved::*;
pub use taste::*;
pub use together::*;

use relay_domain::{
    ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber, SessionId, UserId,
};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior, params,
    types::Type,
};
use std::{
    collections::{HashMap, HashSet},
    fmt::{self, Write},
    path::Path,
    str::FromStr,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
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

/// A lock that stays taken is no failed migration: that would start a recovery of a
/// healthy database (CE-025).
fn migration_error(error: rusqlite::Error) -> StorageError {
    if is_busy(&error) {
        StorageError::Database
    } else {
        StorageError::Migration
    }
}

fn is_busy(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
}

/// How long [`use_wal`] tries again; as long as one wait of rusqlite for a lock.
const WAL_LIMIT: Duration = Duration::from_secs(5);

/// Switches the database to WAL, which changes nothing and takes no write lock when it
/// already is. SQLite waits for readers here, but fails at once when another connection
/// writes, so an empty write transaction does the waiting.
fn use_wal(conn: &Connection) -> Result<(), StorageError> {
    let started = Instant::now();
    loop {
        match conn.pragma_update(None, "journal_mode", "WAL") {
            Err(error) if is_busy(&error) && started.elapsed() < WAL_LIMIT => {
                conn.execute_batch("BEGIN IMMEDIATE; COMMIT")?;
            }
            result => return Ok(result?),
        }
    }
}

/// Forward-only embedded migrations; step `n` moves `user_version` to `n + 1` (CE-023).
const MIGRATIONS: [&str; 11] = [
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_read_state.sql"),
    include_str!("../migrations/0003_receipt_cursors.sql"),
    include_str!("../migrations/0004_drafts.sql"),
    include_str!("../migrations/0005_conversation_created_at.sql"),
    include_str!("../migrations/0006_contact_state.sql"),
    include_str!("../migrations/0007_deleted_authors.sql"),
    include_str!("../migrations/0008_taste.sql"),
    include_str!("../migrations/0009_can_report.sql"),
    include_str!("../migrations/0010_together.sql"),
    include_str!("../migrations/0011_saved_messages.sql"),
];

/// The newest `user_version` this build can open (CE-024).
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Settings key of the event cursor up to which receipt events are part of the stored
/// receipt cursors, see [`Store::receipts_need_repair`]. Without it that is event 0. No
/// released build shares this schema version without this logic; a development build that
/// does can leave a gap or an old read position behind when it resets the store.
pub const RECEIPTS_APPLIED_KEY: &str = "receipts_applied";

/// Value of [`RECEIPTS_APPLIED_KEY`] after a snapshot that omitted receipt cursors. It
/// equals no event cursor, so only a complete repair or snapshot ends it.
const RECEIPTS_INCOMPLETE: &str = "incomplete";

/// Settings key prefix, before the conversation id, of the position the user marked read.
const READ_INTENT_PREFIX: &str = "read_intent:";

/// What [`Store::record_read`] changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordedRead {
    /// The local read cursor moved, so unread counts changed.
    pub cursor_moved: bool,
    /// The position to report moved and the server has not confirmed it.
    pub to_report: bool,
}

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
    /// When the server created the conversation, as it sent it. `None` while this device has
    /// not learned it; nothing else, such as the last activity, stands in for it.
    pub created_at: Option<String>,
    /// Cursors the server reported with this summary; empty on rows read back from the
    /// store, where [`Store::receipt_cursors`] returns the confirmed values.
    pub reported: ReportedCursors,
    /// Whether the peer is known to be deleted.
    pub peer_deleted: bool,
    /// Contact state reported by the server, if available.
    pub contact_state: Option<ContactState>,
}
/// The signed-in user's contact controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContactState {
    /// This user blocked the peer.
    pub blocked_by_me: bool,
    /// This user ended the contact.
    pub ended_by_me: bool,
    /// The server currently permits blocking.
    pub can_block: bool,
    /// The server permits reporting this chat.
    pub can_report: bool,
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
    /// Whether the server reported every cursor.
    fn complete(&self) -> bool {
        self.last_read_sequence.is_some()
            && self.peer_delivered_sequence.is_some()
            && self.peer_read_sequence.is_some()
    }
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
/// A whole author's history is deleted in this conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeletedAuthor {
    /// Conversation containing the author's messages.
    pub conversation_id: ConversationId,
    /// Deleted author's immutable user ID.
    pub actor_id: UserId,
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
/// Outcome of [`Store::apply_contact_summary`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppliedContactSummary {
    /// Whether any stored value shown by a chat row or its header changed: handle, start,
    /// last sequence, last activity, own read position, or contact state.
    pub list_changed: bool,
    /// Whether the peer's delivery or read cursor moved (`upsert_conversation` semantics).
    pub peer_cursors_moved: bool,
    /// Committed state of the conversation after the write, or `None` when not stored.
    pub committed: Option<CommittedConversation>,
}
/// Outcome of [`Store::apply_batch_with_effects`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchEffects {
    /// Conversations whose messages, receipt cursors, or stored contact state changed in the batch.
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
/// `Debug` leaves both texts out (`SEC-001`).
#[derive(Clone, PartialEq, Eq)]
pub struct ConversationOverview {
    /// The underlying conversation row.
    pub conversation: ConversationRow,
    /// Local read cursor of this device.
    pub last_read_sequence: SequenceNumber,
    /// Confirmed peer delivery cursor.
    pub peer_delivered_sequence: SequenceNumber,
    /// Confirmed peer read cursor.
    pub peer_read_sequence: SequenceNumber,
    /// Collapsed text of the newest item, already truncated to [`PREVIEW_SCALARS`] Unicode scalars plus `…` when needed (`ADR-032` §2).
    pub preview: Option<String>,
    /// Who wrote the newest item.
    pub kind: PreviewKind,
    /// Delivery state of the newest item.
    pub state: PreviewState,
    /// Peer messages after the read cursor, capped at [`UNREAD_CAP`].
    pub unread_count: u32,
    /// Unsent text, cut like `preview`, when the row shows it in place of `preview`: nothing
    /// is unread, the newest item is not a failed send, and the chat is not blocked by me
    /// (`blocked_by_me` is not true). Otherwise `None` (ADR-061, ADR-063).
    pub draft_preview: Option<String>,
    /// The whole text of the newest item when it can be a card (ADR-075): short, and its last
    /// line starts with [`CARD_MARK`]. The caller has to parse it.
    pub card_text: Option<String>,
}
impl fmt::Debug for ConversationOverview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConversationOverview")
            .field("conversation", &self.conversation)
            .field("last_read_sequence", &self.last_read_sequence)
            .field("peer_delivered_sequence", &self.peer_delivered_sequence)
            .field("peer_read_sequence", &self.peer_read_sequence)
            .field("kind", &self.kind)
            .field("state", &self.state)
            .field("unread_count", &self.unread_count)
            .finish_non_exhaustive()
    }
}
/// Start of the last line of every card.
const CARD_MARK: &str = "[relay ";
/// No card is longer than this many bytes.
const CARD_BYTES: usize = 1024;

fn card_text(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    let last = text.rsplit('\n').next()?;
    (body.len() <= CARD_BYTES && last.starts_with(CARD_MARK)).then(|| text.to_owned())
}

/// Unread counts stop here (ADR-032 §2).
pub const UNREAD_CAP: u32 = 999;
/// Previews keep this many Unicode scalars before the ellipsis (ADR-032 §2).
pub const PREVIEW_SCALARS: usize = 80;

/// Collapse whitespace runs to one space and cut to [`PREVIEW_SCALARS`] plus `…`.
/// Every word has at least one scalar, so no more words than that are read.
pub fn preview_text(body: &[u8]) -> String {
    let collapsed = String::from_utf8_lossy(body)
        .split_whitespace()
        .take(PREVIEW_SCALARS + 1)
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

fn decode_contact(row: &Row<'_>, column: usize) -> rusqlite::Result<Option<ContactState>> {
    let blocked: Option<bool> = row.get(column)?;
    Ok(match blocked {
        Some(blocked_by_me) => Some(ContactState {
            blocked_by_me,
            ended_by_me: row.get(column + 1)?,
            can_block: row.get(column + 2)?,
            can_report: row.get(column + 3)?,
        }),
        None => None,
    })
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
        // SEC-001: SQLCipher writes nothing to the system log. The level holds for the whole process;
        // only failures of its own start, before any connection exists, can't be silenced here.
        conn.pragma_update(None, "cipher_log_level", "NONE")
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

/// Checks the schema version of a keyed connection and upgrades an old database.
fn upgrade(conn: &mut Connection) -> Result<(), StorageError> {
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
        // Another connection may upgrade first, so the version is read again under the
        // write lock.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(StorageError::NewerSchema);
        }
        if version < SCHEMA_VERSION {
            let applied = usize::try_from(version).map_err(|_| StorageError::Corrupt)?;
            for (step, sql) in MIGRATIONS.iter().enumerate().skip(applied) {
                // CE-021: embedded migrations are constant SQL with no interpolation.
                tx.execute_batch(sql).map_err(migration_error)?;
                tx.pragma_update(None, "user_version", step as i64 + 1)
                    .map_err(migration_error)?;
            }
            tx.commit().map_err(migration_error)?;
        }
    }
    Ok(())
}

impl Store {
    /// Apply the block confirmed by a report and schedule its authoritative refresh.
    pub fn confirm_report_block(&mut self, id: ConversationId) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE conversations SET blocked_by_me = 1, ended_by_me = coalesce(ended_by_me, 0), can_block = coalesce(can_block, 0), contact_done = contact_wanted, contact_wanted = contact_wanted + 1 WHERE id = ?1",
            [id.to_string()],
        )?;
        Ok(())
    }

    /// Opens or creates the encrypted database at `path` and applies any pending
    /// migrations (CE-019, CE-024).
    pub fn open(path: impl AsRef<Path>, key: &[u8; 32]) -> Result<Self, StorageError> {
        Self::prepare(open_keyed_connection(path.as_ref(), None, key)?)
    }
    fn prepare(mut conn: Connection) -> Result<Self, StorageError> {
        upgrade(&mut conn)?;
        use_wal(&conn)?;
        Ok(Self { conn })
    }
    /// Inserts or updates one conversation row. Returns whether that moved a peer cursor
    /// or changed the contact state of a stored chat, or recorded a deleted peer.
    pub fn upsert_conversation(&self, c: &ConversationRow) -> Result<bool, StorageError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let observe =
            |(committed, contact, deleted): (CommittedConversation, Option<ContactState>, bool)| {
                (
                    committed.cursors.peer_delivered_sequence,
                    committed.cursors.peer_read_sequence,
                    contact,
                    deleted,
                )
            };
        let before = committed_with_contact_tx(&tx, c.id)?.map(observe);
        upsert_conversation(&tx, c, true)?;
        let after = committed_with_contact_tx(&tx, c.id)?.map(observe);
        let changed = (before.is_some() && before != after)
            || (c.peer_deleted && before.as_ref().is_none_or(|(_, _, _, deleted)| !deleted));
        tx.commit()?;
        Ok(changed)
    }
    /// All conversation rows, newest activity first.
    pub fn conversations(&self) -> Result<Vec<ConversationRow>, StorageError> {
        let mut s = self.conn.prepare("SELECT id, peer_user_id, peer_handle, last_sequence, last_activity, created_at, blocked_by_me, ended_by_me, can_block, can_report, EXISTS(SELECT 1 FROM deleted_authors a WHERE a.conversation_id = conversations.id AND a.actor_id = conversations.peer_user_id) FROM conversations ORDER BY last_activity DESC, id")?;
        let rows = s.query_map([], decode_conversation_row)?;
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
    /// Only drafts of `session` are shown, and none once it has ended (ADR-061).
    pub fn overviews(
        &self,
        own: UserId,
        session: Option<SessionId>,
    ) -> Result<Vec<ConversationOverview>, StorageError> {
        self.overview_query(own, session, None)
    }
    /// One chat-list row by id, from local storage only (ADR-032 §3). See
    /// [`Store::overviews`] for `session`.
    pub fn overview(
        &self,
        own: UserId,
        session: Option<SessionId>,
        id: ConversationId,
    ) -> Result<Option<ConversationOverview>, StorageError> {
        Ok(self.overview_query(own, session, Some(id))?.pop())
    }
    fn overview_query(
        &self,
        own: UserId,
        session: Option<SessionId>,
        id: Option<ConversationId>,
    ) -> Result<Vec<ConversationOverview>, StorageError> {
        // The newest pending send wins over the newest confirmed message; pending
        // rows are ordered by their internal insertion key (ADR-032 §4). Without a session
        // no draft matches, and none while the session is marked as ended (ADR-061).
        let mut s = self.conn.prepare(
            "SELECT c.id, c.peer_user_id, c.peer_handle, c.last_sequence, c.last_activity, c.last_read_sequence, \
             p.body, p.status, m.id, m.body, m.sender_id, m.parked, \
             (SELECT count(*) FROM (SELECT 1 FROM messages u WHERE u.conversation_id = c.id AND u.sender_id != ?1 AND u.sequence_number > c.last_read_sequence LIMIT ?3)), c.peer_delivered_sequence, c.peer_read_sequence, c.created_at, d.body, c.blocked_by_me, c.ended_by_me, c.can_block, c.can_report, \
             EXISTS(SELECT 1 FROM deleted_authors a WHERE a.conversation_id = c.id AND a.actor_id = c.peer_user_id) \
             FROM conversations c \
             LEFT JOIN pending_sends p ON p.rowid = (SELECT rowid FROM pending_sends WHERE conversation_id = c.id ORDER BY rowid DESC LIMIT 1) \
             LEFT JOIN messages m ON m.rowid = (SELECT rowid FROM messages WHERE conversation_id = c.id ORDER BY sequence_number DESC LIMIT 1) \
             LEFT JOIN drafts d ON d.conversation_id = c.id AND d.session_id = ?4 AND NOT EXISTS (SELECT 1 FROM settings WHERE key = ?5 AND value = ?4) \
             WHERE ?2 IS NULL OR c.id = ?2 \
             ORDER BY c.last_activity DESC, c.id",
        )?;
        let own_text = own.to_string();
        let rows = s.query_map(
            params![
                own_text,
                id.map(|id| id.to_string()),
                UNREAD_CAP,
                session.map(|id| id.to_string()),
                drafts::ENDED_SESSION_KEY
            ],
            |r| {
                let conversation = ConversationRow {
                    id: decode_id(r, 0)?,
                    peer_user_id: decode_id(r, 1)?,
                    peer_handle: r.get(2)?,
                    last_sequence: SequenceNumber(decode_sequence(r, 3)?),
                    last_activity: r.get(4)?,
                    created_at: r.get(15)?,
                    reported: ReportedCursors::default(),
                    contact_state: decode_contact(r, 17)?,
                    peer_deleted: r.get(21)?,
                };
                let pending: Option<Vec<u8>> = r.get(6)?;
                let confirmed: Option<String> = r.get(8)?;
                let mut card = None;
                let (preview, kind, state) = if let Some(body) = pending {
                    card = card_text(&body);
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
                        card = card_text(&body);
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
                let unread_count = r.get(12)?;
                // The one place that chooses the line of a row (ADR-061, "Chat list"; ADR-063).
                let draft: Option<Vec<u8>> = if state == PreviewState::Failed
                    || unread_count > 0
                    || conversation.peer_deleted
                    || conversation.contact_state.is_some_and(|s| s.blocked_by_me)
                {
                    None
                } else {
                    r.get(16)?
                };
                Ok(ConversationOverview {
                    conversation,
                    last_read_sequence: SequenceNumber(decode_sequence(r, 5)?),
                    peer_delivered_sequence: SequenceNumber(decode_sequence(r, 13)?),
                    peer_read_sequence: SequenceNumber(decode_sequence(r, 14)?),
                    preview,
                    kind,
                    state,
                    unread_count,
                    draft_preview: draft.as_deref().map(preview_text),
                    card_text: card,
                })
            },
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    /// Move the read cursor forward to `min(up_to, last_sequence)`; it never moves
    /// backwards. True only when the cursor changed (ADR-032 §3). See
    /// [`Store::record_read`].
    pub fn mark_read(
        &self,
        id: ConversationId,
        up_to: SequenceNumber,
    ) -> Result<bool, StorageError> {
        Ok(self.record_read(id, up_to)?.cursor_moved)
    }
    /// Records that the user read up to `min(up_to, last_sequence)`: moves the local read
    /// cursor forward and keeps the position, in the same transaction, for
    /// [`Store::unconfirmed_reads`]. An upgrade or a reset can have set the local cursor
    /// already (ADR-032 §1), so the position is kept even when that cursor does not move.
    pub fn record_read(
        &self,
        id: ConversationId,
        up_to: SequenceNumber,
    ) -> Result<RecordedRead, StorageError> {
        let id = id.to_string();
        let up_to = i64::try_from(up_to.0).unwrap_or(i64::MAX);
        let tx = self.conn.unchecked_transaction()?;
        let cursor_moved = tx.execute("UPDATE conversations SET last_read_sequence = min(?2, last_sequence) WHERE id = ?1 AND last_read_sequence < min(?2, last_sequence)", params![id, up_to])? > 0;
        let advanced = tx.execute(
            "INSERT INTO settings (key, value) SELECT ?3 || id, min(?2, last_sequence) FROM conversations WHERE id = ?1 AND min(?2, last_sequence) > 0 \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE CAST(value AS INTEGER) < CAST(excluded.value AS INTEGER)",
            params![id, up_to, READ_INTENT_PREFIX],
        )? > 0;
        let to_report = advanced
            && tx.query_row(
                "SELECT synced_read_sequence < min(?2, last_sequence) FROM conversations WHERE id = ?1",
                params![id, up_to],
                |r| r.get(0),
            )?;
        tx.commit()?;
        Ok(RecordedRead {
            cursor_moved,
            to_report,
        })
    }
    /// Ends a rejected read intent unless a newer position has been recorded.
    /// The local read cursor is unchanged.
    pub fn end_rejected_read(
        &self,
        id: ConversationId,
        rejected: SequenceNumber,
    ) -> Result<(), StorageError> {
        let rejected = i64::try_from(rejected.0).unwrap_or(i64::MAX);
        self.conn.execute(
            "DELETE FROM settings WHERE key = ?1 || ?2 AND CAST(value AS INTEGER) <= ?3",
            params![READ_INTENT_PREFIX, id.to_string(), rejected],
        )?;
        Ok(())
    }
    /// Positions the user marked read on this device that the server has not confirmed.
    ///
    /// The local read cursor alone is no evidence of that: an upgrade and a reset also set
    /// it for chats nobody opened (ADR-032 §1), and neither may create a read receipt
    /// (ADR-056 §6). A reset limits the position to the new `last_sequence`, and drops it
    /// with a chat that the snapshot no longer has.
    pub fn unconfirmed_reads(&self) -> Result<Vec<(ConversationId, SequenceNumber)>, StorageError> {
        let mut s = self.conn.prepare(
            "SELECT c.id, CAST(s.value AS INTEGER) \
             FROM conversations c JOIN settings s ON s.key = ?1 || c.id \
             WHERE CAST(s.value AS INTEGER) > c.synced_read_sequence ORDER BY c.last_activity DESC, c.id",
        )?;
        let rows = s.query_map([READ_INTENT_PREFIX], |r| {
            Ok((decode_id(r, 0)?, SequenceNumber(decode_sequence(r, 1)?)))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    /// Whether stored receipt cursors may miss events: a build that does not apply receipts
    /// moved the event cursor past them, so it differs from [`RECEIPTS_APPLIED_KEY`]. That
    /// also finds such a build running again after a repair. A store without chats has
    /// nothing to repair.
    pub fn receipts_need_repair(&self) -> Result<bool, StorageError> {
        let has_chats: bool =
            self.conn
                .query_row("SELECT EXISTS (SELECT 1 FROM conversations)", [], |r| {
                    r.get(0)
                })?;
        Ok(has_chats && !receipts_applied(&self.conn)?)
    }
    /// Repairs the receipt cursors from `summaries`, the server's complete chat list,
    /// and returns the chats that changed (newly stored chats, or stored chats whose
    /// receipt cursors or contact state changed) (ADR-053 §2, ADR-063).
    ///
    /// Summaries, the local read cursors and [`RECEIPTS_APPLIED_KEY`] commit together, and
    /// no cursor moves backwards. A server that omits a cursor changes nothing. A stored
    /// chat missing from the list (it can move to an earlier page while the list is read)
    /// is not repaired yet, so the key stays as it is and the repair is still due.
    pub fn repair_receipts(
        &mut self,
        summaries: &[ConversationRow],
    ) -> Result<Vec<ConversationId>, StorageError> {
        let complete = !summaries.is_empty() && summaries.iter().all(|c| c.reported.complete());
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut changed = Vec::new();
        if !complete {
            for summary in summaries.iter().filter(|c| c.peer_deleted) {
                let before = committed_with_contact_tx(&tx, summary.id)?;
                upsert_conversation(&tx, summary, true)?;
                if (before.as_ref().is_none_or(|(_, _, deleted)| !deleted)
                    || committed_with_contact_tx(&tx, summary.id)? != before)
                    && !changed.contains(&summary.id)
                {
                    changed.push(summary.id);
                }
            }
            tx.commit()?;
            return Ok(changed);
        }
        for summary in summaries {
            let before = committed_with_contact_tx(&tx, summary.id)?;
            upsert_conversation(&tx, summary, true)?;
            if committed_with_contact_tx(&tx, summary.id)? != before
                && !changed.contains(&summary.id)
            {
                changed.push(summary.id);
            }
        }
        let listed: HashSet<String> = summaries.iter().map(|c| c.id.to_string()).collect();
        let stored: Vec<String> = {
            let mut s = tx.prepare("SELECT id FROM conversations")?;
            s.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        if stored.iter().all(|id| listed.contains(id)) {
            set_receipts_applied(&tx)?;
        }
        tx.commit()?;
        Ok(changed)
    }
    /// Inserts or updates one confirmed message in its own transaction.
    pub fn upsert_confirmed(
        &mut self,
        m: &ConfirmedMessage,
        self_user_id: UserId,
    ) -> Result<(), StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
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
        insert_pending(&self.conn, p)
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
        self.apply_batch_with_effects(&[], batch, &[], &[], &[], new_cursor, self_user_id)?;
        Ok(())
    }
    /// Atomically applies conversations, messages, receipt effects, contact-change marks,
    /// and `event_cursor`, returning committed conversation states and affected chats
    /// (including stored chats whose receipt cursors or contact state changed)
    /// (`CE-029`, `ADR-053`, `ADR-063`).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_batch_with_effects(
        &mut self,
        conversations: &[ConversationRow],
        batch: &[ConfirmedMessage],
        receipts: &[ReceiptEvent],
        contact_changed: &[ConversationId],
        deleted_authors: &[DeletedAuthor],
        new_cursor: EventSeq,
        self_user_id: UserId,
    ) -> Result<BatchEffects, StorageError> {
        let cursor = encode_sequence(new_cursor.0)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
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
            if conversation.peer_deleted
                && !valid_deleted_author(
                    &tx,
                    DeletedAuthor {
                        conversation_id: conversation.id,
                        actor_id: conversation.peer_user_id,
                    },
                    Some(self_user_id),
                )?
            {
                continue;
            }
            track_ref(conversation.id);
            let prev = committed_with_contact_tx(&tx, conversation.id)?;
            upsert_conversation(&tx, conversation, true)?;
            if (prev.is_some() && committed_with_contact_tx(&tx, conversation.id)? != prev)
                || (conversation.peer_deleted
                    && prev.as_ref().is_none_or(|(_, _, deleted)| !deleted))
            {
                track_affected(conversation.id);
            }
        }
        for deleted in deleted_authors {
            if !valid_deleted_author(&tx, *deleted, Some(self_user_id))? {
                continue;
            }
            track_ref(deleted.conversation_id);
            park_author(&tx, *deleted)?;
            track_affected(deleted.conversation_id);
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
        for id in contact_changed {
            tx.execute(
                "UPDATE conversations SET contact_wanted = contact_wanted + 1 WHERE id = ?1",
                [id.to_string()],
            )?;
        }
        let receipts_current = receipts_applied(&tx)?;
        tx.execute(
            "UPDATE sync_state SET event_cursor = max(event_cursor, ?1) WHERE id = 1",
            [cursor],
        )?;
        // A gap from before this batch stays visible until a repair closes it.
        if receipts_current {
            set_receipts_applied(&tx)?;
        }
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
    /// Due conversation ids and the mark to pass back after fetching, ordered by id,
    /// optionally starting strictly after `after`.
    pub fn due_contact_summaries(
        &self,
        after: Option<ConversationId>,
        limit: u32,
    ) -> Result<Vec<(ConversationId, i64)>, StorageError> {
        let mut s = self.conn.prepare(
            "SELECT id, contact_wanted FROM conversations \
             WHERE contact_wanted > contact_done AND (?1 IS NULL OR id > ?1) \
             ORDER BY id LIMIT ?2",
        )?;
        let rows = s.query_map(params![after.map(|id| id.to_string()), limit], |r| {
            Ok((decode_id(r, 0)?, r.get(1)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    /// Applies a fetched summary for a stored chat and completes only the mark read
    /// before its fetch. Does nothing when the chat is no longer stored.
    pub fn apply_contact_summary(
        &mut self,
        summary: &ConversationRow,
        mark: i64,
    ) -> Result<AppliedContactSummary, StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = summary.id.to_string();
        let Some(before_row) = conversation_row_tx(&tx, summary.id)? else {
            return Ok(AppliedContactSummary::default());
        };
        let Some(before_committed) = committed_conversation_tx(&tx, summary.id)? else {
            return Ok(AppliedContactSummary::default());
        };
        let done: i64 = tx.query_row(
            "SELECT contact_done FROM conversations WHERE id = ?1",
            [&id],
            |r| r.get(0),
        )?;
        if mark > done {
            upsert_conversation(&tx, summary, false)?;
            complete_contact_mark(&tx, &id, mark)?;
        } else {
            let without_contact = ConversationRow {
                contact_state: None,
                ..summary.clone()
            };
            upsert_conversation(&tx, &without_contact, false)?;
        }
        let after_row = conversation_row_tx(&tx, summary.id)?;
        let after_committed = committed_conversation_tx(&tx, summary.id)?;
        tx.commit()?;
        let Some((after_row, after_committed)) = after_row.zip(after_committed) else {
            return Ok(AppliedContactSummary::default());
        };
        let list_changed = after_row.peer_handle != before_row.peer_handle
            || after_row.created_at != before_row.created_at
            || after_row.last_sequence != before_row.last_sequence
            || after_row.last_activity != before_row.last_activity
            || after_row.contact_state != before_row.contact_state
            || after_row.peer_deleted != before_row.peer_deleted
            || after_committed.last_read_sequence != before_committed.last_read_sequence;
        let peer_cursors_moved = (
            after_committed.cursors.peer_delivered_sequence,
            after_committed.cursors.peer_read_sequence,
        ) != (
            before_committed.cursors.peer_delivered_sequence,
            before_committed.cursors.peer_read_sequence,
        );
        Ok(AppliedContactSummary {
            list_changed,
            peer_cursors_moved,
            committed: Some(after_committed),
        })
    }
    /// Records that a contact summary fetch ended with no such chat on the server (404),
    /// completing only `mark` (never a newer mark and never above wanted) and changing
    /// nothing else. Unknown chats are ignored without error.
    pub fn finish_contact_fetch(&self, id: ConversationId, mark: i64) -> Result<(), StorageError> {
        complete_contact_mark(&self.conn, &id.to_string(), mark)
    }
    /// Replaces conversations and messages with a snapshot, keeping pending sends and drafts.
    pub fn reset_snapshot(
        &mut self,
        snapshot: &Snapshot,
        head: EventSeq,
    ) -> Result<(), StorageError> {
        let cursor = encode_sequence(head.0)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for conversation in snapshot.conversations.iter().filter(|c| c.peer_deleted) {
            park_author(
                &tx,
                DeletedAuthor {
                    conversation_id: conversation.id,
                    actor_id: conversation.peer_user_id,
                },
            )?;
        }
        // The local read cursor is state the server can't resend (ADR-032 §1), and it may
        // leave out the confirmed cursors (ADR-053 §2).
        let mut known: HashMap<String, StoredCursors> = {
            let mut s = tx.prepare("SELECT id, last_read_sequence, synced_read_sequence, peer_delivered_sequence, peer_read_sequence FROM conversations")?;
            s.query_map([], |r| {
                Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]))
            })?
            .collect::<Result<_, _>>()?
        };
        // Neither can this device make up when a chat was created, if the snapshot omits it.
        let starts: HashMap<String, String> = {
            let mut s = tx
                .prepare("SELECT id, created_at FROM conversations WHERE created_at IS NOT NULL")?;
            s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?
        };
        let mut contacts: HashMap<String, StoredContact> = {
            let mut s = tx.prepare("SELECT id, blocked_by_me, ended_by_me, can_block, can_report, contact_wanted, contact_done FROM conversations")?;
            s.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    (
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ),
                ))
            })?
            .collect::<Result<_, _>>()?
        };
        tx.execute("DELETE FROM messages", [])?;
        tx.execute("DELETE FROM conversations", [])?;
        for conversation in &snapshot.conversations {
            upsert_conversation(&tx, conversation, false)?;
            // A paged list can return a chat twice; the later entry then builds on the
            // row written here, not on the state from before the reset.
            let id = conversation.id.to_string();
            let written = reset_cursors(&tx, conversation, known.get(&id))?;
            if let Some((blocked, ended, can_block, can_report, wanted, done)) =
                contacts.remove(&id)
            {
                // Bump due chats so a fetch started before the reset cannot overwrite snapshot state or clear the mark.
                let (wanted, done) = if wanted > done {
                    (wanted.checked_add(1).ok_or(StorageError::Database)?, wanted)
                } else {
                    (wanted, done)
                };
                tx.execute("UPDATE conversations SET blocked_by_me = coalesce(blocked_by_me, ?2), ended_by_me = coalesce(ended_by_me, ?3), can_block = coalesce(can_block, ?4), can_report = CASE WHEN blocked_by_me IS NULL THEN ?5 ELSE can_report END, contact_wanted = ?6, contact_done = ?7 WHERE id = ?1", params![id, blocked, ended, can_block, can_report, wanted, done])?;
            }
            if let Some(start) = starts.get(&id) {
                tx.execute(
                    "UPDATE conversations SET created_at = coalesce(created_at, ?2) WHERE id = ?1",
                    [&id, start],
                )?;
            }
            known.insert(id, written);
        }
        for message in &snapshot.messages {
            if insert_message(&tx, message)? == 0 {
                return Err(StorageError::Database);
            }
            update_activity(&tx, message)?;
        }
        // A read of a chat that is gone must not come back with the chat, and one above the
        // new last message must not count for the messages that follow (ADR-056 §6).
        tx.execute(
            "DELETE FROM settings WHERE substr(key, 1, length(?1)) = ?1 AND substr(key, length(?1) + 1) NOT IN (SELECT id FROM conversations)",
            [READ_INTENT_PREFIX],
        )?;
        tx.execute(
            "UPDATE settings SET value = min(CAST(value AS INTEGER), (SELECT last_sequence FROM conversations WHERE ?1 || id = key)) \
             WHERE substr(key, 1, length(?1)) = ?1",
            [READ_INTENT_PREFIX],
        )?;
        tx.execute(
            "UPDATE sync_state SET event_cursor = ?1 WHERE id = 1",
            [cursor],
        )?;
        if snapshot.conversations.iter().all(|c| c.reported.complete()) {
            set_receipts_applied(&tx)?;
        } else {
            // The events up to the snapshot were skipped and the server did not report
            // what they changed.
            tx.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                [RECEIPTS_APPLIED_KEY, RECEIPTS_INCOMPLETE],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}
/// The local read cursor, then the synced read, peer delivery and peer read cursors.
type StoredCursors = [i64; 4];
/// The three optional contact flags and the wanted and completed fetch marks.
type StoredContact = (Option<bool>, Option<bool>, Option<bool>, bool, i64, i64);

/// A reported cursor as a SQL value. One too large for SQLite is cut to the largest value
/// it has; every statement then limits it to `last_sequence`.
fn reported_cursor(value: Option<SequenceNumber>) -> Option<i64> {
    value.map(|value| i64::try_from(value.0).unwrap_or(i64::MAX))
}
/// Whether the stored receipt cursors contain every event up to the event cursor.
fn receipts_applied(conn: &Connection) -> Result<bool, StorageError> {
    Ok(conn.query_row(
        "SELECT CAST(event_cursor AS TEXT) = coalesce((SELECT value FROM settings WHERE key = ?1), '0') FROM sync_state WHERE id = 1",
        [RECEIPTS_APPLIED_KEY],
        |r| r.get(0),
    )?)
}
/// Records that the stored receipt cursors contain every event up to the event cursor.
fn set_receipts_applied(conn: &Connection) -> Result<(), StorageError> {
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) SELECT ?1, event_cursor FROM sync_state WHERE id = 1",
        [RECEIPTS_APPLIED_KEY],
    )?;
    Ok(())
}
/// Inserts or updates a summary. It can be older than events already applied, so neither
/// `last_sequence` nor a cursor moves backwards. What this user read on another device is
/// read here too, so a reported own read also raises the local read cursor. `min` with an
/// absent (NULL) report is NULL, which counts as 0 here. An unknown creation time never
/// replaces a known one.
fn upsert_conversation(
    conn: &Connection,
    c: &ConversationRow,
    raise_on_stop_change: bool,
) -> Result<(), StorageError> {
    if c.peer_deleted {
        park_author(
            conn,
            DeletedAuthor {
                conversation_id: c.id,
                actor_id: c.peer_user_id,
            },
        )?;
    }
    conn.execute(
        "INSERT INTO conversations (id, peer_user_id, peer_handle, last_sequence, last_activity, last_read_sequence, synced_read_sequence, peer_delivered_sequence, peer_read_sequence, created_at, blocked_by_me, ended_by_me, can_block, can_report) \
         VALUES (?1, ?2, ?3, ?4, ?5, coalesce(min(?6, ?4), 0), coalesce(min(?6, ?4), 0), coalesce(min(?7, ?4), 0), coalesce(min(?8, ?4), 0), ?9, ?10, ?11, ?12, coalesce(?14, 0)) \
         ON CONFLICT(id) DO UPDATE SET peer_user_id=excluded.peer_user_id, peer_handle=excluded.peer_handle, \
         last_sequence=max(last_sequence, excluded.last_sequence), last_activity=max(last_activity, excluded.last_activity), \
         created_at=coalesce(excluded.created_at, created_at), \
         contact_wanted=contact_wanted + CASE WHEN ?13 != 0 AND blocked_by_me IS NOT NULL AND excluded.blocked_by_me IS NOT NULL AND (excluded.blocked_by_me != blocked_by_me OR excluded.ended_by_me != ended_by_me) THEN 1 ELSE 0 END, \
         blocked_by_me=coalesce(excluded.blocked_by_me, blocked_by_me), ended_by_me=coalesce(excluded.ended_by_me, ended_by_me), can_block=coalesce(excluded.can_block, can_block), can_report=CASE WHEN excluded.blocked_by_me IS NULL THEN can_report ELSE excluded.can_report END, \
         last_read_sequence=max(last_read_sequence, coalesce(min(?6, max(last_sequence, excluded.last_sequence)), 0)), \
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
            c.created_at,
            c.contact_state.map(|s| s.blocked_by_me),
            c.contact_state.map(|s| s.ended_by_me),
            c.contact_state.map(|s| s.can_block),
            raise_on_stop_change,
            c.contact_state.map(|s| s.can_report),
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
fn insert_pending(conn: &Connection, p: &PendingSend) -> Result<(), StorageError> {
    conn.execute("INSERT INTO pending_sends (client_message_id, conversation_id, body, created_at, attempts, last_error, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![p.client_message_id.to_string(), p.conversation_id.to_string(), p.body, p.created_at, p.attempts, p.last_error, match p.status { PendingStatus::Pending => "pending", PendingStatus::Failed => "failed" }])?;
    Ok(())
}
fn update_activity(conn: &Connection, m: &ConfirmedMessage) -> Result<(), StorageError> {
    conn.execute(
        "UPDATE conversations SET last_activity = max(last_activity, ?2) WHERE id = ?1",
        params![m.conversation_id.to_string(), m.created_at],
    )?;
    Ok(())
}
fn complete_contact_mark(conn: &Connection, id: &str, mark: i64) -> Result<(), StorageError> {
    conn.execute(
        "UPDATE conversations SET contact_done = max(contact_done, min(?2, contact_wanted)) WHERE id = ?1",
        params![id, mark],
    )?;
    Ok(())
}
fn decode_conversation_row(r: &Row<'_>) -> rusqlite::Result<ConversationRow> {
    Ok(ConversationRow {
        id: decode_id(r, 0)?,
        peer_user_id: decode_id(r, 1)?,
        peer_handle: r.get(2)?,
        last_sequence: SequenceNumber(decode_sequence(r, 3)?),
        last_activity: r.get(4)?,
        created_at: r.get(5)?,
        reported: ReportedCursors::default(),
        contact_state: decode_contact(r, 6)?,
        peer_deleted: r.get(10)?,
    })
}
pub(crate) fn conversation_row_tx(
    conn: &Connection,
    id: ConversationId,
) -> Result<Option<ConversationRow>, StorageError> {
    Ok(conn
        .query_row(
            "SELECT id, peer_user_id, peer_handle, last_sequence, last_activity, created_at, blocked_by_me, ended_by_me, can_block, can_report, EXISTS(SELECT 1 FROM deleted_authors a WHERE a.conversation_id = conversations.id AND a.actor_id = conversations.peer_user_id) \
             FROM conversations WHERE id = ?1",
            [id.to_string()],
            decode_conversation_row,
        )
        .optional()?)
}
fn committed_with_contact_tx(
    conn: &Connection,
    id: ConversationId,
) -> Result<Option<(CommittedConversation, Option<ContactState>, bool)>, StorageError> {
    let Some(committed) = committed_conversation_tx(conn, id)? else {
        return Ok(None);
    };
    let row = conversation_row_tx(conn, id)?.ok_or(StorageError::Database)?;
    Ok(Some((committed, row.contact_state, row.peer_deleted)))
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
fn valid_deleted_author(
    conn: &Connection,
    deleted: DeletedAuthor,
    own: Option<UserId>,
) -> Result<bool, StorageError> {
    let chat = deleted.conversation_id.to_string();
    let actor = deleted.actor_id.to_string();
    let peer: Option<String> = conn
        .query_row(
            "SELECT peer_user_id FROM conversations WHERE id = ?1",
            [&chat],
            |r| r.get(0),
        )
        .optional()?;
    Ok(Some(deleted.actor_id) != own
        && actor != "00000000-0000-0000-0000-000000000000"
        && peer.is_none_or(|peer| peer == actor))
}

fn park_author(conn: &Connection, deleted: DeletedAuthor) -> Result<(), StorageError> {
    if !valid_deleted_author(conn, deleted, None)? {
        return Err(StorageError::Database);
    }
    let chat = deleted.conversation_id.to_string();
    let actor = deleted.actor_id.to_string();
    conn.execute(
        "INSERT OR IGNORE INTO deleted_authors (conversation_id, actor_id) VALUES (?1, ?2)",
        params![chat, actor],
    )?;
    conn.execute(
        "UPDATE messages SET body = X'', parked = 1 WHERE conversation_id = ?1 AND sender_id = ?2",
        params![chat, actor],
    )?;
    Ok(())
}

fn insert_message(conn: &Connection, m: &ConfirmedMessage) -> Result<usize, StorageError> {
    let marked: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM deleted_authors WHERE conversation_id = ?1 AND actor_id = ?2)",
        params![m.conversation_id.to_string(), m.sender_id.to_string()],
        |r| r.get(0),
    )?;
    let parked = m.parked || marked;
    let body = if parked { &[][..] } else { &m.body[..] };
    let inserted = conn.execute("INSERT INTO messages (id, conversation_id, sender_id, client_message_id, sequence_number, body, created_at, parked) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT DO NOTHING", params![m.id.to_string(), m.conversation_id.to_string(), m.sender_id.to_string(), m.client_message_id.to_string(), encode_sequence(m.sequence_number.0)?, body, m.created_at, parked])?;
    if parked && inserted == 0 {
        conn.execute("UPDATE messages SET body = X'', parked = 1 WHERE id = ?1 AND conversation_id = ?2 AND sender_id = ?3", params![m.id.to_string(), m.conversation_id.to_string(), m.sender_id.to_string()])?;
    }
    Ok(inserted)
}

#[cfg(test)]
mod card_text_tests {
    use super::{CARD_BYTES, card_text};

    #[test]
    fn only_a_short_text_with_a_card_line_at_its_end_is_kept() {
        let card = "Done: x\n[relay reminder-done 1 23456789ab]";
        assert_eq!(card_text(card.as_bytes()).as_deref(), Some(card));
        for other in ["hi", "[relay x]\nhi", "see [relay x]", ""] {
            assert_eq!(card_text(other.as_bytes()), None);
        }
        let long = format!("{}\n[relay x]", "a".repeat(CARD_BYTES));
        assert_eq!(card_text(long.as_bytes()), None);
        assert_eq!(card_text(b"\xff\n[relay x]"), None);
    }
}

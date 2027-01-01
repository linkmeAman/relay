//! Coarse chat commands; SQLite and authenticated use cases remain in relay-core.
#![forbid(unsafe_code)]
use super::{
    BridgeError, guard_async,
    together::{MessageCard, message_card},
};
use crate::frb_generated::StreamSink;
use flutter_rust_bridge::frb;
use relay_core::account::session::SessionStamp;
use relay_core::chat::sync_driver::{ChatChange, SyncState};
use relay_core::chat::timestamp;
use relay_core::{
    AccountService, ChatService, ConfirmedMessage, ConversationOverview, CoreError, EngineRuntime,
    NetworkAccountApi, NetworkChatApi, OpenOutcome, PendingSend, PendingStatus, PreviewKind,
    PreviewState, ReceiptCursors, SequenceNumber, UserId,
};
use std::sync::Arc;

/// Local conversation summary, ordered by the core's last-activity query (ADR-032 §2).
pub struct ChatSummary {
    /// Conversation UUID.
    pub id: String,
    /// The other participant's user UUID.
    pub peer_user_id: String,
    /// Caller-visible contact state, absent for older servers.
    pub contact_state: Option<ChatContactState>,
    /// The other participant's verified handle.
    pub peer_handle: String,
    /// Whether the peer account was deleted.
    pub peer_deleted: bool,
    /// Server sequence number of the newest confirmed message.
    pub last_sequence: u64,
    /// Sort key for the chat list: local time of the newest activity.
    pub last_activity: String,
    /// When the server created the conversation, as an RFC 3339 UTC timestamp (`PRO-010`);
    /// `None` while this device has not learned it.
    pub created_at: Option<String>,
    /// Newest pending send, else newest confirmed message; `None` when empty or parked.
    pub last_message_preview: Option<String>,
    /// `none`, `self`, `peer` or `parked`.
    pub last_message_kind: String,
    /// `none`, `pending`, `failed` or `sent`.
    pub last_message_state: String,
    /// Peer messages after the read cursor, capped at 999; per device until ADR-016.
    pub unread_count: u32,
    /// Raw local read cursor, captured by the app when a chat opens.
    pub last_read_sequence: u64,
    /// Peer delivery confirmed by the server, or zero.
    pub peer_delivered_sequence: u64,
    /// Peer read confirmed by the server, or zero.
    pub peer_read_sequence: u64,
    /// Unsent text on this device, cut like `last_message_preview`. The core names it only
    /// when the row shows it in place of `last_message_preview` (ADR-061).
    pub draft_preview: Option<String>,
    /// The card that the newest item stands for; `last_message_preview` is set as well.
    pub last_message_card: Option<MessageCard>,
}

/// Caller-visible stop state for a conversation.
pub struct ChatContactState {
    /// Whether the caller blocked the peer.
    pub blocked_by_me: bool,
    /// Whether the caller ended contact.
    pub ended_by_me: bool,
    /// Whether blocking is available.
    pub can_block: bool,
    /// Whether reporting is available.
    pub can_report: bool,
}

/// A blocked person.
pub struct BlockedPersonRow {
    /// Account UUID.
    pub user_id: String,
    /// Verified handle, or empty when hidden.
    pub handle: String,
}

/// A blocked person with name visibility.
pub struct BlockedPersonRowV2 {
    /// Account UUID.
    pub user_id: String,
    /// Verified handle, or empty when hidden.
    pub handle: String,
    /// Whether the name is hidden.
    pub name_hidden: bool,
}

/// One page of blocked people with name visibility.
pub struct BlockedPeoplePageV2 {
    /// People on this page.
    pub people: Vec<BlockedPersonRowV2>,
    /// Opaque cursor for the next page.
    pub next_cursor: Option<String>,
}

/// One page of blocked people.
pub struct BlockedPeoplePage {
    /// People on this page.
    pub people: Vec<BlockedPersonRow>,
    /// Opaque cursor for the next page.
    pub next_cursor: Option<String>,
}

impl From<ConversationOverview> for ChatSummary {
    fn from(overview: ConversationOverview) -> Self {
        let row = overview.conversation;
        Self {
            id: row.id.to_string(),
            peer_user_id: row.peer_user_id.to_string(),
            contact_state: row.contact_state.map(|state| ChatContactState {
                blocked_by_me: state.blocked_by_me,
                ended_by_me: state.ended_by_me,
                can_block: state.can_block,
                can_report: state.can_report,
            }),
            peer_handle: row.peer_handle,
            peer_deleted: row.peer_deleted,
            last_sequence: row.last_sequence.0,
            last_activity: row.last_activity,
            created_at: row.created_at,
            last_message_preview: overview.preview,
            last_message_kind: match overview.kind {
                PreviewKind::None => "none",
                PreviewKind::Own => "self",
                PreviewKind::Peer => "peer",
                PreviewKind::Parked => "parked",
            }
            .into(),
            last_message_state: match overview.state {
                PreviewState::None => "none",
                PreviewState::Pending => "pending",
                PreviewState::Failed => "failed",
                PreviewState::Sent => "sent",
            }
            .into(),
            unread_count: overview.unread_count,
            last_read_sequence: overview.last_read_sequence.0,
            peer_delivered_sequence: overview.peer_delivered_sequence.0,
            peer_read_sequence: overview.peer_read_sequence.0,
            draft_preview: overview.draft_preview,
            last_message_card: overview.card_text.as_deref().and_then(message_card),
        }
    }
}

/// Confirmed message; parked bodies are empty and never exposed to Dart.
pub struct ChatMessage {
    /// Server message UUID; stable across devices.
    pub id: String,
    /// Client-generated idempotency key chosen when the send was queued.
    pub client_message_id: String,
    /// Per-conversation sequence number assigned by the server.
    pub sequence: u64,
    /// Whether the signed-in user sent this message.
    pub sender_is_self: bool,
    /// Confirmed outgoing status: sent, delivered, or read; absent for incoming.
    pub status: Option<String>,
    /// Message text; empty for parked messages.
    pub body: String,
    /// Server acceptance time as an RFC 3339 UTC timestamp; format in the device locale and time zone for display (`PRO-010`, `UID-015`).
    pub created_at: String,
    /// Whether this message is parked, so the body is withheld (ADR-022).
    pub parked: bool,
    /// The card this message stands for, if its text is exactly one (ADR-075).
    pub card: Option<MessageCard>,
}

impl ChatMessage {
    #[frb(ignore)]
    fn from_row(row: ConfirmedMessage, own: UserId, cursors: Option<ReceiptCursors>) -> Self {
        let status = (row.sender_id == own).then(|| {
            let sequence = row.sequence_number.0;
            let status =
                if sequence > 0 && cursors.is_some_and(|c| sequence <= c.peer_read_sequence.0) {
                    "read"
                } else if sequence > 0
                    && cursors.is_some_and(|c| sequence <= c.peer_delivered_sequence.0)
                {
                    "delivered"
                } else {
                    "sent"
                };
            status.to_string()
        });
        let body = if row.parked {
            String::new()
        } else {
            String::from_utf8_lossy(&row.body).into_owned()
        };
        Self {
            id: row.id.to_string(),
            client_message_id: row.client_message_id.to_string(),
            sequence: row.sequence_number.0,
            sender_is_self: row.sender_id == own,
            status,
            card: message_card(&body),
            body,
            created_at: row.created_at,
            parked: row.parked,
        }
    }
}

/// Result of opening or recovering the local encrypted chat store (CE-025).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatOpenOutcome {
    /// Whether opening had to rebuild the local store from a damaged database.
    pub recovered: bool,
    /// Pending sends carried over from the damaged database.
    pub pending_restored: u64,
    /// Pending rows skipped because they could not be decoded; encrypted `.corrupt` originals remain.
    pub pending_lost: u64,
}

impl From<&OpenOutcome> for ChatOpenOutcome {
    fn from(outcome: &OpenOutcome) -> Self {
        match *outcome {
            OpenOutcome::Opened => Self {
                recovered: false,
                pending_restored: 0,
                pending_lost: 0,
            },
            OpenOutcome::Recovered {
                pending_restored,
                pending_lost,
            } => Self {
                recovered: true,
                pending_restored: u64::try_from(pending_restored).unwrap_or(u64::MAX),
                pending_lost: u64::try_from(pending_lost).unwrap_or(u64::MAX),
            },
        }
    }
}

/// Durable outbound row; status is exactly `pending` or `failed`.
pub struct PendingMessage {
    /// Client-generated idempotency key chosen when the send was queued.
    pub client_message_id: String,
    /// Conversation the message belongs to.
    pub conversation_id: String,
    /// Message text, lossily decoded from the stored bytes.
    pub body: String,
    /// Device queue time encoded as an RFC 3339 UTC timestamp (ADR-032 §4); format in the device locale and time zone for display.
    pub created_at: String,
    /// Terminal or current state: `pending` or `failed`.
    pub status: String,
    /// Machine-readable failure reason while `failed`.
    pub last_error: Option<String>,
    /// The card this message stands for, if its text is exactly one (ADR-075).
    pub card: Option<MessageCard>,
}

/// A bounded invalidation event; resync_all means reload all chat data. A
/// `pending` event names its conversation; without one it means every
/// conversation (ADR-032 §3).
pub struct ChatChangeEvent {
    /// `conversations`, `messages`, `pending`, `me` or `resync_all`.
    pub kind: String,
    /// Conversation named by a `messages` event; absent means all conversations.
    pub conversation_id: Option<String>,
}

impl From<ChatChange> for ChatChangeEvent {
    fn from(change: ChatChange) -> Self {
        let (kind, conversation_id) = match change {
            ChatChange::ConversationsChanged => ("conversations", None),
            ChatChange::MessagesChanged(id) => ("messages", Some(id.to_string())),
            ChatChange::PendingChanged(id) => ("pending", id.map(|id| id.to_string())),
            ChatChange::MeChanged => ("me", None),
            ChatChange::ResyncAll => ("resync_all", None),
        };
        Self {
            kind: kind.into(),
            conversation_id,
        }
    }
}

/// Current sync state and, when offline, its next retry delay.
pub struct ChatSyncState {
    /// `connecting`, `catching_up`, `live`, `offline`, `reset_required`,
    /// `update_required`, `replaced`, `connection_failed` or `signed_out`.
    /// `replaced` (close `4012`, ADR-040) and `connection_failed` (three rejected
    /// post-refresh connection attempts, ADR-042) keep the session; only
    /// [`chat_reconnect`] or a resume reconnects.
    pub state: String,
    /// Delay until the next reconnect attempt while `offline`.
    pub retry_in_ms: Option<u64>,
}

impl From<SyncState> for ChatSyncState {
    fn from(state: SyncState) -> Self {
        let (state, retry_in_ms) = match state {
            SyncState::Connecting => ("connecting", None),
            SyncState::CatchingUp => ("catching_up", None),
            SyncState::Live => ("live", None),
            SyncState::Offline { retry_in_ms } => ("offline", Some(retry_in_ms)),
            SyncState::ResetRequired => ("reset_required", None),
            SyncState::UpdateRequired => ("update_required", None),
            SyncState::Replaced => ("replaced", None),
            SyncState::ConnectionFailed => ("connection_failed", None),
            SyncState::SignedOut => ("signed_out", None),
        };
        Self {
            state: state.into(),
            retry_in_ms,
        }
    }
}

#[frb(ignore)]
async fn next_change(
    receiver: &mut tokio::sync::broadcast::Receiver<ChatChange>,
) -> Option<ChatChangeEvent> {
    match receiver.recv().await {
        Ok(change) => Some(change.into()),
        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
            Some(ChatChange::ResyncAll.into())
        }
        Err(tokio::sync::broadcast::error::RecvError::Closed) => None,
    }
}

/// Subscribe to bounded chat invalidations until shutdown or listener disposal.
pub async fn chat_changes_stream(sink: StreamSink<ChatChangeEvent>) -> Result<(), BridgeError> {
    guard_async(async {
        let engine = EngineRuntime::global()?;
        let token = engine.cancellation_token()?;
        let mut changes = engine.chat_changes();
        loop {
            tokio::select! {
                biased;
                _ = token.cancelled() => return Ok(()),
                change = next_change(&mut changes) => match change {
                    Some(change) => {
                        if sink.add(change).is_err() {
                            return Ok(());
                        }
                    }
                    None => return Ok(()),
                }
            }
        }
    })
    .await
}

/// Subscribe to the current sync state and subsequent changes.
pub async fn chat_state_stream(sink: StreamSink<ChatSyncState>) -> Result<(), BridgeError> {
    guard_async(async {
        let engine = EngineRuntime::global()?;
        let token = engine.cancellation_token()?;
        let mut state = engine.chat_state();
        loop {
            if token.is_cancelled() || sink.add(state.borrow_and_update().clone().into()).is_err() {
                return Ok(());
            }
            tokio::select! {
                biased;
                _ = token.cancelled() => return Ok(()),
                result = state.changed() => if result.is_err() { return Ok(()); },
            }
        }
    })
    .await
}

impl From<PendingSend> for PendingMessage {
    fn from(row: PendingSend) -> Self {
        let body = String::from_utf8_lossy(&row.body).into_owned();
        Self {
            client_message_id: row.client_message_id.to_string(),
            conversation_id: row.conversation_id.to_string(),
            card: message_card(&body),
            body,
            created_at: timestamp::pending_created_at(&row.created_at),
            status: match row.status {
                PendingStatus::Pending => "pending",
                PendingStatus::Failed => "failed",
            }
            .into(),
            last_error: row.last_error,
        }
    }
}

/// Supply the platform's private storage directory and exactly 32 key bytes.
pub async fn chat_configure(data_dir: String, db_key: Vec<u8>) -> Result<(), BridgeError> {
    guard_async(async {
        let _switch = super::ACCOUNT_SWITCH.write().await;
        Ok(EngineRuntime::global()?
            .chat_configure(data_dir.into(), db_key)
            .await?)
    })
    .await
}

/// Reconnect after a newer connection of this device replaced this one (close
/// `4012`, ADR-040), or retry after `connection_failed` (ADR-042). Ordinary chat
/// calls never restart such an engine; this user action does, with the same
/// session, cursor and pending sends.
pub async fn chat_reconnect() -> Result<(), BridgeError> {
    guard_async(async {
        let _session = super::ACCOUNT_SWITCH.read().await;
        Ok(EngineRuntime::global()?.chat_reconnect().await?)
    })
    .await
}

/// The signed-in user's chat service, with the session it belongs to.
#[frb(ignore)]
pub(crate) struct SignedInChat {
    pub(crate) chat: Arc<ChatService<NetworkChatApi, NetworkAccountApi>>,
    pub(crate) account: Arc<AccountService<NetworkAccountApi>>,
    pub(crate) stamp: SessionStamp,
}

// The caller holds the read side of `ACCOUNT_SWITCH`.
#[frb(ignore)]
pub(crate) async fn signed_in_chat() -> Result<SignedInChat, CoreError> {
    let engine = EngineRuntime::global()?;
    let account = engine.account()?;
    let stamp = match account.active_stamp().await {
        Ok(stamp) => stamp,
        Err(CoreError::NotSignedIn) => {
            engine.require_chat_configured().await?;
            return Err(CoreError::NotSignedIn);
        }
        Err(error) => return Err(error),
    };
    let selected = engine.chat().await;
    if account.active_stamp().await.ok() != Some(stamp) {
        return Err(CoreError::NotSignedIn);
    }
    Ok(SignedInChat {
        chat: selected?,
        account,
        stamp,
    })
}

// The read guard pins bridge account switches for the whole operation; session failures
// still invalidate through the core's session watcher.
#[frb(ignore)]
pub(crate) async fn with_chat<T, F>(
    action: impl FnOnce(Arc<ChatService<NetworkChatApi, NetworkAccountApi>>, UserId) -> F,
) -> Result<T, BridgeError>
where
    F: std::future::Future<Output = Result<T, BridgeError>>,
{
    with_chat_session(|chat, stamp| action(chat, stamp.identity.user_id)).await
}

// The session stamp is captured under the same guard as the selected chat.
#[frb(ignore)]
pub(crate) async fn with_chat_session<T, F>(
    action: impl FnOnce(Arc<ChatService<NetworkChatApi, NetworkAccountApi>>, SessionStamp) -> F,
) -> Result<T, BridgeError>
where
    F: std::future::Future<Output = Result<T, BridgeError>>,
{
    let _session = super::ACCOUNT_SWITCH.read().await;
    let SignedInChat {
        chat,
        account,
        stamp,
    } = signed_in_chat().await?;
    let result = action(chat, stamp).await;
    if account.active_stamp().await.ok() != Some(stamp) {
        return Err(CoreError::NotSignedIn.into());
    }
    result
}

/// Change a person's block and refresh its conversation when supplied.
pub async fn chat_set_blocked(
    user_id: String,
    conversation_id: Option<String>,
    blocked: bool,
) -> Result<(), BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let user = user_id.parse().map_err(|_| CoreError::InvalidInput)?;
        let conversation = conversation_id
            .map(|id| id.parse().map_err(|_| CoreError::InvalidInput))
            .transpose()?;
        Ok(chat.set_blocked(user, conversation, blocked).await?)
    }))
    .await
}

/// Reasons for reporting a chat.
pub enum ChatReportReason {
    /// Spam.
    Spam,
    /// Harassment.
    Harassment,
    /// The person may be underage.
    Underage,
    /// Unwanted sexual content.
    Sexual,
    /// A threat.
    Threat,
    /// Another reason.
    Other,
}

/// What the server answered to a report.
pub enum ChatReportStatus {
    /// The server confirmed the report.
    Sent,
    /// No reliable answer was received.
    Unclear,
    /// The report limit was reached.
    LimitReached,
    /// This chat or endpoint is unavailable.
    NotAvailable,
    /// The server refused the request.
    Refused,
}

/// Report status and, when sent, whether the peer was blocked.
pub struct ChatReportResult {
    /// Status of the request.
    pub status: ChatReportStatus,
    /// True only when the server confirmed a block.
    pub blocked: bool,
}

impl From<ChatReportReason> for relay_core::taste::ReportReason {
    fn from(reason: ChatReportReason) -> Self {
        match reason {
            ChatReportReason::Spam => Self::Spam,
            ChatReportReason::Harassment => Self::Harassment,
            ChatReportReason::Underage => Self::Underage,
            ChatReportReason::Sexual => Self::Sexual,
            ChatReportReason::Threat => Self::Threat,
            ChatReportReason::Other => Self::Other,
        }
    }
}

impl From<relay_core::chat::contacts::ChatReportOutcome> for ChatReportResult {
    fn from(outcome: relay_core::chat::contacts::ChatReportOutcome) -> Self {
        use relay_core::chat::contacts::ChatReportOutcome;
        let (status, blocked) = match outcome {
            ChatReportOutcome::Sent { blocked } => (ChatReportStatus::Sent, blocked),
            ChatReportOutcome::Unclear => (ChatReportStatus::Unclear, false),
            ChatReportOutcome::LimitReached => (ChatReportStatus::LimitReached, false),
            ChatReportOutcome::NotAvailable => (ChatReportStatus::NotAvailable, false),
            ChatReportOutcome::Refused => (ChatReportStatus::Refused, false),
        };
        Self { status, blocked }
    }
}

/// Send one report for a chat.
pub async fn chat_report(
    conversation_id: String,
    reason: ChatReportReason,
) -> Result<ChatReportResult, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        Ok(chat.report_chat(id, reason.into()).await?.into())
    }))
    .await
}

/// Read one page of blocked people.
pub async fn chat_blocked_people(cursor: Option<String>) -> Result<BlockedPeoplePage, BridgeError> {
    guard_async(async {
        let page = chat_blocked_people_v2(cursor).await?;
        Ok(BlockedPeoplePage {
            people: page
                .people
                .into_iter()
                .map(|person| BlockedPersonRow {
                    user_id: person.user_id,
                    handle: person.handle,
                })
                .collect(),
            next_cursor: page.next_cursor,
        })
    })
    .await
}

/// Read one page of blocked people with name visibility.
pub async fn chat_blocked_people_v2(
    cursor: Option<String>,
) -> Result<BlockedPeoplePageV2, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let page = chat.blocked_people(cursor).await?;
        Ok(BlockedPeoplePageV2 {
            people: page
                .people
                .into_iter()
                .map(|person| BlockedPersonRowV2 {
                    user_id: person.user_id.to_string(),
                    handle: person.handle,
                    name_hidden: person.name_hidden,
                })
                .collect(),
            next_cursor: page.next_cursor,
        })
    }))
    .await
}

/// Read the storage open/recovery outcome for the active signed-in chat store (CE-025).
pub async fn chat_open_outcome() -> Result<ChatOpenOutcome, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        Ok(chat.open_outcome().into())
    }))
    .await
}

/// Read local conversation summaries.
pub async fn chat_conversations() -> Result<Vec<ChatSummary>, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        Ok(chat
            .overviews()
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }))
    .await
}

/// Read one local conversation summary; `None` when it is not stored (ADR-032 §3).
pub async fn chat_conversation(
    conversation_id: String,
) -> Result<Option<ChatSummary>, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        Ok(chat.overview(id).await?.map(Into::into))
    }))
    .await
}

/// Record visible read intent durably for reporting; it does not confirm a server receipt.
/// The local cursor never moves backwards (ADR-032 §3).
pub async fn chat_mark_read(
    conversation_id: String,
    up_to_sequence: u64,
) -> Result<(), BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        Ok(chat.mark_read(id, SequenceNumber(up_to_sequence)).await?)
    }))
    .await
}

/// Refresh all conversation pages into SQLite.
pub async fn chat_refresh_conversations() -> Result<(), BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        Ok(chat.refresh_conversations().await?)
    }))
    .await
}

/// Open a direct conversation with a verified handle and return its id.
pub async fn chat_open_direct(handle: String) -> Result<String, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        Ok(chat.open_direct(handle).await?.to_string())
    }))
    .await
}

/// Read descending history before an optional conversation sequence cursor.
pub async fn chat_messages(
    conversation_id: String,
    before: Option<u64>,
    limit: u32,
) -> Result<Vec<ChatMessage>, BridgeError> {
    guard_async(with_chat(|chat, own| async move {
        let id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let (rows, cursors) = chat
            .messages_with_receipts(id, before.map(SequenceNumber), limit)
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| ChatMessage::from_row(row, own, cursors))
            .collect())
    }))
    .await
}

/// Persist a pending message before returning its client id.
pub async fn chat_send(conversation_id: String, body: String) -> Result<String, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        Ok(chat.send(id, body).await?.to_string())
    }))
    .await
}

/// Read pending/failed rows for one conversation in creation order.
pub async fn chat_pending(conversation_id: String) -> Result<Vec<PendingMessage>, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        Ok(chat
            .pending()
            .await?
            .into_iter()
            .filter(|row| row.conversation_id == id)
            .map(Into::into)
            .collect())
    }))
    .await
}

/// Retry a failed pending message belonging to the specified conversation.
pub async fn chat_retry(
    conversation_id: String,
    client_message_id: String,
) -> Result<(), BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let conversation_id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let id = client_message_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        if !chat
            .pending()
            .await?
            .iter()
            .any(|row| row.client_message_id == id && row.conversation_id == conversation_id)
        {
            return Err(CoreError::InvalidInput.into());
        }
        Ok(chat.retry(id).await?)
    }))
    .await
}

/// Delete a failed send. Queued sends and confirmed messages are refused with
/// `invalid_input` and stay unchanged; local only (ADR-032 §3, UID-020).
pub async fn chat_discard(
    conversation_id: String,
    client_message_id: String,
) -> Result<(), BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let conversation_id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let id = client_message_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        Ok(chat.discard(conversation_id, id).await?)
    }))
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    const ID: &str = "00000000-0000-0000-0000-000000000001";
    const OTHER: &str = "00000000-0000-0000-0000-000000000002";

    #[tokio::test]
    async fn chat_events_map_all_variants_and_lag_coalesces() {
        use relay_core::chat::sync_driver::{ChatChange as C, SyncState as S};
        for (change, kind, id) in [
            (C::ConversationsChanged, "conversations", None),
            (
                C::MessagesChanged(ID.parse().unwrap()),
                "messages",
                Some(ID),
            ),
            (
                C::PendingChanged(Some(ID.parse().unwrap())),
                "pending",
                Some(ID),
            ),
            (C::PendingChanged(None), "pending", None),
            (C::MeChanged, "me", None),
            (C::ResyncAll, "resync_all", None),
        ] {
            let dto: ChatChangeEvent = change.into();
            assert_eq!(dto.kind, kind);
            assert_eq!(dto.conversation_id.as_deref(), id);
        }
        for (state, name, retry) in [
            (S::Connecting, "connecting", None),
            (S::CatchingUp, "catching_up", None),
            (S::Live, "live", None),
            (S::Offline { retry_in_ms: 42 }, "offline", Some(42)),
            (S::ResetRequired, "reset_required", None),
            (S::SignedOut, "signed_out", None),
            (S::UpdateRequired, "update_required", None),
            (S::Replaced, "replaced", None),
            (S::ConnectionFailed, "connection_failed", None),
        ] {
            let dto: ChatSyncState = state.into();
            assert_eq!((dto.state.as_str(), dto.retry_in_ms), (name, retry));
        }
        let (tx, mut rx) = tokio::sync::broadcast::channel(1);
        tx.send(C::PendingChanged(None)).unwrap();
        tx.send(C::ConversationsChanged).unwrap();
        assert_eq!(next_change(&mut rx).await.unwrap().kind, "resync_all");
        assert_eq!(next_change(&mut rx).await.unwrap().kind, "conversations");
    }

    #[tokio::test]
    async fn bridge_stream_backpressure_is_bounded_and_coalesces_lagging_listeners() {
        use relay_core::chat::sync_driver::ChatChange as C;
        let capacity = relay_core::chat::sync_driver::CHAT_CHANGE_CAPACITY;
        // CE-016 bounds every bridge notification stream at 64 buffered changes.
        assert!(capacity <= 64);

        let (tx, mut rx) = tokio::sync::broadcast::channel(capacity);
        // A UI thread that ignores invalidations while sync catches up must not
        // queue them: the overflow is dropped and reported once as a resync.
        for _ in 0..=capacity {
            let _ = tx.send(C::ConversationsChanged);
        }
        drop(tx);

        let mut kinds = Vec::new();
        while let Some(event) = next_change(&mut rx).await {
            kinds.push(event.kind);
        }
        assert_eq!(kinds.first().map(String::as_str), Some("resync_all"));
        assert!(kinds.len() <= capacity + 1);
    }

    #[tokio::test]
    async fn lagged_changes_receiver_emits_one_resync_then_continues() {
        use relay_core::chat::sync_driver::ChatChange as C;
        let (tx, mut rx) = tokio::sync::broadcast::channel(1);
        tx.send(C::PendingChanged(None)).unwrap();
        tx.send(C::ConversationsChanged).unwrap();
        tx.send(C::MessagesChanged(ID.parse().unwrap())).unwrap();
        assert_eq!(next_change(&mut rx).await.unwrap().kind, "resync_all");
        assert_eq!(next_change(&mut rx).await.unwrap().kind, "messages");
        drop(tx);
        assert!(next_change(&mut rx).await.is_none());
    }

    #[tokio::test]
    async fn account_switch_waits_for_active_chat_scope() {
        let session = super::super::ACCOUNT_SWITCH.read().await;
        let logout = super::super::account::account_logout(ID.into());
        tokio::pin!(logout);
        tokio::select! {
            biased;
            _ = &mut logout => panic!("logout passed an active chat scope"),
            _ = tokio::task::yield_now() => {}
        }
        drop(session);
        // No engine was started: reaching account() after the scope ends is typed.
        assert_eq!(logout.await, Err(CoreError::InvalidState.into()));

        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicBool, Ordering};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let server = std::thread::spawn(move || {
            while let Ok((mut stream, _)) = listener.accept() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                    let mut bytes = Vec::new();
                    let mut byte = [0; 1];
                    while bytes.len() < 4096
                        && !bytes.ends_with(b"\r\n")
                        && stream.read(&mut byte).unwrap_or(0) == 1
                    {
                        bytes.push(byte[0]);
                    }
                    let refresh =
                        bytes.ends_with(b"\r\n") && bytes.starts_with(b"POST /v1/auth/refresh ");
                    let (status, body) = if refresh {
                        (
                            "200 OK",
                            r#"{"access_token":"access","refresh_token":"replacement","access_expires_at":"2099-01-01T00:00:00Z"}"#,
                        )
                    } else {
                        ("404 Not Found", "")
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        let config = relay_core::EngineConfig {
            server_url: format!("http://{address}"),
            platform: "android".into(),
            device_name: None,
        };
        let engine = EngineRuntime::start(config.clone()).unwrap();
        let directory =
            std::env::temp_dir().join(format!("relay-bridge-fence-{}", std::process::id()));
        engine
            .chat_configure(directory.clone(), vec![9; 32])
            .await
            .unwrap();
        let account = engine.account().unwrap();
        let session = relay_core::StoredSession {
            user_id: ID.parse().unwrap(),
            device_id: OTHER.parse().unwrap(),
            session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
            refresh_token: "first".into(),
        };
        for action_fails in [false, true] {
            account.restore(session.clone()).await.unwrap();
            let (entered, arrived) = tokio::sync::oneshot::channel();
            let (release, released) = tokio::sync::oneshot::channel();
            let action = tokio::spawn(with_chat(move |_, _| async move {
                entered.send(()).unwrap();
                released.await.unwrap();
                if action_fails {
                    Err(CoreError::InvalidInput.into())
                } else {
                    Ok(())
                }
            }));
            tokio::time::timeout(std::time::Duration::from_secs(5), arrived)
                .await
                .unwrap()
                .unwrap();
            let _ = account.logout().await;
            account.restore(session.clone()).await.unwrap();
            release.send(()).unwrap();
            assert_eq!(action.await.unwrap(), Err(CoreError::NotSignedIn.into()));
        }
        std::thread::spawn(move || engine.shutdown().unwrap())
            .join()
            .unwrap();
        // A stopped global engine cancels later calls: other tests of this process need it running.
        EngineRuntime::start(config).unwrap();
        stop.store(true, Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(address);
        server.join().unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn report_bridge_maps_all_reasons_and_outcomes() {
        use relay_core::chat::contacts::ChatReportOutcome as O;
        for (reason, wire) in [
            (ChatReportReason::Spam, "spam"),
            (ChatReportReason::Harassment, "harassment"),
            (ChatReportReason::Underage, "underage"),
            (ChatReportReason::Sexual, "sexual"),
            (ChatReportReason::Threat, "threat"),
            (ChatReportReason::Other, "other"),
        ] {
            let reason: relay_core::taste::ReportReason = reason.into();
            assert_eq!(reason.as_str(), wire);
        }
        for (outcome, expected, blocked) in [
            (O::Sent { blocked: true }, 0, true),
            (O::Sent { blocked: false }, 0, false),
            (O::Unclear, 1, false),
            (O::LimitReached, 2, false),
            (O::NotAvailable, 3, false),
            (O::Refused, 4, false),
        ] {
            let result: ChatReportResult = outcome.into();
            let actual = match result.status {
                ChatReportStatus::Sent => 0,
                ChatReportStatus::Unclear => 1,
                ChatReportStatus::LimitReached => 2,
                ChatReportStatus::NotAvailable => 3,
                ChatReportStatus::Refused => 4,
            };
            assert_eq!((actual, result.blocked), (expected, blocked));
        }
    }

    #[test]
    fn summary_mapping_covers_every_kind_and_state() {
        let overview = ConversationOverview {
            conversation: relay_core::ConversationRow {
                peer_deleted: false,
                id: ID.parse().unwrap(),
                peer_user_id: OTHER.parse().unwrap(),
                peer_handle: "bob".into(),
                last_sequence: SequenceNumber(9),
                last_activity: "2026-12-09T00:00:00Z".into(),
                created_at: Some("2026-05-03T08:00:00Z".into()),
                reported: relay_core::ReportedCursors::default(),
                contact_state: None,
            },
            last_read_sequence: SequenceNumber(4),
            peer_delivered_sequence: SequenceNumber(6),
            peer_read_sequence: SequenceNumber(5),
            preview: Some("hi".into()),
            kind: PreviewKind::Own,
            state: PreviewState::Pending,
            unread_count: 3,
            draft_preview: Some("draft".into()),
            card_text: Some("Done: x\n[relay reminder-done 1 23456789ab]".into()),
        };
        let dto: ChatSummary = overview.clone().into();
        assert_eq!((dto.id.as_str(), dto.peer_user_id.as_str()), (ID, OTHER));
        assert_eq!((dto.last_sequence, dto.last_read_sequence), (9, 4));
        assert_eq!(
            (dto.peer_delivered_sequence, dto.peer_read_sequence),
            (6, 5)
        );
        assert_eq!(dto.last_message_preview.as_deref(), Some("hi"));
        assert_eq!(dto.draft_preview.as_deref(), Some("draft"));
        let card = dto.last_message_card.unwrap();
        assert_eq!(
            card.kind,
            crate::api::together::MessageCardKind::ReminderDone
        );
        let mut pick = overview.clone();
        pick.card_text = Some(
            "Fireside question 2026-12-31: Quiz or puzzle? I choose quiz.\n[relay campfire-pick 1 2026-12-31 a]"
                .into(),
        );
        let pick_card = ChatSummary::from(pick).last_message_card.unwrap();
        assert_eq!(pick_card.kind, crate::api::together::MessageCardKind::Pick);
        assert_eq!(dto.last_activity, "2026-12-09T00:00:00Z");
        assert_eq!(dto.created_at.as_deref(), Some("2026-05-03T08:00:00Z"));
        let mut undated = overview.clone();
        undated.conversation.created_at = None;
        assert_eq!(ChatSummary::from(undated).created_at, None);
        assert_eq!(dto.unread_count, 3);
        assert!(!dto.peer_deleted);
        let mut deleted = overview.clone();
        deleted.conversation.peer_deleted = true;
        assert!(ChatSummary::from(deleted).peer_deleted);
        for (kind, state, kind_name, state_name) in [
            (PreviewKind::None, PreviewState::None, "none", "none"),
            (PreviewKind::Own, PreviewState::Pending, "self", "pending"),
            (PreviewKind::Own, PreviewState::Failed, "self", "failed"),
            (PreviewKind::Peer, PreviewState::Sent, "peer", "sent"),
            (PreviewKind::Parked, PreviewState::Sent, "parked", "sent"),
        ] {
            let dto: ChatSummary = ConversationOverview {
                kind,
                state,
                ..overview.clone()
            }
            .into();
            assert_eq!(
                (
                    dto.last_message_kind.as_str(),
                    dto.last_message_state.as_str()
                ),
                (kind_name, state_name)
            );
        }
    }

    #[test]
    fn message_mapping_handles_sender_lossy_body_and_parked() {
        let row = ConfirmedMessage {
            id: ID.parse().unwrap(),
            conversation_id: ID.parse().unwrap(),
            client_message_id: ID.parse().unwrap(),
            sender_id: ID.parse().unwrap(),
            sequence_number: SequenceNumber(4),
            body: vec![b'a', 255],
            created_at: "2026-12-09T00:00:00Z".into(),
            parked: false,
        };
        let dto = ChatMessage::from_row(row.clone(), ID.parse().unwrap(), None);
        assert_eq!(dto.id, ID);
        assert_eq!(dto.client_message_id, ID);
        assert_eq!(dto.sequence, 4);
        assert_eq!(dto.created_at, row.created_at);
        assert!(dto.sender_is_self);
        assert_eq!(dto.body, "a\u{fffd}");
        assert!(!dto.parked);
        let saved = ChatMessageV2::from_row(row.clone(), ID.parse().unwrap(), None, true);
        assert!(saved.saved);
        assert_eq!(saved.body, "a\u{fffd}");
        assert!(!format!("{saved:?}").contains("a\u{fffd}"));
        assert!(!ChatMessage::from_row(row.clone(), OTHER.parse().unwrap(), None).sender_is_self);
        let dto = ChatMessage::from_row(
            ConfirmedMessage {
                parked: true,
                ..row
            },
            ID.parse().unwrap(),
            None,
        );
        assert!(dto.parked);
        assert!(dto.body.is_empty());
    }

    #[test]
    fn confirmed_receipts_respect_boundaries_sender_and_precedence() {
        let row = ConfirmedMessage {
            id: ID.parse().unwrap(),
            conversation_id: ID.parse().unwrap(),
            client_message_id: ID.parse().unwrap(),
            sender_id: ID.parse().unwrap(),
            sequence_number: SequenceNumber(1),
            body: vec![],
            created_at: String::new(),
            parked: true,
        };
        let own = ID.parse().unwrap();
        let cursors = ReceiptCursors {
            synced_read_sequence: SequenceNumber(9),
            peer_delivered_sequence: SequenceNumber(5),
            peer_read_sequence: SequenceNumber(3),
        };
        for (seq, expected) in [
            (0, "sent"),
            (2, "read"),
            (3, "read"),
            (4, "delivered"),
            (5, "delivered"),
            (6, "sent"),
        ] {
            let mut message = row.clone();
            message.sequence_number = SequenceNumber(seq);
            assert_eq!(
                ChatMessage::from_row(message, own, Some(cursors))
                    .status
                    .as_deref(),
                Some(expected)
            );
        }
        let mut read_ahead = cursors;
        read_ahead.peer_read_sequence = SequenceNumber(7);
        let mut message = row.clone();
        message.sequence_number = SequenceNumber(6);
        assert_eq!(
            ChatMessage::from_row(message.clone(), own, Some(read_ahead))
                .status
                .as_deref(),
            Some("read")
        );
        assert_eq!(
            ChatMessage::from_row(message.clone(), own, None)
                .status
                .as_deref(),
            Some("sent")
        );
        let zero = ReceiptCursors {
            synced_read_sequence: SequenceNumber(9),
            peer_delivered_sequence: SequenceNumber(0),
            peer_read_sequence: SequenceNumber(0),
        };
        assert_eq!(
            ChatMessage::from_row(message.clone(), own, Some(zero))
                .status
                .as_deref(),
            Some("sent")
        );
        assert_eq!(
            ChatMessage::from_row(message, OTHER.parse().unwrap(), Some(read_ahead)).status,
            None
        );
    }

    #[test]
    fn message_mapping_exposes_distinct_client_message_id() {
        let row = ConfirmedMessage {
            id: ID.parse().unwrap(),
            conversation_id: ID.parse().unwrap(),
            client_message_id: OTHER.parse().unwrap(),
            sender_id: ID.parse().unwrap(),
            sequence_number: SequenceNumber(4),
            body: b"hi".to_vec(),
            created_at: "2026-12-09T00:00:00Z".into(),
            parked: false,
        };
        let dto = ChatMessage::from_row(row, ID.parse().unwrap(), None);
        assert_eq!(dto.id, ID);
        assert_eq!(dto.client_message_id, OTHER);
    }

    #[test]
    fn open_outcome_mapping_covers_opened_and_recovered() {
        let opened = ChatOpenOutcome::from(&OpenOutcome::Opened);
        assert_eq!(
            opened,
            ChatOpenOutcome {
                recovered: false,
                pending_restored: 0,
                pending_lost: 0,
            }
        );
        let recovered = ChatOpenOutcome::from(&OpenOutcome::Recovered {
            pending_restored: 3,
            pending_lost: 2,
        });
        assert_eq!(
            recovered,
            ChatOpenOutcome {
                recovered: true,
                pending_restored: 3,
                pending_lost: 2,
            }
        );
    }

    #[test]
    fn pending_mapping_preserves_status_and_safe_error() {
        let row = PendingSend {
            client_message_id: ID.parse().unwrap(),
            conversation_id: OTHER.parse().unwrap(),
            body: vec![255],
            created_at: "2026-12-09T00:00:00Z".into(),
            attempts: 1,
            last_error: None,
            status: PendingStatus::Pending,
        };
        let dto: PendingMessage = row.clone().into();
        assert_eq!(dto.client_message_id, ID);
        assert_eq!(dto.conversation_id, OTHER);
        assert_eq!(dto.body, "\u{fffd}");
        assert_eq!(dto.created_at, row.created_at);
        assert_eq!(dto.status, "pending");
        assert_eq!(dto.last_error, None);
        let dto: PendingMessage = PendingSend {
            status: PendingStatus::Failed,
            last_error: Some("forbidden".into()),
            ..row
        }
        .into();
        assert_eq!(dto.status, "failed");
        assert_eq!(dto.last_error.as_deref(), Some("forbidden"));
    }

    #[test]
    fn legacy_pending_timestamp_reaches_dart_as_rfc3339() {
        let dto: PendingMessage = PendingSend {
            client_message_id: ID.parse().unwrap(),
            conversation_id: OTHER.parse().unwrap(),
            body: b"hi".to_vec(),
            created_at: "000000000000000000001764583204000000000".into(),
            attempts: 0,
            last_error: None,
            status: PendingStatus::Pending,
        }
        .into();
        assert_eq!(dto.created_at, "2025-12-01T10:00:04.000Z");
    }
}

/// A confirmed message with its saved marker.
pub struct ChatMessageV2 {
    /// Server message UUID.
    pub id: String,
    /// Client-generated idempotency key.
    pub client_message_id: String,
    /// Per-conversation sequence number.
    pub sequence: u64,
    /// Whether the signed-in user sent this message.
    pub sender_is_self: bool,
    /// Confirmed outgoing status, absent for incoming messages.
    pub status: Option<String>,
    /// Message text, empty when parked.
    pub body: String,
    /// Server acceptance time.
    pub created_at: String,
    /// Whether the message is parked.
    pub parked: bool,
    /// The card represented by the text, if any.
    pub card: Option<MessageCard>,
    /// Whether this message is saved on this phone.
    pub saved: bool,
}

impl std::fmt::Debug for ChatMessageV2 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatMessageV2")
            .field("id", &self.id)
            .field("sequence", &self.sequence)
            .field("sender_is_self", &self.sender_is_self)
            .field("parked", &self.parked)
            .field("saved", &self.saved)
            .finish_non_exhaustive()
    }
}

impl ChatMessageV2 {
    #[frb(ignore)]
    fn from_row(
        row: ConfirmedMessage,
        own: UserId,
        cursors: Option<ReceiptCursors>,
        saved: bool,
    ) -> Self {
        let message = ChatMessage::from_row(row, own, cursors);
        Self {
            id: message.id,
            client_message_id: message.client_message_id,
            sequence: message.sequence,
            sender_is_self: message.sender_is_self,
            status: message.status,
            body: message.body,
            created_at: message.created_at,
            parked: message.parked,
            card: message.card,
            saved,
        }
    }
}

/// Reads a history page with saved markers.
pub async fn chat_messages_v2(
    conversation_id: String,
    before: Option<u64>,
    limit: u32,
) -> Result<Vec<ChatMessageV2>, BridgeError> {
    guard_async(with_chat(|chat, own| async move {
        let id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let (rows, cursors) = chat
            .messages_with_receipts(id, before.map(SequenceNumber), limit)
            .await?;
        let saved = chat.saved_message_ids().await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let is_saved = saved.contains(&row.id);
                ChatMessageV2::from_row(row, own, cursors, is_saved)
            })
            .collect())
    }))
    .await
}

/// Result of saving a message on this phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveMessageOutcome {
    /// The message is saved, including when it was already saved.
    Saved,
    /// There are already 500 saved entries.
    Full,
    /// The message is unknown or cannot currently be shown.
    NotAvailable,
}

/// Result of loading the history containing a saved message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadSavedMessageOutcome {
    /// The message is available locally.
    Loaded,
    /// Another history page is needed.
    More,
    /// The message is parked or was not found.
    Gone,
}

/// Loads at most one older history page towards a saved message.
pub async fn load_saved_message(
    conversation_id: String,
    message_id: String,
) -> Result<LoadSavedMessageOutcome, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let conversation = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let message = message_id.parse().map_err(|_| CoreError::InvalidInput)?;
        use relay_core::chat::saved::LoadSavedMessageResult;
        Ok(
            match chat.load_saved_message(conversation, message).await? {
                LoadSavedMessageResult::Loaded => LoadSavedMessageOutcome::Loaded,
                LoadSavedMessageResult::More => LoadSavedMessageOutcome::More,
                LoadSavedMessageResult::Gone => LoadSavedMessageOutcome::Gone,
            },
        )
    }))
    .await
}

/// A readable saved message, with text omitted from `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct SavedMessageItem {
    /// Message UUID.
    pub message_id: String,
    /// Conversation UUID.
    pub conversation_id: String,
    /// The chat-list name, if known.
    pub peer_name: Option<String>,
    /// Whether the peer account was deleted.
    pub peer_deleted: bool,
    /// Whether the signed-in user sent it.
    pub sender_is_me: bool,
    /// Up to 500 characters of message text.
    pub text: String,
    /// Time sent.
    pub sent_at: String,
    /// Time first saved.
    pub saved_at: String,
}

impl std::fmt::Debug for SavedMessageItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedMessageItem")
            .field("message_id", &self.message_id)
            .field("conversation_id", &self.conversation_id)
            .field("sender_is_me", &self.sender_is_me)
            .field("sent_at", &self.sent_at)
            .field("saved_at", &self.saved_at)
            .finish_non_exhaustive()
    }
}

/// A saved entry whose message is missing or parked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnavailableSavedMessage {
    /// Message UUID.
    pub message_id: String,
    /// Conversation UUID.
    pub conversation_id: String,
    /// Time first saved.
    pub saved_at: String,
}

/// Saved messages and entries that cannot currently be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedMessages {
    /// Readable messages matching the search.
    pub items: Vec<SavedMessageItem>,
    /// Entries whose messages are unavailable.
    pub unavailable: Vec<UnavailableSavedMessage>,
}

/// Saves a readable, confirmed message locally.
pub async fn save_message(
    conversation_id: String,
    message_id: String,
) -> Result<SaveMessageOutcome, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let conversation = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let message = message_id.parse().map_err(|_| CoreError::InvalidInput)?;
        use relay_core::chat::saved::SaveMessageResult;
        Ok(match chat.save_message(conversation, message).await? {
            SaveMessageResult::Saved => SaveMessageOutcome::Saved,
            SaveMessageResult::Full => SaveMessageOutcome::Full,
            SaveMessageResult::NotAvailable => SaveMessageOutcome::NotAvailable,
        })
    }))
    .await
}

/// Removes a saved entry, even when it is unavailable.
pub async fn unsave_message(message_id: String) -> Result<(), BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let message = message_id.parse().map_err(|_| CoreError::InvalidInput)?;
        Ok(chat.unsave_message(message).await?)
    }))
    .await
}

/// Reads the saved page and its unavailable entries.
pub async fn saved_messages(
    conversation_id: Option<String>,
    query: Option<String>,
) -> Result<SavedMessages, BridgeError> {
    guard_async(with_chat(|chat, _| async move {
        let conversation = conversation_id
            .map(|id| id.parse().map_err(|_| CoreError::InvalidInput))
            .transpose()?;
        let rows = chat.saved_messages(conversation, query).await?;
        let mut result = SavedMessages {
            items: Vec::new(),
            unavailable: Vec::new(),
        };
        for row in rows.items.into_iter().chain(rows.unavailable) {
            let message_id = row.message_id.to_string();
            let conversation_id = row.conversation_id.to_string();
            if let Some(content) = row.available {
                result.items.push(SavedMessageItem {
                    message_id,
                    conversation_id,
                    peer_name: content.peer_name,
                    peer_deleted: content.peer_deleted,
                    sender_is_me: content.sender_is_me,
                    text: content.text,
                    sent_at: content.sent_at,
                    saved_at: row.saved_at,
                });
            } else {
                result.unavailable.push(UnavailableSavedMessage {
                    message_id,
                    conversation_id,
                    saved_at: row.saved_at,
                });
            }
        }
        Ok(result)
    }))
    .await
}

/// Reads local history back to a particular readable message; absent when it is unavailable.
pub async fn messages_back_to(
    conversation_id: String,
    message_id: String,
) -> Result<Option<Vec<ChatMessageV2>>, BridgeError> {
    guard_async(with_chat(|chat, own| async move {
        let conversation = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let message = message_id.parse().map_err(|_| CoreError::InvalidInput)?;
        let (rows, cursors) = chat
            .messages_back_to_with_receipts(conversation, message)
            .await?;
        let saved = chat.saved_message_ids().await?;
        Ok(rows.map(|rows| {
            rows.into_iter()
                .map(|row| {
                    let is_saved = saved.contains(&row.id);
                    ChatMessageV2::from_row(row, own, cursors, is_saved)
                })
                .collect()
        }))
    }))
    .await
}

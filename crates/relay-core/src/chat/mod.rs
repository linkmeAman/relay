//! Local-first chat use cases.
mod contact_fetch;
/// Contact stop calls and their transport port.
pub mod contacts;
/// Unsent text: one owner per chat opens, saves and sends it.
pub mod drafts;
pub(crate) mod local_drafts;
/// HTTP and sync transport adapters for chat.
pub mod network;
/// Chat ports the use cases depend on.
pub mod ports;
/// Session-local saved messages.
pub mod saved;
mod snapshot;
/// Local SQLite access used by the use cases.
pub mod store;
pub(crate) mod supervisor;
pub mod sync_driver;
pub mod timestamp;
pub mod together;

use crate::{AccountApi, AccountService, CoreError};
use ports::ChatApi;
use relay_domain::{
    ClientMessageId, ConversationId, IdGenerator, SequenceNumber, UserId, UuidV7Generator,
};
use relay_protocol::{
    http::{ConversationSummary, HISTORY_MAX_LIMIT, HistoryQuery, HttpErrorCode},
    limits::MAX_BODY_BYTES,
};
use relay_storage::{
    ConfirmedMessage, ConversationOverview, ConversationRow, PendingSend, PendingStatus,
    ReceiptCursors, ReportedCursors,
};
use std::{
    fmt,
    future::Future,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use store::StoreHandle;
use sync_driver::ChatChange;
use tokio::sync::{Notify, broadcast};

/// Settings key of the cached `/me` value (ADR-031 "Engine and bridge").
pub(crate) const ME_KEY: &str = "me";

/// The signed-in user's own identity, as last read from `GET /v1/me` (ADR-031).
#[derive(Clone, PartialEq, Eq)]
pub struct Me {
    /// Account UUID from `GET /v1/me`.
    pub user_id: UserId,
    /// Verified handle.
    pub handle: String,
    /// Verified email; excluded from `Debug` output (SEC-001).
    pub email: String,
}

impl fmt::Debug for Me {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Me { email: [REDACTED] }")
    }
}

impl Me {
    pub(crate) fn encode(&self) -> String {
        serde_json::json!({
            "user_id": self.user_id.to_string(),
            "handle": self.handle,
            "email": self.email,
        })
        .to_string()
    }

    fn decode(value: &str) -> Result<Self, CoreError> {
        let value: serde_json::Value =
            serde_json::from_str(value).map_err(|_| CoreError::StorageCorrupt)?;
        let field = |name: &str| {
            value
                .get(name)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .ok_or(CoreError::StorageCorrupt)
        };
        Ok(Self {
            user_id: field("user_id")?
                .parse()
                .map_err(|_| CoreError::StorageCorrupt)?,
            handle: field("handle")?,
            email: field("email")?,
        })
    }
}

/// The part of a typed text that is sent; empty when nothing is worth keeping. U+FEFF is
/// invisible and counts as a space here, as it always did for the user, whose app trimmed it.
fn message_text(typed: &str) -> &str {
    typed.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// A new row of the outbox, created now.
fn pending_send(
    id: ClientMessageId,
    conversation_id: ConversationId,
    body: String,
) -> Result<PendingSend, CoreError> {
    let created_at = timestamp::rfc3339_millis(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| CoreError::Internal)?,
    );
    Ok(PendingSend {
        client_message_id: id,
        conversation_id,
        body: body.into_bytes(),
        created_at,
        attempts: 0,
        last_error: None,
        status: PendingStatus::Pending,
    })
}

/// The one mapping of a server summary to a local row, so that every path stores the
/// same fields (ADR-053 §2).
fn conversation_row(summary: ConversationSummary) -> ConversationRow {
    ConversationRow {
        peer_deleted: summary.peer.deleted,
        id: summary.id,
        peer_user_id: summary.peer.user_id,
        peer_handle: summary.peer.handle,
        last_sequence: summary.last_sequence,
        last_activity: summary.created_at.clone(),
        created_at: timestamp::known_utc(summary.created_at),
        reported: ReportedCursors {
            last_read_sequence: summary.last_read_sequence,
            peer_delivered_sequence: summary.peer_delivered_sequence,
            peer_read_sequence: summary.peer_read_sequence,
        },
        contact_state: summary
            .contact_state
            .map(|state| relay_storage::ContactState {
                blocked_by_me: state.blocked_by_me,
                ended_by_me: state.ended_by_me,
                can_block: state.can_block,
                can_report: state.can_report,
            }),
    }
}

/// Chat operations use the same authenticated session as account operations.
pub struct ChatService<A: ChatApi, B: AccountApi> {
    api: A,
    account: Arc<AccountService<B>>,
    self_user_id: UserId,
    pub(crate) store: StoreHandle,
    outbound: Arc<Notify>,
    changes: broadcast::Sender<ChatChange>,
    drafts: Option<drafts::Drafts>,
    /// Told when a conversation write has been queued and has to wait for the store.
    #[cfg(test)]
    pub(crate) write_waiting: Option<tokio::sync::mpsc::UnboundedSender<()>>,
}

impl<A: ChatApi, B: AccountApi> ChatService<A, B> {
    /// Binds the transports, the account service owning credentials, the local store
    /// and the signed-in user the service reads as.
    pub fn new(
        api: A,
        account: Arc<AccountService<B>>,
        self_user_id: UserId,
        store: StoreHandle,
    ) -> Self {
        Self {
            api,
            account,
            self_user_id,
            store,
            outbound: Arc::new(Notify::new()),
            changes: broadcast::channel(sync_driver::CHAT_CHANGE_CAPACITY).0,
            drafts: None,
            #[cfg(test)]
            write_waiting: None,
        }
    }
    /// Opening/recovery result, including pending rows requiring salvage from `.corrupt`.
    pub fn open_outcome(&self) -> &relay_storage::OpenOutcome {
        self.store.open_outcome()
    }
    /// Publish local invalidations on `changes` (the runtime's chat stream).
    pub fn with_changes(mut self, changes: broadcast::Sender<ChatChange>) -> Self {
        self.changes = changes;
        self
    }
    /// Without this, every draft command is refused as signed out.
    pub(crate) fn with_drafts(mut self, drafts: drafts::Drafts) -> Self {
        self.drafts = Some(drafts);
        self
    }
    /// Invalidations this service publishes for local writes.
    pub fn subscribe_changes(&self) -> broadcast::Receiver<ChatChange> {
        self.changes.subscribe()
    }
    /// Persist `me` for this store's user; emits `MeChanged` only on a real change.
    /// Another account's value is never written into this user's store.
    pub async fn store_me(&self, me: &Me) -> Result<(), CoreError> {
        if me.user_id != self.self_user_id {
            return Ok(());
        }
        let value = me.encode();
        if self
            .store
            .run(move |s| s.put_setting(ME_KEY, &value))
            .await?
        {
            let _ = self.changes.send(ChatChange::MeChanged);
        }
        Ok(())
    }
    /// The cached `/me` value only for the current session's user, without a network call.
    pub async fn cached_me(&self) -> Result<Option<Me>, CoreError> {
        let stamp = match self.account.active_stamp().await {
            Ok(stamp) => stamp,
            Err(CoreError::NotSignedIn) => return Ok(None),
            Err(error) => return Err(error),
        };
        let result = self.store.run(|s| s.setting(ME_KEY)).await;
        if self.account.active_stamp().await.ok() != Some(stamp) {
            return Ok(None);
        }
        let me = result?.as_deref().map(Me::decode).transpose()?;
        Ok(me.filter(|me| me.user_id == stamp.identity.user_id))
    }
    /// Forget the cached `/me` value on sign-out; emits `MeChanged` if one was removed.
    pub async fn clear_me(&self) -> Result<(), CoreError> {
        if self.store.run(|s| s.delete_setting(ME_KEY)).await? {
            let _ = self.changes.send(ChatChange::MeChanged);
        }
        Ok(())
    }
    /// Signal the sender loop must observe before it looks for queued sends.
    pub fn outbound_signal(&self) -> Arc<Notify> {
        self.outbound.clone()
    }
    /// Local conversation rows without previews or unread counts.
    pub async fn conversations(&self) -> Result<Vec<ConversationRow>, CoreError> {
        self.store.run(|s| s.conversations()).await
    }
    /// Chat-list rows with previews, unread counts and this session's unsent text (ADR-032
    /// §2, ADR-061).
    pub async fn overviews(&self) -> Result<Vec<ConversationOverview>, CoreError> {
        let (own, session) = (self.self_user_id, self.shown_drafts());
        self.store.run(move |s| s.overviews(own, session())).await
    }
    /// One chat-list row from local storage, if the conversation is known (ADR-032 §3).
    pub async fn overview(
        &self,
        id: ConversationId,
    ) -> Result<Option<ConversationOverview>, CoreError> {
        let (own, session) = (self.self_user_id, self.shown_drafts());
        self.store
            .run(move |s| s.overview(own, session(), id))
            .await
    }
    /// Records that the user read up to `up_to`. Only a move of the local read cursor emits
    /// `ConversationsChanged` (ADR-032). A new position that the server has not confirmed
    /// wakes the sender, which reports it until it is confirmed, also after a restart
    /// (ADR-053 §3). An upgrade or a reset can have set the local cursor before the user
    /// opened the chat, so the two do not depend on each other.
    pub async fn mark_read(
        &self,
        id: ConversationId,
        up_to: SequenceNumber,
    ) -> Result<(), CoreError> {
        let read = self.store.run(move |s| s.record_read(id, up_to)).await?;
        if read.cursor_moved {
            let _ = self.changes.send(ChatChange::ConversationsChanged);
        }
        if read.to_report {
            self.outbound.notify_one();
        }
        Ok(())
    }
    /// Runs one request with this store user's token, under the session lock, so the answer
    /// is always that user's. The check afterwards only drops it early once another user is
    /// signed in; a later switch can still precede the write, into that user's own store.
    async fn request<T, F: Future<Output = Result<T, CoreError>>>(
        &self,
        operation: impl Fn(String) -> F,
    ) -> Result<T, CoreError> {
        let value = self
            .account
            .with_user_access(self.self_user_id, operation)
            .await?;
        if self.account.whoami().await?.user_id != self.self_user_id {
            return Err(CoreError::NotSignedIn);
        }
        Ok(value)
    }
    /// Stores one server summary. Peer cursors that moved are announced at once, for the
    /// ticks of an open chat: a later page can fail, and a repeat finds nothing changed.
    async fn save_conversation(&self, summary: ConversationSummary) -> Result<(), CoreError> {
        let row = conversation_row(summary);
        let id = row.id;
        let write = self.store.run(move |s| s.upsert_conversation(&row));
        #[cfg(test)]
        let write = crate::chat_runtime::report_if_pending(write, self.write_waiting.as_ref());
        if write.await? {
            let _ = self.changes.send(ChatChange::MessagesChanged(id));
        }
        self.store.contact_wake.notify_one();
        Ok(())
    }
    /// Refreshes and upserts local conversation summaries across every server page,
    /// following every cursor while retaining local rows absent from the response.
    pub async fn refresh_conversations(&self) -> Result<(), CoreError> {
        let mut cursor = None;
        loop {
            let page = self
                .request(|access| self.api.list_conversations(access, cursor.clone()))
                .await?;
            let upserted = !page.conversations.is_empty();
            for summary in page.conversations {
                self.save_conversation(summary).await?;
            }
            // One list invalidation per committed page keeps the bounded stream from lagging.
            if upserted {
                let _ = self.changes.send(ChatChange::ConversationsChanged);
            }
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => return Ok(()),
            }
        }
    }
    /// Opens or reuses the direct conversation with a verified handle and caches it.
    pub async fn open_direct(&self, handle: String) -> Result<ConversationId, CoreError> {
        let summary = self
            .request(|access| self.api.open_direct(access, handle.clone()))
            .await?;
        let id = summary.id;
        self.save_conversation(summary).await?;
        let _ = self.changes.send(ChatChange::ConversationsChanged);
        Ok(id)
    }
    /// One page of local history, with best-effort HTTP backfill when rows are short.
    pub async fn messages(
        &self,
        id: ConversationId,
        before: Option<SequenceNumber>,
        limit: u32,
    ) -> Result<Vec<ConfirmedMessage>, CoreError> {
        if limit == 0 || limit > HISTORY_MAX_LIMIT {
            return Err(CoreError::InvalidInput);
        }
        let mut local = self.store.run(move |s| s.page(id, before, limit)).await?;
        for _ in 0..3 {
            let top_gap = before.zip(local.first()).is_some_and(|(bound, first)| {
                bound.0.checked_sub(1) != Some(first.sequence_number.0)
            });
            let gap = local
                .windows(2)
                .find(|pair| {
                    pair[0].sequence_number.0.checked_sub(1) != Some(pair[1].sequence_number.0)
                })
                .map(|pair| pair[0].sequence_number);
            let tail_gap = local.len() < limit as usize
                && local.last().is_none_or(|m| m.sequence_number.0 > 1);
            if !top_gap && gap.is_none() && !tail_gap {
                break;
            }
            let query = HistoryQuery {
                before: if top_gap {
                    before
                } else {
                    gap.or_else(|| local.last().map(|m| m.sequence_number))
                        .or(before)
                },
                limit: Some(limit),
            };
            let page = match self
                .request(|access| self.api.history(access, id, query.clone()))
                .await
            {
                Ok(page) => page,
                // Differs from `CoreError::is_transient`: history backfill surfaces
                // `RateLimited` instead of silently returning cached gaps.
                Err(
                    CoreError::Network
                    | CoreError::Api(HttpErrorCode::Internal)
                    | CoreError::Internal,
                ) => break,
                Err(error) => return Err(error),
            };
            let own = self.self_user_id;
            for message in page.messages {
                let body = if message.parked {
                    Vec::new()
                } else {
                    message.body.ok_or(CoreError::Internal)?.into_bytes()
                };
                let row = ConfirmedMessage {
                    id: message.id,
                    conversation_id: id,
                    sender_id: message.sender_id,
                    client_message_id: message.client_message_id,
                    sequence_number: message.sequence_number,
                    body,
                    created_at: message.created_at,
                    parked: message.parked,
                };
                let session = self.shown_drafts();
                let changes = self.changes.clone();
                self.store
                    .run(move |s| {
                        if s.upsert_confirmed_saved(&row, own, session())? {
                            let _ = changes.send(ChatChange::MessagesChanged(id));
                        }
                        Ok(())
                    })
                    .await?;
            }
            let updated = self.store.run(move |s| s.page(id, before, limit)).await?;
            local = updated;
        }
        Ok(local)
    }
    /// Read a history page and its confirmed receipt cursors on the store thread.
    pub async fn messages_with_receipts(
        &self,
        id: ConversationId,
        before: Option<SequenceNumber>,
        limit: u32,
    ) -> Result<(Vec<ConfirmedMessage>, Option<ReceiptCursors>), CoreError> {
        self.messages(id, before, limit).await?;
        self.store
            .run(move |s| Ok((s.page(id, before, limit)?, s.receipt_cursors(id)?)))
            .await
    }
    /// Queues a send locally, returning its idempotency key, and signals the sender.
    pub async fn send(
        &self,
        conversation_id: ConversationId,
        body: String,
    ) -> Result<ClientMessageId, CoreError> {
        if body.trim().is_empty() || body.len() > MAX_BODY_BYTES {
            return Err(CoreError::InvalidInput);
        }
        let id = ClientMessageId(UuidV7Generator.new_id());
        let pending = pending_send(id, conversation_id, body)?;
        let own = self.self_user_id;
        #[cfg(test)]
        let hooks = self.store.hooks.clone();
        self.store
            .run(move |s| {
                let queue = |s: &mut relay_storage::Store| {
                    #[cfg(test)]
                    hooks.at(store::StorePoint::BeforeWrite, s)?;
                    s.enqueue(&pending)?;
                    #[cfg(test)]
                    hooks.at(store::StorePoint::AfterWrite, s)?;
                    Ok(())
                };
                let Err(error) = queue(s) else {
                    return Ok(());
                };
                // The error can come after the commit. The id is new, so a message that has
                // it is this one, even if its text is withheld by now (ADR-006, ADR-022).
                #[cfg(test)]
                hooks.at(store::StorePoint::Lookup, s)?;
                match s.own_send(id, conversation_id, &pending.body, own) {
                    Ok(Some(_)) => Ok(()),
                    _ => Err(error),
                }
            })
            .await?;
        self.announce_queued(conversation_id);
        Ok(id)
    }
    /// The open timeline and the chat-list preview show a queued message at once, even
    /// offline (ADR-032 §3), and the sender looks for it.
    fn announce_queued(&self, conversation_id: ConversationId) {
        let _ = self
            .changes
            .send(ChatChange::PendingChanged(Some(conversation_id)));
        self.outbound.notify_one();
    }
    /// Requeues a failed send and signals the sender; a confirmed send is unchanged.
    pub async fn retry(&self, id: ClientMessageId) -> Result<(), CoreError> {
        if let Some(conversation) = self.store.run(move |s| s.requeue(id)).await? {
            let _ = self
                .changes
                .send(ChatChange::PendingChanged(Some(conversation)));
        }
        self.outbound.notify_one();
        Ok(())
    }
    /// Deletes a failed send; a queued or confirmed message is refused with
    /// `InvalidInput` and left unchanged. Local only (ADR-032 §3, UID-020).
    pub async fn discard(
        &self,
        conversation_id: ConversationId,
        id: ClientMessageId,
    ) -> Result<(), CoreError> {
        if !self
            .store
            .run(move |s| s.discard_failed(conversation_id, id))
            .await?
        {
            return Err(CoreError::InvalidInput);
        }
        let _ = self
            .changes
            .send(ChatChange::PendingChanged(Some(conversation_id)));
        Ok(())
    }
    /// Queued and failed sends, in creation order, as the outbox drawer lists them.
    pub async fn pending(&self) -> Result<Vec<PendingSend>, CoreError> {
        self.store.run(|s| s.list_in_creation_order()).await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{store::StorePoint, *};
    use crate::{
        NetworkChatApi,
        chat_runtime::support::{Fake, stored},
    };
    use relay_domain::EventSeq;
    use relay_protocol::http::{ConversationListResponse, DirectConversationResponse};
    use relay_storage::{StorageError, Store};

    fn conversation() -> ConversationId {
        "00000000-0000-0000-0000-000000000010".parse().unwrap()
    }

    async fn service(dir: &tempfile::TempDir) -> ChatService<NetworkChatApi, Fake> {
        let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
            .await
            .unwrap();
        let known = ConversationRow {
            peer_deleted: false,
            id: conversation(),
            peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            peer_handle: "bob".into(),
            last_sequence: SequenceNumber(0),
            last_activity: "2026-12-26T00:00:00Z".into(),
            reported: ReportedCursors::default(),
            created_at: None,
            contact_state: None,
        };
        store
            .run(move |s| s.upsert_conversation(&known))
            .await
            .unwrap();
        let api =
            NetworkChatApi(relay_network::ApiClient::new("http://127.0.0.1:9".into()).unwrap());
        let account = Arc::new(AccountService::new(Fake::default()));
        ChatService::new(api, account, stored("").user_id, store)
    }

    /// The server's answer to the first queued send.
    fn confirm(store: &mut Store, parked: bool) -> Result<(), StorageError> {
        let sent = store.list_in_creation_order()?.remove(0);
        let message = ConfirmedMessage {
            id: "00000000-0000-0000-0000-000000000031".parse().unwrap(),
            conversation_id: sent.conversation_id,
            sender_id: stored("").user_id,
            client_message_id: sent.client_message_id,
            sequence_number: SequenceNumber(1),
            body: if parked { Vec::new() } else { sent.body },
            created_at: "2026-12-26T00:00:01Z".into(),
            parked,
        };
        store.apply_batch(&[message], EventSeq(1), stored("").user_id)
    }

    #[tokio::test]
    async fn a_send_that_fails_after_its_write_is_a_success() {
        let dir = tempfile::tempdir().unwrap();
        let service = service(&dir).await;
        let mut changes = service.subscribe_changes();
        service.store.hooks.set(|point, _| match point {
            StorePoint::AfterWrite => Err(StorageError::Database),
            _ => Ok(()),
        });
        let id = service.send(conversation(), "hello".into()).await.unwrap();
        let rows = service.pending().await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].client_message_id, id);
        let changed = ChatChange::PendingChanged(Some(conversation()));
        assert_eq!(changes.try_recv().unwrap(), changed);
    }

    #[tokio::test]
    async fn a_send_confirmed_before_the_lookup_is_a_success() {
        for parked in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let service = service(&dir).await;
            service.store.hooks.set(move |point, store| match point {
                StorePoint::AfterWrite => {
                    confirm(store, parked)?;
                    Err(StorageError::Database)
                }
                _ => Ok(()),
            });
            let id = service.send(conversation(), "hello".into()).await.unwrap();
            assert!(service.pending().await.unwrap().is_empty());
            let page = service
                .store
                .run(|s| s.page(conversation(), None, 10))
                .await
                .unwrap();
            assert_eq!(page.len(), 1);
            assert_eq!(page[0].client_message_id, id);
        }
    }

    #[tokio::test]
    async fn a_send_that_stored_nothing_or_can_not_tell_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let service = service(&dir).await;
        let mut changes = service.subscribe_changes();
        service.store.hooks.set(|point, _| match point {
            StorePoint::BeforeWrite => Err(StorageError::Database),
            _ => Ok(()),
        });
        let sent = service.send(conversation(), "hello".into()).await;
        assert_eq!(sent, Err(CoreError::Storage));
        assert!(service.pending().await.unwrap().is_empty());
        service.store.hooks.set(|point, _| match point {
            StorePoint::BeforeWrite => Ok(()),
            _ => Err(StorageError::Database),
        });
        let sent = service.send(conversation(), "hello".into()).await;
        assert_eq!(sent, Err(CoreError::Storage));
        assert!(changes.try_recv().is_err());
    }

    const OPENED: &str =
        include_str!("../../../../docs/protocol/fixtures/http/direct_conversation_response.json");
    const LISTED: &str =
        include_str!("../../../../docs/protocol/fixtures/http/conversation_list_response.json");

    /// ADR-027: both answers that carry a summary say when the chat was created.
    #[test]
    fn the_creation_time_of_the_wire_fixtures_reaches_the_row() {
        let opened: DirectConversationResponse = serde_json::from_str(OPENED).unwrap();
        let listed: ConversationListResponse = serde_json::from_str(LISTED).unwrap();
        assert!(!listed.conversations.is_empty());
        for summary in listed
            .conversations
            .into_iter()
            .chain([opened.conversation])
        {
            let sent = summary.created_at.clone();
            assert!(sent.starts_with("2026-"));
            assert_eq!(conversation_row(summary).created_at, Some(sent));
        }
        for fixture in [OPENED, LISTED] {
            let without = fixture.replace("\"created_at\"", "\"other\"");
            assert_ne!(without, fixture);
            assert!(serde_json::from_str::<DirectConversationResponse>(&without).is_err());
            assert!(serde_json::from_str::<ConversationListResponse>(&without).is_err());
        }
    }

    #[test]
    fn an_unusable_creation_time_is_unknown() {
        let opened: DirectConversationResponse = serde_json::from_str(OPENED).unwrap();
        for bad in ["", "garbage", "2026-02-31T00:00:00Z"] {
            let mut summary = opened.conversation.clone();
            summary.created_at = bad.into();
            assert_eq!(conversation_row(summary).created_at, None, "{bad:?}");
        }
    }
}

//! ADR-029 reset: fetch everything before atomically replacing synced state.
use super::{
    ports::ChatApi,
    store::StoreHandle,
    sync_driver::{ChatChange, still_current},
};
use crate::{AccountApi, AccountService, CoreError, account::session::SessionStamp};
use relay_domain::EventSeq;
use relay_protocol::http::{HISTORY_DEFAULT_LIMIT, HistoryQuery};
use relay_storage::{ConfirmedMessage, ConversationRow, Snapshot};
use std::sync::Arc;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

pub(super) async fn reset<A: ChatApi, B: AccountApi>(
    api: &A,
    account: &Arc<AccountService<B>>,
    session: SessionStamp,
    cancel: &CancellationToken,
    store: &StoreHandle,
    head: EventSeq,
    changes: &broadcast::Sender<ChatChange>,
) -> Result<Option<()>, CoreError> {
    if cancel.is_cancelled() {
        return Ok(None);
    }
    let mut snapshot = Snapshot {
        conversations: Vec::new(),
        messages: Vec::new(),
    };
    let mut cursor = None;
    loop {
        let Some(page) = account
            .with_session_access_cancellable(session, Some(cancel), |access| {
                api.list_conversations(access, cursor.clone())
            })
            .await?
        else {
            return Ok(None);
        };
        snapshot
            .conversations
            .extend(
                page.conversations
                    .into_iter()
                    .map(|summary| ConversationRow {
                        id: summary.id,
                        peer_user_id: summary.peer.user_id,
                        peer_handle: summary.peer.handle,
                        last_sequence: summary.last_sequence,
                        last_activity: summary.created_at,
                    }),
            );
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    for conversation in &snapshot.conversations {
        let Some(page) = account
            .with_session_access_cancellable(session, Some(cancel), |access| {
                api.history(
                    access,
                    conversation.id,
                    HistoryQuery {
                        before: None,
                        // Captain CONTEXT §29: latest 50 per conversation is a client choice.
                        limit: Some(HISTORY_DEFAULT_LIMIT),
                    },
                )
            })
            .await?
        else {
            return Ok(None);
        };
        for message in page.messages {
            snapshot.messages.push(ConfirmedMessage {
                id: message.id,
                conversation_id: conversation.id,
                sender_id: message.sender_id,
                client_message_id: message.client_message_id,
                sequence_number: message.sequence_number,
                body: if message.parked {
                    Vec::new()
                } else {
                    message.body.ok_or(CoreError::Internal)?.into_bytes()
                },
                created_at: message.created_at,
                parked: message.parked,
            });
        }
    }
    if cancel.is_cancelled() {
        return Ok(None);
    }
    let conversations: Vec<_> = snapshot.conversations.iter().map(|c| c.id).collect();
    let current = still_current(account.clone(), session, cancel.clone());
    if store
        .run_if(current, move |s| s.reset_snapshot(&snapshot, head))
        .await?
        .is_none()
    {
        return Ok(None);
    }
    if cancel.is_cancelled() {
        return Ok(None);
    }
    let _ = changes.send(ChatChange::ConversationsChanged);
    for id in conversations {
        let _ = changes.send(ChatChange::MessagesChanged(id));
    }
    Ok(Some(()))
}

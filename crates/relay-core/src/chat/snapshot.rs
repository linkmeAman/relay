//! ADR-029 reset: fetch everything before atomically replacing synced state.
use super::{
    conversation_row,
    ports::ChatApi,
    store::StoreHandle,
    sync_driver::{ChatChange, still_current},
};
use crate::{AccountApi, AccountService, CoreError, account::session::SessionStamp};
use relay_domain::EventSeq;
use relay_protocol::http::{HISTORY_DEFAULT_LIMIT, HistoryQuery};
use relay_storage::{ConfirmedMessage, Snapshot};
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
        for mut row in page.conversations.into_iter().map(conversation_row) {
            // A chat can move between pages while they are read. The later page is the newer
            // answer, and storage takes each chat and its history only once. A cursor that
            // only the earlier page reported is still confirmed (ADR-053 §2), and so is a
            // creation time that only the earlier page had.
            match snapshot.conversations.iter_mut().find(|c| c.id == row.id) {
                Some(earlier) => {
                    row.reported = row.reported.or(earlier.reported);
                    row.contact_state = row.contact_state.or(earlier.contact_state);
                    row.peer_deleted |= earlier.peer_deleted;
                    row.created_at = row.created_at.or(earlier.created_at.take());
                    *earlier = row;
                }
                None => snapshot.conversations.push(row),
            }
        }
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

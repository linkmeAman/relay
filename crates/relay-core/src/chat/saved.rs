//! Saved-message operations for the active session (ADR-080).

use super::{ChatService, sync_driver::ChatChange, timestamp};
use crate::{AccountApi, CoreError, chat::ports::ChatApi};
use relay_domain::{ConversationId, MessageId};
use relay_protocol::http::{HISTORY_MAX_LIMIT, HistoryQuery};
use relay_storage::ConfirmedMessage;
pub use relay_storage::{SaveMessageResult, SavedMessage, SavedMessageContent};
use std::{
    collections::HashSet,
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(test)]
mod tests;

/// Saved entries split by whether the message can currently be displayed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedMessages {
    /// Readable entries matching the search.
    pub items: Vec<SavedMessage>,
    /// Missing and parked entries, which can still be removed.
    pub unavailable: Vec<SavedMessage>,
}

/// Result of loading the history containing a saved message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadSavedMessageResult {
    /// The message is available locally.
    Loaded,
    /// The message is parked or was not found before the start of the chat.
    Gone,
}

impl<A: ChatApi, B: AccountApi> ChatService<A, B> {
    /// Saves a confirmed, readable message on this phone.
    pub async fn save_message(
        &self,
        conversation: ConversationId,
        message: MessageId,
    ) -> Result<SaveMessageResult, CoreError> {
        let now = timestamp::rfc3339_millis(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| CoreError::Internal)?,
        );
        let result = self
            .session_store(move |store, session| {
                store.save_message(session, conversation, message, &now)
            })
            .await?;
        if result == SaveMessageResult::Saved {
            let _ = self.changes.send(ChatChange::MessagesChanged(conversation));
        }
        Ok(result)
    }

    /// Removes a saved entry, including an unavailable one.
    pub async fn unsave_message(&self, message: MessageId) -> Result<(), CoreError> {
        let conversation = self
            .session_store(move |store, session| store.unsave_message(session, message))
            .await?;
        if let Some(conversation) = conversation {
            let _ = self.changes.send(ChatChange::MessagesChanged(conversation));
        }
        Ok(())
    }

    /// Lists current saved entries, with unavailable entries retained for removal.
    pub async fn saved_messages(
        &self,
        conversation: Option<ConversationId>,
        query: Option<String>,
    ) -> Result<SavedMessages, CoreError> {
        let own = self.self_user_id;
        let rows = self
            .session_store(move |store, session| {
                store.saved_messages(session, own, conversation, query.as_deref())
            })
            .await?;
        let (items, unavailable) = rows.into_iter().partition(|row| row.available.is_some());
        Ok(SavedMessages { items, unavailable })
    }

    /// IDs saved in the active session, for marking a chat's messages.
    pub async fn saved_message_ids(&self) -> Result<HashSet<MessageId>, CoreError> {
        self.session_store(move |store, session| store.saved_ids(session))
            .await
    }

    /// Loads older history until the message is available or the chat begins.
    pub async fn load_saved_message(
        &self,
        conversation: ConversationId,
        message: MessageId,
    ) -> Result<LoadSavedMessageResult, CoreError> {
        let lock = {
            let mut locks = self
                .store
                .saved_loads
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            locks.retain(|_, lock| lock.strong_count() > 0);
            if let Some(lock) = locks.get(&conversation).and_then(|lock| lock.upgrade()) {
                lock
            } else {
                let lock = std::sync::Arc::new(tokio::sync::Mutex::new(()));
                locks.insert(conversation, std::sync::Arc::downgrade(&lock));
                lock
            }
        };
        let _guard = lock.lock().await;
        let stamp = self.drafts.as_ref().ok_or(CoreError::NotSignedIn)?.session;
        loop {
            let (target, before) = self
                .session_store(move |store, _| store.saved_history_position(conversation, message))
                .await?;
            match target {
                Some(false) if before.is_none() => return Ok(LoadSavedMessageResult::Loaded),
                Some(true) => return Ok(LoadSavedMessageResult::Gone),
                _ => {}
            }
            if before.is_some_and(|sequence| sequence.0 <= 1) {
                return Ok(LoadSavedMessageResult::Gone);
            }
            let query = HistoryQuery {
                before,
                limit: Some(HISTORY_MAX_LIMIT),
            };
            let page = self
                .account
                .with_session_access(stamp, |access| {
                    self.api.history(access, conversation, query.clone())
                })
                .await?;
            let reached_start = page.next_before.is_none();
            let own = self.self_user_id;
            let mut rows = Vec::with_capacity(page.messages.len());
            let mut sequences = Vec::with_capacity(page.messages.len());
            let mut bound = before;
            for item in page.messages {
                if item.sequence_number.0 == 0
                    || bound.is_some_and(|bound| item.sequence_number.0 >= bound.0)
                {
                    return Err(CoreError::Internal);
                }
                bound = Some(item.sequence_number);
                sequences.push(item.sequence_number);
                rows.push(ConfirmedMessage {
                    id: item.id,
                    conversation_id: conversation,
                    sender_id: item.sender_id,
                    client_message_id: item.client_message_id,
                    sequence_number: item.sequence_number,
                    body: if item.parked {
                        Vec::new()
                    } else {
                        item.body.ok_or(CoreError::Internal)?.into_bytes()
                    },
                    created_at: item.created_at,
                    parked: item.parked,
                });
            }
            if !reached_start && (sequences.is_empty() || page.next_before != bound) {
                return Err(CoreError::Internal);
            }
            let changes = self.changes.clone();
            self.session_store(move |store, session| {
                if store.apply_saved_history_page(
                    conversation,
                    message,
                    own,
                    session,
                    before,
                    &rows,
                    reached_start,
                )? {
                    let _ = changes.send(ChatChange::MessagesChanged(conversation));
                }
                Ok(())
            })
            .await?;
            let (target, next) = self
                .session_store(move |store, _| store.saved_history_position(conversation, message))
                .await?;
            match target {
                Some(false) if next.is_none() => return Ok(LoadSavedMessageResult::Loaded),
                Some(true) => return Ok(LoadSavedMessageResult::Gone),
                _ => {}
            }
            if reached_start && target.is_none() {
                return Ok(LoadSavedMessageResult::Gone);
            }
            if next.is_none() || before == next {
                return Err(CoreError::Internal);
            }
        }
    }

    /// Reads all local messages back through the target and up to 20 older messages.
    pub async fn messages_back_to(
        &self,
        conversation: ConversationId,
        message: MessageId,
    ) -> Result<Option<Vec<ConfirmedMessage>>, CoreError> {
        match self.load_saved_message(conversation, message).await {
            Ok(LoadSavedMessageResult::Loaded) => {}
            Ok(LoadSavedMessageResult::Gone) | Err(CoreError::Network) => return Ok(None),
            Err(error) => return Err(error),
        }
        self.session_store(move |store, _| store.messages_back_to(conversation, message))
            .await
    }

    /// Reads the local window together with the current receipt cursors.
    pub async fn messages_back_to_with_receipts(
        &self,
        conversation: ConversationId,
        message: MessageId,
    ) -> Result<
        (
            Option<Vec<ConfirmedMessage>>,
            Option<relay_storage::ReceiptCursors>,
        ),
        CoreError,
    > {
        let rows = self.messages_back_to(conversation, message).await?;
        if rows.is_none() {
            return Ok((None, None));
        }
        self.session_store(move |store, _| {
            Ok((
                store.messages_back_to(conversation, message)?,
                store.receipt_cursors(conversation)?,
            ))
        })
        .await
    }
}

//! Unsent text: exactly one owner per chat opens, saves and sends it (ADR-061).
//!
//! Every command holds the draft lock until its work on the store is over, also when its
//! caller is gone, so commands run strictly in the order in which they asked for it.
//!
//! Lock order: draft lock, then `opening` (only to repeat a failed clean-up), then the
//! store. Whoever holds one of them waits for nothing but the disk, never for the chat
//! runtime, the session or the network. A sign-out holds the session and waits for
//! `opening` at most, so the two can't wait for each other.

mod owner;

use super::{ChatService, message_text, pending_send, ports::ChatApi, sync_driver::ChatChange};
use crate::{AccountApi, CoreError};
pub(crate) use owner::Drafts;
use owner::{Owner, State, Work};
use relay_domain::{ClientMessageId, ConversationId, SessionId};
use relay_protocol::limits::MAX_BODY_BYTES;
use relay_storage::StorageError;
use std::fmt;
use tokio::sync::OwnedMutexGuard;

/// Names the owner of one chat's unsent text. Only the newest ticket of a chat is
/// accepted; the engine keeps it in memory only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraftTicket(pub u64);

/// Answer of [`ChatService::open_draft`]. `Debug` leaves the text out (`SEC-001`).
#[derive(Clone, PartialEq, Eq)]
pub struct OpenedDraft {
    /// Goes with every later command of this owner.
    pub ticket: DraftTicket,
    /// The stored text exactly as typed; empty when there is none.
    pub text: String,
    /// The id for every attempt to send this text, until an answer names another one.
    pub send_id: ClientMessageId,
}

impl fmt::Debug for OpenedDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenedDraft")
            .field("ticket", &self.ticket)
            .field("send_id", &self.send_id)
            .finish_non_exhaustive()
    }
}

/// Why a command did nothing at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftRefused {
    /// The engine knows no owner of this chat, for example after a restart. Open again and
    /// keep the text in the message box.
    NotOpen,
    /// Another owner has opened this chat since. Stop.
    Replaced,
    /// The session has signed out. Never repeat the command.
    SessionEnded,
}

/// Result of [`ChatService::save_draft`]. After an error nobody knows whether the text is
/// stored; the next save or send sorts it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum DraftSaveOutcome {
    /// The text is committed, or removed if it was blank.
    Saved,
    /// The text is too long to be kept; the version saved before stays.
    TooLong,
    /// Nothing was written, because the last send has no answer yet: the stored text must
    /// stay the one that send was made from. Repeat the send first, then save.
    SendUnanswered,
    /// Nothing was done.
    Refused(DraftRefused),
}

/// Result of [`ChatService::send_draft`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum DraftSendOutcome {
    /// The message is stored, now or by an earlier attempt.
    Sent {
        /// The id for the text that comes next.
        next_id: ClientMessageId,
        /// A saved text that is not the one sent is still stored, under `next_id`. Saving
        /// what the message box holds now, also if that is empty, replaces it.
        draft_kept: bool,
    },
    /// Nothing was queued and the text stays: storing failed, or the id belongs to another
    /// message of this user. The engine never sends again by itself.
    NotSent {
        /// The id for the next attempt.
        send_id: ClientMessageId,
    },
    /// Nobody can tell yet. Only the same text with the same id may be sent now.
    Unknown,
    /// Nothing was done.
    Refused(DraftRefused),
}

impl<A: ChatApi, B: AccountApi> ChatService<A, B> {
    pub(super) async fn session_store<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut relay_storage::Store, SessionId) -> Result<T, StorageError>
        + Send
        + 'static,
    ) -> Result<T, CoreError> {
        let drafts = self.drafts.as_ref().ok_or(CoreError::NotSignedIn)?;
        let session = drafts.session;
        let mut state = drafts.state.clone().lock_owned().await;
        let exclusive = if state.begun {
            None
        } else {
            Some(drafts.opening.clone().lock_owned().await)
        };
        let account = self.account.clone();
        self.store
            .run(move |store| {
                let _exclusive = exclusive;
                if !account.may_begin(session) {
                    return Ok(None);
                }
                let id = session.identity.session_id;
                if !state.begun {
                    store.begin_session(id)?;
                    state.begun = true;
                }
                operation(store, id).map(Some)
            })
            .await?
            .ok_or(CoreError::NotSignedIn)
    }
    /// Makes the caller the only owner of this chat's unsent text and hands it the text.
    /// It waits for the commands before it, so their result is in the answer, and refuses
    /// those that come later with an older ticket.
    ///
    /// A caller that still waits for the answer to a send repeats it with its old id as the
    /// first command after this one. The engine can't know of that send any more, and a save
    /// in between could be removed together with it.
    ///
    /// A stored text whose id was already sent was kept on purpose, so it stays, under a
    /// new id. An error leaves everything, also the present owner, as it was.
    pub async fn open_draft(
        &self,
        conversation_id: ConversationId,
    ) -> Result<OpenedDraft, CoreError> {
        let drafts = self.drafts.as_ref().ok_or(CoreError::NotSignedIn)?;
        let session = drafts.session;
        let mut state = drafts.state.clone().lock_owned().await;
        let exclusive = if state.begun {
            None
        } else {
            Some(drafts.opening.clone().lock_owned().await)
        };
        let (account, own) = (self.account.clone(), self.self_user_id);
        #[cfg(test)]
        let hooks = self.store.hooks.clone();
        let opened = self.store.run(move |store| {
            let _exclusive = exclusive;
            if !account.may_begin(session) {
                return Ok(None);
            }
            let session_id = session.identity.session_id;
            if !state.begun {
                store.begin_session(session_id)?;
                state.begun = true;
            }
            let mut work = Work {
                store,
                session_id,
                #[cfg(test)]
                hooks,
            };
            let (owner, text) = Owner::open(&mut work, conversation_id, own)?;
            let opened = OpenedDraft {
                ticket: owner.ticket,
                text: String::from_utf8_lossy(&text.unwrap_or_default()).into_owned(),
                send_id: owner.send_id,
            };
            state.owners.insert(conversation_id, owner);
            Ok(Some(opened))
        });
        opened.await?.ok_or(CoreError::NotSignedIn)
    }

    /// Keeps `text` as typed in place of the version saved before; blank text removes it.
    /// While a send has no answer, nothing is written ([`DraftSaveOutcome::SendUnanswered`]).
    ///
    /// `leaving`: the last save before the chat is left. The chat list is told once it is
    /// over, also if this text could not be kept: an earlier save was not announced.
    pub async fn save_draft(
        &self,
        conversation_id: ConversationId,
        ticket: DraftTicket,
        text: String,
        leaving: bool,
    ) -> Result<DraftSaveOutcome, CoreError> {
        let saved = self
            .draft_command(conversation_id, ticket, move |owner, work| {
                owner.save(work, conversation_id, text)
            })
            .await
            .map(|done| done.unwrap_or_else(DraftSaveOutcome::Refused));
        if leaving && !matches!(saved, Ok(DraftSaveOutcome::Refused(_))) {
            let _ = self.changes.send(ChatChange::ConversationsChanged);
        }
        saved
    }

    /// Queues the trimmed `text` as a message and removes the save it was made from, in one
    /// transaction. `text` is passed as typed: this is the only place that trims it.
    ///
    /// `send_id` is the id the last answer named. After [`DraftSendOutcome::Unknown`], or
    /// when no answer came, pass the same text and the same id again before anything else,
    /// also with the ticket of a new `open_draft`. The message is then stored at most once
    /// (ADR-006).
    ///
    /// Blank or too long text is `InvalidInput`; nothing was done.
    pub async fn send_draft(
        &self,
        conversation_id: ConversationId,
        ticket: DraftTicket,
        send_id: ClientMessageId,
        text: String,
    ) -> Result<DraftSendOutcome, CoreError> {
        let body = message_text(&text);
        if body.is_empty() || body.len() > MAX_BODY_BYTES {
            return Err(CoreError::InvalidInput);
        }
        let send = pending_send(send_id, conversation_id, body.to_owned())?;
        let own = self.self_user_id;
        let sent = self
            .draft_command(conversation_id, ticket, move |owner, work| {
                Ok(owner.send(work, &send, own))
            })
            .await;
        let outcome = match sent {
            Ok(done) => done.unwrap_or_else(DraftSendOutcome::Refused),
            // The store thread gave no answer, so the write may have happened.
            Err(_) => DraftSendOutcome::Unknown,
        };
        if matches!(outcome, DraftSendOutcome::Sent { .. }) {
            self.announce_queued(conversation_id);
        }
        Ok(outcome)
    }

    /// The session whose drafts the chat list may show; none once its sign-out has begun. Ask
    /// on the store thread: a read can wait longer than the session lives.
    pub(super) fn shown_drafts(
        &self,
    ) -> impl FnOnce() -> Option<SessionId> + Send + use<A, B> + 'static {
        let account = self.account.clone();
        let session = self.drafts.as_ref().map(|drafts| drafts.session);
        move || {
            session
                .filter(|session| account.may_begin(*session))
                .map(|session| session.identity.session_id)
        }
    }

    /// Runs one command of the owner that `ticket` names, after all commands before it.
    async fn draft_command<T: Send + 'static>(
        &self,
        conversation_id: ConversationId,
        ticket: DraftTicket,
        command: impl FnOnce(&mut Owner, &mut Work<'_>) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<Result<T, DraftRefused>, CoreError> {
        let Some(drafts) = &self.drafts else {
            return Ok(Err(DraftRefused::SessionEnded));
        };
        let session = drafts.session;
        // Moved into the store thread: dropping this future must not let the next one pass.
        let mut state: OwnedMutexGuard<State> = drafts.state.clone().lock_owned().await;
        let account = self.account.clone();
        #[cfg(test)]
        let hooks = self.store.hooks.clone();
        self.store
            .run(move |store| {
                let owner = match state.owner(&account, session, ticket, conversation_id) {
                    Ok(owner) => owner,
                    Err(refused) => return Ok(Err(refused)),
                };
                let mut work = Work {
                    store,
                    session_id: session.identity.session_id,
                    #[cfg(test)]
                    hooks,
                };
                command(owner, &mut work).map(Ok)
            })
            .await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests;

//! Unsent text: exactly one owner per chat opens, saves and sends it (ADR-061).
//!
//! Every command holds the draft lock until its work on the store is over, also when its
//! caller is gone, so commands run strictly in the order in which they asked for it.
//!
//! Lock order: draft lock, then `opening` (only to repeat a failed clean-up), then the
//! store. Whoever holds one of them waits for nothing but the disk, never for the chat
//! runtime, the session or the network. A sign-out holds the session and waits for
//! `opening` at most, so the two can't wait for each other.

use super::{ChatService, message_text, pending_send, ports::ChatApi, sync_driver::ChatChange};
use crate::{AccountApi, AccountService, CoreError, account::session::SessionStamp};
use relay_domain::{
    ClientMessageId, ConversationId, IdGenerator, SessionId, UserId, UuidV7Generator,
};
use relay_protocol::limits::MAX_BODY_BYTES;
use relay_storage::{Draft, DraftSaved, DraftSent, PendingSend, StorageError, Store};
use std::{
    collections::HashMap,
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::{Mutex, OwnedMutexGuard};

/// Process-wide, so that no later store can take an old ticket for one of its own.
static NEXT_TICKET: AtomicU64 = AtomicU64::new(1);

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

/// The unsent text of one session. A service without it refuses every draft command.
pub(crate) struct Drafts {
    session: SessionStamp,
    /// Held while the clean-up is repeated, because a sign-out writes its mark under it.
    opening: Arc<Mutex<()>>,
    state: Arc<Mutex<State>>,
}

impl Drafts {
    /// `begun`: whether [`Store::begin_session`] has succeeded for this session.
    pub(crate) fn new(session: SessionStamp, opening: Arc<Mutex<()>>, begun: bool) -> Self {
        Self {
            session,
            opening,
            state: Arc::new(Mutex::new(State {
                begun,
                owners: HashMap::new(),
            })),
        }
    }
}

struct State {
    begun: bool,
    owners: HashMap<ConversationId, Owner>,
}

impl State {
    /// Asked on the store thread directly before the work: a command can wait longer than
    /// its session lives.
    fn owner<B: AccountApi>(
        &mut self,
        account: &AccountService<B>,
        session: SessionStamp,
        ticket: DraftTicket,
        conversation_id: ConversationId,
    ) -> Result<&mut Owner, DraftRefused> {
        if !account.may_begin(session) {
            // The same session restored again has another store, which knows no owner yet.
            let restored = account
                .session_snapshot()
                .active()
                .is_some_and(|now| now != session && now.identity == session.identity);
            return Err(if restored {
                DraftRefused::NotOpen
            } else {
                DraftRefused::SessionEnded
            });
        }
        match self.owners.get_mut(&conversation_id) {
            None => Err(DraftRefused::NotOpen),
            Some(owner) if owner.ticket != ticket => Err(DraftRefused::Replaced),
            Some(owner) => Ok(owner),
        }
    }
}

struct Owner {
    ticket: DraftTicket,
    /// The id of the stored draft and of the next save.
    send_id: ClientMessageId,
    last_save: LastSave,
    /// Whether nobody could tell the result of the last send. Until its repeat has an answer
    /// nothing is saved, so the stored draft stays the one that send was made from.
    unanswered: bool,
}

/// The stored text; `None` when nothing is stored.
type SavedText = Option<Vec<u8>>;

enum LastSave {
    Completed(SavedText),
    /// It failed, so the stored draft has to be read before the next send.
    Unknown,
}

/// What every command works on.
struct Work<'a> {
    store: &'a mut Store,
    session_id: SessionId,
    #[cfg(test)]
    hooks: super::store::StoreHooks,
}

impl Work<'_> {
    #[cfg(test)]
    fn at(&mut self, point: super::store::StorePoint) -> Result<(), StorageError> {
        self.hooks.at(point, self.store)
    }
}

impl Owner {
    /// Takes over what is stored, and first of all saves it under the present id.
    fn adopt(
        &mut self,
        work: &mut Work<'_>,
        conversation_id: ConversationId,
    ) -> Result<SavedText, StorageError> {
        self.last_save = LastSave::Unknown;
        #[cfg(test)]
        work.at(super::store::StorePoint::ReadDraft)?;
        let mut found = work.store.draft(conversation_id, work.session_id)?;
        if let Some(draft) = &mut found
            && draft.send_id != self.send_id
        {
            draft.send_id = self.send_id;
            #[cfg(test)]
            work.at(super::store::StorePoint::NewId)?;
            if work.store.save_draft(draft)? != DraftSaved::Stored {
                return Err(StorageError::Database);
            }
        }
        let text = found.map(|draft| draft.body);
        self.last_save = LastSave::Completed(text.clone());
        Ok(text)
    }

    fn save(
        &mut self,
        work: &mut Work<'_>,
        conversation_id: ConversationId,
        text: String,
    ) -> Result<DraftSaveOutcome, StorageError> {
        if self.unanswered {
            return Ok(DraftSaveOutcome::SendUnanswered);
        }
        let before = std::mem::replace(&mut self.last_save, LastSave::Unknown);
        #[cfg(test)]
        work.at(super::store::StorePoint::BeforeWrite)?;
        let stored = if message_text(&text).is_empty() {
            work.store.delete_draft(conversation_id, work.session_id)?;
            None
        } else {
            let draft = Draft {
                conversation_id,
                session_id: work.session_id,
                body: text.into_bytes(),
                send_id: self.send_id,
            };
            let refused = match work.store.save_draft(&draft)? {
                DraftSaved::Stored => None,
                DraftSaved::TooLong => Some(DraftSaveOutcome::TooLong),
                DraftSaved::SessionEnded => {
                    Some(DraftSaveOutcome::Refused(DraftRefused::SessionEnded))
                }
            };
            if let Some(refused) = refused {
                self.last_save = before;
                return Ok(refused);
            }
            Some(draft.body)
        };
        #[cfg(test)]
        work.at(super::store::StorePoint::AfterWrite)?;
        self.last_save = LastSave::Completed(stored);
        Ok(DraftSaveOutcome::Saved)
    }

    fn queue(
        &mut self,
        work: &mut Work<'_>,
        send: &PendingSend,
        own: UserId,
    ) -> Result<DraftSent, StorageError> {
        // The text of the last completed save, which this send is made from.
        let saved = match &self.last_save {
            LastSave::Completed(saved) => saved.clone(),
            LastSave::Unknown => self.adopt(work, send.conversation_id)?,
        };
        #[cfg(test)]
        work.at(super::store::StorePoint::BeforeWrite)?;
        let sent = work
            .store
            .queue_draft(work.session_id, send, saved.as_deref(), own);
        #[cfg(test)]
        work.at(super::store::StorePoint::AfterWrite)?;
        sent
    }

    fn send(&mut self, work: &mut Work<'_>, send: &PendingSend, own: UserId) -> DraftSendOutcome {
        self.unanswered = true;
        let same_message = match self.queue(work, send, own) {
            Ok(DraftSent::Queued { .. } | DraftSent::AlreadySent { .. }) => Some(true),
            Ok(DraftSent::IdTaken) => Some(false),
            Ok(DraftSent::SessionEnded) => {
                return DraftSendOutcome::Refused(DraftRefused::SessionEnded);
            }
            // The error can come after the commit, so ask whether the message is there.
            Err(_) => match look_up(work, send, own) {
                Ok(found) => found,
                Err(_) => return DraftSendOutcome::Unknown,
            },
        };
        self.unanswered = false;
        if same_message.is_none() {
            return DraftSendOutcome::NotSent {
                send_id: self.send_id,
            };
        }
        // A used id never names another text. If the user sends an older one again, the
        // present id is still unused.
        if self.send_id == send.client_message_id {
            self.send_id = new_send_id();
        }
        // If this fails, the last save counts as unknown, and the next send does it first.
        let left = self.adopt(work, send.conversation_id);
        if same_message == Some(true) {
            DraftSendOutcome::Sent {
                next_id: self.send_id,
                draft_kept: !matches!(left, Ok(None)),
            }
        } else {
            DraftSendOutcome::NotSent {
                send_id: self.send_id,
            }
        }
    }
}

fn look_up(
    work: &mut Work<'_>,
    send: &PendingSend,
    own: UserId,
) -> Result<Option<bool>, StorageError> {
    #[cfg(test)]
    work.at(super::store::StorePoint::Lookup)?;
    work.store.own_send(
        send.client_message_id,
        send.conversation_id,
        &send.body,
        own,
    )
}

fn new_send_id() -> ClientMessageId {
    ClientMessageId(UuidV7Generator.new_id())
}

impl<A: ChatApi, B: AccountApi> ChatService<A, B> {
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
        let hooks = self.hooks.clone();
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
            let send_id = match work.store.draft(conversation_id, session_id)? {
                Some(d)
                    if work
                        .store
                        .own_send(d.send_id, conversation_id, &d.body, own)?
                        .is_none() =>
                {
                    d.send_id
                }
                _ => new_send_id(),
            };
            let mut owner = Owner {
                ticket: DraftTicket(NEXT_TICKET.fetch_add(1, Ordering::Relaxed)),
                send_id,
                last_save: LastSave::Unknown,
                unanswered: false,
            };
            let text = owner.adopt(&mut work, conversation_id)?.unwrap_or_default();
            let opened = OpenedDraft {
                ticket: owner.ticket,
                text: String::from_utf8_lossy(&text).into_owned(),
                send_id,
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
        let hooks = self.hooks.clone();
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

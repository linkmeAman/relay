//! The owner of one chat's unsent text and what it does to the store (ADR-061). It lives
//! inside the draft lock and works on the store thread.

use super::{DraftRefused, DraftSaveOutcome, DraftSendOutcome, DraftTicket};
#[cfg(test)]
use crate::chat::store::{StoreHooks, StorePoint};
use crate::{AccountApi, AccountService, account::session::SessionStamp, chat::message_text};
use relay_domain::{
    ClientMessageId, ConversationId, IdGenerator, SessionId, UserId, UuidV7Generator,
};
use relay_storage::{Draft, DraftSaved, DraftSent, PendingSend, StorageError, Store};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::Mutex;

/// Process-wide, so that no later store can take an old ticket for one of its own.
static NEXT_TICKET: AtomicU64 = AtomicU64::new(1);

/// The unsent text of one session. A service without it refuses every draft command.
pub(crate) struct Drafts {
    pub(in crate::chat) session: SessionStamp,
    /// Held while the clean-up is repeated, because a sign-out writes its mark under it.
    pub(super) opening: Arc<Mutex<()>>,
    pub(super) state: Arc<Mutex<State>>,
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

pub(super) struct State {
    pub(super) begun: bool,
    pub(super) owners: HashMap<ConversationId, Owner>,
}

impl State {
    /// Asked on the store thread directly before the work: a command can wait longer than
    /// its session lives.
    pub(super) fn owner<B: AccountApi>(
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

pub(super) struct Owner {
    pub(super) ticket: DraftTicket,
    /// The id of the stored draft and of the next save.
    pub(super) send_id: ClientMessageId,
    last_save: LastSave,
    /// Whether nobody could tell the result of the last send. Until its repeat has an answer
    /// nothing is saved, so the stored draft stays the one that send was made from.
    unanswered: bool,
}

/// The stored text; `None` when nothing is stored.
pub(super) type SavedText = Option<Vec<u8>>;

enum LastSave {
    Completed(SavedText),
    /// It failed, so the stored draft has to be read before the next send.
    Unknown,
}

/// What every command works on.
pub(super) struct Work<'a> {
    pub(super) store: &'a mut Store,
    pub(super) session_id: SessionId,
    #[cfg(test)]
    pub(super) hooks: StoreHooks,
}

impl Work<'_> {
    #[cfg(test)]
    fn at(&mut self, point: StorePoint) -> Result<(), StorageError> {
        self.hooks.at(point, self.store)
    }
}

impl Owner {
    /// A new owner of the stored draft, with its text. If the id of that draft was already
    /// sent, the text was kept on purpose: it gets a new id.
    pub(super) fn open(
        work: &mut Work<'_>,
        conversation_id: ConversationId,
        own: UserId,
    ) -> Result<(Self, SavedText), StorageError> {
        let used = |d: &Draft, store: &Store| {
            let sent = store.own_send(d.send_id, conversation_id, &d.body, own)?;
            Ok::<_, StorageError>(sent.is_some())
        };
        let send_id = match work.store.draft(conversation_id, work.session_id)? {
            Some(draft) if !used(&draft, work.store)? => draft.send_id,
            _ => new_send_id(),
        };
        let mut owner = Self {
            ticket: DraftTicket(NEXT_TICKET.fetch_add(1, Ordering::Relaxed)),
            send_id,
            last_save: LastSave::Unknown,
            unanswered: false,
        };
        let text = owner.adopt(work, conversation_id)?;
        Ok((owner, text))
    }

    /// Takes over what is stored, and first of all saves it under the present id.
    fn adopt(
        &mut self,
        work: &mut Work<'_>,
        conversation_id: ConversationId,
    ) -> Result<SavedText, StorageError> {
        self.last_save = LastSave::Unknown;
        #[cfg(test)]
        work.at(StorePoint::ReadDraft)?;
        let mut found = work.store.draft(conversation_id, work.session_id)?;
        if let Some(draft) = &mut found
            && draft.send_id != self.send_id
        {
            draft.send_id = self.send_id;
            #[cfg(test)]
            work.at(StorePoint::NewId)?;
            if work.store.save_draft(draft)? != DraftSaved::Stored {
                return Err(StorageError::Database);
            }
        }
        let text = found.map(|draft| draft.body);
        self.last_save = LastSave::Completed(text.clone());
        Ok(text)
    }

    pub(super) fn save(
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
        work.at(StorePoint::BeforeWrite)?;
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
        work.at(StorePoint::AfterWrite)?;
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
        work.at(StorePoint::BeforeWrite)?;
        let sent = work
            .store
            .queue_draft(work.session_id, send, saved.as_deref(), own);
        #[cfg(test)]
        work.at(StorePoint::AfterWrite)?;
        sent
    }

    pub(super) fn send(
        &mut self,
        work: &mut Work<'_>,
        send: &PendingSend,
        own: UserId,
    ) -> DraftSendOutcome {
        self.unanswered = true;
        let same_message = match self.queue(work, send, own) {
            Ok(DraftSent::Queued | DraftSent::AlreadySent) => Some(true),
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
    work.at(StorePoint::Lookup)?;
    work.store.own_send(
        send.client_message_id,
        send.conversation_id,
        &send.body,
        own,
    )
}

pub(super) fn new_send_id() -> ClientMessageId {
    ClientMessageId(UuidV7Generator.new_id())
}

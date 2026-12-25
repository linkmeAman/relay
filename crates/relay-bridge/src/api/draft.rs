//! A chat's unsent text for its one owner in the app (ADR-061). The rules live in
//! relay-core; no error and no `Debug` output here holds the text (`SEC-001`).
#![forbid(unsafe_code)]
use super::{
    BridgeError,
    chat::{SignedInChat, signed_in_chat},
    guard_async,
};
use flutter_rust_bridge::frb;
use relay_core::{CoreError, DraftRefused, DraftSaveOutcome, DraftSendOutcome, DraftTicket};
use std::fmt;

/// Answer of [`draft_open`]. `Debug` leaves the text out (`SEC-001`).
pub struct OpenedDraft {
    /// Names the owner; goes with every later save and send.
    pub ticket: u64,
    /// The stored text exactly as typed; empty when there is none.
    pub text: String,
    /// The id for every attempt to send this text, until an answer names another one.
    pub send_id: String,
}

impl fmt::Debug for OpenedDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenedDraft")
            .field("ticket", &self.ticket)
            .field("send_id", &self.send_id)
            .finish_non_exhaustive()
    }
}

/// Answer of [`draft_save`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftSaveResult {
    /// The text is stored, or removed if it was blank.
    Saved,
    /// Too long to be kept; the version saved before stays.
    TooLong,
    /// Nothing was written, because the last send has no answer yet. Repeat it first.
    SendUnanswered,
    /// The engine knows no owner of this chat: open again and keep the text in the box.
    NotOpen,
    /// Another owner has opened this chat since. Stop.
    Replaced,
    /// The session has signed out. Never repeat.
    SessionEnded,
}

/// What a [`DraftSendResult`] says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftSendKind {
    /// The message is stored, now or by an earlier attempt.
    Sent,
    /// The message is surely not stored and the text stays.
    NotSent,
    /// The engine can't tell. It writes no save until the same text was sent again with
    /// the same id.
    Unknown,
    /// This call did nothing: it failed before the engine's owner of the text heard of
    /// it. What an earlier attempt left open stays open.
    NotReached,
    /// Blank or too long to be sent; nothing was done.
    NotAccepted,
    /// The engine knows no owner of this chat; nothing was done.
    NotOpen,
    /// Another owner has opened this chat since; nothing was done.
    Replaced,
    /// The session has signed out; nothing was done. Never repeat.
    SessionEnded,
}

/// Answer of [`draft_send`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftSendResult {
    /// What happened.
    pub kind: DraftSendKind,
    /// The id for the next attempt or text; only with `Sent` and `NotSent`.
    pub send_id: Option<String>,
    /// Only with `Sent`: a saved text that is not the one sent is still stored.
    pub draft_kept: bool,
}

impl From<DraftSaveOutcome> for DraftSaveResult {
    fn from(outcome: DraftSaveOutcome) -> Self {
        match outcome {
            DraftSaveOutcome::Saved => Self::Saved,
            DraftSaveOutcome::TooLong => Self::TooLong,
            DraftSaveOutcome::SendUnanswered => Self::SendUnanswered,
            DraftSaveOutcome::Refused(DraftRefused::NotOpen) => Self::NotOpen,
            DraftSaveOutcome::Refused(DraftRefused::Replaced) => Self::Replaced,
            DraftSaveOutcome::Refused(DraftRefused::SessionEnded) => Self::SessionEnded,
        }
    }
}

impl From<DraftSendKind> for DraftSendResult {
    fn from(kind: DraftSendKind) -> Self {
        Self {
            kind,
            send_id: None,
            draft_kept: false,
        }
    }
}

impl From<DraftSendOutcome> for DraftSendResult {
    fn from(outcome: DraftSendOutcome) -> Self {
        match outcome {
            DraftSendOutcome::Sent {
                next_id,
                draft_kept,
            } => Self {
                kind: DraftSendKind::Sent,
                send_id: Some(next_id.to_string()),
                draft_kept,
            },
            DraftSendOutcome::NotSent { send_id } => Self {
                kind: DraftSendKind::NotSent,
                send_id: Some(send_id.to_string()),
                draft_kept: false,
            },
            DraftSendOutcome::Unknown => DraftSendKind::Unknown.into(),
            DraftSendOutcome::Refused(DraftRefused::NotOpen) => DraftSendKind::NotOpen.into(),
            DraftSendOutcome::Refused(DraftRefused::Replaced) => DraftSendKind::Replaced.into(),
            DraftSendOutcome::Refused(DraftRefused::SessionEnded) => {
                DraftSendKind::SessionEnded.into()
            }
        }
    }
}

// Unlike other chat commands these let an account switch pass once they have the service,
// so a save that hangs on the disk can't hold up a sign-out. They need no longer
// protection: they never use the account's credentials, the service belongs to one session,
// and the engine checks that session and the ticket directly before it touches the store.
#[frb(ignore)]
async fn draft_chat() -> Result<SignedInChat, CoreError> {
    let _fetching = super::ACCOUNT_SWITCH.read().await;
    signed_in_chat().await
}

/// Make the caller the only owner of this chat's unsent text and hand it the text. It waits
/// for the commands before it. An error leaves the owner before it in place.
pub async fn draft_open(conversation_id: String) -> Result<OpenedDraft, BridgeError> {
    guard_async(async {
        let id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let SignedInChat {
            chat,
            account,
            stamp,
        } = draft_chat().await?;
        let opened = chat.open_draft(id).await;
        // The text of a session that ended meanwhile is not handed out.
        if account.active_stamp().await.ok() != Some(stamp) {
            return Err(CoreError::NotSignedIn.into());
        }
        let opened = opened?;
        Ok(OpenedDraft {
            ticket: opened.ticket.0,
            text: opened.text,
            send_id: opened.send_id.to_string(),
        })
    })
    .await
}

/// Keep `text` as typed in place of the version saved before; blank text removes it.
/// `leaving` marks the last save before the chat is left, which the chat list hears of.
/// After an error nobody knows whether the text is stored.
pub async fn draft_save(
    conversation_id: String,
    ticket: u64,
    text: String,
    leaving: bool,
) -> Result<DraftSaveResult, BridgeError> {
    guard_async(async {
        let id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let chat = draft_chat().await?.chat;
        let saved = chat
            .save_draft(id, DraftTicket(ticket), text, leaving)
            .await?;
        Ok(saved.into())
    })
    .await
}

/// Queue the trimmed `text` as a message and remove the save it was made from. Pass the text
/// as typed.
///
/// Every certain answer is a [`DraftSendKind`]. `chat_not_configured` means that nothing was
/// done and the call may be repeated after [`super::chat::chat_configure`]. Any other error is
/// no answer: the engine stopped or failed while the send may already have been under way.
/// Then save nothing, and first repeat the same text with the same id.
pub async fn draft_send(
    conversation_id: String,
    ticket: u64,
    send_id: String,
    text: String,
) -> Result<DraftSendResult, BridgeError> {
    guard_async(async {
        let id = conversation_id
            .parse()
            .map_err(|_| CoreError::InvalidInput)?;
        let send_id = send_id.parse().map_err(|_| CoreError::InvalidInput)?;
        let chat = match draft_chat().await {
            Ok(found) => found.chat,
            Err(CoreError::ChatNotConfigured) => return Err(CoreError::ChatNotConfigured.into()),
            Err(_) => return Ok(DraftSendKind::NotReached.into()),
        };
        // From here on an error must not claim that nothing was done.
        match chat
            .send_draft(id, DraftTicket(ticket), send_id, text)
            .await
        {
            Ok(outcome) => Ok(outcome.into()),
            Err(CoreError::InvalidInput) => Ok(DraftSendKind::NotAccepted.into()),
            Err(error) => Err(error.into()),
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "00000000-0000-0000-0000-000000000001";

    #[test]
    fn save_mapping_covers_every_outcome() {
        for (outcome, result) in [
            (DraftSaveOutcome::Saved, DraftSaveResult::Saved),
            (DraftSaveOutcome::TooLong, DraftSaveResult::TooLong),
            (
                DraftSaveOutcome::SendUnanswered,
                DraftSaveResult::SendUnanswered,
            ),
            (
                DraftSaveOutcome::Refused(DraftRefused::NotOpen),
                DraftSaveResult::NotOpen,
            ),
            (
                DraftSaveOutcome::Refused(DraftRefused::Replaced),
                DraftSaveResult::Replaced,
            ),
            (
                DraftSaveOutcome::Refused(DraftRefused::SessionEnded),
                DraftSaveResult::SessionEnded,
            ),
        ] {
            assert_eq!(DraftSaveResult::from(outcome), result);
        }
    }

    #[test]
    fn send_mapping_covers_every_outcome() -> Result<(), Box<dyn std::error::Error>> {
        for draft_kept in [false, true] {
            let sent = DraftSendOutcome::Sent {
                next_id: ID.parse()?,
                draft_kept,
            };
            let expected = DraftSendResult {
                kind: DraftSendKind::Sent,
                send_id: Some(ID.into()),
                draft_kept,
            };
            assert_eq!(DraftSendResult::from(sent), expected);
        }
        let not_sent = DraftSendOutcome::NotSent {
            send_id: ID.parse()?,
        };
        let expected = DraftSendResult {
            kind: DraftSendKind::NotSent,
            send_id: Some(ID.into()),
            draft_kept: false,
        };
        assert_eq!(DraftSendResult::from(not_sent), expected);
        for (outcome, kind) in [
            (DraftSendOutcome::Unknown, DraftSendKind::Unknown),
            (
                DraftSendOutcome::Refused(DraftRefused::NotOpen),
                DraftSendKind::NotOpen,
            ),
            (
                DraftSendOutcome::Refused(DraftRefused::Replaced),
                DraftSendKind::Replaced,
            ),
            (
                DraftSendOutcome::Refused(DraftRefused::SessionEnded),
                DraftSendKind::SessionEnded,
            ),
        ] {
            let result = DraftSendResult::from(outcome);
            assert_eq!(
                (result.kind, result.send_id, result.draft_kept),
                (kind, None, false)
            );
        }
        Ok(())
    }
}

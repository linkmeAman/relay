//! Client account orchestration and the process runtime.
#![warn(missing_docs)]
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate self as relay_core;

/// Account use cases, transport port, and memory-only session management.
pub mod account;
/// Campfire puzzle rules.
pub mod campfire;
/// Shared message cards.
pub mod cards;
pub mod chat;
mod chat_runtime;
mod error;
/// Daily fireside questions.
pub mod questions;
mod runtime;
/// Memes membership, offline deck and answer synchronization.
pub mod taste;

pub use account::{
    AccountService, DeletionOutcome,
    network::NetworkAccountApi,
    ports::AccountApi,
    session::{SessionEvent, SessionIdentity, StoredSession},
};
pub use chat::{
    ChatService, Me,
    drafts::{DraftRefused, DraftSaveOutcome, DraftSendOutcome, DraftTicket, OpenedDraft},
    network::NetworkChatApi,
    ports::ChatApi,
    store::StoreHandle,
};
pub use chat_runtime::{
    ConfirmedMessage, ConversationOverview, ConversationRow, OpenOutcome, PendingSend,
    PendingStatus, PreviewKind, PreviewState, ReceiptCursors, ReportedCursors,
};
pub use error::CoreError;
pub use relay_domain::{DeviceId, SequenceNumber, SessionId, UserId};
/// Update announcement checks without an engine or session.
pub use relay_network::update;
pub use relay_protocol::http;
pub use relay_protocol::http::HttpErrorCode;
pub use runtime::{EngineConfig, EngineRuntime, EngineState, ShutdownStatus};

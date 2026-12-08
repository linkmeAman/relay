//! Conversation ownership and application service.
mod error;
mod model;
mod ports;
mod service;

pub use error::{ConversationsError, CreateDirectError};
pub use model::{Conversation, ConversationKind, ConversationSummary, DirectKey};
pub use ports::ConversationRepository;
pub use service::ConversationsService;

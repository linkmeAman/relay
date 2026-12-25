//! Conversation ownership and application service.
mod error;
mod model;
mod ports;
mod service;

pub use error::{ConversationsError, CreateDirectError};
pub use model::{Conversation, ConversationKind, ConversationSummary, DirectKey};
pub use ports::ConversationRepository;
pub use service::ConversationsService;

/// ADR-027 HTTP application boundary and bounded activity cursor.
pub use model::{ConversationCursor, ConversationPage};
pub use ports::{
    AdvancingMember, ContactStop, ContactStopReason, ContactStopRepository, ConversationApi,
    ConversationDeliveryRepository, ConversationListing, ConversationReadRepository,
};
pub use service::ConversationHttpService;

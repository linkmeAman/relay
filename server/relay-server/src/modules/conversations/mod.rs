//! Conversation ownership and application service.
mod contact_stops;
mod error;
mod model;
mod ports;
mod reports;
mod retention;
mod service;

pub use contact_stops::ContactStopsService;
pub use error::{ConversationsError, CreateDirectError};
pub use model::{Conversation, ConversationKind, ConversationSummary, DirectKey};
pub use ports::CleanupConversations;
pub use ports::ConversationRepository;
pub use reports::{ChatReport, ChatReportAdmin, ChatReportsRepository};
pub use retention::{ChatReportCleanup, ChatReportPruner};
pub use service::ConversationsService;

/// ADR-027 HTTP application boundary and bounded activity cursor.
pub use model::{
    BlockedPeoplePage, BlockedPerson, BlockedPersonCursor, ConversationCursor, ConversationPage,
};
pub use ports::{
    AdvancingMember, BlockedPeopleReader, ContactStop, ContactStopReason, ContactStopRemoval,
    ContactStopRepository, ConversationApi, ConversationDeliveryRepository, ConversationListing,
    ConversationReadRepository, ReceiptPositions,
};
pub use service::ConversationHttpService;

pub use ports::RemainingNotices;

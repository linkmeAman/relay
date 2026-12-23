//! Receipts module public facade (ARC-019, ARC-020, ADR-016, ADR-053).

mod error;
mod model;
mod ports;
mod service;

pub use error::ReceiptsError;
pub use model::{
    AckOutcome, DeliveryCandidateSnapshot, DeliveryReceiptTarget, DeliveryRecomputeSnapshot,
    PeerMessageRef, ReadOutcome,
};
pub use ports::{DeliverySnapshotRepository, ReceiptsPorts};
pub use service::ReceiptsService;

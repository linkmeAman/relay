mod error;
mod model;
mod ports;
mod service;

pub use error::TasteError;
pub use model::{AdultAnswer, CONSENT_VERSION, JoinOutcome, Membership, Profile};
pub use ports::{TasteReader, TasteWriter};
pub use service::TasteService;

//! Message persistence types and repository contract.
mod error;
mod model;
mod ports;

pub use error::{InsertMessageError, MessagingError};
pub use model::{ContentType, HistoryPage, MessageBody, NewMessage, StoredMessage};
pub use ports::MessageRepository;

#[cfg(test)]
mod service;

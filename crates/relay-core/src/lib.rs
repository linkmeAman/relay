//! Client account orchestration and the process runtime.
#![forbid(unsafe_code)]

/// Account use cases, transport port, and memory-only session management.
pub mod account;
pub mod chat;
mod error;
mod runtime;

pub use account::{
    AccountService,
    network::NetworkAccountApi,
    ports::AccountApi,
    session::{SessionEvent, SessionIdentity, StoredSession},
};
pub use chat::{ChatService, network::NetworkChatApi, ports::ChatApi, store::StoreHandle};
pub use error::CoreError;
pub use relay_domain::{DeviceId, SessionId, UserId};
pub use relay_protocol::http;
pub use relay_protocol::http::HttpErrorCode;
pub use runtime::{EngineConfig, EngineRuntime, EngineState};

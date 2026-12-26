//! Domain modules with public facades (ARC-019, ARC-020). Tasks append `pub mod <module>;`.
pub mod auth;
pub mod deletion;
pub mod devices;
pub mod uow;
pub mod users;

pub mod conversations;
pub mod messaging;
pub mod receipts;
pub mod sync;

pub mod taste;

//! Infrastructure adapters implementing module ports (ARC-021). Tasks append `pub mod <adapter>;`.
pub mod email;
pub mod postgres;

pub mod outbox;

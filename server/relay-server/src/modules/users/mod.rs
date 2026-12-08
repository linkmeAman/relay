//! Users domain module facade (ARC-019, ARC-020).

mod error;
mod model;

pub use error::UsersError;
pub use model::{Email, Handle, Password};

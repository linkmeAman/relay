//! Users domain module facade (ARC-019, ARC-020).

mod error;
mod model;
mod ports;
mod service;

pub use error::UsersError;
pub use model::{Email, Handle, Password};
pub use ports::CleanupUsers;
pub use ports::{
    ClaimHandleOutcome, CreateUserOutcome, LockedUser, NewUser, UserDeletionRepository, UserLookup,
    UserProfile, UserRecord, UserRepository,
};
pub use service::UserService;

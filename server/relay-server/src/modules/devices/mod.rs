//! Devices module public facade (ARC-019, ARC-020).

mod error;
mod model;

pub use error::DevicesError;
pub use model::{DeviceName, Platform, ensure_below_device_limit};

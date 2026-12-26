//! Devices module public facade (ARC-019, ARC-020).

mod error;
mod model;
mod ports;
mod service;

pub use error::DevicesError;
pub use model::{DeviceName, InactiveCause, Platform, ensure_below_device_limit};
pub use ports::{
    DeviceAckRepository, DeviceAckState, DeviceAuthorizationReader, DeviceDeletionRepository,
    DeviceRepository, DeviceRow, DeviceSessionRevoker, NewDevice, RemovalDevices,
};
pub use service::{DeviceService, DeviceView};

pub use ports::RemainingDevices;

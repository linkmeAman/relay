//! WebSocket transport and reconnect policy (`ADR-017`, `CE-040`..`CE-046`).

pub mod reconnect;

pub use reconnect::{
    RECONNECT_BASE_DELAY, RECONNECT_FACTOR, RECONNECT_HEALTHY_RESET, RECONNECT_MAX_DELAY,
    ReconnectSchedule, Reconnector,
};

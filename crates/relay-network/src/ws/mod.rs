//! WebSocket transport and reconnect policy (`ADR-017`, `CE-040`..`CE-046`).

pub mod client;
pub mod reconnect;

pub use client::{
    DEAD_CONNECTION_TIMEOUT, HEARTBEAT_INTERVAL, MAX_BODY_BYTES, MAX_FRAME_BYTES,
    OUTBOUND_BUFFER_FRAMES, ServerFrame, WsClient, WsError, WsReceiver, WsSender, WsTimings,
};
pub use reconnect::{
    RECONNECT_BASE_DELAY, RECONNECT_FACTOR, RECONNECT_HEALTHY_RESET, RECONNECT_MAX_DELAY,
    ReconnectSchedule, Reconnector,
};

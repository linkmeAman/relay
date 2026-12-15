use super::WsFrame;
use crate::modules::auth::SessionFamily;
use relay_domain::{DeviceId, SessionId, UserId};
use relay_protocol::limits::OUTBOUND_BUFFER_FRAMES;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Authenticated identity supplied by the caller before spawning a connection.
#[derive(Clone, Copy)]
pub struct ConnectionIdentity {
    pub user_id: UserId,
    pub device_id: DeviceId,
    pub session_id: SessionId,
    /// The refresh-token family the socket stays bound to across in-band refreshes
    /// (ADR-017); `None` only for connections that are not token-authenticated.
    pub family: Option<SessionFamily>,
}

/// Bounded outbound sender; clones share overflow and revocation signals.
#[derive(Clone)]
pub struct ConnectionHandle {
    outbound: mpsc::Sender<WsFrame>,
    pub(super) revoke: CancellationToken,
    pub(super) overflow: CancellationToken,
}

impl ConnectionHandle {
    pub(super) fn channel() -> (Self, mpsc::Receiver<WsFrame>) {
        let (outbound, receiver) = mpsc::channel(OUTBOUND_BUFFER_FRAMES);
        (
            Self {
                outbound,
                revoke: CancellationToken::new(),
                overflow: CancellationToken::new(),
            },
            receiver,
        )
    }

    /// All outbound producers use this method so saturation signals a 4008 close.
    pub fn try_send(&self, frame: WsFrame) -> Result<(), mpsc::error::TrySendError<WsFrame>> {
        let result = self.outbound.try_send(frame);
        if matches!(result, Err(mpsc::error::TrySendError::Full(_))) {
            self.overflow.cancel();
        }
        result
    }
}

type Connections = HashMap<(UserId, DeviceId), (ConnectionIdentity, ConnectionHandle)>;

/// One live connection per user/device pair; locks cover only synchronous operations.
#[derive(Clone, Default)]
pub struct ConnectionRegistry {
    connections: Arc<Mutex<Connections>>,
}

impl ConnectionRegistry {
    /// Replaces and revokes any previous connection for this user/device pair.
    pub fn register(&self, identity: ConnectionIdentity, handle: ConnectionHandle) {
        let mut connections = self
            .connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, previous)) =
            connections.insert((identity.user_id, identity.device_id), (identity, handle))
        {
            previous.revoke.cancel();
        }
    }

    /// A replaced connection must not unregister its successor on the same device.
    pub fn unregister(&self, identity: ConnectionIdentity, handle: &ConnectionHandle) {
        let mut connections = self
            .connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (identity.user_id, identity.device_id);
        if connections
            .get(&key)
            .is_some_and(|(_, current)| current.outbound.same_channel(&handle.outbound))
        {
            connections.remove(&key);
        }
    }

    /// Fans out to this user's devices without awaiting; full queues close with 4008.
    pub fn send_to_user(&self, user_id: UserId, frame: WsFrame) {
        let connections = self
            .connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for ((user, _), (_, handle)) in connections.iter() {
            if *user == user_id {
                // Full queues signal closure; closed queues have no live receiver.
                let _ = handle.try_send(frame.clone());
            }
        }
    }

    /// Signals matching live sessions to close with 4002.
    pub fn revoke_session(&self, session_id: SessionId) {
        let connections = self
            .connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (identity, handle) in connections.values() {
            if identity.session_id == session_id {
                handle.revoke.cancel();
            }
        }
    }

    /// Signals live connections bound to `family` to close with 4002, including
    /// sockets that moved to a newer session of it by in-band refresh.
    pub fn revoke_family(&self, family: SessionFamily) {
        let connections = self
            .connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (identity, handle) in connections.values() {
            if identity.family == Some(family) {
                handle.revoke.cancel();
            }
        }
    }

    /// Signals matching live devices to close with 4002.
    pub fn revoke_device(&self, device_id: DeviceId) {
        let connections = self
            .connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for ((_, device), (_, handle)) in connections.iter() {
            if *device == device_id {
                handle.revoke.cancel();
            }
        }
    }

    /// Signals all live connections of `user_id` to close with 4002.
    pub fn revoke_user(&self, user_id: UserId) {
        let connections = self
            .connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for ((user, _), (_, handle)) in connections.iter() {
            if *user == user_id {
                handle.revoke.cancel();
            }
        }
    }

    /// Returns the number of registered user/device pairs.
    pub fn len(&self) -> usize {
        self.connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// Returns whether all connections have unregistered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub(super) struct Registration {
    pub registry: ConnectionRegistry,
    pub identity: ConnectionIdentity,
    pub handle: ConnectionHandle,
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.registry.unregister(self.identity, &self.handle);
    }
}

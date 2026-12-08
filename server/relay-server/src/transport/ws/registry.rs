use super::WsFrame;
use relay_domain::{DeviceId, SessionId, UserId};
use relay_protocol::limits::OUTBOUND_BUFFER_FRAMES;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy)]
pub struct ConnectionIdentity {
    pub user_id: UserId,
    pub device_id: DeviceId,
    pub session_id: SessionId,
}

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

#[derive(Clone, Default)]
pub struct ConnectionRegistry {
    connections: Arc<Mutex<HashMap<(UserId, DeviceId), (SessionId, ConnectionHandle)>>>,
}

impl ConnectionRegistry {
    pub fn register(&self, identity: ConnectionIdentity, handle: ConnectionHandle) {
        let mut connections = self
            .connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, previous)) = connections.insert(
            (identity.user_id, identity.device_id),
            (identity.session_id, handle),
        ) {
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

    pub fn revoke_session(&self, session_id: SessionId) {
        let connections = self
            .connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (session, handle) in connections.values() {
            if *session == session_id {
                handle.revoke.cancel();
            }
        }
    }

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

    pub fn len(&self) -> usize {
        self.connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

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

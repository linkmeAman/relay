//! `SessionKicker` backed by the in-process WebSocket registry (CONTEXT §11e).

use relay_domain::{DeviceId, SessionId, UserId};

use crate::modules::auth::{SessionFamily, SessionKicker};

use super::ConnectionRegistry;

/// Closes live connections through [`ConnectionRegistry`] after a session/device/user revocation.
#[derive(Clone)]
pub struct RegistryKicker {
    registry: ConnectionRegistry,
}

impl RegistryKicker {
    pub fn new(registry: ConnectionRegistry) -> Self {
        Self { registry }
    }
}

impl SessionKicker for RegistryKicker {
    fn kick_session(&self, session_id: SessionId) {
        self.registry.revoke_session(session_id);
    }

    fn kick_family(&self, family: SessionFamily) {
        self.registry.revoke_family(family);
    }

    fn kick_device(&self, device_id: DeviceId) {
        self.registry.revoke_device(device_id);
    }

    fn kick_user(&self, user_id: UserId) {
        self.registry.revoke_user(user_id);
    }
}

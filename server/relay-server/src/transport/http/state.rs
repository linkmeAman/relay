use crate::modules::auth::{AuthPorts, AuthService};
use std::sync::Arc;

pub struct AppState<P: AuthPorts> {
    pub auth: Arc<AuthService<P>>,
}

impl<P: AuthPorts> Clone for AppState<P> {
    fn clone(&self) -> Self {
        Self {
            auth: Arc::clone(&self.auth),
        }
    }
}

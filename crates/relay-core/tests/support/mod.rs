use relay_core::{AccountApi, CoreError, DeviceId, StoredSession, http::*};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use tokio::sync::{mpsc, oneshot};

pub fn stored(refresh: &str) -> StoredSession {
    StoredSession {
        user_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
        device_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
        session_id: "00000000-0000-0000-0000-000000000003".parse().unwrap(),
        refresh_token: refresh.into(),
    }
}

/// Bounds a wait on a gate or another task, so a regression fails instead of hanging.
pub async fn within<F: std::future::IntoFuture>(what: &str, future: F) -> F::Output {
    let done = tokio::time::timeout(std::time::Duration::from_secs(10), future).await;
    assert!(done.is_ok(), "timed out waiting for {what}");
    done.unwrap()
}

pub fn other_device() -> DeviceId {
    "00000000-0000-0000-0000-000000000004".parse().unwrap()
}

pub fn login_response() -> LoginResponse {
    let session = stored("refresh-secret");
    LoginResponse {
        user_id: session.user_id,
        device_id: session.device_id,
        session_id: session.session_id,
        access_token: "access-secret".into(),
        refresh_token: session.refresh_token,
        access_expires_at: "2099-01-01T00:00:00Z".into(),
        push_enabled: false,
    }
}

#[derive(Clone, Default)]
pub struct Fake(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    deletion: Option<Result<AccountDeletionStatus, CoreError>>,
    deletion_gate: Option<RefreshGate>,
    calls: Vec<String>,
    devices: VecDeque<CoreError>,
    verify_errors: VecDeque<CoreError>,
    last_verify: Option<VerifyEmailRequest>,
    revoke: Option<CoreError>,
    refresh: Option<CoreError>,
    refresh_response: Option<RefreshResponse>,
    refresh_gate: Option<RefreshGate>,
    family: Option<Family>,
    me: VecDeque<CoreError>,
    me_gate: Option<RefreshGate>,
}

/// Server side of one single-use refresh family (ADR-017, SEC-006).
struct Family {
    valid: String,
    issued: usize,
    revoked: bool,
}

struct RefreshGate {
    accepted: mpsc::UnboundedSender<String>,
    release: oneshot::Receiver<()>,
}

impl Fake {
    pub fn gate_deletion(&self) -> (mpsc::UnboundedReceiver<String>, oneshot::Sender<()>) {
        let (accepted, accepted_rx) = mpsc::unbounded_channel();
        let (release_tx, release) = oneshot::channel();
        self.0.lock().unwrap().deletion_gate = Some(RefreshGate { accepted, release });
        (accepted_rx, release_tx)
    }
    pub fn deletion_result(&self, result: Result<AccountDeletionStatus, CoreError>) {
        self.0.lock().unwrap().deletion = Some(result);
    }
    pub fn calls(&self) -> Vec<String> {
        self.0.lock().unwrap().calls.clone()
    }
    pub fn device_errors(&self, errors: impl IntoIterator<Item = CoreError>) {
        self.0.lock().unwrap().devices.extend(errors);
    }
    pub fn verify_errors(&self, errors: impl IntoIterator<Item = CoreError>) {
        self.0.lock().unwrap().verify_errors.extend(errors);
    }
    pub fn last_verify(&self) -> Option<VerifyEmailRequest> {
        self.0.lock().unwrap().last_verify.clone()
    }
    pub fn revoke_error(&self, error: CoreError) {
        self.0.lock().unwrap().revoke = Some(error);
    }
    pub fn refresh_error(&self, error: CoreError) {
        self.0.lock().unwrap().refresh = Some(error);
    }
    pub fn me_errors(&self, errors: impl IntoIterator<Item = CoreError>) {
        self.0.lock().unwrap().me = errors.into_iter().collect();
    }
    pub fn refresh_response(&self, response: RefreshResponse) {
        self.0.lock().unwrap().refresh_response = Some(response);
    }
    /// From now on only `valid` is accepted, once: it is replaced by `R1`, `R2` and so on,
    /// and any other token revokes the family.
    #[allow(dead_code)]
    pub fn single_use(&self, valid: &str) {
        let mut state = self.0.lock().unwrap();
        let issued = state.family.as_ref().map_or(0, |family| family.issued);
        state.family = Some(Family {
            valid: valid.into(),
            issued,
            revoked: false,
        });
    }
    #[allow(dead_code)]
    pub fn family_revoked(&self) -> bool {
        self.0.lock().unwrap().family.as_ref().unwrap().revoked
    }
    /// Every refresh token presented so far, in order.
    #[allow(dead_code)]
    pub fn presented(&self) -> Vec<String> {
        let calls = self.calls();
        let tokens = calls.iter().filter_map(|c| c.strip_prefix("refresh:"));
        tokens.map(Into::into).collect()
    }
    #[allow(dead_code)]
    pub fn gate_refresh(&self) -> (mpsc::UnboundedReceiver<String>, oneshot::Sender<()>) {
        let (accepted, accepted_rx) = mpsc::unbounded_channel();
        let (release_tx, release) = oneshot::channel();
        self.0.lock().unwrap().refresh_gate = Some(RefreshGate { accepted, release });
        (accepted_rx, release_tx)
    }
    /// Holds the next `me` call until released; reports its access token.
    #[allow(dead_code)]
    pub fn gate_me(&self) -> (mpsc::UnboundedReceiver<String>, oneshot::Sender<()>) {
        let (accepted, accepted_rx) = mpsc::unbounded_channel();
        let (release_tx, release) = oneshot::channel();
        self.0.lock().unwrap().me_gate = Some(RefreshGate { accepted, release });
        (accepted_rx, release_tx)
    }
    fn record(&self, call: impl Into<String>) {
        self.0.lock().unwrap().calls.push(call.into());
    }
}

impl AccountApi for Fake {
    async fn delete_account(
        &self,
        access: String,
        _: AccountDeletionRequest,
    ) -> Result<AccountDeletionStatus, CoreError> {
        self.record("delete_account");
        let gate = self.0.lock().unwrap().deletion_gate.take();
        if let Some(gate) = gate {
            let _ = gate.accepted.send(access);
            let _ = gate.release.await;
        }
        self.0
            .lock()
            .unwrap()
            .deletion
            .take()
            .unwrap_or(Ok(AccountDeletionStatus::Deleted))
    }
    async fn register(&self, body: RegisterRequest) -> Result<(), CoreError> {
        assert_eq!(body.handle, "alice");
        assert_eq!(body.email, "a@example.org");
        assert_eq!(body.password, "password123");
        self.record("register");
        Ok(())
    }
    async fn verify_email(&self, body: VerifyEmailRequest) -> Result<(), CoreError> {
        self.0.lock().unwrap().last_verify = Some(body);
        self.record("verify");
        match self.0.lock().unwrap().verify_errors.pop_front() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
    async fn resend_verification(&self, body: VerifyEmailResendRequest) -> Result<(), CoreError> {
        assert_eq!(body.email, "a@example.org");
        self.record("resend");
        Ok(())
    }
    async fn me(&self, access: String) -> Result<MeResponse, CoreError> {
        self.record(format!("me:{access}"));
        let gate = self.0.lock().unwrap().me_gate.take();
        if let Some(gate) = gate {
            let _ = gate.accepted.send(access);
            let _ = gate.release.await;
        }
        if let Some(error) = self.0.lock().unwrap().me.pop_front() {
            return Err(error);
        }
        Ok(MeResponse {
            user_id: stored("").user_id,
            handle: "alice".into(),
            email: "a@example.org".into(),
            email_verified_at: Some("2026-12-08T00:00:00Z".into()),
            created_at: "2026-12-07T00:00:00Z".into(),
        })
    }
    async fn login(&self, body: LoginRequest) -> Result<LoginResponse, CoreError> {
        assert_eq!(body.handle, "alice");
        assert_eq!(body.password, "password123");
        assert_eq!(body.device.platform, "android");
        assert_eq!(body.device.name.as_deref(), Some("Relay Android"));
        self.record("login");
        Ok(login_response())
    }
    async fn refresh(&self, body: RefreshRequest) -> Result<RefreshResponse, CoreError> {
        let token = body.refresh_token.clone();
        self.record(format!("refresh:{token}"));
        let gate = self.0.lock().unwrap().refresh_gate.take();
        if let Some(gate) = gate {
            let _ = gate.accepted.send(body.refresh_token);
            let _ = gate.release.await;
        } else {
            tokio::task::yield_now().await;
        }
        if let Some(error) = self.0.lock().unwrap().refresh.take() {
            return Err(error);
        }
        if let Some(family) = &mut self.0.lock().unwrap().family {
            if family.revoked || token != family.valid {
                family.revoked = true;
                return Err(CoreError::Api(HttpErrorCode::TokenReused));
            }
            family.issued += 1;
            family.valid = format!("R{}", family.issued);
            return Ok(RefreshResponse {
                access_token: format!("access-{}", family.issued),
                refresh_token: family.valid.clone(),
                access_expires_at: "2099-01-01T00:00:00Z".into(),
            });
        }
        if let Some(response) = self.0.lock().unwrap().refresh_response.clone() {
            return Ok(response);
        }
        Ok(RefreshResponse {
            access_token: "rotated-access".into(),
            refresh_token: "rotated-refresh".into(),
            access_expires_at: "2099-01-01T00:00:00Z".into(),
        })
    }
    async fn list_devices(&self, access: String) -> Result<DeviceListResponse, CoreError> {
        self.record(format!("devices:{access}"));
        match self.0.lock().unwrap().devices.pop_front() {
            Some(error) => Err(error),
            None => Ok(DeviceListResponse { devices: vec![] }),
        }
    }
    async fn revoke_device(&self, access: String, id: DeviceId) -> Result<(), CoreError> {
        self.record(format!(
            "revoke:{access}:{}",
            if id == stored("").device_id {
                "current"
            } else {
                "other"
            }
        ));
        match self.0.lock().unwrap().revoke.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
    async fn lookup(
        &self,
        access: String,
        handle: String,
    ) -> Result<UserLookupResponse, CoreError> {
        self.record(format!("lookup:{access}:{handle}"));
        Ok(UserLookupResponse {
            user_id: stored("").user_id,
            handle,
        })
    }
    async fn forgot_password(&self, body: PasswordResetRequest) -> Result<(), CoreError> {
        assert_eq!(body.email, "a@example.org");
        self.record("forgot");
        Ok(())
    }
    async fn reset_password(&self, body: PasswordResetConfirm) -> Result<(), CoreError> {
        assert_eq!(body.email, "a@example.org");
        assert_eq!(body.code, "720145");
        assert_eq!(body.new_password, "new-password123");
        self.record("reset");
        Ok(())
    }
}

//! Lifecycle of the chat sync driver: at most one live driver, its cancellation,
//! and the task that forwards its events to runtime-level subscribers.
use super::sync_driver::{ChatChange, SyncHandle, SyncState};
use crate::chat_runtime::DriverControl;
use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    sync::{broadcast, watch},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

/// Stopped states that only an explicit reconnect or a lifecycle resume may leave:
/// close `4012` (ADR-040), the post-refresh authentication bound (ADR-042),
/// and the snapshot attempt bound (ADR-056).
pub(crate) fn waits_for_explicit_start(state: &SyncState) -> bool {
    matches!(state, SyncState::Replaced | SyncState::ConnectionFailed)
}

/// Forwarding future handed to the caller's task tracker.
pub(crate) type Forwarder = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

struct Current {
    control: Arc<DriverControl>,
    state: watch::Receiver<SyncState>,
    forwarder: Option<JoinHandle<()>>,
}

/// Owns the single live driver. Subscribers taken before a restart keep receiving
/// events from the next driver; a cancelled driver's events are never forwarded.
pub(crate) struct DriverSupervisor {
    changes: broadcast::Sender<ChatChange>,
    state: watch::Sender<SyncState>,
    /// Set from [`Self::pause`] to [`Self::resume`]; see [`publish_signed_out`].
    pub(crate) paused: Arc<AtomicBool>,
    current: Mutex<Option<Current>>,
}

impl DriverSupervisor {
    pub(crate) fn new(
        changes: broadcast::Sender<ChatChange>,
        state: watch::Sender<SyncState>,
    ) -> Self {
        Self {
            changes,
            state,
            paused: Arc::default(),
            current: Mutex::new(None),
        }
    }

    pub(crate) fn subscribe_changes(&self) -> broadcast::Receiver<ChatChange> {
        self.changes.subscribe()
    }

    pub(crate) fn subscribe_state(&self) -> watch::Receiver<SyncState> {
        self.state.subscribe()
    }

    fn current(&self) -> MutexGuard<'_, Option<Current>> {
        self.current
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Whether a driver was started and has not been cancelled.
    pub(crate) fn is_live(&self) -> bool {
        self.current()
            .as_ref()
            .is_some_and(|current| !current.control.is_cancelled())
    }

    /// Detach the last forwarder so the caller can await its exit before a restart.
    pub(crate) fn take_forwarder(&self) -> Option<JoinHandle<()>> {
        self.current()
            .as_mut()
            .and_then(|current| current.forwarder.take())
    }

    /// Start a driver unless one is live, which returns `None`. `spawn` builds the
    /// driver from the new token; `track` owns the forwarder task. Ordinary chat
    /// calls use this, so a replaced or connection-failed driver stays stopped
    /// (ADR-040, ADR-042).
    pub(crate) fn start(
        &self,
        token: CancellationToken,
        spawn: impl FnOnce(CancellationToken) -> Option<SyncHandle>,
        track: impl FnOnce(Forwarder) -> JoinHandle<()>,
    ) -> Option<Arc<DriverControl>> {
        self.start_with(token, spawn, track, false)
    }

    /// Like [`Self::start`], for an explicit reconnect or a lifecycle resume: these
    /// may restart after `4012` or a connection failure (ADR-040, ADR-042,
    /// `PRO-030`). A driver that stopped in such a state is retired first even if
    /// its forwarder has not run yet, so its late publication is fenced by its own
    /// token and never reaches the successor.
    /// Update-required and headless reset still block.
    pub(crate) fn start_explicit(
        &self,
        token: CancellationToken,
        spawn: impl FnOnce(CancellationToken) -> Option<SyncHandle>,
        track: impl FnOnce(Forwarder) -> JoinHandle<()>,
    ) -> Option<Arc<DriverControl>> {
        self.start_with(token, spawn, track, true)
    }

    /// Retire the current driver if it stopped as replaced or connection-failed;
    /// it has already ended.
    pub(crate) fn retire_replaced(&self) {
        if let Some(current) = self.current().as_ref()
            && waits_for_explicit_start(&current.state.borrow())
        {
            current.control.cancel();
        }
    }

    fn start_with(
        &self,
        token: CancellationToken,
        spawn: impl FnOnce(CancellationToken) -> Option<SyncHandle>,
        track: impl FnOnce(Forwarder) -> JoinHandle<()>,
        explicit: bool,
    ) -> Option<Arc<DriverControl>> {
        let mut current = self.current();
        if explicit
            && let Some(current) = current.as_ref()
            && waits_for_explicit_start(&current.state.borrow())
        {
            current.control.cancel();
        }
        let gated = match *self.state.borrow() {
            SyncState::UpdateRequired | SyncState::ResetRequired => true,
            ref state if waits_for_explicit_start(state) => !explicit,
            _ => false,
        };
        if gated
            || current
                .as_ref()
                .is_some_and(|current| !current.control.is_cancelled())
        {
            return None;
        }
        let control = Arc::new(DriverControl::new(token.clone()));
        // `None`: the session it was asked for is gone, so nothing here changes.
        let handle = spawn(token)?;
        self.state.send_replace(SyncState::Connecting);
        let driver_state = handle.state.clone();
        let forwarder: Forwarder = Box::pin(forward(
            handle,
            control.clone(),
            self.changes.clone(),
            self.state.clone(),
        ));
        *current = Some(Current {
            control: control.clone(),
            state: driver_state,
            forwarder: Some(track(forwarder)),
        });
        Some(control)
    }

    /// Lift the `4012` or connection-failed gate when the session identity
    /// changed (ADR-040, ADR-042).
    pub(crate) fn clear_replaced(&self) {
        clear_replaced(&self.state);
    }

    /// Cancel before reading the driver's latest state; forwarding may still be pending.
    /// Update-required, headless reset, replaced and connection-failed stay as they
    /// are; other states become offline. A resume may still restart a replaced or
    /// connection-failed driver (ADR-040, ADR-042).
    pub(crate) fn pause(&self) {
        // Set before the state: a sign-out published first is replaced below, and a later
        // one sees the flag.
        self.paused.store(true, Ordering::SeqCst);
        let current = self.current();
        let terminal = current.as_ref().and_then(|current| {
            current.control.cancel();
            match current.state.borrow().clone() {
                state @ (SyncState::UpdateRequired | SyncState::ResetRequired) => Some(state),
                state if waits_for_explicit_start(&state) => Some(state),
                _ => None,
            }
        });
        self.state.send_if_modified(|state| {
            if let Some(terminal) = terminal {
                *state = terminal;
                return true;
            }
            if matches!(*state, SyncState::UpdateRequired | SyncState::ResetRequired)
                || waits_for_explicit_start(state)
            {
                return false;
            }
            *state = SyncState::Offline { retry_in_ms: 0 };
            true
        });
    }

    /// End the pause; the caller publishes a sign-out that happened before or during it.
    pub(crate) fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
    }
}

/// Publishes a sign-out, except over update-required. While paused the state stays as
/// [`DriverSupervisor::pause`] left it, because the session watcher can handle a sign-out
/// from before the pause late, and a login while paused would then keep `SignedOut`. The
/// resume publishes a sign-out that still holds.
///
/// The caller holds the session watch guard, so no newer session can start in between.
pub(crate) fn publish_signed_out(state: &watch::Sender<SyncState>, paused: &AtomicBool) {
    state.send_if_modified(|state| {
        // Read under the state lock, which orders it with `pause`.
        if paused.load(Ordering::SeqCst) || *state == SyncState::UpdateRequired {
            return false;
        }
        *state = SyncState::SignedOut;
        true
    });
}

/// Turns a `Replaced` or `ConnectionFailed` runtime state into `Offline` so an
/// ordinary start may run. Other states are left as they are.
pub(crate) fn clear_replaced(state: &watch::Sender<SyncState>) {
    state.send_if_modified(|state| {
        if !waits_for_explicit_start(state) {
            return false;
        }
        *state = SyncState::Offline { retry_in_ms: 0 };
        true
    });
}

/// Copies one driver's events to the runtime subscribers until the driver closes.
/// Publication is guarded by the driver's own token, so a cancelled driver is silent.
/// A driver that ends by itself (4002, a rejected refresh, a session change, a
/// terminal state) is retired here by cancelling its own control, so `is_live` and
/// `start` never treat a finished driver as running. Each driver has its own
/// token, so a finished driver can never cancel its successor.
async fn forward(
    mut handle: SyncHandle,
    driver: Arc<DriverControl>,
    changes: broadcast::Sender<ChatChange>,
    state: watch::Sender<SyncState>,
) {
    loop {
        tokio::select! {
            result = handle.changes.recv() => match result {
                Ok(event) => driver.publish(|| { let _ = changes.send(event); }),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => driver.publish(|| { let _ = changes.send(ChatChange::ResyncAll); }),
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                    driver.publish(|| { state.send_replace(handle.state.borrow_and_update().clone()); });
                    break;
                },
            },
            result = handle.state.changed() => {
                driver.publish(|| { state.send_replace(handle.state.borrow_and_update().clone()); });
                if result.is_err() { break; }
            }
        }
    }
    // The final state is published above; only then is this driver retired.
    driver.cancel();
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use relay_domain::ConversationId;
    use std::time::Duration;
    use tokio::sync::{broadcast::error::TryRecvError, mpsc};

    fn supervisor() -> DriverSupervisor {
        DriverSupervisor::new(
            broadcast::channel(64).0,
            watch::channel(SyncState::SignedOut).0,
        )
    }

    /// The test side of one fake driver: the senders play the driver's events.
    struct FakeDriver {
        changes: broadcast::Sender<ChatChange>,
        state: watch::Sender<SyncState>,
        token: CancellationToken,
    }

    #[derive(Clone, Default)]
    struct Drivers(Arc<Mutex<Vec<FakeDriver>>>);

    impl Drivers {
        fn spawner(&self) -> impl FnOnce(CancellationToken) -> Option<SyncHandle> {
            let drivers = self.clone();
            move |token| {
                let changes = broadcast::channel(64).0;
                let state = watch::channel(SyncState::Connecting).0;
                let handle = SyncHandle::from_channels(changes.subscribe(), state.subscribe());
                drivers.0.lock().unwrap().push(FakeDriver {
                    changes,
                    state,
                    token,
                });
                Some(handle)
            }
        }
        fn len(&self) -> usize {
            self.0.lock().unwrap().len()
        }
        fn token(&self, index: usize) -> CancellationToken {
            self.0.lock().unwrap()[index].token.clone()
        }
        fn send(&self, index: usize, change: ChatChange) {
            let _ = self.0.lock().unwrap()[index].changes.send(change);
        }
        fn set_state(&self, index: usize, state: SyncState) {
            self.0.lock().unwrap()[index].state.send_replace(state);
        }
    }

    async fn next_change(rx: &mut broadcast::Receiver<ChatChange>) -> ChatChange {
        tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap()
    }

    async fn wait_for_state(rx: &mut watch::Receiver<SyncState>, want: SyncState) {
        tokio::time::timeout(Duration::from_secs(2), async {
            while *rx.borrow_and_update() != want {
                rx.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn start_spawns_once_and_ignores_start_while_live() {
        let sup = supervisor();
        let drivers = Drivers::default();
        assert!(
            sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .is_some()
        );
        assert!(
            sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .is_none()
        );
        assert_eq!(drivers.len(), 1);
        assert!(sup.is_live());
    }

    #[tokio::test]
    async fn pause_cancels_driver_and_reports_offline_without_retry() {
        let sup = supervisor();
        let drivers = Drivers::default();
        let mut state = sup.subscribe_state();
        sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        sup.pause();
        assert!(drivers.token(0).is_cancelled());
        assert!(!sup.is_live());
        assert_eq!(
            *state.borrow_and_update(),
            SyncState::Offline { retry_in_ms: 0 }
        );
    }

    #[tokio::test]
    async fn update_required_survives_pause_and_blocks_restart() {
        let sup = supervisor();
        let drivers = Drivers::default();
        let mut state = sup.subscribe_state();
        sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        // The driver maps close code 4003 to this terminal state.
        drivers.set_state(0, SyncState::UpdateRequired);
        wait_for_state(&mut state, SyncState::UpdateRequired).await;
        sup.pause();
        assert!(drivers.token(0).is_cancelled());
        assert!(
            sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .is_none()
        );
        assert_eq!(drivers.len(), 1);
        assert_eq!(*state.borrow(), SyncState::UpdateRequired);
    }

    #[tokio::test]
    async fn update_required_before_forwarder_runs_survives_pause() {
        let sup = supervisor();
        let drivers = Drivers::default();
        sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        // No await: the current-thread runtime cannot run the forwarder yet.
        drivers.set_state(0, SyncState::UpdateRequired);
        assert_eq!(*sup.subscribe_state().borrow(), SyncState::Connecting);
        sup.pause();
        assert!(drivers.token(0).is_cancelled());
        assert!(
            sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .is_none()
        );
        assert_eq!(drivers.len(), 1);
        assert_eq!(*sup.subscribe_state().borrow(), SyncState::UpdateRequired);
    }

    #[tokio::test]
    async fn start_after_pause_spawns_new_uncancelled_driver() {
        let sup = supervisor();
        let drivers = Drivers::default();
        sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        sup.pause();
        let control = sup
            .start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        assert_eq!(drivers.len(), 2);
        assert!(drivers.token(0).is_cancelled());
        assert!(!drivers.token(1).is_cancelled());
        assert!(!control.is_cancelled());
        assert!(sup.is_live());
    }

    #[tokio::test]
    async fn subscribers_survive_restart_and_old_driver_events_are_dropped() {
        let sup = supervisor();
        let drivers = Drivers::default();
        let mut changes = sup.subscribe_changes();
        let mut state = sup.subscribe_state();
        let conversation: ConversationId = "00000000-0000-0000-0000-000000000010".parse().unwrap();

        sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        drivers.send(0, ChatChange::PendingChanged(Some(conversation)));
        assert_eq!(
            next_change(&mut changes).await,
            ChatChange::PendingChanged(Some(conversation))
        );

        sup.pause();
        sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        drivers.set_state(1, SyncState::Live);
        wait_for_state(&mut state, SyncState::Live).await;

        // The cancelled driver's late event must never reach subscribers.
        drivers.send(0, ChatChange::ConversationsChanged);
        drivers.send(1, ChatChange::MessagesChanged(conversation));
        assert_eq!(
            next_change(&mut changes).await,
            ChatChange::MessagesChanged(conversation)
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(matches!(changes.try_recv(), Err(TryRecvError::Empty)));
    }

    #[tokio::test]
    async fn forwarder_ends_when_driver_closes() {
        let sup = supervisor();
        let drivers = Drivers::default();
        let (done, mut finished) = mpsc::unbounded_channel();
        sup.start(
            CancellationToken::new(),
            drivers.spawner(),
            move |forwarder| {
                tokio::spawn(async move {
                    forwarder.await;
                    let _ = done.send(());
                })
            },
        )
        .unwrap();
        // Dropping the driver side closes its channels, which ends the forwarder.
        drivers.0.lock().unwrap().clear();
        tokio::time::timeout(Duration::from_secs(2), finished.recv())
            .await
            .unwrap()
            .unwrap();
        // D1: a finished driver is retired, so it cannot block a replacement.
        assert!(
            !sup.is_live(),
            "completed driver must not block a replacement"
        );
        assert!(
            sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .is_some()
        );
        assert!(sup.is_live());
    }

    /// D1 (CE-043): a driver that signs itself out (close 4002 or a rejected
    /// refresh) publishes `SignedOut`, then is retired without any cancel or
    /// pause from the session watcher; the next session's driver starts.
    #[tokio::test]
    async fn self_signed_out_driver_is_retired_and_next_session_starts() {
        let sup = supervisor();
        let drivers = Drivers::default();
        let mut state = sup.subscribe_state();
        let first = sup
            .start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        drivers.set_state(0, SyncState::Live);
        wait_for_state(&mut state, SyncState::Live).await;
        // The driver publishes its final state and ends, dropping its channels.
        drivers.set_state(0, SyncState::SignedOut);
        drivers.0.lock().unwrap().clear();
        tokio::time::timeout(Duration::from_secs(2), sup.take_forwarder().unwrap())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(*state.borrow_and_update(), SyncState::SignedOut);
        assert!(first.is_cancelled());
        assert!(!sup.is_live());
        let next = sup
            .start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        assert_eq!(drivers.len(), 1);
        assert!(!next.is_cancelled());
        assert!(sup.is_live());
    }

    /// Retirement is identity-safe: an old driver whose forwarder ends after a
    /// successor started cancels only itself.
    #[tokio::test]
    async fn late_finish_of_old_driver_never_cancels_successor() {
        let sup = supervisor();
        let drivers = Drivers::default();
        let (done, mut finished) = mpsc::unbounded_channel();
        sup.start(
            CancellationToken::new(),
            drivers.spawner(),
            move |forwarder| {
                tokio::spawn(async move {
                    forwarder.await;
                    let _ = done.send(());
                })
            },
        )
        .unwrap();
        sup.pause();
        let successor = sup
            .start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        // The old driver's channels close only now, after the successor started.
        let old = drivers.0.lock().unwrap().remove(0);
        drop(old);
        tokio::time::timeout(Duration::from_secs(2), finished.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(!successor.is_cancelled());
        assert!(!drivers.token(0).is_cancelled());
        assert!(sup.is_live());
    }

    /// A driver that ends in `UpdateRequired` is retired but still blocks restart.
    #[tokio::test]
    async fn self_ended_update_required_still_blocks_restart() {
        let sup = supervisor();
        let drivers = Drivers::default();
        let mut state = sup.subscribe_state();
        sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        drivers.set_state(0, SyncState::UpdateRequired);
        wait_for_state(&mut state, SyncState::UpdateRequired).await;
        drivers.0.lock().unwrap().clear();
        tokio::time::timeout(Duration::from_secs(2), sup.take_forwarder().unwrap())
            .await
            .unwrap()
            .unwrap();
        assert!(!sup.is_live());
        assert!(
            sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .is_none()
        );
        assert_eq!(*state.borrow(), SyncState::UpdateRequired);
    }
    #[tokio::test]
    async fn headless_reset_survives_pause_and_blocks_restart() {
        for forward_first in [false, true] {
            let sup = supervisor();
            let drivers = Drivers::default();
            let mut state = sup.subscribe_state();
            sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .unwrap();
            drivers.set_state(0, SyncState::ResetRequired);
            if forward_first {
                wait_for_state(&mut state, SyncState::ResetRequired).await;
            }
            sup.pause();
            assert_eq!(
                *state.borrow(),
                SyncState::ResetRequired,
                "headless reset must remain distinct across pause"
            );
            assert!(
                sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                    .is_none()
            );
            assert_eq!(drivers.len(), 1);
        }
    }

    /// ADR-040: a driver that stopped on `4012` blocks ordinary starts (chat reads
    /// and sends), while an explicit reconnect starts the next driver.
    #[tokio::test]
    async fn replaced_blocks_ordinary_start_until_explicit_reconnect() {
        let sup = supervisor();
        let drivers = Drivers::default();
        let mut state = sup.subscribe_state();
        sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        drivers.set_state(0, SyncState::Replaced);
        wait_for_state(&mut state, SyncState::Replaced).await;
        drivers.0.lock().unwrap().clear();
        tokio::time::timeout(Duration::from_secs(2), sup.take_forwarder().unwrap())
            .await
            .unwrap()
            .unwrap();
        assert!(!sup.is_live());
        for _ in 0..3 {
            assert!(
                sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                    .is_none(),
                "an ordinary start must not restart a replaced driver"
            );
        }
        assert_eq!(drivers.len(), 0);
        assert_eq!(*state.borrow(), SyncState::Replaced);
        let next = sup
            .start_explicit(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        assert_eq!(drivers.len(), 1);
        assert!(!next.is_cancelled());
        assert_eq!(*state.borrow_and_update(), SyncState::Connecting);
        // Once restarted, a second explicit request is a no-op while it runs.
        assert!(
            sup.start_explicit(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .is_none()
        );
        assert_eq!(drivers.len(), 1);
    }

    /// Pause keeps the replaced state (no silent "offline" that a later chat call
    /// could restart); the lifecycle resume path restarts explicitly (`PRO-030`).
    #[tokio::test]
    async fn replaced_survives_pause_and_resume_restarts() {
        for forward_first in [false, true] {
            let sup = supervisor();
            let drivers = Drivers::default();
            let mut state = sup.subscribe_state();
            sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .unwrap();
            drivers.set_state(0, SyncState::Replaced);
            if forward_first {
                wait_for_state(&mut state, SyncState::Replaced).await;
            }
            sup.pause();
            assert_eq!(*state.borrow(), SyncState::Replaced);
            assert!(
                sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                    .is_none()
            );
            assert!(
                sup.start_explicit(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                    .is_some()
            );
            assert_eq!(drivers.len(), 2);
        }
    }

    /// Stale-driver fencing: an explicit reconnect retires a replaced driver whose
    /// forwarder has not run yet. Its late state and changes never reach the
    /// successor's subscribers, and it can never cancel the successor.
    #[tokio::test]
    async fn stale_replaced_driver_cannot_affect_its_successor() {
        let sup = supervisor();
        let drivers = Drivers::default();
        let mut changes = sup.subscribe_changes();
        let mut state = sup.subscribe_state();
        let conversation: ConversationId = "00000000-0000-0000-0000-000000000010".parse().unwrap();
        let old = sup
            .start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        // No await: the current-thread runtime cannot forward this state yet.
        drivers.set_state(0, SyncState::Replaced);
        let successor = sup
            .start_explicit(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        assert!(old.is_cancelled());
        assert_eq!(drivers.len(), 2);
        drivers.set_state(1, SyncState::Live);
        wait_for_state(&mut state, SyncState::Live).await;
        // The stale driver reports again and then ends; none of it is forwarded.
        drivers.set_state(0, SyncState::Replaced);
        drivers.send(0, ChatChange::ConversationsChanged);
        drivers.send(1, ChatChange::MessagesChanged(conversation));
        assert_eq!(
            next_change(&mut changes).await,
            ChatChange::MessagesChanged(conversation)
        );
        let stale = drivers.0.lock().unwrap().remove(0);
        drop(stale);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(matches!(changes.try_recv(), Err(TryRecvError::Empty)));
        assert_eq!(*state.borrow(), SyncState::Live);
        assert!(!successor.is_cancelled());
        assert!(sup.is_live());
    }

    /// Account switch after `4012` (ADR-040), in the runtime's order: the old driver
    /// is cancelled (`stop_driver`), the gate is lifted and the new identity's driver
    /// starts normally. The old forwarder runs only afterwards: it re-reads
    /// `Replaced` and then ends, but publishes nothing, so the gate stays lifted.
    #[tokio::test]
    async fn delayed_old_forwarder_cannot_reapply_replaced_after_a_switch() {
        let sup = supervisor();
        let drivers = Drivers::default();
        let mut state = sup.subscribe_state();
        let (done, mut finished) = mpsc::unbounded_channel();
        let old = sup
            .start(
                CancellationToken::new(),
                drivers.spawner(),
                move |forwarder| {
                    tokio::spawn(async move {
                        forwarder.await;
                        let _ = done.send(());
                    })
                },
            )
            .unwrap();
        drivers.set_state(0, SyncState::Replaced);
        wait_for_state(&mut state, SyncState::Replaced).await;
        // The old driver has not ended, so its forwarder is still running.
        old.cancel();
        sup.clear_replaced();
        assert_eq!(*state.borrow(), SyncState::Offline { retry_in_ms: 0 });
        let next = sup
            .start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        drivers.set_state(1, SyncState::Live);
        wait_for_state(&mut state, SyncState::Live).await;
        drivers.set_state(0, SyncState::Replaced);
        let stale = drivers.0.lock().unwrap().remove(0);
        drop(stale);
        tokio::time::timeout(Duration::from_secs(2), finished.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(*state.borrow_and_update(), SyncState::Live);
        assert!(!next.is_cancelled());
        assert!(sup.is_live());
        // The lifted gate also lets a later ordinary start through after a pause.
        sup.pause();
        assert_eq!(*state.borrow(), SyncState::Offline { retry_in_ms: 0 });
        assert!(
            sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .is_some()
        );
    }

    /// ADR-042: a connection-failed driver blocks ordinary starts (chat reads,
    /// sends) and survives a pause; an explicit retry or a resume starts the next
    /// driver, whose own count starts from zero.
    #[tokio::test]
    async fn connection_failed_blocks_ordinary_start_until_retry_or_resume() {
        for resume in [false, true] {
            let sup = supervisor();
            let drivers = Drivers::default();
            let mut state = sup.subscribe_state();
            sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .unwrap();
            drivers.set_state(0, SyncState::ConnectionFailed);
            wait_for_state(&mut state, SyncState::ConnectionFailed).await;
            drivers.0.lock().unwrap().clear();
            tokio::time::timeout(Duration::from_secs(2), sup.take_forwarder().unwrap())
                .await
                .unwrap()
                .unwrap();
            assert!(!sup.is_live());
            if resume {
                sup.pause();
            }
            assert_eq!(*state.borrow(), SyncState::ConnectionFailed);
            for _ in 0..3 {
                assert!(
                    sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                        .is_none(),
                    "an ordinary start must not restart a failed connection"
                );
            }
            assert_eq!(drivers.len(), 0);
            let next = sup
                .start_explicit(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .unwrap();
            assert_eq!(drivers.len(), 1);
            assert!(!next.is_cancelled());
            assert_eq!(*state.borrow_and_update(), SyncState::Connecting);
        }
    }

    /// ADR-042 session fence: a retry retires a connection-failed driver whose
    /// forwarder has not run yet, so its late state never reaches the successor.
    #[tokio::test]
    async fn stale_connection_failed_driver_cannot_stop_its_successor() {
        let sup = supervisor();
        let drivers = Drivers::default();
        let mut state = sup.subscribe_state();
        let old = sup
            .start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        // No await: the current-thread runtime cannot forward this state yet.
        drivers.set_state(0, SyncState::ConnectionFailed);
        let successor = sup
            .start_explicit(CancellationToken::new(), drivers.spawner(), tokio::spawn)
            .unwrap();
        assert!(old.is_cancelled());
        drivers.set_state(1, SyncState::Live);
        wait_for_state(&mut state, SyncState::Live).await;
        drivers.set_state(0, SyncState::ConnectionFailed);
        drop(drivers.0.lock().unwrap().remove(0));
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(*state.borrow(), SyncState::Live);
        assert!(!successor.is_cancelled());
        assert!(sup.is_live());
    }

    /// A changed session identity lifts the connection-failed gate like `4012`.
    #[test]
    fn clear_replaced_lifts_connection_failed() {
        let (tx, _rx) = watch::channel(SyncState::ConnectionFailed);
        clear_replaced(&tx);
        assert_eq!(*tx.borrow(), SyncState::Offline { retry_in_ms: 0 });
    }

    /// Lifting the gate changes only `Replaced` (and `ConnectionFailed`, above);
    /// other states are left alone.
    #[test]
    fn clear_replaced_leaves_other_states() {
        for other in [
            SyncState::Live,
            SyncState::SignedOut,
            SyncState::UpdateRequired,
            SyncState::ResetRequired,
        ] {
            let (tx, _rx) = watch::channel(other.clone());
            clear_replaced(&tx);
            assert_eq!(*tx.borrow(), other);
        }
    }

    /// An explicit reconnect never bypasses update-required or a headless reset.
    #[tokio::test]
    async fn explicit_start_still_blocks_on_update_or_reset() {
        for terminal in [SyncState::UpdateRequired, SyncState::ResetRequired] {
            let sup = supervisor();
            let drivers = Drivers::default();
            let mut state = sup.subscribe_state();
            sup.start(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                .unwrap();
            drivers.set_state(0, terminal.clone());
            wait_for_state(&mut state, terminal.clone()).await;
            sup.pause();
            assert!(
                sup.start_explicit(CancellationToken::new(), drivers.spawner(), tokio::spawn)
                    .is_none()
            );
            assert_eq!(drivers.len(), 1);
            assert_eq!(*state.borrow(), terminal);
        }
    }
}

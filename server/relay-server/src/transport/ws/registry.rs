use super::{WsFrame, connection::CLOSE_TIMEOUT};
use crate::modules::auth::SessionFamily;
use relay_domain::{DeviceId, SessionId, UserId};
use relay_protocol::{CloseCode, limits::OUTBOUND_BUFFER_FRAMES};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};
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

/// Bounded outbound sender; clones share overflow, replace, and revocation signals.
#[derive(Clone)]
pub struct ConnectionHandle {
    pub(super) conn_id: u64,
    outbound: mpsc::Sender<WsFrame>,
    pub(super) revoke: CancellationToken,
    pub(super) replace: CancellationToken,
    pub(super) overflow: CancellationToken,
    pub(super) protocol_close_token: CancellationToken,
    pub(super) protocol_close: Arc<Mutex<Option<(WsFrame, CloseCode)>>>,
    pub(super) peer_close_token: CancellationToken,
    pub(super) peer_close: Arc<Mutex<Option<Option<u16>>>>,
    close_deadline: watch::Sender<Option<(Instant, Instant)>>,
}

impl ConnectionHandle {
    pub(super) fn channel(conn_id: u64) -> (Self, mpsc::Receiver<WsFrame>) {
        let (outbound, receiver) = mpsc::channel(OUTBOUND_BUFFER_FRAMES);
        let (close_deadline, _) = watch::channel(None);
        (
            Self {
                conn_id,
                outbound,
                revoke: CancellationToken::new(),
                replace: CancellationToken::new(),
                overflow: CancellationToken::new(),
                protocol_close_token: CancellationToken::new(),
                protocol_close: Arc::new(Mutex::new(None)),
                peer_close_token: CancellationToken::new(),
                peer_close: Arc::new(Mutex::new(None)),
                close_deadline,
            },
            receiver,
        )
    }

    /// Starts the single 2-second closure deadline if no earlier close trigger already started it,
    /// and returns `(started_at, deadline)` (`ADR-052`).
    pub(super) fn trigger_close_deadline(&self) -> (Instant, Instant) {
        let mut recorded = None;
        self.close_deadline.send_if_modified(|slot| {
            if let Some(pair) = *slot {
                recorded = Some(pair);
                false
            } else {
                let now = Instant::now();
                let pair = (now, now + CLOSE_TIMEOUT);
                *slot = Some(pair);
                recorded = Some(pair);
                true
            }
        });
        recorded.unwrap_or_else(|| {
            let now = Instant::now();
            (now, now + CLOSE_TIMEOUT)
        })
    }

    /// Subscribes to the connection's closure `(started_at, deadline)` watch (`ADR-052`).
    pub(super) fn subscribe_close_deadline(&self) -> watch::Receiver<Option<(Instant, Instant)>> {
        self.close_deadline.subscribe()
    }

    /// Initiates a protocol-violation close (`4003`) with a preface error frame (`PRO-016`),
    /// starting the single 2-second closure deadline immediately (`ADR-052`).
    pub(super) fn trigger_protocol_close(&self, preface: WsFrame, code: CloseCode) {
        self.trigger_close_deadline();
        let mut slot = self
            .protocol_close
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some((preface, code));
        }
        drop(slot);
        self.protocol_close_token.cancel();
    }

    /// Initiates a peer-initiated close (`ADR-052`), starting the single 2-second closure
    /// deadline immediately and preserving the peer's close code for the actor.
    pub(super) fn trigger_peer_close(&self, code: Option<u16>) {
        self.trigger_close_deadline();
        let mut slot = self
            .peer_close
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(code);
        }
        drop(slot);
        self.peer_close_token.cancel();
    }

    fn revoke_target(&self) -> RevokeTarget {
        RevokeTarget {
            revoke: self.revoke.clone(),
            close_deadline: self.close_deadline.clone(),
        }
    }

    /// All outbound producers use this method so saturation signals a 4008 close.
    pub fn try_send(&self, frame: WsFrame) -> Result<(), mpsc::error::TrySendError<WsFrame>> {
        let result = self.outbound.try_send(frame);
        if matches!(result, Err(mpsc::error::TrySendError::Full(_))) {
            self.trigger_close_deadline();
            self.overflow.cancel();
        }
        result
    }
}

#[derive(Clone)]
struct RevokeTarget {
    revoke: CancellationToken,
    close_deadline: watch::Sender<Option<(Instant, Instant)>>,
}

impl RevokeTarget {
    fn revoke(&self) {
        self.close_deadline.send_if_modified(|slot| {
            if slot.is_some() {
                false
            } else {
                let now = Instant::now();
                *slot = Some((now, now + CLOSE_TIMEOUT));
                true
            }
        });
        self.revoke.cancel();
    }
}

type LiveConnections = HashMap<(UserId, DeviceId), (ConnectionIdentity, ConnectionHandle)>;

#[derive(Default)]
struct Connections {
    /// One live connection per user/device pair.
    live: LiveConnections,
    /// Connections reserved by [`ConnectionRegistry::reserve`] and not yet admitted:
    /// revocation reaches them, fan-out does not, and they displace nothing.
    pending: HashMap<u64, (ConnectionIdentity, RevokeTarget)>,
    /// Displaced connections still closing until close-commit or task teardown:
    /// every revocation scope still reaches them, while fan-out goes only to `live`.
    closing: HashMap<u64, (ConnectionIdentity, RevokeTarget)>,
    next_id: u64,
}

/// One live connection per user/device pair; locks cover only synchronous operations.
#[derive(Clone, Default)]
pub struct ConnectionRegistry {
    connections: Arc<Mutex<Connections>>,
}

impl ConnectionRegistry {
    fn lock(&self) -> std::sync::MutexGuard<'_, Connections> {
        self.connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Reserves a connection before its session is revalidated (SEC-011, PRO-033).
    ///
    /// Every revocation already reaches the reservation, so a revocation that commits
    /// after the caller's revalidation read still closes it with 4002. Until
    /// [`PendingConnection::admit`], it receives no fan-out and does not displace the
    /// live connection of its device; dropping it withdraws the reservation.
    pub(super) fn reserve(&self, identity: ConnectionIdentity) -> PendingConnection {
        let (id, handle, outbound) = {
            let mut connections = self.lock();
            let id = connections.next_id;
            connections.next_id = id.wrapping_add(1);
            let (handle, outbound) = ConnectionHandle::channel(id);
            connections
                .pending
                .insert(id, (identity, handle.revoke_target()));
            (id, handle, outbound)
        };
        PendingConnection {
            reservation: Reservation {
                registry: self.clone(),
                id,
            },
            identity,
            handle,
            outbound,
        }
    }

    /// A replaced connection must not unregister its successor on the same device.
    /// Always clears any displaced `closing` entry for `handle.conn_id`.
    pub fn unregister(&self, identity: ConnectionIdentity, handle: &ConnectionHandle) {
        let mut connections = self.lock();
        let key = (identity.user_id, identity.device_id);
        if connections
            .live
            .get(&key)
            .is_some_and(|(_, current)| current.conn_id == handle.conn_id)
        {
            connections.live.remove(&key);
        }
        connections.closing.remove(&handle.conn_id);
    }

    /// Linearization point for closing a displaced connection (`ADR-040`).
    ///
    /// Removes `handle.conn_id` from `closing` under the registry lock and chooses
    /// `4002` if a revocation reached it before commit, or `4012` otherwise.
    pub(super) fn commit_replace(&self, handle: &ConnectionHandle) -> CloseCode {
        let mut connections = self.lock();
        connections.closing.remove(&handle.conn_id);
        if handle.revoke.is_cancelled() {
            CloseCode::SessionRevoked
        } else {
            CloseCode::ConnectionReplaced
        }
    }

    /// Fans out to this user's devices without awaiting; full queues close with 4008.
    pub fn send_to_user(&self, user_id: UserId, frame: WsFrame) {
        let connections = self.lock();
        for ((user, _), (_, handle)) in connections.live.iter() {
            if *user == user_id {
                // Full queues signal closure; closed queues have no live receiver.
                let _ = handle.try_send(frame.clone());
            }
        }
    }

    /// Signals every live, reserved, or displaced connection matching `revoked` to close with 4002.
    fn revoke_matching(&self, revoked: impl Fn(&ConnectionIdentity) -> bool) {
        let connections = self.lock();
        let live = connections
            .live
            .values()
            .map(|(identity, handle)| (identity, handle.revoke_target()));
        let pending = connections
            .pending
            .values()
            .map(|(identity, target)| (identity, target.clone()));
        let closing = connections
            .closing
            .values()
            .map(|(identity, target)| (identity, target.clone()));
        for (identity, target) in live.chain(pending).chain(closing) {
            if revoked(identity) {
                target.revoke();
            }
        }
    }

    /// Signals matching live sessions to close with 4002.
    pub fn revoke_session(&self, session_id: SessionId) {
        self.revoke_matching(|identity| identity.session_id == session_id);
    }

    /// Signals live connections bound to `family` to close with 4002, including
    /// sockets that moved to a newer session of it by in-band refresh.
    pub fn revoke_family(&self, family: SessionFamily) {
        self.revoke_matching(|identity| identity.family == Some(family));
    }

    /// Signals matching live devices to close with 4002.
    pub fn revoke_device(&self, device_id: DeviceId) {
        self.revoke_matching(|identity| identity.device_id == device_id);
    }

    /// Signals all live connections of `user_id` to close with 4002.
    pub fn revoke_user(&self, user_id: UserId) {
        self.revoke_matching(|identity| identity.user_id == user_id);
    }

    /// Returns the number of registered user/device pairs.
    pub fn len(&self) -> usize {
        self.lock().live.len()
    }

    /// Returns whether all live connections have unregistered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[cfg(test)]
    pub(super) fn closing_len(&self) -> usize {
        self.lock().closing.len()
    }

    #[cfg(test)]
    pub(super) fn pending_len(&self) -> usize {
        self.lock().pending.len()
    }
}

/// A connection reserved by [`ConnectionRegistry::reserve`] and not yet live.
pub(super) struct PendingConnection {
    reservation: Reservation,
    identity: ConnectionIdentity,
    handle: ConnectionHandle,
    outbound: mpsc::Receiver<WsFrame>,
}

impl PendingConnection {
    pub(super) fn registry(&self) -> ConnectionRegistry {
        self.reservation.registry.clone()
    }

    pub(super) fn handle(&self) -> &ConnectionHandle {
        &self.handle
    }

    pub(super) fn identity(&self) -> ConnectionIdentity {
        self.identity
    }

    /// Makes the connection live, replacing any previous connection of its device
    /// (moving it to `closing` and signalling `replace`, `ADR-040`), unless a
    /// revocation reached it while reserved. A revoked reservation stays out of the
    /// registry, so it never displaces the device's live connection, and its revoke
    /// signal closes it with 4002 before any frame.
    pub(super) fn admit(self) -> (Registration, mpsc::Receiver<WsFrame>) {
        let Self {
            reservation,
            identity,
            handle,
            outbound,
        } = self;
        let registry = reservation.registry.clone();
        {
            let mut connections = registry.lock();
            connections.pending.remove(&reservation.id);
            // Kicks cancel under this lock, so this check cannot miss one in flight.
            if !handle.revoke.is_cancelled()
                && let Some((prev_identity, previous)) = connections.live.insert(
                    (identity.user_id, identity.device_id),
                    (identity, handle.clone()),
                )
            {
                connections
                    .closing
                    .insert(previous.conn_id, (prev_identity, previous.revoke_target()));
                // Bound displaced closure from closing-set entry unless an earlier
                // close trigger already started the deadline (`ADR-052`).
                previous.trigger_close_deadline();
                if !previous.revoke.is_cancelled() {
                    previous.replace.cancel();
                }
            }
        }
        (
            Registration {
                registry,
                identity,
                handle,
            },
            outbound,
        )
    }
}

/// Withdraws a reservation that is dropped without being admitted.
struct Reservation {
    registry: ConnectionRegistry,
    id: u64,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.registry.lock().pending.remove(&self.id);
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use sqlx::types::Uuid;

    fn identity(user: u128, device: u128, session: u128, family: u128) -> ConnectionIdentity {
        ConnectionIdentity {
            user_id: UserId(Uuid::from_u128(user)),
            device_id: DeviceId(Uuid::from_u128(device)),
            session_id: SessionId(Uuid::from_u128(session)),
            family: Some(SessionFamily(Uuid::from_u128(family))),
        }
    }

    /// Admits a connection straight away, as `spawn_with` does.
    fn live(
        registry: &ConnectionRegistry,
        identity: ConnectionIdentity,
    ) -> (Registration, mpsc::Receiver<WsFrame>) {
        registry.reserve(identity).admit()
    }

    type Revocation = (&'static str, fn(&ConnectionRegistry));

    #[test]
    fn every_revocation_kind_reaches_a_reserved_connection() {
        let kinds: [Revocation; 4] = [
            ("session", |r| {
                r.revoke_session(SessionId(Uuid::from_u128(3)))
            }),
            ("family", |r| {
                r.revoke_family(SessionFamily(Uuid::from_u128(4)))
            }),
            ("device", |r| r.revoke_device(DeviceId(Uuid::from_u128(2)))),
            ("user", |r| r.revoke_user(UserId(Uuid::from_u128(1)))),
        ];
        for (kind, revoke) in kinds {
            let registry = ConnectionRegistry::default();
            let pending = registry.reserve(identity(1, 2, 3, 4));
            let other = registry.reserve(identity(9, 8, 7, 6));
            revoke(&registry);
            assert!(pending.handle().revoke.is_cancelled(), "{kind}");
            assert!(!other.handle().revoke.is_cancelled(), "{kind}");
        }
    }

    #[test]
    fn reserved_connection_gets_no_fan_out_and_displaces_nothing_until_admitted() {
        let registry = ConnectionRegistry::default();
        let (current, mut current_rx) = live(&registry, identity(1, 2, 3, 4));
        let mut pending = registry.reserve(identity(1, 2, 5, 6));
        assert_eq!(registry.len(), 1);

        registry.send_to_user(UserId(Uuid::from_u128(1)), WsFrame::Text("x".into()));
        assert!(current_rx.try_recv().is_ok());
        assert!(pending.outbound.try_recv().is_err());
        assert!(!current.handle.revoke.is_cancelled());
        assert!(!current.handle.replace.is_cancelled());

        // A validated admission replaces the device's previous connection (ADR-040).
        let (_successor, _) = pending.admit();
        assert!(current.handle.replace.is_cancelled());
        assert!(!current.handle.revoke.is_cancelled());
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.closing_len(), 1);
    }

    #[test]
    fn revoked_reservation_is_never_admitted_and_keeps_the_live_successor() {
        let registry = ConnectionRegistry::default();
        let (successor, _successor_rx) = live(&registry, identity(1, 2, 5, 6));
        let late = registry.reserve(identity(1, 2, 3, 4));
        registry.revoke_session(SessionId(Uuid::from_u128(3)));

        let (late, _) = late.admit();
        assert!(late.handle.revoke.is_cancelled());
        assert!(!successor.handle.revoke.is_cancelled());
        assert_eq!(registry.len(), 1);

        // Its teardown leaves the successor registered.
        drop(late);
        assert_eq!(registry.len(), 1);
        registry.revoke_session(SessionId(Uuid::from_u128(5)));
        assert!(successor.handle.revoke.is_cancelled());
    }

    #[test]
    fn dropped_reservation_is_withdrawn() {
        let registry = ConnectionRegistry::default();
        let pending = registry.reserve(identity(1, 2, 3, 4));
        let revoke = pending.handle().revoke.clone();
        drop(pending);
        assert!(registry.lock().pending.is_empty());
        registry.revoke_user(UserId(Uuid::from_u128(1)));
        assert!(!revoke.is_cancelled());
        assert!(registry.is_empty());
    }

    #[test]
    fn every_revocation_scope_reaches_displaced_connections_in_closing() {
        let kinds: [Revocation; 4] = [
            ("session", |r| {
                r.revoke_session(SessionId(Uuid::from_u128(3)))
            }),
            ("family", |r| {
                r.revoke_family(SessionFamily(Uuid::from_u128(4)))
            }),
            ("device", |r| r.revoke_device(DeviceId(Uuid::from_u128(2)))),
            ("user", |r| r.revoke_user(UserId(Uuid::from_u128(1)))),
        ];
        for (kind, revoke) in kinds {
            let registry = ConnectionRegistry::default();
            let (displaced, _) = live(&registry, identity(1, 2, 3, 4));
            let (successor, _) = live(&registry, identity(1, 2, 5, 6));
            let (unrelated, _) = live(&registry, identity(9, 8, 7, 6));
            assert!(displaced.handle.replace.is_cancelled(), "{kind}");
            assert!(!displaced.handle.revoke.is_cancelled(), "{kind}");
            assert_eq!(registry.closing_len(), 1);

            revoke(&registry);
            assert!(displaced.handle.revoke.is_cancelled(), "{kind}");
            assert!(!unrelated.handle.revoke.is_cancelled(), "{kind}");

            assert_eq!(
                registry.commit_replace(&displaced.handle),
                CloseCode::SessionRevoked,
                "{kind}"
            );
            assert_eq!(registry.closing_len(), 0);
            drop(displaced);
            drop(successor);
            drop(unrelated);
            assert!(registry.is_empty());
        }
    }

    #[test]
    fn chained_replacement_keeps_all_displaced_entries_and_drop_clears_closing() {
        let registry = ConnectionRegistry::default();
        let (conn_a, _) = live(&registry, identity(1, 2, 10, 100));
        let (conn_b, _) = live(&registry, identity(1, 2, 11, 100));
        let (conn_c, _) = live(&registry, identity(1, 2, 12, 100));
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.closing_len(), 2);
        assert!(conn_a.handle.replace.is_cancelled());
        assert!(conn_b.handle.replace.is_cancelled());
        assert!(!conn_c.handle.replace.is_cancelled());

        // Dropping a displaced registration without commit_replace clears closing,
        // leaving the remaining displaced and live entries untouched.
        drop(conn_a);
        assert_eq!(registry.closing_len(), 1);
        assert_eq!(registry.len(), 1);

        // Revoking reaches the remaining displaced B and live C.
        registry.revoke_family(SessionFamily(Uuid::from_u128(100)));
        assert!(conn_b.handle.revoke.is_cancelled());
        assert!(conn_c.handle.revoke.is_cancelled());

        assert_eq!(
            registry.commit_replace(&conn_b.handle),
            CloseCode::SessionRevoked
        );
        assert_eq!(registry.closing_len(), 0);
        drop(conn_b);
        assert_eq!(registry.len(), 1);

        drop(conn_c);
        assert!(registry.is_empty());
        assert_eq!(registry.closing_len(), 0);
    }
}

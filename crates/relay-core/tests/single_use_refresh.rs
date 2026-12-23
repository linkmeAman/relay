//! A refresh token works once, and presenting a used one revokes the session's family
//! (ADR-017, SEC-006). A caller can still supply a token that the engine has used in the
//! meantime; these tests show which token reaches the server then.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(dead_code)]
mod support;

use relay_core::{AccountService, CoreError, HttpErrorCode, SessionEvent, StoredSession};
use std::{
    future::{Future, poll_fn},
    pin::{Pin, pin},
    task::Poll,
};
use support::{Fake, other_device, stored, within};

const TOKEN_REUSED: CoreError = CoreError::Api(HttpErrorCode::TokenReused);

/// A service without a session, and a server that accepts `valid` next.
fn service(valid: &str) -> (Fake, AccountService<Fake>) {
    let api = Fake::default();
    api.single_use(valid);
    (api.clone(), AccountService::new(api))
}

/// Runs `future` up to its first wait: a gate, or its place in the session queue.
async fn start<F: Future>(mut future: Pin<&mut F>) {
    let waiting = poll_fn(|cx| Poll::Ready(future.as_mut().poll(cx).is_pending())).await;
    assert!(waiting, "the call ended instead of waiting");
}

/// Restores `token` while the server cannot be reached.
async fn restore_offline(api: &Fake, service: &AccountService<Fake>, token: &str) -> StoredSession {
    api.refresh_error(CoreError::Network);
    service.restore(stored(token)).await.unwrap()
}

/// Makes the engine refresh from a request whose access token is rejected.
async fn refresh_by_request(api: &Fake, service: &AccountService<Fake>) {
    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    service.list_devices().await.unwrap();
}

fn latest(service: &AccountService<Fake>) -> SessionEvent {
    service.session_stream().borrow().clone()
}

async fn assert_signed_out(service: &AccountService<Fake>) {
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    assert_eq!(latest(service), SessionEvent::SignedOut);
}

/// A1: the second restore read R0 before the first one replaced it.
#[tokio::test]
async fn a_restore_queued_behind_a_restore_of_the_same_token_presents_its_successor() {
    let (api, service) = service("R0");
    let (mut accepted, release) = api.gate_refresh();
    let mut first = pin!(service.restore(stored("R0")));
    let mut second = pin!(service.restore(stored("R0")));
    start(first.as_mut()).await;
    assert_eq!(accepted.try_recv().unwrap(), "R0");
    start(second.as_mut()).await;
    release.send(()).unwrap();

    assert_eq!(within("the first restore", first).await, Ok(stored("R1")));
    assert_eq!(latest(&service), SessionEvent::Rotated(stored("R1")));
    assert_eq!(within("the second restore", second).await, Ok(stored("R2")));
    assert_eq!(latest(&service), SessionEvent::Rotated(stored("R2")));
    assert_eq!(api.presented(), ["R0", "R1"]);
    assert!(!api.family_revoked());
    // The engine holds what it returned.
    refresh_by_request(&api, &service).await;
    assert_eq!(api.presented(), ["R0", "R1", "R2"]);
}

/// A2: a request, not a restore, used R0 up.
#[tokio::test]
async fn a_restore_queued_behind_a_request_that_refreshes_presents_its_successor() {
    let (api, service) = service("R0");
    restore_offline(&api, &service, "R0").await;
    let (mut accepted, release) = api.gate_refresh();
    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    let mut request = pin!(service.list_devices());
    let mut restore = pin!(service.restore(stored("R0")));
    start(request.as_mut()).await;
    assert_eq!(accepted.try_recv().unwrap(), "R0");
    start(restore.as_mut()).await;
    release.send(()).unwrap();

    assert!(within("the request", request).await.is_ok());
    assert_eq!(latest(&service), SessionEvent::Rotated(stored("R1")));
    assert_eq!(within("the restore", restore).await, Ok(stored("R2")));
    assert_eq!(latest(&service), SessionEvent::Rotated(stored("R2")));
    // The first R0 is the offline attempt, which never reached the server.
    assert_eq!(api.presented(), ["R0", "R0", "R1"]);
    assert!(!api.family_revoked());
    refresh_by_request(&api, &service).await;
    assert_eq!(api.presented().last().unwrap(), "R2");
}

/// A3: the caller gets the held token back, so it stores that one again.
#[tokio::test]
async fn an_offline_restore_of_a_used_token_returns_and_keeps_the_held_one() {
    let (api, service) = service("R0");
    service.restore(stored("R0")).await.unwrap();

    assert_eq!(restore_offline(&api, &service, "R0").await, stored("R1"));
    refresh_by_request(&api, &service).await;
    assert_eq!(api.presented(), ["R0", "R1", "R1"]);
    assert_eq!(latest(&service), SessionEvent::Rotated(stored("R2")));
    assert!(!api.family_revoked());
}

/// A4: a restore always asks the server, and a credential rejection of the held token
/// signs out. A transient failure does not (A3).
#[tokio::test]
async fn a_rejected_held_token_signs_out() {
    for code in [
        HttpErrorCode::Unauthorized,
        HttpErrorCode::InvalidToken,
        HttpErrorCode::TokenReused,
    ] {
        let (api, service) = service("R0");
        service.restore(stored("R0")).await.unwrap();
        api.refresh_error(CoreError::Api(code));

        let result = service.restore(stored("R0")).await;
        assert_eq!(result, Err(CoreError::Api(code)));
        assert_eq!(api.presented(), ["R0", "R1"]);
        assert_signed_out(&service).await;
    }
}

/// A5: a caller that asks for another identity never gets the held one.
#[tokio::test]
async fn a_used_token_of_another_identity_is_presented_as_supplied() {
    let other_user = StoredSession {
        user_id: "00000000-0000-0000-0000-000000000009".parse().unwrap(),
        ..stored("R0")
    };
    let other_device = StoredSession {
        device_id: other_device(),
        ..stored("R0")
    };
    let other_session = StoredSession {
        session_id: "00000000-0000-0000-0000-000000000009".parse().unwrap(),
        ..stored("R0")
    };
    for other in [other_user, other_device, other_session] {
        let (api, service) = service("R0");
        service.restore(stored("R0")).await.unwrap();
        api.single_use("R0");

        let restored = service.restore(other.clone()).await.unwrap();
        assert_eq!(api.presented(), ["R0", "R0"]);
        let expected = StoredSession {
            refresh_token: "R2".into(),
            ..other
        };
        assert_eq!(restored, expected);
        assert_eq!(latest(&service), SessionEvent::Rotated(expected.clone()));
        let held = service.whoami().await.unwrap();
        assert_eq!(held.user_id, expected.user_id);
        assert_eq!(held.device_id, expected.device_id);
        assert_eq!(held.session_id, expected.session_id);
    }
}

/// A6a: a logout behind a restore still ends the session.
#[tokio::test]
async fn a_logout_queued_behind_a_restore_wins() {
    let (api, service) = service("R0");
    let (_accepted, release) = api.gate_refresh();
    let mut restore = pin!(service.restore(stored("R0")));
    let mut logout = pin!(service.logout());
    start(restore.as_mut()).await;
    start(logout.as_mut()).await;
    release.send(()).unwrap();

    assert_eq!(within("the restore", restore).await, Ok(stored("R1")));
    assert_eq!(within("the logout", logout).await, Ok(()));
    assert_signed_out(&service).await;
}

/// A6b: nothing is remembered over a logout, so the server decides again.
#[tokio::test]
async fn a_restore_after_logout_presents_the_supplied_token() {
    let (api, service) = service("R0");
    service.restore(stored("R0")).await.unwrap();
    service.logout().await.unwrap();

    assert_eq!(restore_offline(&api, &service, "R0").await, stored("R0"));
    assert_eq!(service.whoami().await.unwrap().user_id, stored("").user_id);
    service.logout().await.unwrap();

    assert_eq!(service.restore(stored("R0")).await, Err(TOKEN_REUSED));
    assert_eq!(api.presented(), ["R0", "R0", "R0"]);
    assert_signed_out(&service).await;
}

/// A7b: the limit of the rule. Only the newest 64 used tokens are remembered; an older
/// one is presented as supplied, and the server revokes the family.
#[tokio::test]
async fn a_used_token_that_is_no_longer_remembered_revokes_the_family() {
    let (api, service) = service("R0");
    let mut held = stored("R0");
    for _ in 0..65 {
        held = service.restore(held).await.unwrap();
    }
    assert_eq!(held, stored("R65"));

    assert_eq!(service.restore(stored("R0")).await, Err(TOKEN_REUSED));
    assert_eq!(api.presented().len(), 66);
    assert_eq!(api.presented().last().unwrap(), "R0");
    assert!(api.family_revoked());
    assert_signed_out(&service).await;
}

/// A8: neither a used nor the held token reaches the service's `Debug` (SEC-001).
#[tokio::test]
async fn service_debug_names_no_token() {
    let (_api, service) = service("R0");
    service.restore(stored("R0")).await.unwrap();
    assert_eq!(
        format!("{service:?} {service:#?}"),
        "AccountService { credentials: [REDACTED] } AccountService { credentials: [REDACTED] }"
    );
}

/// A9: an unknown token can be the newer one, so it is not replaced by the held one.
#[tokio::test]
async fn an_unknown_token_is_presented_although_another_is_held() {
    let (api, service) = service("R0");
    restore_offline(&api, &service, "R0").await;
    // Something else used R0 and stored its successor.
    api.single_use("newer");

    assert_eq!(service.restore(stored("newer")).await, Ok(stored("R1")));
    assert_eq!(api.presented(), ["R0", "newer"]);
    assert!(!api.family_revoked());
}

/// A10: used tokens stay remembered over a restore with an unknown token.
#[tokio::test]
async fn used_tokens_are_remembered_across_a_restore_of_the_same_identity() {
    let (api, service) = service("R0");
    service.restore(stored("R0")).await.unwrap();
    api.single_use("newer");
    service.restore(stored("newer")).await.unwrap();

    assert_eq!(service.restore(stored("R0")).await, Ok(stored("R3")));
    assert_eq!(api.presented(), ["R0", "newer", "R2"]);
    assert!(!api.family_revoked());
}

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use relay_core::{AccountService, CoreError, HttpErrorCode, SessionEvent};
use support::{Fake, login_response, stored};

#[tokio::test]
async fn all_public_account_flows_use_the_port() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service
        .register("alice".into(), "a@example.org".into(), "password123".into())
        .await
        .unwrap();
    service
        .verify_email("a@example.org".into(), "483920".into())
        .await
        .unwrap();
    service
        .resend_verification("a@example.org".into())
        .await
        .unwrap();
    service
        .forgot_password("a@example.org".into())
        .await
        .unwrap();
    service
        .reset_password(
            "a@example.org".into(),
            "720145".into(),
            "new-password123".into(),
        )
        .await
        .unwrap();
    let session = service
        .login(
            "alice".into(),
            "password123".into(),
            "android".into(),
            Some("Relay Android".into()),
        )
        .await
        .unwrap();
    assert_eq!(session, stored("refresh-secret"));
    assert_eq!(service.whoami().await.unwrap().user_id, session.user_id);
    let me = service.me().await.unwrap();
    assert_eq!(me.handle, "alice");
    assert_eq!(me.email, "a@example.org");
    assert!(service.list_devices().await.unwrap().devices.is_empty());
    assert_eq!(service.lookup("bob".into()).await.unwrap().handle, "bob");
    service
        .revoke_device(support::other_device())
        .await
        .unwrap();
    service.logout().await.unwrap();
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    assert_eq!(
        api.calls(),
        [
            "register",
            "verify",
            "resend",
            "forgot",
            "reset",
            "login",
            "me:access-secret",
            "devices:access-secret",
            "lookup:access-secret:bob",
            "revoke:access-secret:other",
            "revoke:access-secret:current"
        ]
    );
}

#[tokio::test]
async fn refresh_retries_once_and_publishes_rotation_before_retry() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service.restore(stored("saved-refresh")).await.unwrap();
    let mut events = service.session_stream();
    assert!(
        matches!(&*events.borrow_and_update(), SessionEvent::Rotated(s) if s.refresh_token == "rotated-refresh")
    );
    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    service.list_devices().await.unwrap();
    assert!(events.has_changed().unwrap());
    assert!(
        matches!(&*events.borrow_and_update(), SessionEvent::Rotated(s) if s.refresh_token == "rotated-refresh")
    );
    assert_eq!(
        api.calls(),
        [
            "refresh:saved-refresh",
            "devices:rotated-access",
            "refresh:rotated-refresh",
            "devices:rotated-access"
        ]
    );
}

#[tokio::test]
async fn second_unauthorized_stops_retrying_and_signs_out() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service.restore(stored("saved-refresh")).await.unwrap();
    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized); 2]);
    assert_eq!(
        service.list_devices().await,
        Err(CoreError::Api(HttpErrorCode::Unauthorized))
    );
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.starts_with("refresh:"))
            .count(),
        2
    );
    assert_eq!(*service.session_stream().borrow(), SessionEvent::SignedOut);
}

#[tokio::test]
async fn logout_unauthorized_or_not_found_still_signs_out() {
    for error in [HttpErrorCode::Unauthorized, HttpErrorCode::NotFound] {
        let api = Fake::default();
        let service = AccountService::new(api.clone());
        service.restore(stored("saved-refresh")).await.unwrap();
        api.revoke_error(CoreError::Api(error));
        service.logout().await.unwrap();
        assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
        assert_eq!(*service.session_stream().borrow(), SessionEvent::SignedOut);
    }
}

#[tokio::test]
async fn revoking_current_device_signs_out_but_network_logout_failure_keeps_session() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service.restore(stored("saved-refresh")).await.unwrap();
    api.revoke_error(CoreError::Network);
    assert_eq!(service.logout().await, Err(CoreError::Network));
    assert!(service.whoami().await.is_ok());
    service.revoke_device(stored("").device_id).await.unwrap();
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
}

#[tokio::test]
async fn latest_event_coalesces_and_credentials_are_redacted() {
    let api = Fake::default();
    let service = AccountService::new(api);
    let mut events = service.session_stream();
    for _ in 0..100 {
        service.restore(stored("saved-refresh")).await.unwrap();
    }
    service.logout().await.unwrap();
    assert!(events.has_changed().unwrap());
    assert_eq!(*events.borrow_and_update(), SessionEvent::SignedOut);
    assert!(!events.has_changed().unwrap());
    for debug in [
        format!("{:?}", stored("refresh-secret")),
        format!("{:?}", login_response()),
        format!("{service:?}"),
    ] {
        assert!(!debug.contains("access-secret"));
        assert!(!debug.contains("refresh-secret"));
    }
}

#[tokio::test]
async fn no_session_no_network_and_invalid_platform_is_rejected() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    assert_eq!(service.list_devices().await, Err(CoreError::NotSignedIn));
    assert_eq!(
        service.lookup("bob".into()).await,
        Err(CoreError::NotSignedIn)
    );
    assert_eq!(
        service
            .login("alice".into(), "password123".into(), "web".into(), None)
            .await,
        Err(CoreError::InvalidInput)
    );
    assert!(api.calls().is_empty());
}

#[tokio::test]
async fn refresh_rejection_signs_out_and_non_auth_errors_do_not_refresh() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service.restore(stored("saved-refresh")).await.unwrap();
    api.device_errors([CoreError::Network]);
    assert_eq!(service.list_devices().await, Err(CoreError::Network));
    assert!(service.whoami().await.is_ok());
    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    api.refresh_error(CoreError::Api(HttpErrorCode::TokenReused));
    assert_eq!(
        service.list_devices().await,
        Err(CoreError::Api(HttpErrorCode::TokenReused))
    );
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    assert_eq!(*service.session_stream().borrow(), SessionEvent::SignedOut);
    let mut events = service.session_stream();
    events.borrow_and_update();
    api.refresh_error(CoreError::Network);
    assert_eq!(
        service.restore(stored("saved-refresh")).await,
        Err(CoreError::Network)
    );
    let saved = stored("saved-refresh");
    assert_eq!(
        service.whoami().await,
        Ok(relay_core::SessionIdentity {
            user_id: saved.user_id,
            device_id: saved.device_id,
            session_id: saved.session_id,
        })
    );
    assert!(!events.has_changed().unwrap());
}

#[tokio::test]
async fn simultaneous_requests_share_one_refresh_rotation() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service.restore(stored("saved-refresh")).await.unwrap();
    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    let (first, second) = tokio::join!(service.list_devices(), service.list_devices());
    assert!(first.is_ok());
    assert!(second.is_ok());
    assert_eq!(
        api.calls(),
        [
            "refresh:saved-refresh",
            "devices:rotated-access",
            "refresh:rotated-refresh",
            "devices:rotated-access",
            "devices:rotated-access"
        ]
    );
}

#[tokio::test]
async fn restore_network_failure_keeps_session_and_retries_after_recovery() {
    for error in [CoreError::Network, CoreError::Internal] {
        let api = Fake::default();
        let service = AccountService::new(api.clone());
        let mut events = service.session_stream();
        events.borrow_and_update();
        api.refresh_error(error);
        assert_eq!(service.restore(stored("saved-refresh")).await, Err(error));
        let identity = service.whoami().await.unwrap();
        let saved = stored("saved-refresh");
        assert_eq!(identity.user_id, saved.user_id);
        assert_eq!(identity.device_id, saved.device_id);
        assert_eq!(identity.session_id, saved.session_id);
        assert!(!events.has_changed().unwrap());

        api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
        assert!(service.list_devices().await.unwrap().devices.is_empty());
        assert!(events.has_changed().unwrap());
        assert!(
            matches!(&*events.borrow_and_update(), SessionEvent::Rotated(s) if s == &stored("rotated-refresh"))
        );
        assert_eq!(
            api.calls(),
            [
                "refresh:saved-refresh",
                "devices:",
                "refresh:saved-refresh",
                "devices:rotated-access"
            ]
        );
    }
}

#[tokio::test]
async fn restore_rejected_credential_signs_out_and_emits_event() {
    for code in [
        HttpErrorCode::Unauthorized,
        HttpErrorCode::TokenReused,
        HttpErrorCode::InvalidToken,
    ] {
        let api = Fake::default();
        let service = AccountService::new(api.clone());
        let mut events = service.session_stream();
        events.borrow_and_update();
        api.refresh_error(CoreError::Api(code));
        assert_eq!(
            service.restore(stored("saved-refresh")).await,
            Err(CoreError::Api(code))
        );
        assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
        assert!(events.has_changed().unwrap());
        assert_eq!(*events.borrow_and_update(), SessionEvent::SignedOut);
    }
}

#[tokio::test]
async fn authenticated_refresh_invalid_token_signs_out() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service.restore(stored("saved-refresh")).await.unwrap();
    let mut events = service.session_stream();
    events.borrow_and_update();
    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    api.refresh_error(CoreError::Api(HttpErrorCode::InvalidToken));
    assert_eq!(
        service.list_devices().await,
        Err(CoreError::Api(HttpErrorCode::InvalidToken))
    );
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    assert!(events.has_changed().unwrap());
    assert_eq!(*events.borrow_and_update(), SessionEvent::SignedOut);
}

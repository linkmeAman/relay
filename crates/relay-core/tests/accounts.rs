#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use relay_core::{AccountService, CoreError, HttpErrorCode, SessionEvent, StoredSession};
use support::{Fake, login_response, stored};

#[tokio::test]
async fn a_sign_in_waits_for_a_running_deletion_and_stays_signed_in() {
    let api = Fake::default();
    let (mut accepted, release) = api.gate_deletion();
    let service = std::sync::Arc::new(AccountService::new(api));
    service.restore(stored("saved-refresh")).await.unwrap();
    let deleting = {
        let service = service.clone();
        tokio::spawn(async move { service.delete_account("secret".into()).await })
    };
    support::within("deletion request", accepted.recv())
        .await
        .unwrap();
    let signing_in = {
        let service = service.clone();
        tokio::spawn(async move {
            service
                .login(
                    "alice".into(),
                    "password123".into(),
                    "android".into(),
                    Some("Relay Android".into()),
                )
                .await
        })
    };
    // One thread runs this test: the sign-in goes as far as it can before we go on.
    tokio::task::yield_now().await;
    assert!(!signing_in.is_finished());
    release.send(()).unwrap();
    deleting.await.unwrap().unwrap();
    signing_in.await.unwrap().unwrap();
    assert!(service.whoami().await.is_ok());
}

#[tokio::test]
async fn account_deletion_ends_only_a_confirmed_session_and_never_revokes() {
    use relay_core::{DeletionOutcome, http::AccountDeletionStatus};
    for (status, expected) in [
        (AccountDeletionStatus::Deleted, DeletionOutcome::Deleted),
        (AccountDeletionStatus::InProgress, DeletionOutcome::Unknown),
    ] {
        let api = Fake::default();
        api.deletion_result(Ok(status));
        let service = AccountService::new(api.clone());
        service.restore(stored("saved-refresh")).await.unwrap();
        assert_eq!(
            service
                .delete_account("private-password".into())
                .await
                .unwrap(),
            expected
        );
        assert_eq!(
            service.whoami().await.is_err(),
            status == AccountDeletionStatus::Deleted
        );
        assert!(!api.calls().iter().any(|call| call.starts_with("revoke:")));
    }
}

#[tokio::test]
async fn deletion_errors_do_not_expose_the_password() {
    for error in [
        CoreError::Api(HttpErrorCode::InvalidCredentials),
        CoreError::Api(HttpErrorCode::DeletionUnavailable),
        CoreError::Api(HttpErrorCode::RateLimited),
        CoreError::Network,
        CoreError::NotSignedIn,
    ] {
        let api = Fake::default();
        api.deletion_result(Err(error));
        let service = AccountService::new(api);
        service.restore(stored("saved-refresh")).await.unwrap();
        let result = service
            .delete_account("private-password".into())
            .await
            .unwrap_err();
        assert_eq!(result, error);
        assert!(!format!("{result:?} {result}").contains("private-password"));
        assert!(service.whoami().await.is_ok());
    }
}

#[tokio::test]
async fn all_public_account_flows_use_the_port() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service
        .register("alice".into(), "a@example.org".into(), "password123".into())
        .await
        .unwrap();
    service
        .verify_email(
            "a@example.org".into(),
            "483920".into(),
            "chosen-password123".into(),
            None,
        )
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
async fn failed_logout_clears_session_and_current_device_revoke_still_signs_out() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service.restore(stored("saved-refresh")).await.unwrap();
    api.revoke_error(CoreError::Network);
    assert_eq!(service.logout().await, Err(CoreError::Network));
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    assert_eq!(*service.session_stream().borrow(), SessionEvent::SignedOut);
    service.restore(stored("saved-refresh")).await.unwrap();
    service.revoke_device(stored("").device_id).await.unwrap();
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
}

/// The first call waits behind a restore that puts the next session in place (ADR-061).
#[tokio::test]
async fn a_late_logout_for_an_ended_session_leaves_the_next_one_alone() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    let ended = stored("ended");
    let next = StoredSession {
        session_id: "00000000-0000-0000-0000-000000000004".parse().unwrap(),
        ..stored("next")
    };
    service.restore(ended.clone()).await.unwrap();
    let (mut accepted, release) = api.gate_refresh();
    let mut restoring = std::pin::pin!(service.restore(next.clone()));
    let mut late = std::pin::pin!(service.logout_session(ended.session_id));
    tokio::select! {
        biased;
        _ = &mut restoring => panic!("the restore did not wait"),
        _ = &mut late => panic!("the logout did not wait"),
        started = support::within("the refresh", accepted.recv()) => started.unwrap(),
    };
    release.send(()).unwrap();
    let (restored, late) = support::within("both", async { tokio::join!(restoring, late) }).await;
    restored.unwrap();
    assert_eq!(late, Err(CoreError::NotSignedIn));
    assert_eq!(service.whoami().await.unwrap().session_id, next.session_id);
    assert!(matches!(
        &*service.session_stream().borrow(),
        SessionEvent::Rotated(_)
    ));
    assert!(!api.calls().iter().any(|call| call.starts_with("revoke")));

    // The session it means is signed out, and a repeat has nothing left to do.
    service.logout_session(next.session_id).await.unwrap();
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    service.logout_session(next.session_id).await.unwrap();
    let revokes = api.calls().into_iter().filter(|c| c.starts_with("revoke"));
    assert_eq!(revokes.count(), 1);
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
        Ok(stored("saved-refresh"))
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
        assert_eq!(
            service.restore(stored("saved-refresh")).await,
            Ok(stored("saved-refresh"))
        );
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

#[tokio::test]
async fn malformed_refresh_expiry_still_publishes_rotated_credentials() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    api.refresh_response(relay_core::http::RefreshResponse {
        access_token: "new-access".into(),
        refresh_token: "new-refresh".into(),
        access_expires_at: "invalid-expiry".into(),
    });
    assert!(
        service.restore(stored("saved")).await.is_ok(),
        "an unparsable expiry must not block sign-in"
    );
    assert!(service.whoami().await.is_ok());
    assert!(
        matches!(&*service.session_stream().borrow(), SessionEvent::Rotated(s) if s.refresh_token == "new-refresh")
    );
}

#[tokio::test]
async fn logout_with_expired_access_revokes_after_private_refresh() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service.restore(stored("saved-refresh")).await.unwrap();
    api.refresh_response(relay_core::http::RefreshResponse {
        access_token: "private-access".into(),
        refresh_token: "private-refresh".into(),
        access_expires_at: "2099-01-01T00:00:00Z".into(),
    });
    api.revoke_error(CoreError::Api(HttpErrorCode::Unauthorized));
    service.logout().await.unwrap();
    let calls = api.calls();
    assert_eq!(
        calls[calls.len() - 3..],
        [
            "revoke:rotated-access:current",
            "refresh:rotated-refresh",
            "revoke:private-access:current",
        ],
        "expired access must not skip remote revocation"
    );
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    assert_eq!(*service.session_stream().borrow(), SessionEvent::SignedOut);
}

#[tokio::test]
async fn me_refreshes_once_after_unauthorized() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service.restore(stored("saved-refresh")).await.unwrap();
    api.me_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    assert_eq!(service.me().await.unwrap().handle, "alice");
    let calls = api.calls();
    assert_eq!(
        calls[calls.len() - 3..],
        [
            "me:rotated-access",
            "refresh:rotated-refresh",
            "me:rotated-access"
        ]
    );
}

#[tokio::test]
async fn restore_transient_api_errors_keep_provisional_session_and_rotate_later() {
    for error in [
        CoreError::Api(HttpErrorCode::Internal),
        CoreError::Api(HttpErrorCode::RateLimited),
    ] {
        let api = Fake::default();
        let service = AccountService::new(api.clone());
        let mut events = service.session_stream();
        events.borrow_and_update();
        api.refresh_error(error);
        let saved = stored("saved-refresh");
        assert_eq!(service.restore(saved.clone()).await, Ok(saved.clone()));
        assert_eq!(
            service.whoami().await,
            Ok(relay_core::SessionIdentity {
                user_id: saved.user_id,
                device_id: saved.device_id,
                session_id: saved.session_id,
            })
        );
        assert!(!events.has_changed().unwrap());

        api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
        assert!(service.list_devices().await.unwrap().devices.is_empty());
        assert!(events.has_changed().unwrap());
        assert!(
            matches!(&*events.borrow_and_update(), SessionEvent::Rotated(s) if s == &stored("rotated-refresh"))
        );
    }
}

#[tokio::test]
async fn restore_invalid_input_and_non_transient_api_errors_fail() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    let mut events = service.session_stream();
    events.borrow_and_update();
    assert_eq!(
        service.restore(stored("")).await,
        Err(CoreError::InvalidInput)
    );
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    assert!(!events.has_changed().unwrap());
    assert!(api.calls().is_empty());

    for code in [
        HttpErrorCode::InvalidRequest,
        HttpErrorCode::NotFound,
        HttpErrorCode::DeviceLimit,
        HttpErrorCode::EmailNotVerified,
        HttpErrorCode::InvalidCredentials,
        HttpErrorCode::InvalidCode,
        HttpErrorCode::HandleTaken,
    ] {
        api.refresh_error(CoreError::Api(code));
        assert_eq!(
            service.restore(stored("saved-refresh")).await,
            Err(CoreError::Api(code))
        );
        assert!(!events.has_changed().unwrap());
    }
}

#[tokio::test]
async fn logout_after_offline_provisional_restore_signs_out_cleanly() {
    // Online recovery during logout: revokes after private refresh and signs out.
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    api.refresh_error(CoreError::Network);
    let saved = stored("saved-refresh");
    assert_eq!(service.restore(saved.clone()).await, Ok(saved));
    api.revoke_error(CoreError::Api(HttpErrorCode::Unauthorized));
    service.logout().await.unwrap();
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    assert_eq!(*service.session_stream().borrow(), SessionEvent::SignedOut);
    assert_eq!(
        api.calls(),
        [
            "refresh:saved-refresh",
            "revoke::current",
            "refresh:saved-refresh",
            "revoke:rotated-access:current",
        ]
    );

    // Offline logout: still clears local state and emits SignedOut.
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    api.refresh_error(CoreError::Network);
    service.restore(stored("saved-refresh")).await.unwrap();
    api.revoke_error(CoreError::Network);
    assert_eq!(service.logout().await, Err(CoreError::Network));
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    assert_eq!(*service.session_stream().borrow(), SessionEvent::SignedOut);
}

#[tokio::test]
async fn interleaved_logout_and_login_during_gated_restore_serialize_cleanly() {
    for fail_restore in [true, false] {
        let api = Fake::default();
        let service = std::sync::Arc::new(AccountService::new(api.clone()));
        let (mut accepted, release) = api.gate_refresh();
        if fail_restore {
            api.refresh_error(CoreError::Network);
        }

        let restoring = {
            let service = service.clone();
            tokio::spawn(async move { service.restore(stored("gated-refresh")).await })
        };
        let started = support::within("the gated refresh", accepted.recv()).await;
        assert_eq!(started.unwrap(), "gated-refresh");

        let logging_out = {
            let service = service.clone();
            tokio::spawn(async move { service.logout().await })
        };
        let logging_in = {
            let service = service.clone();
            tokio::spawn(async move {
                service
                    .login(
                        "alice".into(),
                        "password123".into(),
                        "android".into(),
                        Some("Relay Android".into()),
                    )
                    .await
            })
        };
        tokio::task::yield_now().await;
        assert!(!logging_out.is_finished());
        assert!(!logging_in.is_finished());

        release.send(()).unwrap();
        let restored = support::within("restore", restoring).await.unwrap();
        assert!(restored.is_ok());
        support::within("logout", logging_out)
            .await
            .unwrap()
            .unwrap();
        let logged_in = support::within("login", logging_in).await.unwrap().unwrap();
        assert_eq!(logged_in, stored("refresh-secret"));
        assert!(service.whoami().await.is_ok());
        assert_eq!(
            api.calls()
                .iter()
                .filter(|c| c.as_str() == "refresh:gated-refresh")
                .count(),
            1
        );
    }
}

#[tokio::test]
async fn refresh_not_signed_in_does_not_sign_out() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    service.restore(stored("saved-refresh")).await.unwrap();
    let mut events = service.session_stream();
    events.borrow_and_update();

    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    api.refresh_error(CoreError::NotSignedIn);
    assert_eq!(service.list_devices().await, Err(CoreError::NotSignedIn));
    assert!(service.whoami().await.is_ok());
    assert!(!events.has_changed().unwrap());

    // Restore returning NotSignedIn from refresh does not emit SignedOut either.
    api.refresh_error(CoreError::NotSignedIn);
    assert_eq!(
        service.restore(stored("saved-refresh")).await,
        Err(CoreError::NotSignedIn)
    );
    assert!(!events.has_changed().unwrap());
}

#[tokio::test]
async fn verify_email_forwards_password_and_optional_handle_without_caching_or_leaking() {
    let api = Fake::default();
    let service = AccountService::new(api.clone());
    let mut events = service.session_stream();
    events.borrow_and_update();
    let secret = "chosen-verify-password-123";

    api.verify_errors([
        CoreError::Api(HttpErrorCode::HandleTaken),
        CoreError::Api(HttpErrorCode::InvalidCode),
        CoreError::Api(HttpErrorCode::InvalidRequest),
    ]);

    for expected in [
        HttpErrorCode::HandleTaken,
        HttpErrorCode::InvalidCode,
        HttpErrorCode::InvalidRequest,
    ] {
        let err = service
            .verify_email(
                "a@example.org".into(),
                "483920".into(),
                secret.into(),
                Some("alice_2".into()),
            )
            .await
            .unwrap_err();
        assert_eq!(err, CoreError::Api(expected));
        assert_eq!(err.code(), expected.as_str());
        let text = format!("{err:?} {err} {service:?}");
        assert!(!text.contains(secret));
        assert!(!text.contains("483920"));
    }

    service
        .verify_email(
            "a@example.org".into(),
            "483920".into(),
            secret.into(),
            Some("alice_3".into()),
        )
        .await
        .unwrap();

    let sent = api.last_verify().unwrap();
    assert_eq!(sent.email, "a@example.org");
    assert_eq!(sent.code, "483920");
    assert_eq!(sent.new_password, secret);
    assert_eq!(sent.handle.as_deref(), Some("alice_3"));
    assert_eq!(service.whoami().await, Err(CoreError::NotSignedIn));
    assert!(!events.has_changed().unwrap());
}

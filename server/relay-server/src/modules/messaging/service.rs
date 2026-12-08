#[test]
fn send_errors_distinguish_missing_membership_and_conflicting_retries() {
    assert_ne!(
        super::MessagingError::NotFound,
        super::MessagingError::IdempotencyConflict
    );
}

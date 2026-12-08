//! Plain-text auth mail and the delivery port (E1 reviewer decisions; SEC-001).

use std::future::Future;

/// An email payload. Intentionally has no Debug implementation to protect tokens and addresses.
#[derive(Clone, PartialEq, Eq)]
pub struct OutgoingEmail {
    pub to: String,
    pub subject: String,
    pub text_body: String,
}

/// Safe error categories; provider diagnostics and credentials are never retained.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EmailError {
    #[error("invalid email configuration")]
    Configuration,
    #[error("invalid email message")]
    InvalidMessage,
    #[error("email delivery failed")]
    Delivery,
}

/// Delivers a plain-text email to a syntactically valid mailbox.
/// Success means accepted by the delivery provider, not confirmed inbox delivery.
pub trait EmailSender: Send + Sync {
    fn send(&self, msg: OutgoingEmail) -> impl Future<Output = Result<(), EmailError>> + Send;
}

/// Builds verification mail from a configured base URL (without trailing slash) and base64url token.
pub fn verification_email(to: &str, base_url: &str, token: &str) -> OutgoingEmail {
    OutgoingEmail {
        to: to.to_owned(),
        subject: "Verify your email".to_owned(),
        text_body: format!(
            "Verify your email:\n{base_url}/verify-email?token={token}\n\nUsing the relay CLI? Run:\nrelay verify {token}\n\nThis link is valid for 24 hours."
        ),
    }
}

/// Builds reset mail from a configured base URL (without trailing slash) and base64url token.
pub fn password_reset_email(to: &str, base_url: &str, token: &str) -> OutgoingEmail {
    OutgoingEmail {
        to: to.to_owned(),
        subject: "Reset your password".to_owned(),
        text_body: format!(
            "Reset your password:\n{base_url}/reset-password?token={token}\n\nUsing the relay CLI? Run:\nrelay reset-password {token}\n\nThis link is valid for 1 hour."
        ),
    }
}

/// In-memory delivery double for unit tests and downstream tests using the testing feature.
#[cfg(any(test, feature = "testing"))]
#[derive(Default)]
pub struct RecordingEmailSender {
    messages: tokio::sync::Mutex<Vec<OutgoingEmail>>,
}

#[cfg(any(test, feature = "testing"))]
impl RecordingEmailSender {
    /// Returns a snapshot without draining previously recorded messages.
    pub async fn messages(&self) -> Vec<OutgoingEmail> {
        self.messages.lock().await.clone()
    }
}

#[cfg(any(test, feature = "testing"))]
impl EmailSender for RecordingEmailSender {
    async fn send(&self, msg: OutgoingEmail) -> Result<(), EmailError> {
        self.messages.lock().await.push(msg);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) async fn sender_contract(
        sender: &impl EmailSender,
    ) -> Result<OutgoingEmail, EmailError> {
        let msg = verification_email("alice@example.com", "https://relay.example", "a_b-C9");
        sender.send(msg.clone()).await?;
        Ok(msg)
    }

    #[tokio::test]
    async fn recording_sender_passes_contract() -> Result<(), EmailError> {
        let sender = RecordingEmailSender::default();
        let msg = sender_contract(&sender).await?;
        assert!(sender.messages().await == vec![msg]);
        Ok(())
    }

    #[test]
    fn verification_message_has_recipient_link_and_lifetime() {
        let msg = verification_email("alice@example.com", "https://relay.example", "a_b-C9");
        assert_eq!(msg.to, "alice@example.com");
        assert!(!msg.subject.is_empty());
        assert!(
            msg.text_body
                .contains("https://relay.example/verify-email?token=a_b-C9")
        );
        assert!(msg.text_body.contains("valid for 24 hours"));
        assert!(!msg.text_body.contains("reset-password"));
        assert_eq!(
            msg.text_body,
            "Verify your email:\nhttps://relay.example/verify-email?token=a_b-C9\n\nUsing the relay CLI? Run:\nrelay verify a_b-C9\n\nThis link is valid for 24 hours."
        );
    }

    #[test]
    fn reset_message_has_recipient_link_and_lifetime() {
        let msg = password_reset_email("bob@example.com", "https://relay.example", "d_E-f0");
        assert_eq!(msg.to, "bob@example.com");
        assert!(!msg.subject.is_empty());
        assert!(
            msg.text_body
                .contains("https://relay.example/reset-password?token=d_E-f0")
        );
        assert!(msg.text_body.contains("valid for 1 hour"));
        assert!(!msg.text_body.contains("verify-email"));
        assert_eq!(
            msg.text_body,
            "Reset your password:\nhttps://relay.example/reset-password?token=d_E-f0\n\nUsing the relay CLI? Run:\nrelay reset-password d_E-f0\n\nThis link is valid for 1 hour."
        );
    }

    #[tokio::test]
    async fn recording_sender_preserves_messages_in_order() -> Result<(), EmailError> {
        async fn send(sender: &impl EmailSender, msg: OutgoingEmail) -> Result<(), EmailError> {
            sender.send(msg).await
        }
        let sender = RecordingEmailSender::default();
        assert!(sender.messages().await.is_empty());
        let verification =
            verification_email("alice@example.com", "https://relay.example", "token1");
        let reset = password_reset_email("bob@example.com", "https://relay.example", "token2");
        send(&sender, verification.clone()).await?;
        send(&sender, reset.clone()).await?;
        let messages = sender.messages().await;
        assert!(messages == vec![verification, reset]);
        assert_eq!(sender.messages().await.len(), 2);
        Ok(())
    }
}

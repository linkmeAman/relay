//! Plain-text auth mail and the delivery port (ADR-031 "Emails"; SEC-001).
//!
//! Both templates carry a six-digit code: the code is only ever in the mail
//! body and, for verification, in the subject. It never reaches `tracing`, a
//! metric or an error message.

use std::future::Future;

/// An email payload. Intentionally has no Debug implementation to protect codes and addresses.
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

/// Builds verification mail for a six-digit code (ADR-031 "Emails", ADR-051).
pub fn verification_email(to: &str, code: &str) -> OutgoingEmail {
    OutgoingEmail {
        to: to.to_owned(),
        subject: format!("{code} is your Relay code"),
        text_body: format!(
            "{code}\n\nIt expires in 30 minutes. Finish by choosing your password in Relay.\nIf you didn't start this signup, ignore this email. Never share this code.\n\nUsing the relay CLI? Run:\nrelay verify --email <your email> {code} [--handle <replacement>]"
        ),
    }
}

/// Builds password-reset mail for a six-digit code (ADR-031 "Emails").
pub fn password_reset_email(to: &str, code: &str) -> OutgoingEmail {
    OutgoingEmail {
        to: to.to_owned(),
        subject: "Reset your Relay password".to_owned(),
        text_body: format!(
            "{code}\n\nIt expires in 15 minutes. If you didn't ask for this, ignore this email.\n\nUsing the relay CLI? Run:\nrelay reset-password --email <your email> {code}"
        ),
    }
}

/// In-memory delivery double for unit tests and downstream tests using the testing feature.
#[cfg(any(test, feature = "testing"))]
#[derive(Default)]
pub struct RecordingEmailSender {
    pub(crate) messages: tokio::sync::Mutex<Vec<OutgoingEmail>>,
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
        let msg = verification_email("alice@example.com", "483920");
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
    fn verification_message_has_code_lifetime_and_cli_hint() {
        let msg = verification_email("alice@example.com", "483920");
        assert_eq!(msg.to, "alice@example.com");
        assert_eq!(msg.subject, "483920 is your Relay code");
        assert_eq!(
            msg.text_body,
            "483920\n\nIt expires in 30 minutes. Finish by choosing your password in Relay.\nIf you didn't start this signup, ignore this email. Never share this code.\n\nUsing the relay CLI? Run:\nrelay verify --email <your email> 483920 [--handle <replacement>]"
        );
        assert!(!msg.text_body.contains("http"));
    }

    #[test]
    fn reset_message_has_no_code_in_subject_and_a_short_lifetime() {
        let msg = password_reset_email("bob@example.com", "720145");
        assert_eq!(msg.to, "bob@example.com");
        assert_eq!(msg.subject, "Reset your Relay password");
        assert_eq!(
            msg.text_body,
            "720145\n\nIt expires in 15 minutes. If you didn't ask for this, ignore this email.\n\nUsing the relay CLI? Run:\nrelay reset-password --email <your email> 720145"
        );
        assert!(!msg.text_body.contains("http"));
    }

    #[tokio::test]
    async fn recording_sender_preserves_messages_in_order() -> Result<(), EmailError> {
        async fn send(sender: &impl EmailSender, msg: OutgoingEmail) -> Result<(), EmailError> {
            sender.send(msg).await
        }
        let sender = RecordingEmailSender::default();
        assert!(sender.messages().await.is_empty());
        let verification = verification_email("alice@example.com", "111111");
        let reset = password_reset_email("bob@example.com", "222222");
        send(&sender, verification.clone()).await?;
        send(&sender, reset.clone()).await?;
        let messages = sender.messages().await;
        assert!(messages == vec![verification, reset]);
        assert_eq!(sender.messages().await.len(), 2);
        Ok(())
    }
}

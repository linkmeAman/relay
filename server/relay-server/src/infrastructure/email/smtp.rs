//! SMTP delivery through lettre; error mapping excludes all provider diagnostics (SEC-001).

use crate::modules::auth::email::{EmailError, EmailSender, OutgoingEmail};
use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{Mailbox, header::ContentType},
};

/// SMTP adapter with an explicitly configured transport and sender mailbox.
pub struct SmtpEmailSender {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
}

impl SmtpEmailSender {
    /// Validates configuration without connecting. Deployed URLs must use smtps or tls=required;
    /// plaintext SMTP is only for local development/test loopback (SEC-023).
    pub fn from_url(url: &str, from: &str) -> Result<Self, EmailError> {
        let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
            .map_err(|_| EmailError::Configuration)?
            .build();
        let from = from.parse().map_err(|_| EmailError::Configuration)?;
        Ok(Self { transport, from })
    }
}

impl EmailSender for SmtpEmailSender {
    async fn send(&self, msg: OutgoingEmail) -> Result<(), EmailError> {
        let to = msg.to.parse().map_err(|_| EmailError::InvalidMessage)?;
        let message = Message::builder()
            .from(self.from.clone())
            .to(to)
            .subject(msg.subject)
            .header(ContentType::TEXT_PLAIN)
            .body(msg.text_body)
            .map_err(|_| EmailError::InvalidMessage)?;
        self.transport
            .send(message)
            .await
            .map(|_| ())
            .map_err(|_| EmailError::Delivery)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::modules::auth::email::{tests::sender_contract, verification_email};
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
        time::Duration,
    };

    // Local protocol peer exercises lettre's real SMTP path without an external service.
    fn smtp_peer(reply: &'static str) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("smtp://{}", listener.local_addr().unwrap());
        let peer = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let reader = BufReader::new(stream.try_clone().unwrap());
            stream.write_all(b"220 localhost ready\r\n").unwrap();
            let mut body = String::new();
            let mut in_data = false;
            for line in reader.lines() {
                let line = line.unwrap();
                if in_data {
                    if line == "." {
                        stream.write_all(reply.as_bytes()).unwrap();
                        break;
                    }
                    body.push_str(&line);
                    body.push('\n');
                } else if line == "DATA" {
                    in_data = true;
                    stream.write_all(b"354 send message\r\n").unwrap();
                } else {
                    stream.write_all(b"250 OK\r\n").unwrap();
                }
            }
            body
        });
        (url, peer)
    }

    #[tokio::test]
    async fn smtp_sender_passes_contract_and_sends_plain_text() -> Result<(), EmailError> {
        let (url, peer) = smtp_peer("250 queued\r\n");
        let sender = SmtpEmailSender::from_url(&url, "sender@example.com")?;
        let msg = sender_contract(&sender).await?;
        let wire = peer.join().unwrap();
        assert!(wire.contains("From: sender@example.com"));
        assert!(wire.contains(&format!("To: {}", msg.to)));
        assert!(wire.contains(&format!("Subject: {}", msg.subject)));
        assert!(wire.contains("Content-Type: text/plain; charset=utf-8"));
        assert!(wire.contains(&msg.text_body));
        Ok(())
    }

    #[tokio::test]
    async fn delivery_errors_are_redacted() -> Result<(), EmailError> {
        let (url, peer) = smtp_peer("550 secret-token alice@example.com\r\n");
        let sender = SmtpEmailSender::from_url(&url, "sender@example.com")?;
        let msg = verification_email("alice@example.com", "https://relay.example", "secret-token");
        let error = sender.send(msg).await.unwrap_err();
        peer.join().unwrap();
        assert!(matches!(error, EmailError::Delivery));
        assert_eq!(error.to_string(), "email delivery failed");
        assert_eq!(format!("{error:?}"), "Delivery");
        assert!(std::error::Error::source(&error).is_none());
        Ok(())
    }

    #[test]
    fn malformed_url_is_rejected_without_leaking_credentials() {
        let result = SmtpEmailSender::from_url(
            "https://smtp-user:secret-password@example.com",
            "sender@example.com",
        );
        assert!(matches!(result, Err(EmailError::Configuration)));
        if let Err(error) = result {
            assert_eq!(error.to_string(), "invalid email configuration");
            assert_eq!(format!("{error:?}"), "Configuration");
        }
    }

    #[test]
    fn invalid_from_address_is_rejected() {
        assert!(matches!(
            SmtpEmailSender::from_url("smtp://127.0.0.1:1025", "invalid-address"),
            Err(EmailError::Configuration)
        ));
    }

    #[test]
    fn smtp_configuration_builds_without_connecting() {
        assert!(SmtpEmailSender::from_url("smtp://127.0.0.1:1025", "sender@example.com").is_ok());
        assert!(
            SmtpEmailSender::from_url("smtps://smtp.example.com", "sender@example.com").is_ok()
        );
    }

    #[tokio::test]
    async fn invalid_recipient_is_rejected_before_connecting() -> Result<(), EmailError> {
        let sender = SmtpEmailSender::from_url("smtp://127.0.0.1:1025", "sender@example.com")?;
        let msg = verification_email("invalid-address", "https://relay.example", "secret-token");
        assert!(matches!(
            sender.send(msg).await,
            Err(EmailError::InvalidMessage)
        ));
        Ok(())
    }
}

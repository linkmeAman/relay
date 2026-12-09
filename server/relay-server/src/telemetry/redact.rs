use std::io::{self, Write};
use tracing_subscriber::fmt::MakeWriter;

#[derive(Clone, Debug)]
pub struct RedactingMakeWriter<M>(M);

impl<M> RedactingMakeWriter<M> {
    pub fn new(inner: M) -> Self {
        Self(inner)
    }
}

impl<'a, M> MakeWriter<'a> for RedactingMakeWriter<M>
where
    M: for<'b> MakeWriter<'b> + 'static,
{
    type Writer = RedactingWriter<<M as MakeWriter<'a>>::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter {
            inner: self.0.make_writer(),
            buf: Vec::new(),
        }
    }
}

pub struct RedactingWriter<W: Write> {
    inner: W,
    buf: Vec<u8>,
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(buf);
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            let redacted = redact_line(&line);
            self.inner.write_all(redacted.as_bytes())?;
            self.inner.write_all(b"\n")?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() {
            let line = std::mem::take(&mut self.buf);
            let redacted = redact_line(&line);
            self.inner.write_all(redacted.as_bytes())?;
            self.inner.write_all(b"\n")?;
        }
        self.inner.flush()
    }
}

impl<W: Write> Drop for RedactingWriter<W> {
    fn drop(&mut self) {
        if !self.buf.is_empty() {
            let line = std::mem::take(&mut self.buf);
            let redacted = redact_line(&line);
            let _ = self.inner.write_all(redacted.as_bytes());
            let _ = self.inner.write_all(b"\n");
        }
    }
}

fn redact_line(line: &[u8]) -> String {
    let Ok(mut value) = serde_json::from_slice::<serde_json::Value>(line) else {
        // Fail closed: never emit unparseable log content.
        return "{\"redaction_error\":true}".to_owned();
    };
    redact_value(&mut value);
    serde_json::to_string(&value).unwrap_or_else(|_| "{\"redaction_error\":true}".to_owned())
}

fn redact_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if is_sensitive_key(k) {
                    *v = serde_json::Value::String("[REDACTED]".to_owned());
                } else {
                    redact_value(v);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                redact_value(item);
            }
        }
        serde_json::Value::String(s) if looks_like_credential(s) => {
            *s = "[REDACTED]".to_owned();
        }
        serde_json::Value::String(_) => {}
        _ => {}
    }
}

fn is_sensitive_key(key: &str) -> bool {
    if is_allowlisted_key(key) {
        return false;
    }
    let k = key.to_ascii_lowercase();
    [
        "token",
        "password",
        "passwd",
        "secret",
        "authorization",
        "cookie",
        "body",
        "key",
        "credential",
        "otp",
    ]
    .iter()
    .any(|needle| k.contains(needle))
}

fn is_allowlisted_key(key: &str) -> bool {
    // Safe identifiers that contain sensitive-looking substrings.
    matches!(
        key.to_ascii_lowercase().as_str(),
        "token_kind" | "key_id" | "kid" | "body_len"
    )
}

fn looks_like_credential(value: &str) -> bool {
    // Detect credentials anywhere (not just prefixes) so embedded secrets don't leak (SEC-001).
    let lower = value.to_ascii_lowercase();
    if contains_bearer_token(&lower) {
        return true;
    }
    [
        "v4.local.",
        "v4.public.",
        "k4.local.",
        "k4.secret.",
        "k4.public.",
        "-----begin",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn contains_bearer_token(lower: &str) -> bool {
    // case-insensitive "bearer " followed by a non-space
    let mut rest = lower;
    while let Some(pos) = rest.find("bearer ") {
        let after = pos + "bearer ".len();
        if rest[after..]
            .chars()
            .next()
            .is_some_and(|c| !c.is_whitespace())
        {
            return true;
        }
        rest = &rest[after..];
    }
    false
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl<'a> MakeWriter<'a> for Buf {
        type Writer = BufWriter;
        fn make_writer(&'a self) -> Self::Writer {
            BufWriter(self.0.clone())
        }
    }
    struct BufWriter(Arc<Mutex<Vec<u8>>>);
    impl Write for BufWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("lock").extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn redact_one(line: &str) -> serde_json::Value {
        serde_json::from_str(&redact_line(line.as_bytes())).expect("json")
    }

    #[test]
    fn redacts_sensitive_keys_at_top_level_span_and_nested() {
        let v = redact_one(
            r#"{"password":"p","fields":{"access_token":"t"},"spans":[{"span":{"authorization":"Bearer abc","nested":{"refresh_token":"r"}}}],"ok":"y"}"#,
        );
        assert_eq!(v["password"], "[REDACTED]");
        assert_eq!(v["fields"]["access_token"], "[REDACTED]");
        assert_eq!(v["spans"][0]["span"]["authorization"], "[REDACTED]");
        assert_eq!(
            v["spans"][0]["span"]["nested"]["refresh_token"],
            "[REDACTED]"
        );
        assert_eq!(v["ok"], "y");
    }

    #[test]
    fn allowlisted_keys_are_kept() {
        let v = redact_one(r#"{"token_kind":"bearer","key_id":"k1","kid":"k2","body_len":42}"#);
        assert_eq!(v["token_kind"], "bearer");
        assert_eq!(v["key_id"], "k1");
        assert_eq!(v["kid"], "k2");
        assert_eq!(v["body_len"], 42);
    }

    #[test]
    fn credential_like_values_redacted_under_innocent_keys() {
        // The key marker is split with concat! so the SEC-032 secret scanner does not
        // flag this fake fixture; the value under test is unchanged.
        let v = redact_one(concat!(
            r#"{"note":"Bearer secretstuff","k":"v4.public.abc","p":"v4.local.def","pk":"-----BEGIN "#,
            r#"PRIVATE KEY-----","q":"k4.secret.x"}"#,
        ));
        assert_eq!(v["note"], "[REDACTED]");
        assert_eq!(v["k"], "[REDACTED]");
        assert_eq!(v["p"], "[REDACTED]");
        assert_eq!(v["pk"], "[REDACTED]");
        assert_eq!(v["q"], "[REDACTED]");
    }

    #[test]
    fn redacts_credentials_embedded_in_message_field() {
        let v = redact_one(r#"{"message":"upstream rejected bearer abc.def","level":"INFO"}"#);
        assert_eq!(v["message"], "[REDACTED]");
        assert_eq!(v["level"], "INFO");
    }

    #[test]
    fn redacts_credentials_embedded_in_span_field() {
        let v = redact_one(r#"{"spans":[{"span":{"note":"login failed for v4.public.xxxx"}}]}"#);
        assert_eq!(v["spans"][0]["span"]["note"], "[REDACTED]");
    }

    #[test]
    fn redacts_every_embedded_credential_form() {
        let cases = [
            ("upstream rejected Bearer abc.def", "Bearer"),
            ("login failed for v4.public.xxxx", "v4.public"),
            ("login failed for v4.local.xxxx", "v4.local"),
            ("loaded key=k4.secret.xxxx", "k4.secret"),
            ("loaded key=k4.local.xxxx", "k4.local"),
            ("loaded key=k4.public.xxxx", "k4.public"),
            (concat!("pem -----BEGIN ", "PRIVATE KEY-----"), "-----BEGIN"),
        ];
        for (embedded, label) in cases {
            let v = redact_one(&format!(r#"{{"note":"{embedded}"}}"#));
            assert_eq!(v["note"], "[REDACTED]", "{label} was not redacted");
        }
    }

    #[test]
    fn invalid_json_fails_closed() {
        assert_eq!(
            redact_line(b"not json {"),
            "{\"redaction_error\":true}".to_owned()
        );
    }

    #[test]
    fn handles_multiline_write() {
        let buf = Buf::default();
        let mut w = RedactingWriter {
            inner: buf.make_writer(),
            buf: Vec::new(),
        };
        write!(w, "{{\"password\":\"x\"}}\n{{\"ok\":1}}\n").expect("write");
        w.flush().expect("flush");
        let out = String::from_utf8(buf.0.lock().expect("lock").clone()).expect("utf8");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2);
        let first: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        let second: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(first["password"], "[REDACTED]");
        assert_eq!(second["ok"], 1);
    }
}

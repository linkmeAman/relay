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

impl<W: Write> RedactingWriter<W> {
    fn write_redacted_line(&mut self, line: &[u8]) -> io::Result<()> {
        let mut out = redact_line(line).into_bytes();
        out.push(b'\n');
        self.inner.write_all(&out)
    }
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(buf);
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            self.write_redacted_line(&line)?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() {
            let line = std::mem::take(&mut self.buf);
            self.write_redacted_line(&line)?;
        }
        self.inner.flush()
    }
}

impl<W: Write> Drop for RedactingWriter<W> {
    fn drop(&mut self) {
        if !self.buf.is_empty() {
            let line = std::mem::take(&mut self.buf);
            if self.write_redacted_line(&line).is_err() {
                // Separate a partial record from the next one even after an error.
                let _ = self.inner.write_all(b"\n");
            }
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

    #[test]
    fn concurrent_json_log_lines_do_not_interleave() {
        use std::sync::{Barrier, Condvar};
        use std::time::{Duration, Instant};

        struct TimedBarrier {
            arrived: Mutex<usize>,
            cv: Condvar,
            parties: usize,
            timeout: Duration,
        }

        impl TimedBarrier {
            fn new(parties: usize, timeout: Duration) -> Self {
                Self {
                    arrived: Mutex::new(0),
                    cv: Condvar::new(),
                    parties,
                    timeout,
                }
            }

            fn wait(&self) {
                let mut arrived = self.arrived.lock().expect("lock");
                *arrived += 1;
                if *arrived >= self.parties {
                    self.cv.notify_all();
                    return;
                }
                let deadline = Instant::now() + self.timeout;
                while *arrived < self.parties {
                    let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                        break;
                    };
                    let (guard, res) = self.cv.wait_timeout(arrived, rem).expect("lock");
                    arrived = guard;
                    if res.timed_out() {
                        break;
                    }
                }
                assert!(*arrived >= self.parties, "barrier timed out");
            }
        }

        #[derive(Clone)]
        struct BarrierMakeWriter {
            out: Arc<Mutex<Vec<u8>>>,
            barrier: Arc<TimedBarrier>,
        }

        impl<'a> MakeWriter<'a> for BarrierMakeWriter {
            type Writer = BarrierWriter;
            fn make_writer(&'a self) -> Self::Writer {
                BarrierWriter {
                    out: Arc::clone(&self.out),
                    barrier: Arc::clone(&self.barrier),
                }
            }
        }

        struct BarrierWriter {
            out: Arc<Mutex<Vec<u8>>>,
            barrier: Arc<TimedBarrier>,
        }

        impl Write for BarrierWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.out.lock().expect("lock").extend_from_slice(buf);
                if !buf.ends_with(b"\n") {
                    self.barrier.wait();
                }
                Ok(buf.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let out = Arc::new(Mutex::new(Vec::new()));
        let make_writer = BarrierMakeWriter {
            out: Arc::clone(&out),
            barrier: Arc::new(TimedBarrier::new(2, Duration::from_secs(2))),
        };
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(RedactingMakeWriter::new(make_writer))
            .finish();
        let dispatch = Arc::new(tracing::Dispatch::new(subscriber));

        let start = Arc::new(Barrier::new(2));
        let handles: Vec<_> = ["event_one", "event_two"]
            .into_iter()
            .map(|msg| {
                let dispatch = Arc::clone(&dispatch);
                let start = Arc::clone(&start);
                std::thread::spawn(move || {
                    start.wait();
                    tracing::dispatcher::with_default(&dispatch, || {
                        tracing::info!(token = "secret-val", "{msg}");
                    });
                })
            })
            .collect();

        for handle in handles {
            handle.join().expect("thread");
        }

        let captured = String::from_utf8(out.lock().expect("lock").clone()).expect("utf8");
        let lines: Vec<&str> = captured.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(lines.len(), 2, "expected 2 log lines, got: {captured}");
        for line in lines {
            let parsed: serde_json::Value =
                serde_json::from_str(line).expect("each line must parse as one JSON object");
            assert!(parsed.is_object(), "line must be a JSON object: {line}");
        }
    }

    #[test]
    fn write_flush_and_drop_emit_newline_terminated_single_writes() {
        #[derive(Clone, Default)]
        struct ChunkRecorder(Arc<Mutex<Vec<Vec<u8>>>>);

        struct ChunkWriter(Arc<Mutex<Vec<Vec<u8>>>>);
        impl Write for ChunkWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.0.lock().expect("lock").push(buf.to_vec());
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let chunks = ChunkRecorder::default();
        let mut w = RedactingWriter {
            inner: ChunkWriter(Arc::clone(&chunks.0)),
            buf: Vec::new(),
        };
        w.flush().expect("empty flush");
        assert!(chunks.0.lock().expect("lock").is_empty());
        w.write_all(b"{\"password\":").expect("first part");
        assert!(chunks.0.lock().expect("lock").is_empty());
        w.write_all(b"\"raw-value\"}\n").expect("second part");
        w.write_all(b"{\"password\":\"raw-value\"}")
            .expect("partial write");
        w.flush().expect("flush");
        w.write_all(b"{\"password\":\"raw-value\"}")
            .expect("partial before drop");
        drop(w);

        let recorded = chunks.0.lock().expect("lock");
        assert_eq!(recorded.len(), 3);
        for chunk in recorded.iter() {
            assert!(!String::from_utf8_lossy(chunk).contains("raw-value"));
            assert!(chunk.ends_with(b"\n"), "chunk missing trailing newline");
            let line = std::str::from_utf8(chunk)
                .expect("utf8")
                .trim_end_matches('\n');
            let parsed: serde_json::Value = serde_json::from_str(line).expect("json");
            assert!(parsed.is_object());
            assert_eq!(parsed["password"], "[REDACTED]");
        }
        drop(recorded);
        let empty = RedactingWriter {
            inner: ChunkWriter(Arc::clone(&chunks.0)),
            buf: Vec::new(),
        };
        drop(empty);
        assert_eq!(chunks.0.lock().expect("lock").len(), 3);
    }

    #[test]
    fn drop_terminates_partial_record_after_write_error() {
        struct FaultWriter {
            calls: usize,
            output: Arc<Mutex<Vec<u8>>>,
        }
        impl Write for FaultWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.calls += 1;
                match self.calls {
                    1 => {
                        self.output
                            .lock()
                            .expect("lock")
                            .extend_from_slice(&buf[..3]);
                        Ok(3)
                    }
                    2 => Err(io::Error::other("injected failure")),
                    _ => {
                        self.output.lock().expect("lock").extend_from_slice(buf);
                        Ok(buf.len())
                    }
                }
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let output = Arc::new(Mutex::new(Vec::new()));
        let mut writer = RedactingWriter {
            inner: FaultWriter {
                calls: 0,
                output: Arc::clone(&output),
            },
            buf: Vec::new(),
        };
        writer
            .write_all(b"{\"password\":\"raw-value\"}")
            .expect("buffer");
        drop(writer);
        assert_eq!(&*output.lock().expect("lock"), b"{\"p\n");
    }
}

pub mod redact;

pub use redact::RedactingMakeWriter;

pub fn init_tracing() {
    let _ = tracing_subscriber::fmt()
        .json()
        .with_writer(RedactingMakeWriter::new(std::io::stdout))
        .try_init();
}

/// Runs the calling test alone in a child process and returns true in the parent, which must
/// then return. Returns false in the child, which runs the test body.
///
/// `tracing` caches per process whether a callsite is of interest. If another test's thread without
/// a subscriber is the first to reach a callsite after this test has installed its own, the
/// callsite is cached as "never" and nothing is captured. A test needs this when it expects a line
/// from a callsite that other tests also reach.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) fn passed_in_own_process(module: &str, test: &str) -> bool {
    const CHILD: &str = "RELAY_LOG_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return false;
    }
    let (_crate_name, module) = module.split_once("::").unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("{module}::{test}"), "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    // The count catches a wrong name, which would run no test and still succeed.
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed"),
        "{test} failed in its own process:\nstdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    true
}

/// Collects this thread's log lines in the production format until the guard is dropped.
/// See [`passed_in_own_process`] for a test that expects a line other tests can also log.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) fn capture_logs() -> (
    std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    tracing::dispatcher::DefaultGuard,
) {
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::fmt::MakeWriter;

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    struct BufWriter(Arc<Mutex<Vec<u8>>>);
    impl<'a> MakeWriter<'a> for Buf {
        type Writer = BufWriter;
        fn make_writer(&'a self) -> Self::Writer {
            BufWriter(self.0.clone())
        }
    }
    impl std::io::Write for BufWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let buf = Buf::default();
    let inner = buf.0.clone();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_writer(RedactingMakeWriter::new(buf))
        .finish();
    let guard = tracing::dispatcher::set_default(&tracing::Dispatch::new(subscriber));
    (inner, guard)
}

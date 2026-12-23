//! Upper bound for test waits, so a broken close path fails a test instead of hanging the suite.

#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)] // compiled for tests only

use std::{future::Future, panic::Location, time::Duration};

/// Above every deadline under test; on a paused clock it elapses only once the runtime is idle.
const LIMIT: Duration = Duration::from_secs(120);

pub(super) trait Bounded: Future + Sized {
    /// Awaits `self`, panicking with the caller's location after [`LIMIT`].
    #[track_caller]
    fn bounded(self) -> impl Future<Output = Self::Output> {
        let at = Location::caller();
        async move {
            match tokio::time::timeout(LIMIT, self).await {
                Ok(output) => output,
                Err(_) => panic!("test wait at {at} did not finish within {LIMIT:?}"),
            }
        }
    }
}

impl<F: Future> Bounded for F {}

/// Runs a test on paused time, where a deadline only passes once every task is idle. A busy
/// loop never gets there, so the whole test also has a wall-clock deadline on its own thread.
pub(super) fn run_with_deadline(test: impl Future<Output = ()> + Send + 'static) {
    run_with_paused_limit(Duration::from_secs(30), test);
}

/// [`run_with_deadline`] for a test whose subject takes longer than 30 s of paused time.
pub(super) fn run_with_paused_limit(
    limit: Duration,
    test: impl Future<Output = ()> + Send + 'static,
) {
    let (done_tx, done) = std::sync::mpsc::channel();
    let thread = std::thread::spawn(move || {
        let _done_tx = done_tx;
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap()
            .block_on(async { tokio::time::timeout(limit, test).await })
            .expect("the test is blocked");
    });
    // The sender is dropped when the test ends, also by a panic.
    assert_eq!(
        done.recv_timeout(Duration::from_secs(30)),
        Err::<(), _>(std::sync::mpsc::RecvTimeoutError::Disconnected),
        "the test is stuck in a busy loop"
    );
    if let Err(panic) = thread.join() {
        std::panic::resume_unwind(panic);
    }
}

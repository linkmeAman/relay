//! Upper bound for test waits, so a broken close path fails a test instead of hanging the suite.

#![allow(clippy::panic)] // compiled for tests only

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

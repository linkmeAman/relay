use super::{AuthError, codes::EmailCode};
use crate::modules::users::Password;
use argon2::{
    Algorithm, Argon2, Params, Version,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use std::sync::Arc;
use tokio::sync::Semaphore;

// Generated from a test-only fixture, never a user's password (SEC-003).
const DUMMY_PASSWORD_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$cmVsYXktcjQtZHVtbXktc2FsdA$y15OVJTrm0MpBbbkKkhjS8WvUdMMxmg/O9K2rRWJMDU";

/// Bounds Argon2 work on Tokio's blocking pool; share one pool across auth callers.
pub struct PasswordHasherPool {
    semaphore: Arc<Semaphore>,
    #[cfg(any(test, debug_assertions))]
    pub(super) on_start: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Records which kind of Argon2 job was requested, for proof-ordering tests.
    #[cfg(test)]
    pub(super) trace: Option<Arc<std::sync::Mutex<Vec<&'static str>>>>,
}

impl PasswordHasherPool {
    /// Creates a pool allowing at most `permits` queued or running blocking jobs.
    pub fn new(permits: usize) -> Self {
        Self {
            semaphore: Arc::new(Semaphore::new(permits)),
            #[cfg(any(test, debug_assertions))]
            on_start: None,
            #[cfg(test)]
            trace: None,
        }
    }

    /// Installs a blocking-worker hook for integration tests in debug builds.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn set_test_hook(&mut self, hook: Arc<dyn Fn() + Send + Sync>) {
        self.on_start = Some(hook);
    }

    /// Uses available CPU parallelism, with at least two permits.
    pub fn default_permits() -> usize {
        std::thread::available_parallelism().map_or(2, |n| n.get().max(2))
    }

    /// Hashes a validated password using the accepted Argon2id baseline.
    pub async fn hash(&self, password: Password) -> Result<String, AuthError> {
        #[cfg(test)]
        self.note("hash_password");
        self.run(move || hash_password(password.expose())).await
    }

    /// Verifies a password; absent users take the same Argon2 path and return false.
    pub async fn verify(&self, password: &Password, hash: Option<&str>) -> Result<bool, AuthError> {
        #[cfg(test)]
        self.note("verify_password");
        let password = password.clone();
        let known_user = hash.is_some();
        let hash = hash.unwrap_or(DUMMY_PASSWORD_HASH).to_owned();
        self.run(move || verify_password(password.expose(), &hash).map(|valid| valid && known_user))
            .await
    }

    /// Hashes a six-digit email code with the same Argon2id baseline (ADR-031).
    pub async fn hash_code(&self, code: &EmailCode) -> Result<String, AuthError> {
        #[cfg(test)]
        self.note("hash_code");
        let digits = code.as_str().to_owned();
        self.run(move || hash_password(&digits)).await
    }

    /// Verifies a code; `None` runs one dummy Argon2 verify and returns false,
    /// so a missing code costs the same as a wrong one (ADR-031).
    pub async fn verify_code(
        &self,
        code: &EmailCode,
        hash: Option<&str>,
    ) -> Result<bool, AuthError> {
        let digits = code.as_str().to_owned();
        let known = hash.is_some();
        #[cfg(test)]
        self.note(if known {
            "verify_code"
        } else {
            "verify_code_dummy"
        });
        let hash = hash.unwrap_or(DUMMY_PASSWORD_HASH).to_owned();
        self.run(move || verify_password(&digits, &hash).map(|valid| valid && known))
            .await
    }

    #[cfg(test)]
    fn note(&self, job: &'static str) {
        if let Some(trace) = &self.trace
            && let Ok(mut trace) = trace.lock()
        {
            trace.push(job);
        }
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, AuthError> + Send + 'static,
    ) -> Result<T, AuthError> {
        let permit = self
            .semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| AuthError::PasswordHash)?;
        #[cfg(any(test, debug_assertions))]
        let on_start = self.on_start.clone();
        tokio::task::spawn_blocking(move || {
            // The blocking job keeps its permit even if the awaiting caller is cancelled.
            let _permit = permit;
            #[cfg(any(test, debug_assertions))]
            if let Some(on_start) = on_start {
                on_start();
            }
            work()
        })
        .await
        .map_err(|_| AuthError::PasswordHash)?
    }
}

fn hash_password(password: &str) -> Result<String, AuthError> {
    let params = Params::new(19456, 2, 1, None).map_err(|_| AuthError::PasswordHash)?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|_| AuthError::PasswordHash)
}

fn verify_password(password: &str, hash: &str) -> Result<bool, AuthError> {
    let hash = PasswordHash::new(hash).map_err(|_| AuthError::PasswordHash)?;
    match Argon2::default().verify_password(password.as_bytes(), &hash) {
        Ok(()) => Ok(true),
        Err(argon2::password_hash::Error::PasswordInvalid) => Ok(false),
        Err(_) => Err(AuthError::PasswordHash),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::{
        future::{Future, poll_fn},
        sync::{
            Arc, Barrier,
            atomic::{AtomicUsize, Ordering},
        },
        task::Poll,
    };

    #[tokio::test]
    async fn password_hashing_and_policy() {
        assert!(Password::parse(&"é".repeat(10)).is_ok());
        assert!(Password::parse(&"x".repeat(128)).is_ok());
        assert!(Password::parse(&"x".repeat(9)).is_err());
        assert!(Password::parse(&"x".repeat(129)).is_err());
        let pool = PasswordHasherPool::new(1);
        let password = Password::parse("a valid password").unwrap();
        let hash = pool.hash(password.clone()).await.unwrap();
        assert!(hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
        assert!(pool.verify(&password, Some(&hash)).await.unwrap());
        assert!(
            !pool
                .verify(&Password::parse("wrong password").unwrap(), Some(&hash))
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn password_dummy_hash_uses_argon2_and_never_authenticates() {
        let dummy = PasswordHash::new(DUMMY_PASSWORD_HASH).unwrap();
        assert!(DUMMY_PASSWORD_HASH.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
        assert_eq!(
            Params::try_from(&dummy).unwrap(),
            Params::new(19456, 2, 1, Some(32)).unwrap()
        );
        let calls = Arc::new(AtomicUsize::new(0));
        let mut pool = PasswordHasherPool::new(1);
        pool.on_start = Some(Arc::new({
            let calls = calls.clone();
            move || {
                calls.fetch_add(1, Ordering::SeqCst);
            }
        }));
        let password = Password::parse("R4 dummy password fixture").unwrap();
        assert!(verify_password(password.expose(), DUMMY_PASSWORD_HASH).unwrap());
        assert!(!pool.verify(&password, None).await.unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn password_default_permits_matches_available_parallelism() {
        assert_eq!(
            PasswordHasherPool::default_permits(),
            std::thread::available_parallelism().map_or(2, |n| n.get().max(2))
        );
    }

    #[tokio::test]
    async fn password_invalid_hash_returns_error_and_releases_permit() {
        let pool = PasswordHasherPool::new(1);
        let password = Password::parse("a valid password").unwrap();
        assert!(matches!(
            pool.verify(&password, Some("invalid PHC")).await,
            Err(AuthError::PasswordHash)
        ));
        assert_eq!(pool.semaphore.available_permits(), 1);
        assert!(!pool.verify(&password, None).await.unwrap());
    }

    #[tokio::test]
    async fn password_pool_bounds_concurrency_even_after_caller_cancellation() {
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Barrier::new(2));
        let (started, mut starts) = tokio::sync::mpsc::channel(2);
        let mut pool = PasswordHasherPool::new(1);
        pool.on_start = Some(Arc::new({
            let in_flight = in_flight.clone();
            let max_in_flight = max_in_flight.clone();
            let release = release.clone();
            move || {
                let active = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                max_in_flight.fetch_max(active, Ordering::SeqCst);
                started.blocking_send(()).unwrap();
                release.wait();
                in_flight.fetch_sub(1, Ordering::SeqCst);
            }
        }));
        let pool = Arc::new(pool);
        let first = tokio::spawn({
            let pool = pool.clone();
            async move { pool.hash(Password::parse("first password").unwrap()).await }
        });
        starts.recv().await.unwrap();
        first.abort();
        assert!(first.await.unwrap_err().is_cancelled());
        let mut second = Box::pin(pool.hash(Password::parse("second password").unwrap()));
        poll_fn(|cx| {
            assert!(second.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        assert_eq!(pool.semaphore.available_permits(), 0);
        assert_eq!(in_flight.load(Ordering::SeqCst), 1);
        assert!(starts.try_recv().is_err());
        release.wait();
        let (hash, ()) = tokio::join!(second, async {
            starts.recv().await.unwrap();
            release.wait();
        });
        assert!(hash.unwrap().starts_with("$argon2id$"));
        assert_eq!(in_flight.load(Ordering::SeqCst), 0);
        assert_eq!(max_in_flight.load(Ordering::SeqCst), 1);
    }
}

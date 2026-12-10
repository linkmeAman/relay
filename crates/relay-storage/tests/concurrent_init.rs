#![allow(clippy::unwrap_used)]

use relay_storage::Store;
use std::process::Command;
use std::sync::{Arc, Barrier};
use std::thread;

const WORKER_ENV: &str = "RELAY_STORAGE_CONCURRENT_INIT_WORKER";

fn run_concurrent_first_open_worker() {
    let dir = tempfile::tempdir().unwrap();
    let threads = 32;
    let barrier = Arc::new(Barrier::new(threads));
    let key = [17u8; 32];
    let handles: Vec<_> = (0..threads)
        .map(|i| {
            let barrier = barrier.clone();
            let path = dir.path().join(format!("db_{i}.db"));
            thread::spawn(move || {
                barrier.wait();
                if i > 0 {
                    for _ in 0..(i * 30) {
                        std::hint::spin_loop();
                    }
                }
                Store::open(&path, &key).map(|_| ())
            })
        })
        .collect();
    for (thread_idx, handle) in handles.into_iter().enumerate() {
        let result = handle.join().unwrap();
        assert!(
            result.is_ok(),
            "Store::open failed on thread {thread_idx}: {:?}",
            result.err()
        );
    }
}

#[test]
fn concurrent_first_store_open_serializes_sqlcipher_init() {
    if std::env::var_os(WORKER_ENV).is_some() {
        run_concurrent_first_open_worker();
        return;
    }

    let exe = std::env::current_exe().unwrap();
    let runners = 8usize;
    let per_runner = 25usize;
    let handles: Vec<_> = (0..runners)
        .map(|_| {
            let exe = exe.clone();
            thread::spawn(move || {
                for attempt in 0..per_runner {
                    let output = Command::new(&exe)
                        .args([
                            "--exact",
                            "concurrent_first_store_open_serializes_sqlcipher_init",
                            "--nocapture",
                        ])
                        .env(WORKER_ENV, "1")
                        .output()
                        .unwrap();
                    assert!(
                        output.status.success(),
                        "attempt {attempt} failed:\nstdout: {}\nstderr: {}",
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    );
                }
            })
        })
        .collect();

    for handle in handles {
        handle.join().unwrap();
    }
}

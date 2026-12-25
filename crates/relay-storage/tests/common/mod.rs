//! Helpers shared by the crash tests of this crate.

use std::path::{Path, PathBuf};

fn wal(path: &Path) -> PathBuf {
    let mut wal = path.as_os_str().to_os_string();
    wal.push("-wal");
    wal.into()
}

/// Bytes in the write-ahead log of the open database at `path`.
pub fn wal_len(path: &Path) -> usize {
    std::fs::read(wal(path)).map_or(0, |bytes| bytes.len())
}

/// Hands `check` a copy of the database for each moment at which the app could have been
/// killed while the log grew from `before` to its present size: the main file with the log
/// cut after some byte. The database must still be open, so that closing it does not tidy
/// up. The last copy holds the whole log.
pub fn each_crash(path: &Path, before: usize, mut check: impl FnMut(&Path)) {
    let main = std::fs::read(path).unwrap();
    let log = std::fs::read(wal(path)).unwrap();
    assert!(log.len() > before, "nothing was written");
    // Not a divisor of the frame size, so cuts fall on every part of a frame.
    let cuts = (before..log.len()).step_by(1009).chain([log.len()]);
    for cut in cuts {
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("store.db");
        std::fs::write(&copy, &main).unwrap();
        std::fs::write(wal(&copy), &log[..cut]).unwrap();
        check(&copy);
    }
}

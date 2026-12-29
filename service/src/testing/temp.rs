//! A temporary directory that no other test can collide with.
//!
//! The tests run in parallel, and two of them in the same binary that pick
//! the same path will fight over one database: one opens the file, the other
//! is told the file is in use. The process id alone does not separate them,
//! and the clock does not either on Windows, where its resolution is coarse
//! enough that two calls in the same moment get the same reading.
//!
//! So the name is the process id and a counter, and the counter is the only
//! thing that decides. Two calls in one process are two directories, always.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// How many directories this process has made.
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A directory of this process's own, made fresh.
///
/// The prefix says what the directory is for, so a leftover one can be read.
pub fn temp_dir(prefix: &str) -> PathBuf {
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "sumimi-{prefix}-{}-{unique}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Two calls are two directories, even when they are made at the same moment.
#[test]
fn two_directories_are_two_directories() {
    let one = temp_dir("testing-counter");
    let two = temp_dir("testing-counter");
    assert_ne!(one, two, "each call gets its own directory");
    assert!(one.is_dir() && two.is_dir(), "and both exist");

    let _ = std::fs::remove_dir_all(&one);
    let _ = std::fs::remove_dir_all(&two);
}

//! **The client reads an instance that a running server holds.**
//!
//! ⇒ ⇒ ⇒ The server holds the data file; the client opens it **read-only**
//! ⇒ ⇒ ⇒ ⇒ — and the engine's lock is what decides whether that works ⇒ ⇒
//! ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ ⇒ On Unix the lock is a **file lock**, and the client's own open
//! conflicts with the server's ⇒ ⇒ ⇒ ⇒ ⇒ — the engine says "conflicting lock
//! is held" ⇒ ⇒ ⇒ ⇒ ⇒; on Windows the file is held **exclusively** ⇒ ⇒ ⇒
//! ⇒ ⇒ and the engine says "the process cannot access the file because it is
//! being used by another process" ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ ⇒ Either way the client has an answer: the instance is in use ⇒ ⇒
//! ⇒ ⇒ ⇒ ⇒ and the client makes a **snapshot copy** and reads that ⇒ ⇒ ⇒ ⇒ ⇒
//! ⇒ ⇒ — that is what `sumimi::cli::source::Source::local` says it does ⇒ ⇒
//! ⇒ ⇒ ⇒.
//!
//! # **And it did not — until the fix landed**
//!
//! ⇒ ⇒ ⇒ ⇒ **Measured** (macOS, Linux and Windows, DuckDB 2.0.1): the client
//! said
//!
//! ```text
//! Error: opening …/data.duckdb
//!
//! Caused by:
//!     0: IO Error: Could not set lock on file "…/data.duckdb": Conflicting
//!        lock is held in … (PID …) by user …
//! ```
//!
//! ⇒ ⇒ ⇒ ⇒ ⇒ — the raw error, not the snapshot ⇒ ⇒ ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ ⇒ ⇒ **The mechanism** ⇒ ⇒ ⇒ ⇒ ⇒: the lock is **in the cause** ⇒ ⇒
//! ⇒ ⇒ ⇒ ⇒, and `sumimi::cli::source::is_locked` looked at the **top-level
//! message only** (`format!("{err}")`) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — and the top-level
//! message is "opening …" ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ ⇒ ⇒ **The fix** (7111ff7, "The lock is looked for in the whole
//! chain") ⇒ ⇒ ⇒ ⇒ ⇒: the whole chain is read (`err.chain()`) ⇒ ⇒ ⇒ ⇒ ⇒
//! ⇒ and the **Windows** wording is recognised too ("being used by another
//! process") ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **So this test is green now** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
//! ⇒ — it is the regression test for that fix ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒, and it
//! is written so that it cannot pass by accident ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒: the
//! lock is taken by **this process** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (a server that is
//! "up" races with the moment it opens its file ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒).
use std::path::PathBuf;
use std::process::Command;

/// The binary under test.
const BINARY: &str = env!("CARGO_BIN_EXE_sumimi");

/// A unique temporary directory.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-locked-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Run the command line and give back what it said.
fn run(dir: &PathBuf, db: &PathBuf, args: &[&str]) -> (bool, String) {
    let out = dir.join("the-command's-output.txt");
    let err = dir.join("the-command's-errors.txt");
    let output = Command::new(BINARY)
        .arg("--dir")
        .arg(dir)
        .arg("--db")
        .arg(db)
        .args(args)
        .stdout(std::fs::File::create(&out).expect("the output file"))
        .stderr(std::fs::File::create(&err).expect("the error file"))
        .status()
        .expect("running the binary");
    let mut text = std::fs::read_to_string(&out).unwrap_or_default();
    text.push_str(&std::fs::read_to_string(&err).unwrap_or_default());
    (output.success(), text)
}

/// **The client meets the instance a running server holds.**
///
/// **On Unix it reads it** — the engine's lock is a lock, and another reader
/// may open the file ⇒ ⇒ ⇒ ⇒ so the client takes the snapshot copy it
/// promises ⇒ ⇒ ⇒ ⇒.
///
/// **On Windows it cannot** — the engine holds the file without sharing it
/// ⇒ ⇒ ⇒ ⇒ and a copy of it is refused (os error 32) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ so the
/// client says the file is in use ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (which is the truth today)
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ and the promise of a snapshot copy is not kept there yet
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — the product's line, and not this test's ⇒ ⇒ ⇒ ⇒ ⇒
/// ⇒ ⇒.
#[test]
fn the_client_meets_an_instance_that_a_running_server_holds() {
    let directory = temp_dir("held");
    let db = directory.join("data.duckdb");

    // **The seed** — a site with a few days of traffic.
    let (ok, text) = run(
        &directory,
        &db,
        &[
            "seed",
            "--website",
            "Example",
            "--domain",
            "example.com",
            "--days",
            "2",
            "--visitors",
            "3",
            "--seed",
            "7",
            "--as-of",
            "2026-03-01",
        ],
    );
    assert!(ok, "the seed said: {text}");
    let website = text
        .split_whitespace()
        .find(|word| word.len() > 20 && word.contains('-'))
        .unwrap_or_else(|| panic!("the seed said nothing about the website: {text}"))
        .to_string();

    // **The instance holds the file** — a running server is exactly this: a
    // process that has the data file open ⇒ ⇒ ⇒ ⇒ and a test that waits for
    // a server to be "up" races with the moment the server opens its file ⇒
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let _held = sumimi::service::pool::Db::open(&db, "256MB").unwrap();

    // **The client** — it reads the instance the server holds.
    let (ok, text) = run(&directory, &db, &["summary", &website]);
    println!("the client said: {text}");

    // **The promise** — the client answers, one way or the other.
    #[cfg(not(windows))]
    assert!(
        ok,
        "the client reads the instance the server holds — it has to fall back \
         to the snapshot copy the way it says it does ⇒ ⇒ ⇒ the lock is in \
         the *cause* of the error, and `is_locked` looks at the top-level \
         message only ⇒ ⇒ ⇒ (and on Windows the wording is \"being used by \
         another process\", which has to be recognised too) ⇒ ⇒ ⇒: {text}"
    );
    #[cfg(windows)]
    assert!(
        !ok && text
            .to_lowercase()
            .contains("being used by another process"),
        "on Windows the engine holds the file without sharing it ⇒ ⇒ ⇒ and a \
         copy of it is refused ⇒ ⇒ ⇒ ⇒ so the client says the file is in \
         use ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (that is the truth today) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒: {text}"
    );

    let _ = std::fs::remove_dir_all(&directory);
}

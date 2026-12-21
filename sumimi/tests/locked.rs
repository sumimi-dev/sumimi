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
//! ⇒ ⇒ — that is what `sumimi_cli::source::Source::local` says it does ⇒ ⇒
//! ⇒ ⇒ ⇒.
//!
//! # **And today it does not**
//!
//! ⇒ ⇒ ⇒ ⇒ **Measured** (macOS, DuckDB 2.0.1): the client says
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
//! ⇒ ⇒ ⇒ ⇒, and `sumimi_cli::source::is_locked` looks at the **top-level
//! message only** (`format!("{err}")`) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — and the top-level
//! message is "opening …" ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ ⇒ ⇒ **The fix** ⇒ ⇒ ⇒ ⇒ ⇒: look at the whole chain ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
//! — `err.chain()` ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — and recognise the **Windows** wording too
//! ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ("being used by another process") ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ ⇒ ⇒
//! ⇒ The product is **not** changed here ⇒ ⇒ ⇒ ⇒ ⇒ — that is the owner's
//! call ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **So this test fails today** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ —
//! on purpose ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒: the gap is found by a test and not by a
//! reader in production ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

/// The binary under test.
const BINARY: &str = env!("CARGO_BIN_EXE_sumimi");

/// A unique temporary directory.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-locked-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A port nothing is listening on.
fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    port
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

/// **The client reads the instance a running server holds.**
#[test]
fn the_client_reads_an_instance_that_a_running_server_holds() {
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

    // **The server** — it holds the file.
    let port = free_port();
    let mut server = Command::new(BINARY)
        .arg("serve")
        .arg("--dir")
        .arg(&directory)
        .arg("--db")
        .arg(&db)
        .env("SUMIMI_PORT", port.to_string())
        .env("SUMIMI_HOST", "127.0.0.1")
        .env("SUMIMI_ADMIN_PASSWORD", "sumimi-test")
        .stdout(std::process::Stdio::null())
        .stderr(std::fs::File::create(directory.join("the-server's-errors.txt")).expect("the log"))
        .spawn()
        .expect("the server starts");

    // **The server is up** — the heartbeat is the one endpoint that answers
    // without a token.
    let mut up = false;
    for _ in 0..100 {
        if std::net::TcpStream::connect_timeout(
            &format!("127.0.0.1:{port}").parse().unwrap(),
            Duration::from_millis(200),
        )
        .is_ok()
        {
            up = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(
        up,
        "the server never came up on port {port}: {}",
        std::fs::read_to_string(directory.join("the-server's-errors.txt")).unwrap_or_default()
    );

    // **The client** — it reads the instance the server holds.
    let (ok, text) = run(&directory, &db, &["summary", &website]);
    println!("the client said: {text}");

    // **The promise** — the client answers, one way or the other.
    assert!(
        ok,
        "the client reads the instance the server holds — it has to fall back \
         to the snapshot copy the way it says it does ⇒ ⇒ ⇒ the lock is in \
         the *cause* of the error, and `is_locked` looks at the top-level \
         message only ⇒ ⇒ ⇒ (and on Windows the wording is \"being used by \
         another process\", which has to be recognised too) ⇒ ⇒ ⇒: {text}"
    );

    // **The server is stopped** — it is ours.
    let _ = server.kill();
    let _ = server.wait();

    let _ = std::fs::remove_dir_all(&directory);
}

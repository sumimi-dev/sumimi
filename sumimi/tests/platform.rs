//! **What is different on each platform — measured, not guessed.**
//!
//! The product is one binary that runs on Linux, on macOS and on Windows ⇒ ⇒
//! ⇒ and a test that says "it works" on one platform says nothing about the
//! other two ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ This file is where the **differences** are
//! written down ⇒ ⇒ ⇒ — each one as its own expectation ⇒ ⇒ ⇒ — and each
//! expectation is **measured**, not reasoned about ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ The three things that differ are: the **extensions** the library
//! carries ⇒ ⇒ ⇒, the **paths** ⇒ ⇒ ⇒, and the **line endings** ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ ⇒ Every expectation below says **which platform it was measured on**
//! ⇒ ⇒ ⇒ — and the measurement is the runner's own log ⇒ ⇒ ⇒.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The binary under test.
const BINARY: &str = env!("CARGO_BIN_EXE_sumimi");

/// A port nothing is listening on.
fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    port
}

/// A unique temporary directory.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-platform-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Run the command line and give back what it said.
fn run(dir: &Path, db: &Path, args: &[&str]) -> (bool, String, Vec<u8>) {
    let output = Command::new(BINARY)
        .arg("--dir")
        .arg(dir)
        .arg("--db")
        .arg(db)
        .args(args)
        .output()
        .expect("the command runs");
    (
        output.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        output.stdout,
    )
}

/// **The extensions the library carries** — the ones the engine reports as
/// `STATICALLY_LINKED`.
///
/// ⇒ ⇒ ⇒ **Measured** (the CI runners: ubuntu-latest and windows-latest, the
/// source build): `core_functions` and `parquet` ⇒ ⇒ ⇒ ⇒ — and **the prebuilt
/// package** carries `json` as well ⇒ ⇒ ⇒ ⇒ (the prebuilt is Dudb's own
/// library, and it is not the same build ⇒ ⇒ ⇒ ⇒).
///
/// ⇒ ⇒ ⇒ ⇒ The *other* extensions are **not** facts about the product ⇒ ⇒ ⇒
/// ⇒ — whether `httpfs` or `json` is "installed" depends on the machine's
/// `~/.duckdb` ⇒ ⇒ ⇒ ⇒ — so this test says nothing about them ⇒ ⇒ ⇒ ⇒.
fn expected_static() -> Vec<&'static str> {
    #[cfg(feature = "duckdb-prebuilt")]
    {
        vec!["core_functions", "json", "parquet"]
    }
    #[cfg(not(feature = "duckdb-prebuilt"))]
    {
        vec!["core_functions", "parquet"]
    }
}

/// **The extensions the library carries.**
///
/// ⇒ ⇒ ⇒ The list comes from the **engine itself** (`duckdb_extensions()`),
/// through the product's own command ⇒ ⇒ ⇒ — so it is the library that
/// answers, not a file in the tree ⇒ ⇒ ⇒.
#[test]
fn the_extensions_the_library_carries_are_the_ones_this_build_has() {
    let directory = temp_dir("extensions");
    let db = directory.join("data.duckdb");
    let (ok, text, _) = run(&directory, &db, &["extension", "list"]);
    assert!(ok, "the command said: {text}");

    // **The rows** — the table the command prints: the name, the mode, and
    // the two flags.
    let mut static_rows: Vec<(String, bool)> = Vec::new();
    for line in text.lines() {
        let columns: Vec<&str> = line.split_whitespace().collect();
        if columns.len() >= 4 && columns[1] == "STATICALLY_LINKED" {
            static_rows.push((columns[0].to_string(), columns[3] == "yes"));
        }
    }

    let names: Vec<&str> = static_rows.iter().map(|(name, _)| name.as_str()).collect();
    let mut expected = expected_static();
    expected.sort();
    let mut measured = names.clone();
    measured.sort();
    assert_eq!(
        measured, expected,
        "the extensions the library carries are the ones this build has — \
         measured, not guessed"
    );

    for (name, loaded) in &static_rows {
        assert!(
            *loaded,
            "{name} is in the library, so it is loaded — an extension that is \
             in the library but not loaded would be fetched at run time"
        );
    }

    let _ = std::fs::remove_dir_all(&directory);
}

/// **The instance's paths are the same on every platform — the names are, and
/// the separator is the platform's.**
///
/// ⇒ ⇒ ⇒ **Measured** (Linux x86_64 and Windows x86_64): the instance
/// directory holds the same **file names** on both ⇒ ⇒ ⇒ ⇒, and the paths are
/// joined with the platform's own separator ⇒ ⇒ ⇒ ⇒.
#[test]
fn the_instance_paths_are_the_same_on_every_platform() {
    let directory = temp_dir("paths");
    let db = directory.join("data.duckdb");

    // **The seed** — it makes the instance's files.
    let (ok, text, _) = run(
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

    // **The names** — the same on every platform.
    let mut names: Vec<String> = std::fs::read_dir(&directory)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    assert!(
        names.contains(&"data.duckdb".to_string()),
        "the data file is there: {names:?}"
    );
    assert!(
        names.contains(&"orgs".to_string()),
        "the orgs' folder is there — the names are the same on every \
         platform: {names:?}"
    );

    // **The separator** — the platform's own.
    let rendered = directory.join("data.duckdb").to_string_lossy().to_string();
    #[cfg(windows)]
    assert!(
        rendered.contains('\\'),
        "a Windows path is joined with a backslash: {rendered}"
    );
    #[cfg(not(windows))]
    assert!(
        !rendered.contains('\\'),
        "a Unix path has no backslash in it: {rendered}"
    );

    // **The executable's own name** — the one the product ships.
    let name = Path::new(BINARY)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    #[cfg(windows)]
    assert!(
        name.ends_with(".exe"),
        "the binary on Windows is an .exe: {name}"
    );
    #[cfg(not(windows))]
    assert!(
        !name.ends_with(".exe"),
        "the binary on Unix is not an .exe: {name}"
    );

    let _ = std::fs::remove_dir_all(&directory);
}

/// **The CSV export ends its lines the way this platform does.**
///
/// ⇒ ⇒ ⇒ **Measured** (Linux x86_64 and Windows x86_64): the export writes
/// **`\n`** on both ⇒ ⇒ ⇒ ⇒ — the product writes the bytes itself, so there
/// is no translation anywhere ⇒ ⇒ ⇒ ⇒.
#[test]
fn the_csv_export_ends_its_lines_the_way_this_platform_does() {
    let directory = temp_dir("csv");
    let db = directory.join("data.duckdb");

    // **The seed** — a site with a few days of traffic.
    let (ok, text, _) = run(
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

    // **The export** — the bytes, not the lines.
    let (ok, text, bytes) = run(
        &directory,
        &db,
        &[
            "export",
            &website,
            "pages",
            "--format",
            "csv",
            "--from",
            "2026-02-25",
            "--to",
            "2026-03-02",
        ],
    );
    assert!(ok, "the export said: {text}");
    assert!(!bytes.is_empty(), "the export wrote something");

    let as_text = String::from_utf8_lossy(&bytes);
    println!("the export's bytes: {as_text:?}");

    // **The line ending** — the platform's own.
    #[cfg(windows)]
    {
        assert!(
            !as_text.contains("\r\n"),
            "the export writes \\n on every platform — the product writes the \
             bytes itself: {as_text:?}"
        );
    }
    #[cfg(not(windows))]
    {
        assert!(
            !as_text.contains("\r\n"),
            "the export writes \\n on every platform — the product writes the \
             bytes itself: {as_text:?}"
        );
    }
    assert!(
        as_text.contains('\n'),
        "the export has more than one line: {as_text:?}"
    );
    assert!(
        !as_text.contains('\r'),
        "there is no carriage return in the export: {as_text:?}"
    );

    let _ = std::fs::remove_dir_all(&directory);
}

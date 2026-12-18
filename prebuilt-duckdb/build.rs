//! The link instructions for a DuckDB that was compiled elsewhere.
//!
//! Two things the `bundled` route gets for free, and this one does not:
//!
//! - **The C++ runtime.** `cc` adds it when it compiles the C++ sources; a
//!   library that was compiled elsewhere needs it named.
//! - **The registration of the statically linked extensions.** `core_functions`
//!   lives in its own archive, and nothing references it — the linker drops
//!   what nothing asks for — so it goes in whole.
//!
//! The library archive carries the registration inside it (the staging step
//! merges the two), so the whole-archive flag below is on the library itself:
//! then the order of the two `-l` flags on the link line does not matter, and
//! the registration's own references resolve inside the archive.

use std::path::PathBuf;

fn main() {
    // **Not asked to link anything** — the crate is a workspace member, so it
    // is built in every configuration, including the ones that compile
    // DuckDB from source. Then it has nothing to say.
    if !cfg!(feature = "linked") {
        return;
    }

    println!("cargo:rerun-if-env-changed=DUCKDB_LIB_DIR");

    let dir = std::env::var("DUCKDB_LIB_DIR").unwrap_or_else(|_| {
        panic!(
            "DUCKDB_LIB_DIR is not set — the directory with libduckdb_static.a and \
             duckdb.h (run `scripts/prebuilt-duckdb.sh stage` to make one)"
        )
    });
    let dir = PathBuf::from(dir);

    // **The library's name** — the linker looks for `libduckdb_static.a` on
    // unix and `duckdb_static.lib` on MSVC.
    let name = if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        "duckdb_static.lib"
    } else {
        "libduckdb_static.a"
    };
    let library = dir.join(name);
    assert!(
        library.is_file(),
        "the prebuilt DuckDB is not there: {}",
        library.display()
    );

    // **A library that changes has to be linked again.** Without this the
    // build would keep the old one: the environment did not change, only the
    // file did.
    println!("cargo:rerun-if-changed={}", library.display());
    println!("cargo:rerun-if-changed={}", dir.join("version.txt").display());

    println!("cargo:rustc-env=DUCKDB_LIB_DIR={}", dir.display());

    // The version the library was compiled from — `version.txt` sits next to it.
    let version = std::fs::read_to_string(dir.join("version.txt"))
        .map(|text| text.trim().to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    println!("cargo:rustc-env=DUCKDB_VERSION={version}");

    println!("cargo:rustc-link-search=native={}", dir.display());
    // The whole archive: the registration of the statically linked extensions
    // is inside it, and nothing references it.
    println!("cargo:rustc-link-lib=static:+whole-archive=duckdb_static");

    // The C++ runtime the amalgamation needs. Which one depends on what the
    // library was compiled with: libstdc++ on Linux, libc++ elsewhere.
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    match (os.as_str(), target_env.as_str()) {
        ("macos", _) => println!("cargo:rustc-link-lib=dylib=c++"),
        ("linux", "gnu") => println!("cargo:rustc-link-lib=dylib=stdc++"),
        ("linux", "musl") => println!("cargo:rustc-link-lib=dylib=c++"),
        _ => {}
    }
}

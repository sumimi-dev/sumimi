//! The documentation is **not** embedded in the binary.
//!
//! It used to be: a `cargo install sumimi` gave a server with a documentation
//! site at `/docs` and nothing else to deploy. But the documentation is the
//! website's content (`service/docs/` is where the site is built from), it is
//! 2.6 MB, and it was in every binary — the release archive carried the same
//! bytes twice.
//!
//! **Now** the instance serves the documentation from a directory beside the
//! executable (`docs_dir`, which defaults to `docs/` next to it), and the
//! website has it either way.
//!
//! **The prebuilt DuckDB** is not here: its link instructions live in the
//! `prebuilt-duckdb` crate, because cargo hands a build script's link flags
//! to the package's library target only.


fn main() {
    // **One DuckDB, one way.** `duckdb-static` compiles the library here;
    // `duckdb-prebuilt` links one that was compiled elsewhere. Both at once
    // would put two DuckDB libraries on the link line.
    if cfg!(feature = "duckdb-static") && cfg!(feature = "duckdb-prebuilt") {
        panic!(
            "the two DuckDB builds are exclusive: `duckdb-static` compiles the \
             library, `duckdb-prebuilt` links one that was compiled elsewhere"
        );
    }

    // **The final link on Windows** — the same flag the binary's own build
    // script says (`sumimi/build.rs`), for this package's examples and tests,
    // which link DuckDB too.
    if std::env::var("CARGO_FEATURE_DUCKDB_PREBUILT").is_ok()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
    {
        println!("cargo:rustc-link-arg=/OPT:NOICF");
    }
}


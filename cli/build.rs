//! The flag the final link needs when the prebuilt DuckDB is linked — the
//! same one the binary's own build script says (`sumimi/build.rs`), for this
//! package's examples and tests, which link DuckDB too.

fn main() {
    if std::env::var("CARGO_FEATURE_DUCKDB_PREBUILT").is_err() {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg=/OPT:NOICF");
    }
}

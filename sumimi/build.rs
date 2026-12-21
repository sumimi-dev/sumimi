//! The one flag the final link needs when the prebuilt DuckDB is linked.
//!
//! **Why here** — `cargo:rustc-link-arg` from a dependency's build script
//! does not reach the binary's link. Measured on the product's link line:
//! `/OPT:REF` appeared 53 times and `/OPT:NOREF` not once. This build script
//! belongs to the package that owns the binary, so its flag gets there.
//!
//! **What it is for** — MSVC folds identical code (`/OPT:ICF`, on by default
//! in a release link). With the prebuilt DuckDB two functions end up at one
//! address, and the process dies in `DBConfig`'s constructor with an access
//! violation. `/OPT:NOREF` does not help; turning the folding off does. The
//! binary is a few MB bigger for it (70.3 MB against 65.1 MB) and the link
//! takes a little longer.

fn main() {
    if std::env::var("CARGO_FEATURE_DUCKDB_PREBUILT").is_err() {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg=/OPT:NOICF");
    }
}

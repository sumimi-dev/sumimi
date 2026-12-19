//! Link the DuckDB that was compiled somewhere else.
//!
//! **The marker crate.** It holds no code — what it holds is the *link
//! instructions* for a DuckDB that `dudb` compiled and published, so that a
//! product can link it instead of compiling the amalgamation itself.
//!
//! Compiling DuckDB is 91% to 95% of a build (measured: 11.5 to 20.8 minutes
//! per target in CI, 2m24s on a 16-core Mac). Linking a library somebody else
//! compiled is seconds.
//!
//! The instructions live in a build script rather than in the crates that use
//! DuckDB, because cargo hands a build script's `rustc-link-lib` to the
//! package's **library** target only — an example or a test that uses DuckDB
//! directly would not get them. As a dependency, the instructions travel with
//! the rlib and reach every target that links it.
//!
//! The crate is a workspace member, so it is built in every configuration —
//! including the ones that compile DuckDB from source. The `linked` feature is
//! what says "link the library in `DUCKDB_LIB_DIR`"; without it, the crate
//! says nothing at all.

/// The directory the prebuilt lives in.
#[cfg(feature = "linked")]
pub const LIB_DIR: &str = env!("DUCKDB_LIB_DIR");

/// The DuckDB version the prebuilt was compiled from.
///
/// The build script reads it out of the file next to the library, so a
/// product can check that the library and the extensions it ships are the
/// same DuckDB.
#[cfg(feature = "linked")]
pub fn version() -> &'static str {
    env!("DUCKDB_VERSION")
}

/// The extensions that are compiled into the prebuilt, separated by commas.
///
/// `httpfs` is the one that matters: it is what reads https without
/// downloading anything at runtime.
#[cfg(feature = "linked")]
pub fn features() -> &'static str {
    env!("DUCKDB_FEATURES")
}

/// A stamp of the files the library came from.
///
/// **Why it is here.** Cargo watches the *instructions* the build script
/// gives, and two different libraries can be linked the same way ⇒ ⇒ ⇒ so
/// the product would keep the old one ⇒ ⇒ ⇒. The stamp goes into the crate,
/// and then into everything that links it ⇒ ⇒ ⇒.
#[cfg(feature = "linked")]
pub const LIB_STAMP: &str = env!("DUCKDB_LIB_STAMP");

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
//! **The prebuilt DuckDB** — the link instructions live in the `duckdbx`
//! crate, and **this build script says them too**, for this package's
//! examples and tests.
//!
//! **Why twice.** Cargo hands a dependency's link instructions to the targets
//! that **link** it ⇒ ⇒ ⇒ an example that reaches DuckDB through the `duckdb`
//! crate alone does not get them ⇒ ⇒ ⇒ and then the engine's symbols are
//! missing at the link ⇒ ⇒ ⇒ ("undefined symbol: operator new"). The
//! examples and tests of this package use DuckDB directly, so the
//! instructions are said here, for every target of this package.
//!
//! The canonical copy is in duckdbx's own build script (`crates/duckdbx/build.rs`).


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

    // **The link instructions of the prebuilt** — the same ones the `duckdbx`
    // crate says for the targets that link it, said here for the targets of
    // this package that do not.
    if std::env::var("CARGO_FEATURE_DUCKDB_PREBUILT").is_ok() {
        if let Ok(dir) = std::env::var("DUCKDB_LIB_DIR") {
            let dir = std::path::PathBuf::from(dir);
            let name = if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
                "duckdb_static.lib"
            } else {
                "libduckdb_static.a"
            };
            let library = dir.join(name);
            if !library.is_file() {
                panic!("the prebuilt DuckDB is not there: {}", library.display());
            }
            println!("cargo:rerun-if-env-changed=DUCKDB_LIB_DIR");
            println!("cargo:rerun-if-changed={}", library.display());
            println!("cargo:rustc-link-search=native={}", dir.display());

            // **What to link** — the package says it in `link.txt`.
            let mut plain: Vec<String> = Vec::new();
            let mut whole: Vec<String> = Vec::new();
            let link_file = dir.join("link.txt");
            if let Ok(text) = std::fs::read_to_string(&link_file) {
                for line in text.lines() {
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    if let Some(name) = line.strip_prefix("framework:") {
                        plain.push(format!("cargo:rustc-link-lib=framework={name}"));
                        continue;
                    }
                    let (name, kind) = match line.strip_suffix(":whole") {
                        Some(name) => (name, "whole"),
                        None => match line.strip_suffix(":static") {
                            Some(name) => (name, "static"),
                            None => (line, "dylib"),
                        },
                    };
                    match kind {
                        // **The registration of the statically linked
                        // extensions** — nothing references it, so it goes in
                        // whole.
                        "whole" => whole.push(format!(
                            "cargo:rustc-link-lib=static:+whole-archive,-bundle={name}"
                        )),
                        "static" => plain.push(format!("cargo:rustc-link-lib=static:-bundle={name}")),
                        _ => plain.push(format!("cargo:rustc-link-lib=dylib={name}")),
                    }
                }
            }
            // **The order** — the registration's initializer has to run
            // after the library's own globals, so it goes last.
            for line in plain.iter().chain(whole.iter()) {
                println!("{line}");
            }

            // **The C++ runtime** — `cc` adds it when it compiles the C++
            // sources; a library compiled elsewhere needs it named.
            let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
            let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
            match (os.as_str(), target_env.as_str()) {
                ("macos", _) => println!("cargo:rustc-link-lib=dylib=c++"),
                ("linux", "gnu") => println!("cargo:rustc-link-lib=dylib=stdc++"),
                ("linux", "musl") => println!("cargo:rustc-link-lib=dylib=c++"),
                _ => {}
            }
        }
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


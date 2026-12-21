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

    // **A stamp of the files** — the library can change without the version
    // changing (the same DuckDB, compiled another way), and then the
    // product has to be linked again. Cargo watches the *instructions* the
    // build script gives, and those can be the same for two different
    // libraries ⇒ ⇒ ⇒ so the stamp goes into the crate ⇒ ⇒ ⇒ and the crates
    // that depend on it are built again ⇒ ⇒ ⇒.
    let mut stamp = String::new();
    for file in [&library, &dir.join("link.txt")] {
        if let Ok(meta) = std::fs::metadata(file) {
            let modified = meta
                .modified()
                .ok()
                .and_then(|when| when.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|since| since.as_nanos())
                .unwrap_or(0);
            stamp.push_str(&format!("{}:{}:{};", file.display(), meta.len(), modified));
        }
    }
    println!("cargo:rustc-env=DUCKDB_LIB_STAMP={stamp}");

    // **What is inside** — the extensions that are compiled in. A product can
    // ask whether it can read https without downloading anything.
    let features_file = dir.join("features.txt");
    let mut features = String::new();
    if features_file.is_file() {
        println!("cargo:rerun-if-changed={}", features_file.display());
        features = std::fs::read_to_string(&features_file).unwrap_or_default();
    }
    println!("cargo:rustc-env=DUCKDB_FEATURES={}", features.replace('\n', ","));

    println!("cargo:rustc-link-search=native={}", dir.display());

    // **How to link** — the package says it, in `link.txt`: one line per
    // library, in the order they are to be linked.
    //
    //   `name`            the platform's own
    //   `name:static`     the archive that travels with the package
    //   `name:whole`      the whole archive, members and all
    //   `framework:Name`  a framework
    //
    // A package that has no `link.txt` is the old shape: one library with
    // the registration of the statically linked extensions inside it, and
    // nothing asks for the registration — so it goes in whole.
    let link_file = dir.join("link.txt");
    if link_file.is_file() {
        println!("cargo:rerun-if-changed={}", link_file.display());
        // **The order matters** — the archives come on the link line in this
        // order, and the order is what decides two things: which archive's
        // symbols the later one resolves against, and **when the static
        // initializers run**.
        //
        // The registration of the statically linked extensions is a static
        // initializer ⇒ ⇒ ⇒ and it touches DuckDB's own globals ⇒ ⇒ ⇒ so it
        // has to run **after** them ⇒ ⇒ ⇒ and it has to run after the
        // library it registers into is there ⇒ ⇒ ⇒ ⇒ the library first, the
        // registration last.
        let mut plain: Vec<String> = Vec::new();
        let mut whole: Vec<String> = Vec::new();
        // **The experiment's knob** (scratch branch only) — `EXP_LINK_MODE`:
        //
        //   `whole`     what the product does on Windows today: the library
        //               goes in whole (`/WHOLEARCHIVE`).
        //   `ordinary`  the library the way `link.txt` says it: an archive the
        //               linker takes members out of on demand.
        //
        // It exists so that one runner can answer several questions without
        // a rebuild of the marker crate between them.
        let exp_mode = std::env::var("EXP_LINK_MODE").unwrap_or_else(|_| "whole".to_string());
        println!("cargo:rerun-if-env-changed=EXP_LINK_MODE");
        println!("cargo:warning=EXP_LINK_MODE={exp_mode}");
        for line in std::fs::read_to_string(&link_file).unwrap_or_default().lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            // **A framework** — what the archives need on macOS, and what
            // nothing asks for by name.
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
                // The whole archive: what is inside it is what nothing
                // references — the registration of the statically linked
                // extensions lives there.
                // **Not bundled** — rustc's default for a static library is
                // to put it inside the crate's rlib, and then the archive
                // carries its own symbol table inside an archive that has
                // one too: Apple's linker refuses that ("multiple SYMDEF
                // member files"). The archive goes to the linker as it is.
                "whole" => whole.push(format!(
                    "cargo:rustc-link-lib=static:+whole-archive,-bundle={name}"
                )),
                // **Windows: the whole library** — the linker takes a member
                // out of an archive only when something asks for one of its
                // symbols by name ⇒ ⇒ ⇒ and DuckDB's catalog is registered
                // by a constructor nothing names ⇒ ⇒ ⇒ so that object is
                // never pulled out ⇒ ⇒ ⇒ and the database says "the
                // transaction manager should only be created together with
                // a DuckCatalog" ⇒ ⇒ ⇒.
                //
                // **`+whole-archive`** says: take every member ⇒ ⇒ ⇒ the
                // catalog is there ⇒ ⇒ ⇒.
                //
                // **Not bundled** — the archive goes to the linker as it is
                // (rustc would put it inside this crate's rlib, and then
                // `/WHOLEARCHIVE` would have nothing to apply to) ⇒ ⇒ ⇒.
                //
                // **And it comes first** — the registration's static
                // initializer has to run after the library's globals, and
                // the linker does the initializers in the order the
                // archives are on the command line ⇒ ⇒ ⇒.
                "static"
                    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
                        && exp_mode == "whole" =>
                {
                    plain.push(format!(
                        "cargo:rustc-link-lib=static:+whole-archive,-bundle={name}"
                    ))
                }
                "static" => plain.push(format!("cargo:rustc-link-lib=static:-bundle={name}")),
                _ => plain.push(format!("cargo:rustc-link-lib=dylib={name}")),
            }
        }
        for line in plain.iter().chain(whole.iter()) {
            println!("{line}");
        }
    } else {
        println!("cargo:rustc-link-lib=static:+whole-archive,-bundle=duckdb_static");
        // **The Restart Manager** — DuckDB's Windows filesystem code uses
        // it, and the `duckdb` crate only names it when it compiles the
        // library itself.
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            println!("cargo:rustc-link-lib=dylib=rstrtmgr");
        }
    }

    let search_file = dir.join("link-search.txt");
    if search_file.is_file() {
        println!("cargo:rerun-if-changed={}", search_file.display());
        for line in std::fs::read_to_string(&search_file).unwrap_or_default().lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            // **A path inside the package** — the archives that travel with
            // it. The others are the platform's own.
            let path = if line.starts_with('/') || line.contains(':') {
                PathBuf::from(line)
            } else {
                dir.join(line)
            };
            // **A directory that is not there** — the package says where to
            // look, and the linker warns about every path that is not there
            // ("search path ... not found") ⇒ ⇒ ⇒ so it is only said when it
            // is there.
            if path.is_dir() {
                println!("cargo:rustc-link-search=native={}", path.display());
            }
        }
    }

    // The C++ runtime the amalgamation needs. Which one depends on what the
    // library was compiled with: libstdc++ on Linux, libc++ elsewhere.
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    // **Let the linker drop what nothing reaches.** The library was compiled
    // with every function in a section of its own (`-ffunction-sections`), so
    // the linker can drop the functions DuckDB never calls. macOS's linker
    // does that anyway (`-dead_strip`, by symbol); this is the same thing for
    // GNU's, and it is worth megabytes.
    //
    // **Linux only** — on Windows MSVC already prunes (`/OPT:REF`, with
    // `/Gy`), and on macOS `ld64` prunes by symbol without being told.
    if os == "linux" && target_env == "gnu" {
        println!("cargo:rustc-link-arg=-Wl,--gc-sections");
    }

    // **Windows: MSVC must not prune.** The library is compiled with `/Gy`
    // (every function in a section of its own) ⇒ ⇒ ⇒ and MSVC's linker
    // drops a function nothing references (`/OPT:REF`) ⇒ ⇒ ⇒ so the
    // catalog is dropped ⇒ ⇒ ⇒ and the transaction manager is left without
    // it ⇒ ⇒ ⇒ and the database says "DuckTransactionManager should only be
    // created together with a DuckCatalog" ⇒ ⇒ ⇒ (and, before that, the
    // static initializer crashes).
    //
    // Nothing is dropped that the program does not ask for by name.
    //
    // **The experiment's second knob** (scratch branch only) — `EXP_NOREF=0`
    // leaves the flag out, so that one run can tell what the flag is worth.
    let exp_noref = std::env::var("EXP_NOREF").unwrap_or_else(|_| "1".to_string());
    println!("cargo:rerun-if-env-changed=EXP_NOREF");
    println!("cargo:warning=EXP_NOREF={exp_noref}");
    if os == "windows" && exp_noref != "0" {
        println!("cargo:rustc-link-arg=/OPT:NOREF");
    }

    match (os.as_str(), target_env.as_str()) {
        ("macos", _) => println!("cargo:rustc-link-lib=dylib=c++"),
        ("linux", "gnu") => println!("cargo:rustc-link-lib=dylib=stdc++"),
        ("linux", "musl") => println!("cargo:rustc-link-lib=dylib=c++"),
        _ => {}
    }
}

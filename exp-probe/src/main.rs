//! **The experiment's probe** — a tiny binary that links the prebuilt DuckDB
//! the way the product does, and says where it died.
//!
//! It is small on purpose: the question is the *link*, and a binary that
//! takes ten seconds to build answers it as well as the product does.
//!
//! **The extension has to be inside the library** — so the probe turns the
//! download off first. A build that has no parquet inside would still write
//! Parquet on a machine with a network (DuckDB downloads the extension), and
//! that is the mistake this probe exists to avoid.

use duckdb::Connection;

fn main() {
    println!("probe: main entered");
    println!(
        "probe: prebuilt DuckDB {} — inside: {}",
        prebuilt_duckdb::version(),
        prebuilt_duckdb::features()
    );

    let conn = match Connection::open_in_memory() {
        Ok(conn) => conn,
        Err(e) => {
            println!("probe: open FAILED — {e}");
            std::process::exit(10);
        }
    };
    println!("probe: opened");

    // **No downloading, no autoloading** — what works from here on is what is
    // compiled into the library.
    if let Err(e) = conn.execute_batch(
        "SET autoinstall_known_extensions=false; SET autoload_known_extensions=false;",
    ) {
        println!("probe: the switches FAILED — {e}");
        std::process::exit(11);
    }
    println!("probe: autoinstall and autoload are off");

    let version: String = match conn.query_row("SELECT version()", [], |row| row.get(0)) {
        Ok(v) => v,
        Err(e) => {
            println!("probe: version() FAILED — {e}");
            std::process::exit(12);
        }
    };
    println!("probe: duckdb {version}");

    let path = std::env::temp_dir().join("exp-probe.parquet");
    let _ = std::fs::remove_file(&path);
    let write = format!(
        "COPY (SELECT 42 AS answer) TO '{}' (FORMAT PARQUET)",
        path.to_string_lossy().replace('\'', "''")
    );
    if let Err(e) = conn.execute_batch(&write) {
        println!("probe: the parquet WRITE FAILED — {e}");
        std::process::exit(13);
    }
    println!("probe: wrote {}", path.display());

    let read = format!(
        "SELECT answer FROM read_parquet('{}')",
        path.to_string_lossy().replace('\'', "''")
    );
    let answer: i64 = match conn.query_row(&read, [], |row| row.get(0)) {
        Ok(v) => v,
        Err(e) => {
            println!("probe: the parquet READ FAILED — {e}");
            std::process::exit(14);
        }
    };
    println!("probe: read back {answer}");

    let mut statement = match conn.prepare(
        "SELECT extension_name, installed, install_mode, loaded FROM duckdb_extensions() \
         WHERE extension_name IN ('parquet', 'json', 'core_functions') ORDER BY extension_name",
    ) {
        Ok(s) => s,
        Err(e) => {
            println!("probe: duckdb_extensions() FAILED — {e}");
            std::process::exit(15);
        }
    };
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, bool>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, bool>(3)?,
        ))
    });
    match rows {
        Ok(rows) => {
            for row in rows.flatten() {
                let (name, installed, mode, loaded) = row;
                println!("probe:   {name:16} installed={installed} mode={mode} loaded={loaded}");
            }
        }
        Err(e) => {
            println!("probe: the extension rows FAILED — {e}");
            std::process::exit(16);
        }
    }

    if answer != 42 {
        println!("probe: the answer is not 42");
        std::process::exit(17);
    }
    println!("probe: OK");
}

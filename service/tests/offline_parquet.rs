//! **The Parquet extension is in the library — not in the machine's cache.**
//!
//! The cold tier seals its shards with `COPY … TO … (FORMAT PARQUET)`, and
//! DuckDB's Parquet support is an **extension**. ⇒ ⇒ ⇒ If the extension is
//! not inside the library, DuckDB **downloads it at run time** ⇒ ⇒ ⇒ and the
//! write succeeds ⇒ ⇒ ⇒ on a machine that has a network ⇒ ⇒ ⇒ and fails on
//! one that has not ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ That is why "the write worked" proves nothing: this suite ran twice
//! in the last round and gave two wrong answers, because both times the
//! extension had been downloaded into the runner's `~/.duckdb`.
//!
//! ⇒ ⇒ So this suite takes the network **away** — not by unplugging the
//! machine, but by construction:
//!
//! * the **extension directory** points at an empty directory ⇒ ⇒ ⇒ so the
//!   extensions of the machine are not there;
//! * the **custom extension repository** points at the same empty directory
//!   ⇒ ⇒ ⇒ so an `INSTALL` has nowhere to fetch from — the failure is a
//!   local one, and it does not even touch the network;
//! * the **auto-install** and the **auto-load** are off ⇒ ⇒ ⇒ so nothing is
//!   fetched on the side.
//!
//! ⇒ ⇒ And then it **proves that the offline is real** with a **negative
//! control**: an extension that is certainly not in the library (`httpfs`)
//! must fail to install and to load. ⇒ ⇒ ⇒ If that control ever succeeds,
//! the machine is not offline and every other result in this file is void.
//!
//! ⇒ ⇒ The positive side is the same question asked of the product: the cold
//! tier must seal a shard, read it back, and answer the same numbers — with
//! the network away.

use std::path::{Path, PathBuf};

use duckdb::Connection;
use sumimi_service::pool::Db;
use sumimi_service::storage::{Dimension, ReportQuery, Storage, TimeRange};
use sumimi_service::testing::HitBuilder;

/// A temporary directory that cleans itself up.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "sumimi-test-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        Temp(directory)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// **Take the network away** — the four settings that do it.
///
/// ⇒ ⇒ The repository is pointed at a **local empty directory**, not at a dead
/// URL ⇒ ⇒ ⇒ so the failure is a local one and the test does not depend on
/// the machine's network at all ⇒ ⇒ ⇒ (a test that fails "because there is
/// no network" cannot tell a missing extension from a missing route).
fn go_offline(conn: &Connection, empty: &Path) {
    let directory = empty.to_string_lossy().replace('\'', "''");
    conn.execute_batch(&format!("SET extension_directory='{directory}'"))
        .unwrap();
    conn.execute_batch(&format!("SET custom_extension_repository='{directory}'"))
        .unwrap();
    conn.execute_batch("SET autoinstall_known_extensions=false")
        .unwrap();
    conn.execute_batch("SET autoload_known_extensions=false")
        .unwrap();
}

/// **How an extension stands** — the four facts the registry holds.
#[derive(Debug, PartialEq, Eq)]
struct Standing {
    installed: bool,
    mode: String,
    loaded: bool,
}

/// The standing of one extension.
fn standing(conn: &Connection, name: &str) -> Standing {
    conn.query_row(
        "SELECT installed, install_mode, loaded FROM duckdb_extensions() \
         WHERE extension_name = ?1",
        [name],
        |row| {
            Ok(Standing {
                installed: row.get(0)?,
                mode: row.get(1)?,
                loaded: row.get(2)?,
            })
        },
    )
    .unwrap_or_else(|error| panic!("the extension {name} is not in the registry: {error}"))
}

/// **The negative control: the machine really is offline.**
///
/// ⇒ ⇒ An extension that is certainly **not** in the library (`httpfs` is a
/// separate file, built by DuckDB's own toolchain) must fail to install and
/// to load. ⇒ ⇒ ⇒ If it does not, the offline is a fiction and everything
/// else in this file is void.
fn the_offline_is_real(conn: &Connection) {
    let install = conn.execute_batch("INSTALL httpfs");
    assert!(
        install.is_err(),
        "httpfs installed itself — the machine is not offline, so nothing else \
         in this file means anything"
    );
    let load = conn.execute_batch("LOAD httpfs");
    assert!(
        load.is_err(),
        "httpfs loaded itself — the machine is not offline, so nothing else \
         in this file means anything"
    );
    let standing = standing(conn, "httpfs");
    assert!(
        !standing.loaded,
        "httpfs is loaded — the machine is not offline, so nothing else in \
         this file means anything"
    );
}

/// **The Parquet extension is inside the library.**
///
/// ⇒ ⇒ The registry says it is `STATICALLY_LINKED` — that is the library's
/// own claim ⇒ ⇒ ⇒ and the copy below is the proof: with the network away,
/// a Parquet file is written and read back.
#[test]
fn the_parquet_extension_is_in_the_library() {
    let directory = Temp::new("offline-parquet");
    let conn = Connection::open_in_memory().unwrap();
    go_offline(&conn, directory.path());

    // **The control first** — if the machine is not offline, there is nothing
    // to learn from the rest.
    the_offline_is_real(&conn);

    // **What the library says about itself.**
    let parquet = standing(&conn, "parquet");
    assert_eq!(
        parquet.mode, "STATICALLY_LINKED",
        "the Parquet extension is not in the library — it would have to be \
         downloaded at run time, and a machine with no network cannot seal \
         the cold tier"
    );
    assert!(
        parquet.loaded,
        "the Parquet extension is in the library but not loaded — the copy \
         below would have to download it"
    );

    // **And the copy itself** — the same statement the cold tier runs.
    let out = directory.path().join("probe.parquet");
    let quoted = out.to_string_lossy().replace('\'', "''");
    conn.execute_batch(&format!(
        "COPY (SELECT i AS id, 'row-' || i AS name, i / 7.0 AS amount \
         FROM range(1000) t(i) ORDER BY id) \
         TO '{quoted}' (FORMAT PARQUET, COMPRESSION ZSTD)"
    ))
    .expect("the Parquet copy must work with the network away");

    assert!(out.is_file(), "the Parquet file is there");
    assert!(
        out.metadata().unwrap().len() > 0,
        "the Parquet file is not empty"
    );

    // **And it is read back** — by the engine itself, with the same settings.
    let rows: i64 = conn
        .query_row(
            "SELECT count(*) FROM read_parquet(?1)",
            [out.to_string_lossy().to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1000, "the rows come back");

    let sum: f64 = conn
        .query_row(
            "SELECT sum(amount) FROM read_parquet(?1)",
            [out.to_string_lossy().to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        (sum - (0..1000).map(|i| i as f64 / 7.0).sum::<f64>()).abs() < 1e-6,
        "the values come back: {sum}"
    );
}

/// **The cold tier seals its shard with the network away.**
///
/// ⇒ ⇒ This is the product's own path: the days that are due become shards,
/// the shards are read back and verified, and the reports answer the same
/// numbers as before. ⇒ ⇒ ⇒ Nothing here may need a download.
#[test]
fn the_cold_tier_seals_a_shard_with_the_network_away() {
    let directory = Temp::new("offline-cold");
    let db = Db::open(&directory.path().join("data.duckdb"), "128MB").unwrap();

    // **The network goes away** — on the connection the product itself uses.
    db.with_write(|conn| {
        go_offline(conn, directory.path());
        Ok::<_, anyhow::Error>(())
    })
    .unwrap();

    // **The control** — the machine is really offline.
    db.with_write(|conn| {
        the_offline_is_real(conn);
        Ok::<_, anyhow::Error>(())
    })
    .unwrap();

    let site = db
        .create_website("Example", None, 0, None, sumimi_service::db::NO_ORG)
        .unwrap();

    // **Ten page views, three days old** — old enough to be sealed.
    let now = chrono::Utc::now().naive_utc();
    let hits: Vec<sumimi_service::models::Hit> = (0..10)
        .map(|index| {
            HitBuilder::new(
                &site.id,
                &format!("session-{index}"),
                &format!("visitor-{}", index % 4),
            )
            .url(if index % 2 == 0 { "/a" } else { "/b" })
            .region("DE")
            .at(now - chrono::Duration::days(3 + index % 3))
            .build()
        })
        .collect();
    db.write_batch(&hits).unwrap();

    let query = ReportQuery::new(&site.id, TimeRange::last_days(7));
    let before = db.summary(&query).unwrap();
    assert_eq!(before.pageviews, 10, "the ten hits are there");

    // **The seal** — the `COPY … TO … (FORMAT PARQUET)` the cold tier runs.
    let sealed = db.seal_cold(0).unwrap();
    assert!(
        sealed.rows > 0,
        "the old rows should have been sealed into Parquet shards"
    );

    // **The shards are there, and they are Parquet files.**
    let shards: Vec<PathBuf> = sealed
        .shards
        .iter()
        .map(|shard| shard.path.clone())
        .filter(|path| path.extension().is_some_and(|ext| ext == "parquet"))
        .collect();
    assert!(
        !shards.is_empty(),
        "the cold tier should have written Parquet shards"
    );
    for shard in &shards {
        assert!(
            shard.is_file(),
            "the shard {} is a file on disk",
            shard.display()
        );
    }

    // **The rows are in them** — read back with the engine, with the network
    // still away.
    let mut in_shards = 0i64;
    for shard in &shards {
        let count: i64 = db
            .with_read(|conn| {
                Ok(conn.query_row(
                    "SELECT count(*) FROM read_parquet(?1)",
                    [shard.to_string_lossy().to_string()],
                    |row| row.get(0),
                )?)
            })
            .unwrap();
        in_shards += count;
    }
    assert_eq!(
        in_shards, 10,
        "the ten hits should be in the shards, with the network away"
    );

    // **The rows go** — and the reports answer the same numbers.
    for (site_id, day) in &sealed.days {
        db.finish_cold(site_id, *day, &sealed.shards).unwrap();
    }
    let after = db.summary(&query).unwrap();
    assert_eq!(
        before.pageviews, after.pageviews,
        "the numbers must not move when the rows go into the shards"
    );
    let pages = db.breakdown(&query, Dimension::Url).unwrap();
    assert_eq!(pages.len(), 2, "the two pages are still there");
}

//! The cold tier: the Parquet shards beside the DuckDB file.
//!
//! **The hot tier is the DuckDB file; the cold tier is the shards** — one
//! shard per day, written once, and read by the reports through the dialect
//! (see [`crate::service::reports`]).
//!
//! ## The layout
//!
//! ```text
//! data.duckdb.cold/<site>/part=2026-06-01/website_event.sumimi.1780272000.1780358400.parquet
//! ```
//!
//! - **The directory is the part** — the part the shard belongs to. A part
//!   is **seven days** (the natural week, for now), and **the key does not
//!   say so**: it is `part=<the part's first day>`, so the unit can change
//!   without renaming a directory. It is the hive partition, so DuckDB skips
//!   the parts a query does not need, and it is the unit the merge replaces
//!   (a part of day-shards becomes one shard).
//! - **The file carries the range** — `<table>.sumimi.<epoch-start>.<epoch-end>.parquet`
//!   — the half-open interval `[start, end)` the shard holds. The names of
//!   the shards in a part are how the merge finds them: it groups them by
//!   the range they carry, not by their file name.
//!
//! **The uptime has a tree of its own** — the checks of the watched servers
//! are not a website's rows ⇒ ⇒ they live in the main file ⇒ ⇒ and their
//! shards live under `data.duckdb.cold/uptime/` (see [`UPTIME_SITE`]) ⇒ ⇒ ⇒.
//!
//! ## The second layout: the Iceberg tables
//!
//! ```text
//! data.duckdb.cold/<site>/iceberg/website_event/data/01a23c8f-....parquet
//! ```
//!
//! **The rows that come from outside** — an import — land in a **standard
//! Iceberg table** instead of in shards: DuckDB writes the metadata (the
//! manifest, the manifest list, the schema) and the data files are plain
//! Parquet ⇒ ⇒ any Iceberg reader reads them (`iceberg_scan`, Spark,
//! Snowflake) ⇒ ⇒ the imported rows are not locked in our own layout.
//!
//! **The two layouts sit beside each other** — the reports read both, and
//! they do not know which is which (see [`Cold::read_expr`]).
//!
//! ## The rules
//!
//! 1. **A shard is written once.** It is never rewritten. (The merge replaces
//!    a part's shards with one; that is the only thing that removes them.)
//! 2. **The rows are written in [D-079](https://github.com/sumimi-dev/mneme/blob/main/DECISIONS.md)'s
//!    shape** — **the day, then the visit, then the event** — so that the
//!    rows of one visit sit next to each other (they compress) and the day is
//!    the first thing the statistics can skip. A file of one day does not
//!    carry the day in its key: it is in the path.
//! 3. **The hot rows go only after the shard has been read back** — a shard
//!    that was not verified is not a backup, and the hot rows are still
//!    there.
//!
//! ## Why the shards are beside the file
//!
//! The instance is **one directory** to back up, move or delete: the DuckDB
//! file, the sites' files beside it, and the cold tier beside them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use duckdb::Connection;


/// The column list of a table — the same list its schema has.
/// **The identity of a row** — a hash over all of its columns.
///
/// **A row is what it holds** ⇒ ⇒ — not its moment and its resource alone
/// ⇒ ⇒ (two records can share those) ⇒ ⇒ ⇒ — so the delete that follows a
/// shard names the rows the shard holds ⇒ ⇒ ⇒.
///
/// **The hash is the same on both sides** ⇒ ⇒ — the row in the table and the
/// row in the shard are the same row ⇒ ⇒ ⇒.
pub fn identity_of(table: &str, qualifier: &str) -> String {
    let columns = columns_of(table);
    let arguments = columns
        .iter()
        .map(|column| format!("{qualifier}.{}", column.name))
        .collect::<Vec<_>>()
        .join(", ");
    format!("hash({arguments})")
}

/// **The rows a shard holds go from the hot tier** — and only those rows.
///
/// ⇒ ⇒ **A table that has a key is deleted by it** ⇒ ⇒ — the web's events
/// and revenue, the uptime's checks ⇒ ⇒ ⇒ — **and a table that has none is
/// deleted by what its rows hold** ⇒ ⇒ — the telemetry's tables ⇒ ⇒ (two
/// records can share a moment and a resource ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The shard is the list** ⇒ ⇒ — the delete names the rows the file
/// holds ⇒ ⇒ ⇒ — so a row that no shard holds stays where it is ⇒ ⇒ ⇒.
pub fn delete_rows_of(
    conn: &Connection,
    alias: &str,
    table: &Sharded,
    shard: &Shard,
) -> Result<usize> {
    let source = qualified(alias, table.table);
    let path = shard.path.to_string_lossy().replace('\'', "''");
    // ⇒ ⇒ **The rows are the ones of that day** ⇒ ⇒ — the shard holds one
    // day ⇒ ⇒ ⇒ — so the delete looks at that day and not at the whole table
    // ⇒ ⇒ ⇒ (a full scan per shard is a bill nobody asked for) ⇒ ⇒ ⇒.
    let bounds = if nano_moment(table) {
        format!(
            "{moment} >= make_timestamp_ns({start}) AND {moment} < make_timestamp_ns({end})",
            moment = table.moment,
            start = nanos_of(shard.start),
            end = nanos_of(shard.end)
        )
    } else {
        format!(
            "{moment} >= TIMESTAMP '{start}' AND {moment} < TIMESTAMP '{end}'",
            moment = table.moment,
            start = shard.start,
            end = shard.end
        )
    };
    let gone = if table.key.is_empty() {
        // **No key** ⇒ ⇒ — the rows are named by what they hold ⇒ ⇒ ⇒.
        let identity = identity_of(table.table, "s");
        let hot = identity_of(table.table, &source);
        conn.execute(
            &format!(
                "DELETE FROM {source} WHERE {bounds} AND {hot} IN (\
                 SELECT {identity} FROM read_parquet('{path}') s)"
            ),
            [],
        )?
    } else {
        // **A key** ⇒ ⇒ — the rows are named by it ⇒ ⇒ ⇒.
        let conditions = table
            .key
            .iter()
            .map(|column| format!("s.{column} = {source}.{column}"))
            .collect::<Vec<_>>()
            .join(" AND ");
        conn.execute(
            &format!(
                "DELETE FROM {source} WHERE {bounds} AND EXISTS (\
                 SELECT 1 FROM read_parquet('{path}') s WHERE {conditions})"
            ),
            [],
        )?
    };

    // ⇒ ⇒ **The shard's rows go, all of them** ⇒ ⇒ — a delete that takes
    // fewer leaves them in the hot tier ⇒ ⇒ (and the next round would put
    // them in a shard of their own ⇒ ⇒ — then the day would be counted
    // twice ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ **A shard that waits may have gone already** ⇒ ⇒ — its round was
    // interrupted between the delete and the publication ⇒ ⇒ ⇒.
    if !shard.waiting && gone as i64 != shard.rows {
        tracing::warn!(
            table = table.table,
            gone = gone,
            rows = shard.rows,
            file = %shard.path.display(),
            "the delete took fewer rows than the shard holds — the day would be counted twice"
        );
    }
    Ok(gone)
}

fn columns_of(table: &str) -> &'static [crate::service::schema::Column] {
    match table {
        "website_event" => crate::service::schema::EVENT,
        "revenue" => crate::service::schema::REVENUE,
        "uptime_check" => crate::service::schema::UPTIME_CHECK,
        // **The telemetry's own four** ⇒ ⇒ — the fact tables of the signals
        // ⇒ ⇒ — the resources and the kinds stay in the hot file (they are
        // small and every row points at one of them) ⇒ ⇒ ⇒.
        "otel_log" => crate::service::schema::OTEL_LOG,
        "otel_metric" => crate::service::schema::OTEL_METRIC,
        "otel_span" => crate::service::schema::OTEL_SPAN,
        "otel_profile" => crate::service::schema::OTEL_PROFILE,
        _ => &[],
    }
}

/// The `FIELD_IDS` map of a table — **the column and its id**.
///
/// **The id is the column's number in the table's order** (1..N) — the same
/// map the Iceberg table's schema declares, so the file and the table agree
/// (the three places that must agree: this map, the table's schema, and the
/// table's own column order).
///
/// **Why the ids are there at all**: Iceberg's readers map a data file's
/// columns to the table's columns **by id**, not by name ⇒ ⇒ a file without
/// them is not "unreadable", it is read as **empty** (the DuckDB Iceberg
/// extension returns the rows with every column null, silently).
///
/// The ids cost **two bytes per column** and they live in the file's footer,
/// not in its data ⇒ ⇒ the data itself is untouched.
///
/// **The ids reach only the top level.** A **map** is nested — the Parquet
/// file holds it as a group (`key_value`) with a `key` and a `value` under it
/// — and DuckDB's `FIELD_IDS` is a flat map of **column names** ⇒ ⇒ a dotted
/// name is refused ("Column name "props_string.key" specified in FIELD_IDS
/// not found") ⇒ ⇒ **the key and the value of a map carry no id in the file**
/// (measured: `service/examples/props_fieldids.rs`).
///
/// ⇒ ⇒ The **schema** declares the ids inside the map (see
/// [`iceberg_schema`]), and the readers map the nested fields by their
/// **names** — the standard `key_value.key` / `key_value.value` of a Parquet
/// map.
fn field_ids(table: &str) -> String {
    columns_of(table)
        .iter()
        .enumerate()
        .map(|(index, column)| format!("\"{}\": {}", column.name, index + 1))
        .collect::<Vec<_>>()
        .join(", ")
}

/// **The Iceberg schema of a table** — the columns with their ids and their
/// types.
///
/// **This is the map the Iceberg table's schema has to declare**, and the top
/// level of it is the same map the file carries (see [`field_ids`]) — the two
/// must agree, or the reader maps the file's columns to the table's columns
/// wrongly.
///
/// **A map is nested, so it has ids inside it**: the key and the value each
/// have an id, and the ids continue after the columns' own (the columns' ids
/// do not move — a file written before the maps existed still means the same
/// thing).
///
/// The types are Iceberg's, not DuckDB's: the sixteen-byte ids are
/// `fixed16` (Iceberg v2 has no `uuid` type), the moments are `timestamp`,
/// and a map is `map<string, …>`.
pub fn iceberg_schema(table: &str) -> String {
    let columns = columns_of(table);
    // The ids inside the maps continue after the columns' own.
    let mut next_id = columns.len() as i64 + 1;
    let entries: Vec<String> = columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let id = index as i64 + 1;
            match column.kind {
                crate::service::schema::Kind::Map(value) => {
                    let key_id = next_id;
                    let value_id = next_id + 1;
                    next_id += 2;
                    format!(
                        "{{\"name\": \"{}\", \"id\": {}, \"type\": \"map<string, {}>\", \
                          \"optional\": {}, \"key-id\": {}, \"value-id\": {}}}",
                        column.name,
                        id,
                        iceberg_map_value(value),
                        column.nullable,
                        key_id,
                        value_id,
                    )
                }
                _ => format!(
                    "{{\"name\": \"{}\", \"id\": {}, \"type\": \"{}\", \"optional\": {}}}",
                    column.name,
                    id,
                    iceberg_type(column.kind),
                    column.nullable,
                ),
            }
        })
        .collect();
    format!("[{}]", entries.join(", "))
}

/// **The Iceberg type of a column**.
fn iceberg_type(kind: crate::service::schema::Kind) -> &'static str {
    use crate::service::schema::Kind;
    match kind {
        // **The sixteen-byte ids** — Iceberg v2 has no `uuid` type (that is
        // v3), and the bytes are the same either way.
        Kind::RowId | Kind::EventId | Kind::Uuid => "fixed16",
        Kind::Text => "string",
        Kind::Blob => "binary",
        Kind::Int => "long",
        Kind::Small => "int",
        Kind::Real => "double",
        Kind::Time => "timestamp",
        Kind::TimeNano => "timestamp_ns",
        Kind::Bool => "boolean",
        Kind::Map(value) => match value {
            crate::service::schema::MapValue::Text => "map<string, string>",
            crate::service::schema::MapValue::Real => "map<string, double>",
            crate::service::schema::MapValue::Time => "map<string, timestamp>",
        },
    }
}

/// **The Iceberg type of the value a map holds**.
fn iceberg_map_value(value: crate::service::schema::MapValue) -> &'static str {
    match value {
        crate::service::schema::MapValue::Text => "string",
        crate::service::schema::MapValue::Real => "double",
        crate::service::schema::MapValue::Time => "timestamp",
    }
}

/// **A table that is sharded** — what its shards have to know.
///
/// The moment is the column that says when a row happened ⇒ ⇒ the day of a
/// shard is the day of that column (the uptime's is `checked_at`, not
/// `created_at` — see [`UPTIME_TABLE`]).
///
/// The keys are the order the rows are written in ⇒ ⇒ the columns that are
/// constant inside a group of rows sit next to each other and compress.
///
/// The ids say whether the table carries the event and the visit ids ⇒ ⇒ the
/// counters of the instance move when its rows leave the hot tier (the
/// uptime's table carries neither).
///
/// The version is the format of the shards: **v1** (ZSTD and a dictionary)
/// or **v2** (which opens the delta encodings).
pub struct Sharded {
    /// The table's name.
    pub table: &'static str,
    /// The column that holds the moment.
    pub moment: &'static str,
    /// The key of a file of one day.
    pub key_day: &'static str,
    /// The key of a file that spans days.
    pub key_part: &'static str,
    /// **The columns that name a row** — empty when the table has no key.
    ///
    /// ⇒ ⇒ **A table that has a key is deleted by it** ⇒ ⇒ — the web's
    /// events and revenue, the uptime's checks ⇒ ⇒ ⇒ — **and a table that
    /// has none is deleted by what its rows hold** ⇒ ⇒ — the telemetry's
    /// tables ⇒ ⇒ (two records can share a moment and a resource ⇒ ⇒ ⇒)
    /// ⇒ ⇒ ⇒.
    pub key: &'static [&'static str],
    /// Whether the table carries the ids.
    pub ids: bool,
    /// The format of the shards.
    pub version: &'static str,
}

/// The tables that are sharded per site — every table with a moment of its own.
///
/// **There is no property table any more** — the properties are in the event
/// row, in three map columns (see [`crate::service::props`]), so they are sharded with
/// the events they belong to.
pub const TABLES: &[Sharded] = &[
    Sharded {
        table: "website_event",
        moment: "created_at",
        key_day: KEY_ONE_DAY,
        key_part: KEY_SPANS_DAYS,
        key: &["event_id"],
        ids: true,
        version: "v1",
    },
    Sharded {
        table: "revenue",
        moment: "created_at",
        key_day: KEY_ONE_DAY,
        key_part: KEY_SPANS_DAYS,
        key: &["id"],
        ids: true,
        version: "v1",
    },
];

/// **The uptime's own table** — the checks of the watched servers.
///
/// **It is not a site's** ⇒ ⇒ the checks live in the main file (not in a
/// site's file) and their shards live in their own tree (see [`UPTIME_SITE`]).
///
/// **Its key is the target and the moment** ⇒ ⇒ the rows of one target sit
/// next to each other (the panel reads one target at a time) ⇒ ⇒ and the
/// moment is the second key ⇒ ⇒ the statistics of a row group answer "which
/// target, and when".
///
/// **Its shards are parquet v2** ⇒ ⇒ (v2 opens the delta encodings ⇒ ⇒ the
/// moment's neighbours are the checker's own interval ⇒ ⇒ almost a constant ⇒ ⇒
/// so the moment's column gets tiny ⇒ ⇒ **measured on the real checks (one
/// day, eight targets, 2175 rows): 5.87 B a row under v1, 4.33 under v2 — 26%
/// less** ⇒ ⇒ ⇒). **The win is the design's, not the data's** ⇒ ⇒ the
/// interval is the checker's own ⇒ ⇒ (the web's v2 win was the data's, and
/// it was 1.26% — see mneme#401) ⇒ ⇒ ⇒.
pub const UPTIME_TABLE: Sharded = Sharded {
    table: "uptime_check",
    moment: "checked_at",
    key_day: KEY_UPTIME,
    key_part: KEY_UPTIME,
    key: &["target_id", "checked_at"],
    ids: false,
    version: "v2",
};

/// **The key of the uptime's shards** — the target, then the moment.
pub const KEY_UPTIME: &str = "target_id, checked_at";

/// **The uptime's own version segment** — the shape of the checks is changed
/// on its own schedule ⇒ ⇒ and the web's cold layer is not washed with it
/// ⇒ ⇒.
pub const UPTIME_VERSION: &str = "v2";

/// **The version before the shape changed** — its shards are still read.
pub const UPTIME_VERSION_OLD: &str = "v1";

/// **The uptime's tree in the cold tier** — the directory it lives under.
///
/// **The uptime is not a site** ⇒ ⇒ its checks are in the main file ⇒ ⇒ but
/// the cold tier's shape is per site (a directory, a manifest, a retention)
/// ⇒ ⇒ so the uptime gets a directory of its own ⇒ ⇒ **and the name is one
/// no website can have** (the websites' ids are UUIDs) ⇒ ⇒ ⇒.
pub const UPTIME_SITE: &str = "uptime";

/// **The telemetry's tables** — the four that are read as scans.
///
/// **The telemetry is not a site either** ⇒ ⇒ — its rows are the org's ⇒ ⇒ —
/// so the tables that grow without bound get their own tree, beside the
/// uptime's ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **Only the fact tables are sharded** ⇒ ⇒ — the resources and the five
/// kind tables stay in the hot file ⇒ ⇒ (they are small, and every row
/// points at one of them ⇒ ⇒) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **There is no key** ⇒ ⇒ — the tables have none, and the owner has
/// not decided on one ⇒ ⇒ — so the shards are ordered by **the moment and
/// the resource** ⇒ ⇒ (the rows of one resource sit next to each other ⇒ ⇒
/// and the resource's id is then a constant inside a group ⇒ ⇒) ⇒ ⇒ ⇒.
pub const OTEL_TABLES: &[Sharded] = &[
    Sharded {
        table: "otel_log",
        moment: "timestamp",
        key_day: "timestamp, resource_id",
        key_part: "timestamp, resource_id",
        key: &[],
        ids: false,
        version: "v1",
    },
    Sharded {
        table: "otel_metric",
        moment: "timestamp",
        key_day: "timestamp, resource_id",
        key_part: "timestamp, resource_id",
        key: &[],
        ids: false,
        version: "v1",
    },
    Sharded {
        table: "otel_span",
        moment: "start_timestamp",
        key_day: "start_timestamp, resource_id",
        key_part: "start_timestamp, resource_id",
        key: &[],
        ids: false,
        version: "v1",
    },
    Sharded {
        table: "otel_profile",
        moment: "start_timestamp",
        key_day: "start_timestamp, resource_id",
        key_part: "start_timestamp, resource_id",
        key: &[],
        ids: false,
        version: "v1",
    },
];

/// **The telemetry's tree in the cold tier** — the directory it lives under.
///
/// **The telemetry is the org's data** ⇒ ⇒ — it is in the org's folder ⇒ ⇒
/// — so its shards are in the org's cold root too ⇒ ⇒ ⇒.
pub const OTEL_SITE: &str = "otel";

/// **The telemetry's own version segment** — the shape of the telemetry is
/// changed on its own schedule ⇒ ⇒ and the web's cold layer is not washed
/// with it ⇒ ⇒ ⇒.
///
/// **The version is a directory, not a flag** ⇒ ⇒ — the shards of one version
/// have one schema between them ⇒ ⇒ — so a shape that changes later starts
/// a new tree and the old shards stay where they are (they are not read, and
/// not migrated either) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **A column that is added is a new version** ⇒ ⇒ — the shards are
/// frozen when they are written ⇒ ⇒ (so a shard of the old shape has no
/// column that the delete asks for) ⇒ ⇒ ⇒ — **and the old tree is not sealed
/// or read any more** ⇒ ⇒ ⇒ (its rows are archived into the new tree) ⇒ ⇒
/// ⇒.
pub const OTEL_VERSION: &str = "v1";

/// The file that says a site has shards.
///
/// It is written **after** the first shard, so its presence means there is
/// something to read. (The check is one `stat`; walking the tree would cost
/// more than the query it is guarding.)
const MARKER: &str = ".cold";

/// The directory the shards wait in before they are published.
///
/// **The reports' glob is one level deep** (`part=*/<table>.sumimi.*.parquet`)
/// ⇒ ⇒ a shard that waits here is invisible to them ⇒ ⇒ a day is either hot
/// or cold, never both.
const PENDING: &str = ".pending";

/// The name of the manifest — the list of a site's shards.
const MANIFEST: &str = "manifest.json";

/// The directory the Iceberg tables live in, under a site's directory.
///
/// **It is one level down** ⇒ ⇒ the shards' glob (`part=*`) does not see it,
/// and the tables' glob does not see the shards.
const ICEBERG: &str = "iceberg";

/// **How hard the Iceberg data files are compressed** — ZSTD level 9.
///
/// **Level 9, not the default (1)** — on the imported rows it is 7.5% smaller
/// (20.4 against 22.0 bytes a row) and the write of 2.9 million rows costs
/// 0.15 s more. Level 22 buys 0.4% more for five times the time.
const ICEBERG_ZSTD_LEVEL: i64 = 9;

/// **The key of a file that spans days** —— [D-079](https://github.com/sumimi-dev/mneme/blob/main/DECISIONS.md)'s
/// shape: **the day, then the visit, then the event**.
///
/// - **The day first** —— a day is fixed (86 400 seconds) ⇒ ⇒ Parquet's
///   partitioning and its aggregation are happy with it ⇒ ⇒ and a filter on
///   the day still skips the row groups it should;
/// - **then the visit** —— the rows of one visit sit next to each other ⇒ ⇒
///   the columns that are constant inside a visit (`session_start`) or
///   repeated inside it (`visit_id` · `session_id` · the address) compress;
/// - **then the event** —— inside the visit the rows keep their order ⇒ ⇒ the
///   ids stay dense.
///
/// **Measured (2026-12-05 · the scoreboard's tier · 2,767,665 rows)**: the shards
/// are **8.7% smaller** (19.1 → 17.5 bytes a row) and **the visits sit in one
/// piece 99.9% of the time** (against 24.0% when the key is the arrival order)
/// ⇒ ⇒ our DuckDB + cold tier (50.5 MB) is smaller than our ClickHouse
/// (50.9 MB).
const KEY_SPANS_DAYS: &str = "date_trunc('day', created_at), visit_id, event_id";

/// **The key of a file of one day** —— **the visit, then the event**.
///
/// **The day is in the path** ⇒ ⇒ the day filter does not lose anything ⇒ ⇒
/// the key does not have to carry it.
const KEY_ONE_DAY: &str = "visit_id, event_id";

/// The cold tier of one instance.
///
/// **The shards live in the orgs' folders** (schema v19) ⇒ ⇒ the tier knows
/// which org a site belongs to ⇒ ⇒ and the map is shared: it is filled when
/// the sites are attached, and it is the same map the data plane uses to find
/// the site's file.
#[derive(Debug, Clone)]
pub struct Cold {
    root: PathBuf,
    base: PathBuf,
    orgs: Arc<RwLock<HashMap<String, String>>>,
}

impl Cold {
    /// The cold tier beside the given DuckDB file.
    ///
    /// `data.duckdb` ⇒ `data.duckdb.cold/v14/` — the same shape as the sites'
    /// files (`data.duckdb.sites/`), so the instance stays one directory.
    ///
    /// **The schema version is a level of the path.** The shards of one
    /// version have one schema between them — DuckDB reads a glob of files
    /// whose schemas differ either with an error or, worse, by dropping a
    /// column ⇒ ⇒ so a version's shards live in their own directory ⇒ ⇒
    /// when the schema changes, the new version starts with an empty cold
    /// tier and the old one's shards stay where they are (they are not read,
    /// and not migrated either — nobody depends on them).
    pub fn beside(path: &Path) -> Self {
        let mut name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "sumimi.duckdb".to_string());
        name.push_str(".cold");
        Self {
            root: path
                .with_file_name(name)
                .join(format!("v{}", crate::service::db::SCHEMA_VERSION)),
            base: path.to_path_buf(),
            orgs: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// The root of the cold tier — the instance's own tree.
    ///
    /// **The uptime's shards live here** (the uptime is the instance's, not a
    /// site's) ⇒ ⇒ and so do the shards of a site that has no org yet.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The data file the tier belongs to — the path the orgs' folders are
    /// found from.
    pub fn base(&self) -> &Path {
        &self.base
    }

    /// Say which org a site belongs to.
    pub fn set_org(&self, site: &str, org: &str) {
        self.orgs
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .insert(site.to_string(), org.to_string());
    }

    /// Say which orgs the sites belong to.
    pub fn set_orgs(&self, orgs: &HashMap<String, String>) {
        let mut map = self
            .orgs
            .write()
            .unwrap_or_else(|error| error.into_inner());
        for (site, org) in orgs {
            map.insert(site.clone(), org.clone());
        }
    }

    /// **The orgs the tier knows** — the ones of the sites, and the default.
    pub fn orgs(&self) -> Vec<String> {
        let mut orgs: Vec<String> = self
            .orgs
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .values()
            .cloned()
            .collect();
        orgs.sort();
        orgs.dedup();
        orgs
    }

    /// **The org a site belongs to** — `None` when it has none.
    pub fn org_of(&self, site: &str) -> Option<String> {
        self.orgs
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(site)
            .cloned()
    }

    /// **Every root the shards live under** — the instance's own tree and the
    /// orgs' trees.
    pub fn roots(&self) -> Vec<PathBuf> {
        let mut roots = vec![self.root.clone()];
        let orgs: Vec<String> = self
            .orgs
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .values()
            .cloned()
            .collect();
        let mut seen = std::collections::HashSet::new();
        for org in orgs {
            if !seen.insert(org.clone()) {
                continue;
            }
            roots.push(crate::service::db::org_cold_root(&self.base, &org));
        }
        roots
    }

    /// The directory of one site.
    ///
    /// **The org says where it is** (schema v19): the shards of a site live
    /// in its org's tree ⇒ ⇒ and a site with no org is in the instance's own
    /// tree — the shape before the orgs.
    pub fn site_dir(&self, site: &str) -> PathBuf {
        // **A key with a slash is the org's own tree** ⇒ ⇒ — the uptime's
        // key is `<org>/uptime` ⇒ ⇒ and the tree is in the org's folder
        // ⇒ ⇒ ⇒.
        if let Some((org, name)) = site.split_once('/') {
            return crate::service::db::org_cold_root(&self.base, org).join(name);
        }
        match self.org_of(site) {
            Some(org) => crate::service::db::org_site_cold_dir(&self.base, &org, site),
            None => self.root.join(site),
        }
    }

    /// The directory the shards of a part wait in.
    ///
    /// **It is hidden and one level down** ⇒ ⇒ the glob the reports read
    /// does not see the shards that are still waiting.
    pub fn pending_dir(&self, site: &str, part: NaiveDate) -> PathBuf {
        self.part_dir(site, part).join(PENDING)
    }

    /// The directory of one part of one site.
    ///
    /// **The key does not say how long a part is** — it is
    /// `part=<the part's first day>`, and the length is the layout's
    /// constant (seven days for now). So the unit can change without
    /// renaming a directory.
    pub fn part_dir(&self, site: &str, part: NaiveDate) -> PathBuf {
        self.site_dir(site).join(format!("part={part}"))
    }

    /// The directory of a site's Iceberg tables.
    pub fn iceberg_dir(&self, site: &str) -> PathBuf {
        self.site_dir(site).join(ICEBERG)
    }

    /// The directory of one table's Iceberg table.
    pub fn iceberg_table_dir(&self, site: &str, table: &str) -> PathBuf {
        self.iceberg_dir(site).join(table)
    }

    /// The data files of one table's Iceberg table.
    ///
    /// **The layout is DuckDB's** — `data/*.parquet` beside `metadata/` ⇒ ⇒
    /// the glob is the one the Iceberg readers use, and the reports read the
    /// same files without knowing that they are an Iceberg table.
    pub fn iceberg_data_glob(&self, site: &str, table: &str) -> PathBuf {
        self.iceberg_table_dir(site, table)
            .join("data")
            .join("*.parquet")
    }

    /// The name of a shard: the table, the range it holds, the format.
    pub fn shard_name(table: &str, start: NaiveDateTime, end: NaiveDateTime) -> String {
        Self::shard_name_of(table, start, end, 0)
    }

    /// **The name of a shard, with its serial.**
    ///
    /// **A range can have more than one shard** ⇒ ⇒ — a day the producer
    /// filled after the first one was archived ⇒ ⇒ ⇒ — and a part that was
    /// merged twice ⇒ ⇒ ⇒ — so the name carries the serial ⇒ ⇒ and the
    /// older shard is never overwritten ⇒ ⇒ ⇒.
    pub fn shard_name_of(
        table: &str,
        start: NaiveDateTime,
        end: NaiveDateTime,
        serial: u32,
    ) -> String {
        let range = format!(
            "{}.{}",
            start.and_utc().timestamp(),
            end.and_utc().timestamp()
        );
        if serial == 0 {
            format!("{table}.sumimi.{range}.parquet")
        } else {
            format!("{table}.sumimi.{range}.{serial}.parquet")
        }
    }

    /// Whether the site has any shard to read.
    pub fn has_shards(&self, site: &str) -> bool {
        self.site_dir(site).join(MARKER).is_file()
    }

    /// The shards a site has — their keys under the site's directory.
    ///
    /// **This is the manifest's content** ⇒ ⇒ whoever puts the shards in a
    /// bucket writes it beside them, and the customer restores with it too.
    pub fn published_keys(&self, site: &str) -> Result<Vec<String>> {
        let mut keys = Vec::new();
        let directory = self.site_dir(site);
        if !directory.is_dir() {
            return Ok(keys);
        }
        for entry in std::fs::read_dir(&directory)
            .with_context(|| format!("reading {}", directory.display()))?
        {
            let entry = entry?;
            let part = entry.path();
            if !part.is_dir() {
                continue;
            }
            for shard in std::fs::read_dir(&part)
                .with_context(|| format!("reading {}", part.display()))?
            {
                let shard = shard?;
                let path = shard.path();
                if path.extension().and_then(|extension| extension.to_str()) != Some("parquet") {
                    continue;
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                keys.push(format!(
                    "{}/{name}",
                    part.file_name().unwrap_or_default().to_string_lossy()
                ));
            }
        }
        keys.sort();
        Ok(keys)
    }

    /// The rows of a table, as the reports read them.
    ///
    /// `None` when the site has no cold rows — the reports then read the hot
    /// table alone, which is what they did before the cold tier existed.
    ///
    /// **The two layouts are read as one** — the shards (one part per week)
    /// and the Iceberg tables (the rows that came from an import) ⇒ ⇒ the
    /// reports do not know which is which.
    ///
    /// The `part` column is the hive partition DuckDB finds in the
    /// directory names; it is dropped here, so the shard's columns are the
    /// table's columns. **The Iceberg tables have no such column** — their
    /// data files are the table's columns and nothing else ⇒ ⇒ only the
    /// shards are stripped.
    ///
    /// **A shard written before a column was added does not have that
    /// column** — the shards are frozen when they are written. The union with
    /// the hot table is therefore **by name**: the column that the shard does
    /// not have is NULL in its rows, and the read goes on.
    pub fn read_expr(&self, site: &str, table: &str) -> Option<String> {
        self.read_expr_at(&self.site_dir(site), table)
    }

    /// **The rows of a tree, by the directory it lives in.**
    ///
    /// **The uptime has a tree of its own** ⇒ ⇒ — it is not a site's ⇒ ⇒ —
    /// and it is in the org's folder ⇒ ⇒ ⇒.
    pub fn read_expr_at(&self, dir: &Path, table: &str) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();

        // **The table is named in the glob** — a day holds three tables (the
        // events, their properties, the revenue) and their shards live in the
        // same directory ⇒ ⇒ a glob that did not name the table would read
        // them all as one ⇒ ⇒ the union with the hot table would not even
        // line up.
        if Self::has_shards_at(dir, table) {
            let glob = dir
                .join("part=*")
                .join(format!("{table}.sumimi.*.parquet"))
                .to_string_lossy()
                .replace('\'', "''");
            parts.push(format!(
                "SELECT * EXCLUDE (part) FROM read_parquet('{glob}')"
            ));
        }

        if Self::has_iceberg_at(dir, table) {
            let glob = dir
                .join(ICEBERG)
                .join(table)
                .join("data")
                .join("*.parquet")
                .to_string_lossy()
                .replace('\'', "''");
            parts.push(format!("SELECT * FROM read_parquet('{glob}')"));
        }

        if parts.is_empty() {
            return None;
        }
        Some(parts.join(" UNION ALL BY NAME "))
    }

    /// **The uptime's tree** — its own, with **its own version segment**
    /// inside ⇒ ⇒.
    ///
    /// **The version is inside** ⇒ ⇒ — the web's version segment is the
    /// web's own ⇒ ⇒ — so the shape of the checks can change without the
    /// web's cold layer being washed with it ⇒ ⇒ (and the other way round
    /// ⇒ ⇒).
    pub fn uptime_dir(&self, key: &str) -> PathBuf {
        // **The key carries the version** ⇒ ⇒ (`<org>/uptime/v2` ⇒ ⇒) — so
        // the tree is where the key says ⇒ ⇒.
        self.site_dir(key)
    }

    /// **The uptime's tree** — the folder the versions live in.
    ///
    /// **The key names one version** ⇒ ⇒ (`<org>/uptime/v2` ⇒ ⇒) — and the
    /// tree is its parent ⇒ ⇒, because the read wants every version ⇒ ⇒.
    pub fn uptime_tree(&self, key: &str) -> PathBuf {
        match key.rsplit_once('/') {
            Some((tree, _)) => self.site_dir(tree),
            None => self.site_dir(key),
        }
    }

    /// **The uptime's shards, in an org's tree** — the uptime is the org's
    /// own data ⇒ ⇒ and its tree is in the org's folder ⇒ ⇒ ⇒.
    pub fn uptime_read_expr(&self, org: &str, table: &str) -> Option<String> {
        let key = self.uptime_key(org);
        let tree = self.uptime_tree(&key);
        // **Both versions are read** ⇒ ⇒ — the one before the shape changed
        // and the one after it ⇒ ⇒ — and the union is by name ⇒ ⇒, so a row
        // from the old one has no status ⇒ ⇒ and a row from the new one has
        // no yes-or-no ⇒ ⇒ ⇒.
        let mut parts: Vec<String> = Vec::new();
        for version in [UPTIME_VERSION, UPTIME_VERSION_OLD] {
            if let Some(expr) = self.read_expr_at(&tree.join(version), table) {
                parts.push(expr);
            }
        }
        if parts.is_empty() {
            return None;
        }
        Some(parts.join(" UNION ALL BY NAME "))
    }

    /// **The key a site's shards are filed under** — the org and the site.
    ///
    /// **The remote's keys are this** ⇒ ⇒ — the bucket is partitioned by org
    /// as the disk is ⇒ ⇒ ⇒.
    pub fn cold_key(&self, site: &str) -> String {
        match self.org_of(site) {
            Some(org) => format!("{org}/{site}"),
            None => site.to_string(),
        }
    }

    /// **The uptime's cold key** — the org, the tree and **its version**.
    pub fn uptime_key(&self, org: &str) -> String {
        format!("{org}/{UPTIME_SITE}/{UPTIME_VERSION}")
    }

    /// **The telemetry's cold key** — the org, the tree and **its version**.
    ///
    /// **It is the uptime's shape** ⇒ ⇒ — the org, the tree, the version ⇒
    /// ⇒ — because the two are the same kind of thing: the data of an org,
    /// and not of a website ⇒ ⇒ ⇒.
    pub fn otel_key(&self, org: &str) -> String {
        format!("{org}/{OTEL_SITE}/{OTEL_VERSION}")
    }

    /// **The telemetry's tree** — its own, inside the org's cold root.
    pub fn otel_dir(&self, org: &str) -> PathBuf {
        self.site_dir(&self.otel_key(org))
    }

    /// **The telemetry's rows, as the reports read them** — the shards of the
    /// org's tree.
    ///
    /// `None` when the tree has no shards — the report then reads the hot
    /// rows alone, which is what it did before the cold tier existed.
    pub fn otel_read_expr(&self, org: &str, table: &str) -> Option<String> {
        self.read_expr_at(&self.otel_dir(org), table)
    }

    /// Whether the directory has shards of that table.
    fn has_shards_at(dir: &Path, table: &str) -> bool {
        let prefix = format!("{table}.sumimi.");
        let Ok(parts) = std::fs::read_dir(dir) else {
            return false;
        };
        for part in parts.flatten() {
            let path = part.path();
            if !path.is_dir() {
                continue;
            }
            let Ok(files) = std::fs::read_dir(&path) else {
                continue;
            };
            if files.flatten().any(|file| {
                file.file_name().to_string_lossy().starts_with(&prefix)
            }) {
                return true;
            }
        }
        false
    }

    /// Whether the directory has an Iceberg table of that name.
    fn has_iceberg_at(dir: &Path, table: &str) -> bool {
        let data = dir.join(ICEBERG).join(table).join("data");
        let Ok(files) = std::fs::read_dir(data) else {
            return false;
        };
        files.flatten().any(|file| {
            file.path()
                .extension()
                .and_then(|extension| extension.to_str())
                == Some("parquet")
        })
    }

    /// Whether the site has an Iceberg table of that table.
    pub fn has_iceberg(&self, site: &str, table: &str) -> bool {
        let data = self.iceberg_table_dir(site, table).join("data");
        let Ok(files) = std::fs::read_dir(&data) else {
            return false;
        };
        files.flatten().any(|file| {
            file.path()
                .extension()
                .and_then(|extension| extension.to_str())
                == Some("parquet")
        })
    }

    /// Say that the site has cold rows.
    ///
    /// **The marker is written after the rows are there** ⇒ ⇒ its presence
    /// means there is something to read. (The check is one `stat`; walking
    /// the tree would cost more than the query it is guarding.)
    pub fn mark(&self, site: &str) -> Result<()> {
        let marker = self.site_dir(site).join(MARKER);
        if marker.is_file() {
            return Ok(());
        }
        std::fs::create_dir_all(self.site_dir(site))?;
        std::fs::write(&marker, b"")?;
        Ok(())
    }
}

/// Write a table's rows into an Iceberg table of the cold tier.
///
/// **The table is a standard Iceberg table** — DuckDB writes the metadata
/// (the manifest, the manifest list, the schema) and the data files are plain
/// Parquet ⇒ ⇒ any Iceberg reader reads it (`iceberg_scan`, Spark,
/// Snowflake) ⇒ ⇒ the rows are not locked in our own layout.
///
/// **The rows get our shape** — the table's own columns, in its own order,
/// and the moments as the moments of our schema: a timestamp without a zone,
/// holding the UTC wall-clock (what the product stores, so a window means
/// the same thing in the hot tier and in the table) ⇒ ⇒ a file that carries
/// timestamps with a zone is brought into our shape instead of shifting the
/// window.
///
/// **The rows are written in time order** — the same rule the shards follow:
/// the statistics of the row groups are worth something only then.
///
/// **The write needs the iceberg extension.** DuckDB has to write the
/// metadata, and only DuckDB knows how. (The *read* does not need it — the
/// reports read the data files as Parquet.)
pub fn write_iceberg(
    conn: &Connection,
    cold: &Cold,
    site: &str,
    table: &str,
    source: &str,
) -> Result<i64> {
    load_iceberg(conn)?;
    let directory = cold.iceberg_table_dir(site, table);
    // **A table that is there is replaced** — an import writes the whole
    // table of the site, so a second run must not leave two tables behind.
    if directory.exists() {
        std::fs::remove_dir_all(&directory)
            .with_context(|| format!("removing the old table {}", directory.display()))?;
    }
    std::fs::create_dir_all(&directory)
        .with_context(|| format!("creating {}", directory.display()))?;
    let path = directory.to_string_lossy().replace('\'', "''");
    // **The data files are ZSTD** — the extension takes the standard Iceberg
    // write properties as COPY options (the name carries its dots, so it is
    // quoted) and maps them to the Parquet writer ⇒ ⇒ without them it writes
    // Snappy, which is a third bigger than ZSTD on the same rows.
    conn.execute_batch(&format!(
        "COPY (SELECT {columns} FROM ({source}) ORDER BY {key}) \
         TO '{path}' (FORMAT ICEBERG, \
         \"write.parquet.compression-codec\" 'zstd', \
         \"write.parquet.compression-level\" {level})",
        columns = projection(table)?,
        level = ICEBERG_ZSTD_LEVEL,
        key = KEY_SPANS_DAYS
    ))
    .with_context(|| format!("writing the Iceberg table of {table} for {site}"))?;
    // **A table with no rows has no data file** — the copy wrote the
    // metadata and nothing else ⇒ ⇒ the count is asked of the files, and a
    // table without files has no rows (and no error).
    let files: i64 = conn.query_row(
        &format!("SELECT count(*) FROM glob('{path}/data/*.parquet')"),
        [],
        |row| row.get(0),
    )?;
    if files == 0 {
        cold.mark(site)?;
        return Ok(0);
    }
    let rows: i64 = conn.query_row(
        &format!("SELECT count(*) FROM read_parquet('{path}/data/*.parquet')"),
        [],
        |row| row.get(0),
    )?;
    cold.mark(site)?;
    Ok(rows)
}

/// **The columns of a table, in our shape** — the list the COPY writes.
///
/// **The moments are the one thing:** our schema has a timestamp without a
/// zone, holding the UTC wall-clock (what the product stores) ⇒ ⇒ a moment
/// that arrives with a zone is read as the instant it is and kept as the
/// wall-clock ⇒ ⇒ the window means the same thing as it does in the hot tier.
///
/// **The expression does not depend on the session's timezone** — the epoch
/// is the instant and the wall-clock is made from it — so a box in another
/// timezone writes the same table.
fn projection(table: &str) -> Result<String> {
    let columns = columns_of(table);
    if columns.is_empty() {
        anyhow::bail!("there is no table called {table}");
    }
    let types = crate::service::db::Duck;
    let entries: Vec<String> = columns
        .iter()
        .map(|column| {
            let name = column.name;
            match column.kind {
                crate::service::schema::Kind::Time => {
                    format!("make_timestamp(epoch_us(\"{name}\")) AS \"{name}\"")
                }
                _ => format!(
                    "CAST(\"{name}\" AS {kind}) AS \"{name}\"",
                    kind = cast_type(column, &types)
                ),
            }
        })
        .collect();
    Ok(entries.join(", "))
}

/// The type a column is cast to — our shape's type for that column.
fn cast_type(column: &crate::service::schema::Column, types: &dyn crate::service::schema::Types) -> String {
    use crate::service::schema::Kind;
    let kind = match column.kind {
        Kind::RowId => types.row_id(),
        Kind::Text => types.text(),
        Kind::Uuid => types.uuid(),
        Kind::Blob => types.blob(),
        Kind::EventId => types.event_id(),
        Kind::Int => types.int(),
        Kind::Small => types.small(),
        Kind::Real => types.real(),
        Kind::Time => types.time(),
        Kind::TimeNano => types.time_nano(),
        Kind::Bool => types.bool(),
        Kind::Map(value) => types.map(value),
    };
    // **A declaration is not a type** — the row id's declaration carries
    // "NOT NULL", and a cast target is a type.
    kind.replace(" NOT NULL", "")
}

/// Make sure DuckDB's iceberg extension is there.
///
/// **Only the write needs it** — the reports read the data files as Parquet,
/// so an instance without the extension still reads its cold rows.
///
/// **The extension that ships with the product is used first** — a box
/// without internet can still write the tables.
fn load_iceberg(conn: &Connection) -> Result<()> {
    if let Some(path) = crate::service::pool::extension("iceberg") {
        let path = path.to_string_lossy().replace('\'', "''");
        // **INSTALL from the path, then LOAD by name** — DuckDB refuses to
        // `LOAD` a file whose name does not end in `.duckdb_extension`, and
        // the shipped one is the compressed form. The install decompresses it
        // into the extension directory, and the name loads from there.
        if conn.execute_batch(&format!("INSTALL '{path}'")).is_ok()
            && conn.execute_batch("LOAD iceberg").is_ok()
        {
            return Ok(());
        }
    }
    conn.execute_batch("LOAD iceberg")
        .or_else(|_| conn.execute_batch("INSTALL iceberg; LOAD iceberg"))
        .with_context(|| {
            "the Iceberg tables need DuckDB's iceberg extension \
             (it is downloaded the first time it is needed)"
        })?;
    Ok(())
}

/// The cold tier in an object store.
///
/// **The shards are the same files** — the same layout, the same names — so
/// the remote is a copy of the local tier, and the reports read it with the
/// same statement.
///
/// The remote costs a request per shard (the head of the file, and its last
/// sixteen kilobytes — the footer is there) ⇒ ⇒ the fewer shards there are,
/// the cheaper every query is ⇒ ⇒ **folding the days into parts is what
/// makes a remote tier bearable** (measured on R2: sixty day shards cost
/// 122 requests per query, nine part shards twenty).
#[derive(Debug, Clone)]
pub struct Remote {
    /// The bucket the shards live in.
    pub bucket: String,
    /// The prefix inside the bucket — the instance's own space in it.
    pub prefix: String,
    /// The endpoint. R2's is `https://<account>.r2.cloudflarestorage.com`.
    pub endpoint: Option<String>,
    /// The region. R2's is `auto`.
    pub region: Option<String>,
    /// The access key id.
    pub access_key_id: String,
    /// The secret access key.
    pub secret_access_key: String,
    /// An https address instead of a bucket.
    ///
    /// **Reading needs nothing but an address** — a public bucket, a
    /// presigned URL, a CDN in front of the bucket. The address carries the
    /// bucket's own space, so the prefix is empty for that shape.
    pub url: Option<String>,
    /// The shards that are there — the keys under the address.
    ///
    /// **An https address cannot be globbed** (DuckDB says so: *globs for
    /// generic HTTP files are not supported*) ⇒ ⇒ the file list has to come
    /// from somewhere ⇒ ⇒ it comes from the **manifest** beside the shards
    /// (`manifest.json`, one per site).
    pub keys: Vec<String>,
}

impl Remote {
    /// A remote that is only an address — a public bucket, a presigned URL,
    /// a CDN.
    ///
    /// **Reading needs nothing else** ⇒ ⇒ the whole shape of the cold tier
    /// in a bucket is one address.
    pub fn at(url: impl Into<String>) -> Self {
        Self {
            bucket: String::new(),
            prefix: String::new(),
            endpoint: None,
            region: None,
            access_key_id: String::new(),
            secret_access_key: String::new(),
            url: Some(url.into()),
            keys: Vec::new(),
        }
    }

    /// The manifest of a site — the list of its shards.
    ///
    /// It sits beside the shards (`<site>/manifest.json`) ⇒ ⇒ whoever put
    /// the shards there writes it too ⇒ ⇒ the customer restores with it as
    /// well.
    pub fn manifest_url(&self, site: &str) -> Option<String> {
        let url = self.url.as_ref()?;
        Some(format!(
            "{}/{site}/{MANIFEST}",
            url.trim_end_matches('/')
        ))
    }

    /// The shards of a site, from its manifest.
    ///
    /// **One request** ⇒ ⇒ the address is the only thing the operator has
    /// to give, and the manifest says which files are there.
    pub fn load_manifest(&mut self, site: &str) -> Result<()> {
        let Some(url) = self.manifest_url(site) else {
            return Ok(());
        };
        let mut response = ureq::get(&url)
            .call()
            .with_context(|| format!("reading the manifest {url}"))?;
        let text = response
            .body_mut()
            .read_to_string()
            .with_context(|| format!("reading the manifest {url}"))?;
        let keys: Vec<String> = serde_json::from_str(&text)
            .with_context(|| format!("parsing the manifest {url}"))?;
        self.keys = keys;
        Ok(())
    }

    /// The rows of a table, as the reports read them.
    ///
    /// **The same statement the local tier uses** ⇒ ⇒ the numbers do not
    /// know where the rows live.
    pub fn read_expr(&self, site: &str, table: &str) -> String {
        // **An address has no glob** ⇒ ⇒ the list comes from the manifest.
        if let Some(url) = &self.url {
            let mut files = Vec::new();
            for key in self.keys.iter().filter(|key| key_of_table(key) == table) {
                files.push(format!(
                    "'{}'",
                    format!("{}/{site}/{key}", url.trim_end_matches('/'))
                        .replace('\'', "''")
                ));
            }
            if files.is_empty() {
                return String::new();
            }
            return format!(
                "SELECT * EXCLUDE (part) FROM read_parquet([{}])",
                files.join(", ")
            );
        }
        let mut key = match &self.url {
            Some(url) => format!("{}/", url.trim_end_matches('/')),
            None => {
                let mut key = String::from("s3://");
                key.push_str(&self.bucket);
                key.push('/');
                key
            }
        };
        if !self.prefix.is_empty() {
            key.push_str(self.prefix.trim_matches('/'));
            key.push('/');
        }
        key.push_str(site);
        key.push_str("/part=*/");
        key.push_str(table);
        key.push_str(".sumimi.*.parquet");
        format!(
            "SELECT * EXCLUDE (part) FROM read_parquet('{}')",
            key.replace('\'', "''")
        )
    }

    /// The settings the DuckDB connection needs to read the bucket.
    ///
    /// **An address needs none** — the files are read over plain https.
    pub fn settings(&self) -> Vec<(&'static str, String)> {
        if self.url.is_some() {
            return Vec::new();
        }
        let mut settings = Vec::new();
        if let Some(endpoint) = &self.endpoint {
            settings.push(("s3_endpoint", endpoint.clone()));
        }
        if let Some(region) = &self.region {
            settings.push(("s3_region", region.clone()));
        }
        settings.push(("s3_access_key_id", self.access_key_id.clone()));
        settings.push(("s3_secret_access_key", self.secret_access_key.clone()));
        // **Path style** — the S3-compatible services are reached by the
        // path, not by a host name per bucket.
        settings.push(("s3_url_style", "path".to_string()));
        settings
    }
}

/// The table a shard's key belongs to.
///
/// The key is `part=…/<table>.sumimi.<start>.<end>.parquet` ⇒ ⇒ the table is
/// what is between the last slash and the first dot.
fn key_of_table(key: &str) -> &str {
    let name = key.rsplit('/').next().unwrap_or(key);
    name.split('.').next().unwrap_or(name)
}

/// The days a part holds.
///
/// **Seven** — the natural week, the grid the parts are named by.
pub const PART_DAYS: i64 = 7;

/// The first day of the part a day belongs to.
///
/// The part is the unit the merge works in and the unit the hive partition
/// names, so it has to be a fixed calendar grid: **seven days**, Monday to
/// Sunday (the natural week, for now).
pub fn part_start(day: NaiveDate) -> NaiveDate {
    day - Duration::days(day.weekday().num_days_from_monday() as i64)
}

/// Delete the shards of a site whose rows are all older than the given moment.
///
/// **A shard carries its own range in its name** — the day it was sealed for,
/// or the week it was merged into ⇒ ⇒ so the granularity is the shard's, not
/// the window's ⇒ ⇒ a day that is out of the window goes, and a week that
/// straddles it stays.
///
/// The reports read the shards through a glob ⇒ ⇒ a shard that is gone is a
/// shard the reports do not see ⇒ ⇒ the days in it are simply not there any
/// more — which is what the retention window asked for.
pub fn delete_shards_before(
    cold: &Cold,
    site: &str,
    before: NaiveDateTime,
) -> Result<Vec<PathBuf>> {
    let mut removed = Vec::new();
    let cutoff = before.and_utc().timestamp();
    let directory = cold.site_dir(site);
    if !directory.is_dir() {
        return Ok(removed);
    }
    for entry in
        std::fs::read_dir(&directory).with_context(|| format!("reading {}", directory.display()))?
    {
        let entry = entry?;
        let part = entry.path();
        if !part.is_dir() {
            continue;
        }
        for shard in
            std::fs::read_dir(&part).with_context(|| format!("reading {}", part.display()))?
        {
            let shard = shard?;
            let path = shard.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("parquet") {
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let Some(end) = shard_end(&name) else {
                continue;
            };
            if end > cutoff {
                continue;
            }
            std::fs::remove_file(&path)?;
            removed.push(path);
        }
        // **The part's index goes with its shards** ⇒ ⇒ — the index is
        // derived from them ⇒ ⇒ — and a shard that went leaves the index
        // pointing at a file that is not there ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        let holds_shards = std::fs::read_dir(&part)?.any(|entry| {
            entry
                .ok()
                .map(|entry| entry.path().extension().and_then(|e| e.to_str()) == Some("parquet"))
                .unwrap_or(false)
        });
        if !holds_shards {
            crate::service::fts::drop_part(&part);
        }
        // The part goes when it holds nothing any more.
        if std::fs::read_dir(&part)?.next().is_none() {
            std::fs::remove_dir(&part)?;
        }
    }
    // **The marker goes with the last shard** — it says there is something to
    // read, and there is not any more.
    if removed.is_empty() || cold.published_keys(site)?.is_empty() {
        let marker = cold.site_dir(site).join(MARKER);
        if marker.is_file() {
            std::fs::remove_file(marker)?;
        }
    }
    Ok(removed)
}

/// The end of the range a shard carries, in seconds since the epoch.
///
/// The name is `{table}.sumimi.{start}.{end}.parquet` ⇒ ⇒ the end is the
/// second number.
fn shard_end(name: &str) -> Option<i64> {
    let numbers = numbers_of(name);
    numbers.get(1).copied()
}

/// **The serial of a shard** — the number after the range, or none.
///
/// **The name is `{table}.sumimi.{start}.{end}[.{serial}]`** ⇒ ⇒ — so the
/// serial is the third number ⇒ ⇒ and a shard without one is the first of
/// its range ⇒ ⇒ ⇒.
fn shard_serial(name: &str) -> u32 {
    let numbers = numbers_of(name);
    numbers.get(2).copied().unwrap_or(0) as u32
}

/// **The numbers of a shard's name** — in the order they stand in it.
fn numbers_of(name: &str) -> Vec<i64> {
    let Some(stem) = name.strip_suffix(".parquet") else {
        return Vec::new();
    };
    stem.split('.')
        .filter_map(|part| part.parse::<i64>().ok())
        .collect()
}

/// **The next serial of a range** — how many shards that range has already.
///
/// **A day can have more than one shard** ⇒ ⇒ — the producer filled it after
/// the first one was archived ⇒ ⇒ ⇒ — and a part that was merged twice has
/// its merged shards ⇒ ⇒ ⇒ — so the next one takes the next serial ⇒ ⇒ and
/// the older one is never overwritten ⇒ ⇒ ⇒.
fn serial_of(
    cold: &Cold,
    key: &str,
    part: NaiveDate,
    table: &str,
    start: NaiveDateTime,
    end: NaiveDateTime,
) -> u32 {
    let prefix = format!(
        "{}.sumimi.{}.{}.",
        table,
        start.and_utc().timestamp(),
        end.and_utc().timestamp()
    );
    let mut largest = 0;
    for directory in [cold.part_dir(key, part), cold.pending_dir(key, part)] {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with(&prefix) {
                continue;
            }
            largest = largest.max(shard_serial(&name));
        }
    }
    largest + 1
}

/// One shard that was written.
#[derive(Debug, Clone)]
pub struct Shard {
    /// The site it belongs to.
    pub site: String,
    /// The file itself.
    pub path: PathBuf,
    /// The path under the site's cold directory — the key under the site in
    /// the backup.
    pub relative: PathBuf,
    /// The first moment it holds.
    pub start: NaiveDateTime,
    /// The moment after the last one it holds.
    pub end: NaiveDateTime,
    /// The rows in it.
    pub rows: i64,
    /// **Whether it was written in an earlier round and waits** ⇒ ⇒ — its
    /// rows may already have gone from the hot tier ⇒ ⇒ (so the delete takes
    /// nothing and that is right) ⇒ ⇒ ⇒.
    pub waiting: bool,
}

/// What one seal wrote.
#[derive(Debug, Default, Clone)]
pub struct Sealed {
    /// The shards that were written.
    pub shards: Vec<Shard>,
    /// The trees that were sealed, and the days that were sealed for each.
    ///
    /// **The hot rows go only after the backup is verified** ⇒ ⇒ the delete
    /// is not part of the seal: it is the caller's business ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **A day is on the list when it has a shard** ⇒ ⇒ — the ones that
    /// do not have nothing to delete ⇒ ⇒ ⇒.
    pub days: Vec<(String, chrono::NaiveDate)>,
    /// The rows that went into the shards.
    pub rows: i64,
    /// The largest event id that went into them.
    ///
    /// **The rows that carry the ids leave the hot tier** ⇒ ⇒ the largest id
    /// in the tables falls ⇒ ⇒ so the counter's high-water mark has to be
    /// remembered somewhere that does not (see [`crate::service::db::remember_counter`]).
    pub event_counter: u64,
    /// The largest visit id that went into them — the same reason.
    pub visit_counter: u64,
}

/// Seal one day of one site: the rows of that day become a shard.
///
/// **The hot rows are not touched** — that is the caller's business, and only
/// after the shard has been read back (see [`verify`]).
///
/// The rows are written in time order, one file per table, and the file is
/// moved into place after it is written: a crash never leaves a half-written
/// shard behind.
///
/// **The web's shards are parquet v1** ⇒ ⇒ (v2 opens the delta encodings ⇒ ⇒
/// the moments get smaller on some data — but on real traffic the win shrinks
/// to 1.26% while one column grows 13% ⇒ ⇒ ⇒ so the web's shards stay v1 ✓ ⇒
/// ⇒ ⇒). **The v2 shards of an instance that has written them are still read**
/// ⇒ ⇒ (DuckDB reads both ✓ ⇒ ⇒ the two generations sit in the same
/// directory without a migration ✓ ⇒ ⇒ ⇒).
/// **What sealing one tree needs** — the pieces that are the same for every
/// table in it.
///
/// **A struct, not eight arguments** — a call that long is a call nobody
/// reads, and one of them is easy to leave out.
pub struct SealTree<'a> {
    /// The tree's key — the org and the tree, or the site.
    pub key: &'a str,
    /// The alias the tables are read under.
    pub alias: &'a str,
    /// The tables that are sealed.
    pub tables: &'a [Sharded],
    /// How many days of grace a day has.
    pub grace_days: i64,
    /// The day it is.
    pub today: NaiveDate,
    /// The instance's number — the rows that carry it are not ours.
    pub instance: u128,
}

pub fn seal_tree(conn: &Connection, cold: &Cold, ask: &SealTree) -> Result<Sealed> {
    let key = ask.key;
    let alias = ask.alias;
    let last = ask.today - Duration::days(ask.grace_days + 1);
    let mut total = Sealed::default();

    for table in ask.tables {
        // ⇒ ⇒ **The grace is the only clock** ⇒ ⇒ — a day that is older than
        // it is archived ⇒ ⇒ ⇒ — **and the rows that arrive later go into a
        // shard of their own** ⇒ ⇒ ⇒ (the older one is never overwritten)
        // ⇒ ⇒ ⇒.
        //
        // ⇒ ⇒ **The producer's clock is not ours** ⇒ ⇒ — the rows carry the
        // clock of the producer ⇒ ⇒ (the telemetry's backfills come with the
        // clock of the day they belong to) ⇒ ⇒ ⇒ — so a day cannot be
        // closed by "the newest row is not in it" ⇒ ⇒ ⇒ (a quiet table would
        // never close its last day) ⇒ ⇒ ⇒.
        // ⇒ ⇒ **The days that have a shard waiting** ⇒ ⇒ — even when they
        // have no rows left in the hot file ⇒ ⇒ ⇒ (a crash between the
        // delete and the publication leaves exactly that) ⇒ ⇒ ⇒ — **and
        // nothing would look at that day again** ⇒ ⇒ ⇒ (it has no rows ⇒ ⇒
        // ⇒) ⇒ ⇒ ⇒ — so the shard would wait for ever ⇒ ⇒ ⇒.
        let mut days = days_with_rows(conn, alias, table)?;
        for day in waiting_days(cold, key) {
            if !days.contains(&day) {
                days.push(day);
            }
        }
        days.sort();

        for day in days {
            if day > last {
                continue;
            }
            let start = day.and_hms_opt(0, 0, 0).unwrap();
            let end = start + Duration::days(1);
            let part = part_start(day);

            // **A shard that is waiting** ⇒ ⇒ — the interrupted one ⇒ ⇒ ⇒ —
            // it goes into the publication again and it is not written a
            // second time ⇒ ⇒ ⇒.
            //
            // ⇒ ⇒ **And it goes into the round whatever else the day has**
            // ⇒ ⇒ — a day that is filled again must not starve the shard
            // that waits ⇒ ⇒ (it would sit in the waiting room for ever) ⇒
            // ⇒ ⇒.
            if let Some(waiting_file) = waiting_shard(cold, key, part, table.table, start, end) {
                let rows = rows_of(conn, &waiting_file)?;
                total.rows += rows;
                total.shards.push(Shard {
                    site: key.to_string(),
                    // **It keeps its own name** ⇒ ⇒ — the serial is part of it
                    // ⇒ ⇒ and another shard of the same range may already have
                    // that name ⇒ ⇒ ⇒ — **and it leaves the waiting room** ⇒ ⇒
                    // ⇒ (the waiting room is not read ⇒ ⇒ ⇒).
                    relative: cold
                        .part_dir(key, part)
                        .join(
                            waiting_file
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_string(),
                        )
                        .strip_prefix(cold.site_dir(key))
                        .unwrap_or(&waiting_file)
                        .to_path_buf(),
                    path: waiting_file,
                    start,
                    end,
                    rows,
                    waiting: true,
                });
                total.days.push((key.to_string(), day));
                continue;
            }

            // **The rows of that day that are still hot** ⇒ ⇒ — the ones the
            // shards do not have yet ⇒ ⇒ ⇒.
            //
            // **A day that is already archived can still have rows** ⇒ ⇒ — the
            // producer filled it after the first shard was written ⇒ ⇒ — and
            // those rows go into a shard of their own ⇒ ⇒ ⇒ — the older shard
            // is never overwritten ⇒ ⇒ ⇒.
            //
            // ⇒ ⇒ **The serial** ⇒ ⇒ — a day can have more than one shard ⇒
            // ⇒ (the producer filled it after the first one) ⇒ ⇒ ⇒.
            let serial = serial_of(cold, key, part, table.table, start, end);
            let mut sealed = Sealed::default();
            seal_table(conn, cold, ask, table, day, serial, &mut sealed)?;
            for shard in &sealed.shards {
                // **Read it back.** A shard that was written but cannot be
                // read — or that lost rows on the way — is not a backup.
                verify(conn, &shard.path, shard.rows)?;
            }
            total.rows += sealed.rows;
            total.shards.extend(sealed.shards);
            total.event_counter = total.event_counter.max(sealed.event_counter);
            total.visit_counter = total.visit_counter.max(sealed.visit_counter);
            total.days.push((key.to_string(), day));
        }
    }

    // **The high-water marks are remembered** — the rows that carry the ids
    // are about to leave the hot tier ⇒ ⇒ ⇒ — so the counters of the
    // instance do not hand them out again ⇒ ⇒ ⇒.
    crate::service::db::remember_counter(conn, crate::service::db::EVENT_ID_COUNTER, total.event_counter)?;
    crate::service::db::remember_counter(conn, crate::service::db::VISIT_ID_COUNTER, total.visit_counter)?;

    Ok(total)
}

/// **The days that have a shard waiting** — the days the seal must look at
/// even when they have no rows left.
///
/// ⇒ ⇒ **A crash between the delete and the publication** ⇒ ⇒ — the rows
/// are gone from the hot file and the shard is in the waiting room ⇒ ⇒ ⇒ —
/// **and the day has no rows any more** ⇒ ⇒ ⇒ — so the seal would never
/// come to it again ⇒ ⇒ ⇒ — and the shard would wait for ever ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The names say which day they hold** ⇒ ⇒ — the range is in the name
/// ⇒ ⇒ ⇒ — so the day is read off the file ⇒ ⇒ ⇒.
fn waiting_days(cold: &Cold, key: &str) -> Vec<NaiveDate> {
    let mut days: Vec<NaiveDate> = Vec::new();
    let Ok(parts) = std::fs::read_dir(cold.site_dir(key)) else {
        return days;
    };
    for part in parts.flatten() {
        let directory = part.path();
        if !directory.is_dir() {
            continue;
        }
        let Ok(files) = std::fs::read_dir(directory.join(PENDING)) else {
            continue;
        };
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().to_string();
            let numbers = numbers_of(&name);
            if numbers.len() < 2 {
                continue;
            }
            // ⇒ ⇒ **The start is in seconds** ⇒ ⇒ — so the day is the epoch's
            // day ⇒ ⇒ ⇒.
            let day = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap()
                + Duration::days(numbers[0].div_euclid(86_400));
            if !days.contains(&day) {
                days.push(day);
            }
        }
    }
    days.sort();
    days
}

/// **The days a table still has rows for** — the days the seal looks at.
///
/// ⇒ ⇒ **One scan, one answer** ⇒ ⇒ — the days come with the rows they hold
/// ⇒ ⇒ ⇒ — so the seal does not walk the days it has already taken ⇒ ⇒ ⇒
/// (a backfill makes that walk long ⇒ ⇒ and every day of it is a scan ⇒ ⇒)
/// ⇒ ⇒ ⇒.
fn days_with_rows(
    conn: &Connection,
    alias: &str,
    table: &Sharded,
) -> Result<Vec<NaiveDate>> {
    let source = qualified(alias, table.table);
    // ⇒ ⇒ **The day of a row is the epoch's day** ⇒ ⇒ — not a calendar one
    // ⇒ ⇒ (the session's timezone would move the boundary) ⇒ ⇒ ⇒.
    let day = if nano_moment(table) {
        format!(
            "floor(epoch_ns({moment}) / 86400000000000)::BIGINT",
            moment = table.moment
        )
    } else {
        format!(
            "floor(epoch({moment}) / 86400)::BIGINT",
            moment = table.moment
        )
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT DISTINCT {day} AS d FROM {source} ORDER BY 1",
        day = day,
        source = source
    ))?;
    let mut rows = stmt.query([])?;
    let mut days = Vec::new();
    while let Some(row) = rows.next()? {
        let number: i64 = row.get(0)?;
        days.push(NaiveDate::from_ymd_opt(1970, 1, 1).unwrap() + Duration::days(number));
    }
    Ok(days)
}

/// **Seal one table of one day** — its rows of that day become a shard.
///
/// **Where the rows are read from** is the site's own file (the tables of the
/// web) or the main file (the uptime's checks) ⇒ ⇒ that is what the site
/// says: the uptime is the instance's, not a site's ⇒ ⇒ ⇒.
fn seal_table(
    conn: &Connection,
    cold: &Cold,
    ask: &SealTree,
    table: &Sharded,
    day: NaiveDate,
    serial: u32,
    sealed: &mut Sealed,
) -> Result<()> {
    let site = ask.key;
    let alias = ask.alias;
    let instance = ask.instance;
    let start = day.and_hms_opt(0, 0, 0).unwrap();
    let end = start + Duration::days(1);
    let directory = cold.part_dir(site, part_start(day));
    let source = qualified(alias, table.table);
    let name = table.table;

    // **How many rows the shard will hold** — every row of that day,
    // including the ones another instance brought with it.
    let count: i64 = conn
        .query_row(
            &format!(
                "SELECT count(*) FROM {source} \
                 WHERE {condition}",
                condition = day_condition(table),
            ),
            duckdb::params_from_iter(day_values(table, start, end)),
            |row| row.get(0),
        )
        .with_context(|| format!("counting the rows of {name} on {day}"))?;
    if count == 0 {
        return Ok(());
    }

    // **The ranges of this instance's ids** — the rows of another instance
    // (rows that came with a site that moved here) are not ours to continue.
    let event_low = crate::service::event_id::compose(instance, 0);
    let event_high = crate::service::event_id::compose(instance, crate::service::event_id::COUNTER_MAX);
    let visit_low = crate::service::event_id::compose_version(
        crate::service::event_id::VISIT_VERSION,
        instance,
        0,
    );
    let visit_high = crate::service::event_id::compose_version(
        crate::service::event_id::VISIT_VERSION,
        instance,
        crate::service::event_id::COUNTER_MAX,
    );

    // The nil id stands for "none": the crate cannot read a NULL uuid
    // (it panics), and the nil id's counter is zero — which is what an
    // empty day means.
    let nil = "'00000000-0000-0000-0000-000000000000'::UUID";
    // **The counters only move for the rows this instance minted** — the
    // rows of another instance are somebody else's to continue.
    if table.ids {
        let largest_event: uuid::Uuid = conn
            .query_row(
                &format!(
                    "SELECT COALESCE(MAX(event_id), {nil}) FROM {source} \
                     WHERE {moment} >= ? AND {moment} < ? \
                       AND (event_id IS NULL OR event_id BETWEEN ? AND ?)",
                    moment = table.moment
                ),
                duckdb::params![start, end, event_low, event_high],
                |row| row.get(0),
            )
            .with_context(|| format!("finding the largest event id of {name} on {day}"))?;
        sealed.event_counter = sealed
            .event_counter
            .max(crate::service::event_id::counter_of(&largest_event));

        // **Only the ids of this instance count.**
        let largest_visit: uuid::Uuid = conn.query_row(
            &format!(
                "SELECT COALESCE(MAX(visit_id), {nil}) FROM {source} \
                 WHERE {moment} >= ? AND {moment} < ? \
                   AND (visit_id IS NULL OR visit_id BETWEEN ? AND ?)",
                moment = table.moment
            ),
            duckdb::params![start, end, visit_low, visit_high],
            |row| row.get(0),
        )?;
        sealed.visit_counter = sealed
            .visit_counter
            .max(crate::service::event_id::counter_of(&largest_visit));
    }

    // **The shard waits in the hidden directory** ⇒ ⇒ the glob the
    // reports read does not see it ⇒ ⇒ the day is still hot, and the
    // two do not count it twice.
    let file = directory.join(Cold::shard_name_of(table.table, start, end, serial));
    let waiting = cold
        .pending_dir(site, part_start(day))
        .join(Cold::shard_name_of(table.table, start, end, serial));
    std::fs::create_dir_all(waiting.parent().unwrap())
        .with_context(|| format!("creating {}", waiting.parent().unwrap().display()))?;
    let temporary = waiting.with_file_name(format!(
        "{}.tmp",
        waiting.file_name().unwrap().to_string_lossy()
    ));

    conn.execute_batch(&format!(
        "COPY (SELECT * FROM {source} \
           WHERE {bounds} \
           ORDER BY {key}) \
         TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, FIELD_IDS {{{ids}}}{version})",
        temporary.to_string_lossy().replace('\'', "''"),
        bounds = day_bounds(table, start, end),
        ids = field_ids(table.table),
        key = table.key_day,
        version = version_option(table.version)
    ))
    .with_context(|| format!("writing the shard of {name} for {day}"))?;
    std::fs::rename(&temporary, &waiting).with_context(|| {
        format!("moving the shard of {name} for {day} into the waiting room")
    })?;

    tracing::info!(
        table = name,
        day = %day,
        rows = count,
        file = %waiting.display(),
        "the day went into a shard"
    );
    sealed.shards.push(Shard {
        site: site.to_string(),
        // **The file that is there now** — the waiting one.
        path: waiting,
        // **The name it will have** — the key in the bucket and the name
        // the reports' glob will match.
        relative: file
            .strip_prefix(cold.site_dir(site))
            .unwrap_or(&file)
            .to_path_buf(),
        start,
        end,
        rows: count,
        waiting: false,
    });
    sealed.rows += count;
    Ok(())
}

/// **Is the table's moment a nanosecond one?** ⇒ ⇒ — the telemetry's are
/// (OpenTelemetry's own unit) ⇒ ⇒ and the web's are microseconds ⇒ ⇒ ⇒.
fn nano_moment(table: &Sharded) -> bool {
    columns_of(table.table)
        .iter()
        .find(|column| column.name == table.moment)
        .map(|column| column.kind == crate::service::schema::Kind::TimeNano)
        .unwrap_or(false)
}

/// **The nanoseconds of a moment** — the epoch, in nanoseconds.
///
/// **The telemetry's moments are nanoseconds** ⇒ ⇒ — OpenTelemetry's own unit
/// ⇒ ⇒ — so this is the number the engine's own moment is made of ⇒ ⇒ ⇒.
pub fn nanos_of(moment: NaiveDateTime) -> i64 {
    moment.and_utc().timestamp() * 1_000_000_000
}

/// **The microseconds of a moment** — the epoch, in microseconds.
fn micros_of(moment: NaiveDateTime) -> i64 {
    moment.and_utc().timestamp() * 1_000_000
}

/// **The two ends of a day, as the condition that says "the rows of this
/// day"** — with the parameters that go with it.
///
/// **The telemetry's moments are nanoseconds** ⇒ ⇒ — the column is
/// `TIMESTAMP_NS` ⇒ ⇒ and a plain timestamp would be cast with the
/// session's timezone ⇒ ⇒ ⇒ — so the two ends are made with
/// `make_timestamp_ns` ⇒ ⇒ ⇒. **The web's moments are microseconds** ⇒ ⇒
/// and they stay the timestamps they always were ⇒ ⇒ ⇒.
fn day_condition(table: &Sharded) -> String {
    if nano_moment(table) {
        format!(
            "{moment} >= make_timestamp_ns(?) AND {moment} < make_timestamp_ns(?)",
            moment = table.moment
        )
    } else {
        format!(
            "{moment} >= ? AND {moment} < ?",
            moment = table.moment
        )
    }
}

/// **The values of the day's condition** — in the table's own unit.
fn day_values(
    table: &Sharded,
    start: NaiveDateTime,
    end: NaiveDateTime,
) -> Vec<duckdb::types::Value> {
    if nano_moment(table) {
        vec![
            duckdb::types::Value::BigInt(nanos_of(start)),
            duckdb::types::Value::BigInt(nanos_of(end)),
        ]
    } else {
        vec![
            duckdb::types::Value::Timestamp(duckdb::types::TimeUnit::Microsecond, micros_of(start)),
            duckdb::types::Value::Timestamp(duckdb::types::TimeUnit::Microsecond, micros_of(end)),
        ]
    }
}

/// **The two ends of a day, as the literals of a statement** — the same
/// condition, written out.
///
/// **The COPY has no parameters** ⇒ ⇒ — so the two ends are written into the
/// statement ⇒ ⇒ — and they are made the same way the condition makes them
/// ⇒ ⇒ (the nanoseconds of the day, not a timestamp the session's timezone
/// would shift) ⇒ ⇒ ⇒.
fn day_bounds(table: &Sharded, start: NaiveDateTime, end: NaiveDateTime) -> String {
    if nano_moment(table) {
        format!(
            "{moment} >= make_timestamp_ns({start}) AND {moment} < make_timestamp_ns({end})",
            moment = table.moment,
            start = nanos_of(start),
            end = nanos_of(end),
        )
    } else {
        format!(
            "{moment} >= TIMESTAMP '{start}' AND {moment} < TIMESTAMP '{end}'",
            moment = table.moment,
            start = start,
            end = end,
        )
    }
}

/// **The name of a table in the file it lives in** — the alias and the name,
/// or the name alone when the file has no alias.
pub fn qualified(alias: &str, table: &str) -> String {
    if alias.is_empty() {
        table.to_string()
    } else {
        format!("{alias}.{table}")
    }
}

/// **Where a tree's tables are read from** — the site's own file, or the main
/// file.
///
/// **The uptime is the instance's** ⇒ ⇒ its checks are in the main file ⇒ ⇒
/// and every other tree is a site's ⇒ ⇒ its tables are in the site's file ⇒
/// ⇒ ⇒.
pub fn catalog_of(site: &str) -> String {
    // **A key with a slash is the org's own tree** ⇒ ⇒ — the uptime's ⇒ ⇒ —
    // and its rows are in the org's file ⇒ ⇒ ⇒.
    match site.split_once('/') {
        Some((org, _)) => crate::service::db::org_alias(org),
        None => crate::service::db::site_alias(site),
    }
}

/// **The COPY option of a format** — v1 is the writer's default, so it says
/// nothing; v2 opens the delta encodings.
fn version_option(version: &str) -> String {
    if version == "v1" {
        String::new()
    } else {
        format!(", PARQUET_VERSION '{version}'")
    }
}

/// Publish the shards that are waiting: they become the visible ones.
///
/// **The rename is the publication** ⇒ ⇒ the reports' glob sees a shard
/// only once it is there for good — and the caller deletes the hot rows of
/// the day in the same lock, so no report can see the day twice (once in
/// the shard, once in the hot tier) or not at all.
pub fn publish(cold: &Cold, site: &str, shards: &[Shard]) -> Result<()> {
    let mut published = false;
    for shard in shards.iter().filter(|shard| shard.site == site) {
        let file = cold.site_dir(site).join(&shard.relative);
        if shard.path == file || !shard.path.exists() {
            continue;
        }
        std::fs::rename(&shard.path, &file)
            .with_context(|| format!("publishing the shard {}", file.display()))?;
        tracing::info!(file = %file.display(), "the shard is visible now");
        published = true;
    }
    if published {
        // The site has shards now — say so, so the reports read them.
        cold.mark(site)?;
    }
    Ok(())
}

/// How many rows a written shard holds.
fn rows_of(conn: &Connection, file: &Path) -> Result<i64> {
    let path = file.to_string_lossy().replace('\'', "''");
    let count: i64 = conn
        .query_row(&format!("SELECT count(*) FROM read_parquet('{path}')"), [], |row| {
            row.get(0)
        })
        .with_context(|| format!("counting the rows of {}", file.display()))?;
    Ok(count)
}

/// Read a shard back and count its rows.
///
/// **This is the verification.** A shard that was written but cannot be read
/// is not a backup, and the hot rows have to stay where they are.
///
/// **The count has to be the one the shard was written from** — a file that
/// opens is not enough; it has to hold the same rows. Otherwise a shard that
/// lost rows on the way to the disk would pass.
pub fn verify(conn: &Connection, file: &Path, expected: i64) -> Result<()> {
    let path = file.to_string_lossy().replace('\'', "''");
    let count: i64 = conn
        .query_row(&format!("SELECT count(*) FROM read_parquet('{path}')"), [], |row| {
            row.get(0)
        })
        .with_context(|| format!("reading the shard {}", file.display()))?;
    if count != expected {
        anyhow::bail!(
            "the shard {} holds {count} rows, it was written from {expected}",
            file.display()
        );
    }
    Ok(())
}

/// Merge one part of one site into a single shard per table.
///
/// The day's shards are read, written as one shard that carries the whole
/// part, and only then removed. The rows are written in time order, so the
/// statistics of the row groups are worth something.
///
/// The row groups are left at DuckDB's default (122,880 rows) — **the size of
/// them is a question that is still open** (a smaller group prunes finer and
/// costs about 3% more bytes).
pub fn merge_directory(conn: &Connection, directory: &Path) -> Result<Vec<PathBuf>> {
    if !directory.is_dir() {
        return Ok(Vec::new());
    }

    // **The shards of that part, by the table they hold.**
    let mut by_table: std::collections::BTreeMap<String, Vec<PathBuf>> =
        std::collections::BTreeMap::new();
    let entries = std::fs::read_dir(directory)
        .with_context(|| format!("reading the shards of {}", directory.display()))?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("parquet") {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(table) = name.split('.').next() else {
            continue;
        };
        by_table
            .entry(table.to_string())
            .or_default()
            .push(path);
    }

    // **The range the merged shard carries** — the part the directory is.
    let part = directory
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("part="))
        .and_then(|n| NaiveDate::parse_from_str(n, "%Y-%m-%d").ok())
        .unwrap_or_else(|| {
            // The directory is not named after a part ⇒ ⇒ the range is read
            // off the shards themselves.
            NaiveDate::from_ymd_opt(1970, 1, 1).unwrap()
        });
    let start = part.and_hms_opt(0, 0, 0).unwrap();
    let end = start + Duration::days(7);
    let mut written = Vec::new();
    for (table, mut files) in by_table {
        if files.len() < 2 {
            continue;
        }
        files.sort();
        let list = files
            .iter()
            .map(|f| format!("'{}'", f.to_string_lossy().replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(", ");
        // **The output's name is not one of the inputs'** ⇒ ⇒ — a part that
        // is merged twice must not eat its own result ⇒ ⇒ ⇒.
        let serial = merged_serial(&files, &table, start, end);
        let file = directory.join(Cold::shard_name_of(&table, start, end, serial));
        let temporary = directory.join(format!(
            "{}.tmp",
            file.file_name().unwrap().to_string_lossy()
        ));
        // **The key and the format are the table's own** — the web's tables
        // are keyed by the visit and the event, the uptime's by the target and
        // the moment.
        let sharded = sharded_of(&table);
        conn.execute_batch(&format!(
            "COPY (SELECT * FROM read_parquet([{list}]) ORDER BY {key}) \
             TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD, FIELD_IDS {{{ids}}}{version})",
            temporary.to_string_lossy().replace('\'', "''"),
            ids = field_ids(&table),
            key = sharded.key_part,
            version = version_option(sharded.version)
        ))
        .with_context(|| format!("merging the shards of {table} for the part of {part}"))?;
        std::fs::rename(&temporary, &file)
            .with_context(|| format!("moving the merged shard of {table} into place"))?;
        // ⇒ ⇒ **The result is read back** ⇒ ⇒ — a file that cannot be read
        // is not a backup ⇒ ⇒ ⇒ — **and it must hold the rows the inputs
        // held** ⇒ ⇒ ⇒ (the inputs go after it ⇒ ⇒ ⇒).
        let rows: i64 = conn
            .query_row(&format!("SELECT count(*) FROM read_parquet([{list}])"), [], |row| {
                row.get(0)
            })
            .unwrap_or(-1);
        verify(conn, &file, rows)?;
        tracing::info!(table = %table, files = files.len(), rows, "the shards were folded");
        // **Now the inputs go** — the output is not among them ⇒ ⇒ ⇒.
        for old in files {
            if old == file {
                continue;
            }
            std::fs::remove_file(&old)?;
        }
        written.push(file);
    }
    Ok(written)
}

/// **The serial of a merged shard** — the one after the merged shards the
/// part already has.
///
/// **The merged shards of a part share the part's range** ⇒ ⇒ — so the
/// serial is the one of that range ⇒ ⇒ and the older merged shard is never
/// overwritten ⇒ ⇒ ⇒.
fn merged_serial(files: &[PathBuf], table: &str, start: NaiveDateTime, end: NaiveDateTime) -> u32 {
    let prefix = format!(
        "{}.sumimi.{}.{}.",
        table,
        start.and_utc().timestamp(),
        end.and_utc().timestamp()
    );
    let mut largest = 0;
    for file in files {
        let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
        if !name.starts_with(&prefix) {
            continue;
        }
        largest = largest.max(shard_serial(&name));
    }
    largest + 1
}

/// **The table a shard's file belongs to** — with the key that names its
/// rows.
///
/// **The tree says which tables it holds** ⇒ ⇒ — the web's two, the
/// uptime's one, the telemetry's four ⇒ ⇒ ⇒ — and the file's name says
/// which one it is ⇒ ⇒ ⇒.
pub fn table_of(tree: &str, name: &str) -> Option<&'static Sharded> {
    let table = name.split('.').next()?;
    let kind = tree.split_once('/').map(|(_, rest)| rest).unwrap_or("");
    if kind.starts_with(OTEL_SITE) {
        OTEL_TABLES.iter().find(|sharded| sharded.table == table)
    } else if kind.starts_with(UPTIME_SITE) {
        (table == UPTIME_TABLE.table).then_some(&UPTIME_TABLE)
    } else {
        TABLES.iter().find(|sharded| sharded.table == table)
    }
}

/// **The table a shard's name belongs to** — what the shards of a directory
/// have to know.
///
/// **The name of a table that is not sharded is not sharded** ⇒ ⇒ it falls
/// back to the web's shape (the visit, then the event) ⇒ ⇒ that can only
/// happen with a file that was put there by hand.
fn sharded_of(table: &str) -> &'static Sharded {
    match table {
        "uptime_check" => &UPTIME_TABLE,
        // **The telemetry's own four** ⇒ ⇒ — each with its own moment and
        // its own order ⇒ ⇒ ⇒.
        _ => OTEL_TABLES
            .iter()
            .find(|sharded| sharded.table == table)
            .unwrap_or(&TABLES[0]),
    }
}

/// Seal the days that are due, and let the hot tier go of them.
///
/// A day is **due** when it is older than the grace period and it has no
/// shard yet. The days are sealed in order, oldest first, and the hot rows
/// of a day go **only after its shard has been read back** — a shard that
/// cannot be read is not a backup, and the rows are still where they were.
///
/// The grace period matters because the rows carry the clock of the client:
/// a row of "yesterday" can turn up today ⇒ ⇒ a day is left open for a few
/// days, so those rows are still in the hot tier when it is sealed.
pub fn seal_due(
    conn: &Connection,
    cold: &Cold,
    grace_days: i64,
    today: NaiveDate,
    instance: u128,
) -> Result<Sealed> {
    let mut total = Sealed::default();
    for id in crate::service::db::site_ids(conn)? {
        // **The site's own file** — the facts are in it.
        let alias = crate::service::db::site_alias(&id);
        let sealed = seal_tree(
            conn,
            cold,
            &SealTree {
                key: &id,
                alias: &alias,
                tables: TABLES,
                grace_days,
                today,
                instance,
            },
        )?;
        total.shards.extend(sealed.shards);
        total.rows += sealed.rows;
        total.days.extend(sealed.days);
        total.event_counter = total.event_counter.max(sealed.event_counter);
        total.visit_counter = total.visit_counter.max(sealed.visit_counter);
    }
    Ok(total)
}

/// **Seal the days of the uptime that are due** — the checks of a day become a
/// shard, and the hot rows go after the shard has been read back.
///
/// **The uptime is not a site** ⇒ ⇒ its days come from the main file's
/// table, not from a site's file ⇒ ⇒ and its shards live in their own tree
/// (see [`UPTIME_SITE`]) ⇒ ⇒ ⇒.
///
/// **The three states of a day** — published (it is sealed), waiting (the
/// shard was written but the publication did not happen ⇒ ⇒ it goes into the
/// upload again, and it is not written a second time), or missing (it is
/// written now).
pub fn seal_due_uptime(
    conn: &Connection,
    cold: &Cold,
    org: &str,
    grace_days: i64,
    today: NaiveDate,
) -> Result<Sealed> {
    // **The tree is the org's** — the checks are in the org's file ⇒ ⇒ and
    // their key is the org and the tree ⇒ ⇒ ⇒.
    let key = cold.uptime_key(org);
    let alias = crate::service::db::org_alias(org);
    seal_tree(
        conn,
        cold,
        &SealTree {
            key: &key,
            alias: &alias,
            tables: std::slice::from_ref(&UPTIME_TABLE),
            grace_days,
            today,
            instance: 0,
        },
    )
}

/// **Seal the days of the telemetry that are due** — the records of a day
/// become shards, and the hot rows go after the shard has been read back.
///
/// **The telemetry is the org's data** ⇒ ⇒ — the rows are in the org's file
/// ⇒ ⇒ — and its shards live in their own tree (see [`OTEL_SITE`]) ⇒ ⇒ ⇒.
///
/// **The three tables are sealed together** ⇒ ⇒ — a day is a day for all of
/// them ⇒ ⇒ — and the day is **the log's day** ⇒ ⇒ (the log is the big one,
/// and the metric and the span rows of a day belong to the same day) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The three states of a day** ⇒ ⇒ — published (it is sealed), waiting
/// (the shard was written but the publication did not happen ⇒ ⇒ it goes
/// into the upload again), or missing (it is written now) ⇒ ⇒ ⇒.
pub fn seal_due_otel(
    conn: &Connection,
    cold: &Cold,
    org: &str,
    grace_days: i64,
    today: NaiveDate,
) -> Result<Sealed> {
    // **The tree is the org's** — the rows are in the org's file and their
    // key is the org and the tree ⇒ ⇒ ⇒.
    let key = cold.otel_key(org);
    let alias = crate::service::db::org_alias(org);
    seal_tree(
        conn,
        cold,
        &SealTree {
            key: &key,
            alias: &alias,
            tables: OTEL_TABLES,
            grace_days,
            today,
            instance: 0,
        },
    )
}

/// **The shard of a range that is waiting** — the one whose publication did
/// not happen.
///
/// **A range can have more than one waiting shard** ⇒ ⇒ — the producer filled
/// the day twice and the first publication did not happen ⇒ ⇒ ⇒ — so the
/// oldest one is the one that is taken ⇒ ⇒ ⇒.
fn waiting_shard(
    cold: &Cold,
    key: &str,
    part: NaiveDate,
    table: &str,
    start: NaiveDateTime,
    end: NaiveDateTime,
) -> Option<PathBuf> {
    let directory = cold.pending_dir(key, part);
    let prefix = format!(
        "{}.sumimi.{}.{}.",
        table,
        start.and_utc().timestamp(),
        end.and_utc().timestamp()
    );
    let mut names: Vec<String> = Vec::new();
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return None;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with(&prefix) && name.ends_with(".parquet") {
            names.push(name);
        }
    }
    names.sort();
    names.first().map(|name| directory.join(name))
}


/// Merge the parts that are complete into one shard each.
///
/// A part is **complete** when every one of its days has been sealed — that
/// is, when its last day is older than the grace period ⇒ ⇒ **a part is
/// never merged while a day of it is still hot**, because then the day's
/// shard and the part's shard would both hold those rows.
///
/// The merge is idempotent: a part that is already one shard is left alone.
///
/// **The uptime's tree is merged too** ⇒ ⇒ its own directory, its own key
/// (the target and the moment) ⇒ ⇒ ⇒.
///
/// **And the telemetry's tree** ⇒ ⇒ — the same way, in the org's folder ⇒
/// ⇒ ⇒.
pub fn merge_due(
    conn: &Connection,
    cold: &Cold,
    orgs: &[String],
    grace_days: i64,
    today: NaiveDate,
    folded: &mut Vec<PathBuf>,
) -> Result<Vec<PathBuf>> {
    let last = today - Duration::days(grace_days + 1);
    let mut merged = Vec::new();
    for id in crate::service::db::site_ids(conn)? {
        merged.extend(merge_tree(conn, cold, &id, last, folded)?);
    }
    // **The uptime's tree is the org's** ⇒ ⇒ — one tree per org ⇒ ⇒ ⇒.
    for org in orgs {
        merged.extend(merge_tree(conn, cold, &cold.uptime_key(org), last, folded)?);
        // **The telemetry's tree is the org's too** ⇒ ⇒ — one tree per org
        // ⇒ ⇒ and it is merged the same way ⇒ ⇒ ⇒.
        merged.extend(merge_tree(conn, cold, &cold.otel_key(org), last, folded)?);
    }
    Ok(merged)
}

/// **Merge the parts of one tree** — the directory of a site, or of the
/// uptime.
fn merge_tree(
    conn: &Connection,
    cold: &Cold,
    id: &str,
    last: NaiveDate,
    folded: &mut Vec<PathBuf>,
) -> Result<Vec<PathBuf>> {
    let mut merged = Vec::new();
    {
        let directory = cold.site_dir(id);
        if !directory.is_dir() {
            return Ok(merged);
        }
        let mut parts: Vec<NaiveDate> = Vec::new();
        for entry in std::fs::read_dir(&directory)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if let Some(rest) = name.strip_prefix("part=") {
                if let Ok(date) = NaiveDate::parse_from_str(rest, "%Y-%m-%d") {
                    parts.push(date);
                }
            }
        }
        parts.sort();
        for part in parts {
            // **The last day of the part** — the part is only complete when
            // that day is sealed too.
            if part + Duration::days(6) > last {
                continue;
            }
            // **A day that is still waiting must not be folded** — its shard
            // is not visible yet, and the part's shard would hold its rows
            // while the day's own shard would be published later ⇒ ⇒ the
            // part would be counted twice.
            if cold.pending_dir(id, part).is_dir() && std::fs::read_dir(cold.pending_dir(id, part))?
                .filter_map(|entry| entry.ok())
                .any(|entry| entry.path().extension().and_then(|e| e.to_str()) == Some("parquet"))
            {
                continue;
            }
            let part_dir = cold.part_dir(id, part);
            merged.extend(merge_directory(conn, &part_dir)?);
            // **The part's index is built after the lock is free** ⇒ ⇒ — a
            // ⇒ ⇒ build takes minutes ⇒ ⇒ and the lock is the product's ⇒ ⇒
            // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
            folded.push(part_dir);
        }
    }
    Ok(merged)
}

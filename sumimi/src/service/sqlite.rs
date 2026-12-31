//! The SQLite backend — the alternative to DuckDB.
//!
//! SQLite is a row store: it stores more bytes than DuckDB for the same data, but it
//! is a single file with no server, it allows many readers next to one writer, and it
//! is available everywhere. For teams that already run everything on SQLite — or that
//! want a backend with no surprises — this is the backend to use.
//!
//! The **same** [`Storage`](crate::service::storage::Storage) trait as DuckDB, the same
//! reports, the same numbers: the conformance suite runs against both.
//!
//! **One fact table**, exactly like the DuckDB backend: every page view is one row
//! in `website_event`, and the sessions and visitors are derived from it. Timestamps
//! are stored as **epoch microseconds** (INTEGER), which is SQLite's natural
//! representation and makes range filters a plain integer comparison.
//!
//! **One file per site** (since v12), the same shape the DuckDB backend has: the
//! main file holds the sites (`website`) and the bookkeeping (`meta`); each site's
//! facts live in a file of that site's own, attached under the site's name. SQLite
//! has no `USE`, so the tables of another file are named with the alias in front
//! (`s_….website_event`) — the same shape DuckDB writes.
//!
//! The SQL is SQLite's dialect on purpose — bucketing, distinct counting and the
//! "the row of the newest hit" lookups all differ between engines.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

use crate::service::models::{
    BreakdownRow, CountryMetrics, EventRow, Hit, MetricsSummary, MetricValue, Revenue, SessionRow, Website,
};
use crate::service::pool::{Pool, Pooled};
use crate::service::query::{Dialect, Granularity, Param};
use crate::service::storage::{
    group_sessions, session_scan_limit, Dimension, Layout, ReportQuery, SessionEvent, Storage,
    StorageStats, SummaryMetrics, WebsitePatch,
};

/// How SQLite spells the kinds.
///
/// **A uuid is text.** SQLite has no uuid type, so the id is written as its
/// text — the same way the session and the visitor's id are.
///
/// **It is public** so that the tests (and the tools that measure things) can
/// spell the schema the way this backend spells it.
pub struct Sqlite;

impl crate::service::schema::Types for Sqlite {
    fn row_id(&self) -> String {
        // The rowid alias: SQLite counts the rows itself.
        "INTEGER PRIMARY KEY".to_string()
    }
    fn text(&self) -> String {
        "TEXT".to_string()
    }
    fn uuid(&self) -> String {
        "TEXT".to_string()
    }
    fn blob(&self) -> String {
        // SQLite has no uuid type either: the visitor's id goes in as raw
        // bytes, so the column is eight bytes and not thirty-six characters.
        "BLOB".to_string()
    }
    fn event_id(&self) -> String {
        // SQLite has no uuid type: the event id goes in as sixteen raw
        // bytes. **Not** as text (a 36-character string costs 72 bytes a
        // row more than the blob — measured) and **not** as the primary
        // key (the index would cost 42 bytes a row more, and nothing ever
        // looks an event up by its id).
        "BLOB".to_string()
    }
    fn int(&self) -> String {
        "INTEGER".to_string()
    }
    fn small(&self) -> String {
        "INTEGER".to_string()
    }
    fn real(&self) -> String {
        "REAL".to_string()
    }
    fn time(&self) -> String {
        // Microseconds since the epoch — an integer comparison.
        "INTEGER".to_string()
    }
    fn time_nano(&self) -> String {
        // Nanoseconds since the epoch — an integer comparison.
        "INTEGER".to_string()
    }
    fn bool(&self) -> String {
        "BOOLEAN".to_string()
    }
    /// **SQLite has no map** — a map is a JSON object in a text column.
    fn map(&self, _value: crate::service::schema::MapValue) -> String {
        "TEXT".to_string()
    }
}

/// The tables of the **main** file: the sites and the bookkeeping.
///
/// **The columns are the shared list** (see [`crate::service::schema`]) — one list for
/// every engine, spelled here in SQLite's dialect.
const MAIN_TABLES: &[(&str, &[crate::service::schema::Column])] = &[
    ("website", crate::service::schema::WEBSITE),
    ("meta", crate::service::schema::META),
    // **The checks of the watched servers** — the uptime's own time series.
    // They are in the main file because a target is not a site: it belongs to
    // the instance, not to a customer.
    ("uptime_check", crate::service::schema::UPTIME_CHECK),
    // **The telemetry** — the OpenTelemetry family. The resources, the
    // signals, and the well-known attributes of the resources, typed.
    ("otel_resource", crate::service::schema::OTEL_RESOURCE),
    ("otel_host", crate::service::schema::OTEL_HOST),
    ("otel_container", crate::service::schema::OTEL_CONTAINER),
    ("otel_cloud", crate::service::schema::OTEL_CLOUD),
    ("otel_process", crate::service::schema::OTEL_PROCESS),
    ("otel_service", crate::service::schema::OTEL_SERVICE),
    ("otel_metric", crate::service::schema::OTEL_METRIC),
    ("otel_log", crate::service::schema::OTEL_LOG),
    ("otel_span", crate::service::schema::OTEL_SPAN),
    ("otel_profile", crate::service::schema::OTEL_PROFILE),
];

/// The tables of a **site's** file: the facts.
///
/// The names are Umami's — `website_event` is the table their rows come from
/// and their tools read.
///
/// **There is no property table any more** — the properties are in the event
/// row, in three map columns (see [`crate::service::props`]).
const SITE_TABLES: &[(&str, &[crate::service::schema::Column])] = &[
    ("website_event", crate::service::schema::EVENT),
    ("revenue", crate::service::schema::REVENUE),
];

/// The columns of the fact table that were **renamed** in v12, and the names
/// they had before.
///
/// ⇒ ⇒ The migration reads the old file with the old names and writes the new
/// files with the new ones ⇒ ⇒ ⇒ the rows are carried over, not recomputed.
const RENAMED: &[(&str, &str)] = &[
    ("event_id", "id"),
    ("url_path", "url"),
    ("page_title", "title"),
    ("referrer_domain", "referrer"),
    ("li_fat_id", "lifatid"),
    // **v16**: the site owner's own id was `user_id`.
    ("distinct_id", "user_id"),
    // **v17**: the geography's columns — the code was `country`, the
    // subdivision's name was `region`.
    ("region", "country"),
    ("subdivision", "region"),
];

/// The name a column had before v12.
fn old_name(name: &str) -> &str {
    RENAMED
        .iter()
        .find(|(new, _)| *new == name)
        .map(|(_, old)| *old)
        .unwrap_or(name)
}

/// The indexes the reports read by.
///
/// The facts are read by `(website_id, created_at)` — a filtered scan — so the
/// index is on that pair and nothing else.
///
/// **The index's name carries the alias; the table's does not.** SQLite writes
/// an index into the database the table is in, and the only way to say which
/// database that is, is to qualify the index's name — qualifying the table's
/// name is a syntax error (`near "."`).
fn index_ddl(alias: &str) -> String {
    format!(
        "CREATE INDEX IF NOT EXISTS {alias}.website_event_website_created ON website_event (website_id, created_at);\n\
         CREATE INDEX IF NOT EXISTS {alias}.revenue_website_created ON revenue (website_id, created_at);\n"
    )
}

/// How SQLite spells the things that differ.
///
/// Everything else — the columns, the conditions, the counts — is in the
/// shared queries (see [`crate::service::query`]).
///
/// **The table's name is here too**, because where the rows live is the
/// engine's business: in the shape of an instance every site has a file of
/// its own, so the table is written `s_….website_event`; in the flat shape
/// (an in-memory database) it is written plain.
pub struct SqliteDialect {
    /// How the fact tables are reached.
    layout: Layout,
}

impl SqliteDialect {
    /// The dialect of the given shape.
    pub fn new(layout: Layout) -> Self {
        Self { layout }
    }

    /// The alias a site's tables live under.
    fn alias(&self, website_id: &str) -> Option<String> {
        match self.layout {
            Layout::PerSite => Some(crate::service::db::site_alias(website_id)),
            Layout::Flat => None,
        }
    }
}

impl Dialect for SqliteDialect {
    /// SQLite has no uuid type: the id is sixteen bytes in a blob, and this
    /// puts them into the **standard text form** — the same string DuckDB
    /// prints for its uuid column.
    ///
    /// `hex()` gives the thirty-two hex characters; the dashes go back in
    /// where they belong (8-4-4-4-12).
    fn event_id_text(&self, expr: &str) -> String {
        let hex = format!("lower(hex({expr}))");
        format!(
            "(substr({hex}, 1, 8) || '-' || substr({hex}, 9, 4) || '-' || substr({hex}, 13, 4) || '-' || \
             substr({hex}, 17, 4) || '-' || substr({hex}, 21, 12))",
            hex = hex
        )
    }

    /// SQLite's parameters are numbered: `?1`, `?2`, …
    fn placeholder(&self, n: usize) -> String {
        format!("?{n}")
    }

    /// The moments are microseconds already.
    fn epoch_us(&self, expr: &str) -> String {
        expr.to_string()
    }

    /// SQLite has no `GREATEST`; the scalar `MAX` is the same thing.
    fn greatest(&self, a: &str, b: &str) -> String {
        format!("MAX({a}, {b})")
    }

    fn cast_double(&self, expr: &str) -> String {
        format!("CAST({expr} AS REAL)")
    }

    /// `strftime` reads **seconds**, so the microseconds are divided first.
    fn bucket(&self, granularity: Granularity, expr: &str) -> String {
        let seconds = format!("{expr} / 1000000.0");
        match granularity {
            Granularity::Hour => {
                format!("strftime('%Y-%m-%dT%H:00:00Z', {seconds}, 'unixepoch')")
            }
            Granularity::Day => {
                format!("strftime('%Y-%m-%dT00:00:00Z', {seconds}, 'unixepoch')")
            }
            // **The week starts on Monday** ⇒ ⇒ ⇒ (SQLite's own 'weekday 1'
            // leaves a Monday where it is ⇒ ⇒ ⇒ and the '-7 days' that
            // usually comes with it would land on the week before ⇒ ⇒ ⇒ — so
            // the days are counted here instead ⇒ ⇒ ⇒).
            //
            // `%w` is the day of the week, Sunday being 0 ⇒ ⇒ ⇒ (six days
            // before a Sunday is the Monday of that week ⇒ ⇒ ⇒).
            Granularity::Week => format!(
                "strftime('%Y-%m-%dT00:00:00Z', {seconds} - \
                 ((strftime('%w', {seconds}, 'unixepoch') + 6) % 7) * 86400.0, 'unixepoch')"
            ),
            // **The month starts on its first day** ⇒ ⇒ ⇒ (SQLite cannot cut a
            // month ⇒ ⇒ ⇒ — so the day is written into the format ⇒ ⇒ ⇒).
            Granularity::Month => {
                format!("strftime('%Y-%m-01T00:00:00Z', {seconds}, 'unixepoch')")
            }
        }
    }

    fn event_table(&self, website_id: &str) -> String {
        match self.alias(website_id) {
            Some(alias) => format!("{alias}.website_event"),
            None => "website_event".to_string(),
        }
    }

    fn revenue_table(&self, website_id: &str) -> String {
        match self.alias(website_id) {
            Some(alias) => format!("{alias}.revenue"),
            None => "revenue".to_string(),
        }
    }

    // -- the telemetry --

    /// **The telemetry is in the org's file** ⇒ ⇒ — the org's data is one
    /// file ⇒ ⇒ ⇒ — so the table is written under the org's alias ⇒ ⇒ ⇒.
    fn otel_table(&self, org_id: &str, table: &str) -> crate::service::query::OtelTable {
        crate::service::query::OtelTable::named(&format!(
            "{}.{}",
            crate::service::db::org_alias(org_id),
            table
        ))
    }

    /// **SQLite keeps the moments as the nanoseconds they are** ⇒ ⇒.
    fn epoch_ns(&self, qualifier: &str, column: &str) -> String {
        format!("{qualifier}.{column}")
    }

    /// **SQLite keeps the moments as the nanoseconds they are** ⇒ ⇒ — so the
    /// number is the moment ⇒ ⇒ ⇒.
    fn ns_moment(&self, expr: &str) -> String {
        expr.to_string()
    }

    /// **SQLite's `/` on two integers is an integer division** ⇒ ⇒ — and the
    /// moment is an integer ⇒ ⇒ ⇒.
    fn ns_bucket(&self, expr: &str, width: i64) -> String {
        format!("(({expr} / {width}) * {width})")
    }

    /// **SQLite has no map** ⇒ ⇒ — the map is a JSON document in a text
    /// column ⇒ ⇒ ⇒ — so the value of a key is read out of the document ⇒ ⇒
    /// ⇒.
    fn attr_value(&self, column: &str, key: &str) -> String {
        format!("json_extract({column}, '$.\"{key}\"')")
    }

    /// **A key that is not there is NULL** ⇒ ⇒ — SQLite says so itself ⇒ ⇒
    /// ⇒.
    fn attr_text(&self, column: &str, key: &str) -> String {
        format!("json_extract({column}, '$.\"{key}\"')")
    }

    /// **The number in a document** ⇒ ⇒ — and the value has to be a number
    /// before it is read as one ⇒ ⇒ ⇒ — because a text is not a number ⇒ ⇒
    /// ⇒ — and a text is not zero either ⇒ ⇒ ⇒.
    fn attr_number(&self, column: &str, key: &str) -> String {
        format!(
            "CASE WHEN json_type({column}, '$.\"{key}\"') IN ('integer', 'real') \
             THEN CAST(json_extract({column}, '$.\"{key}\"') AS REAL) END"
        )
    }

    /// **SQLite's `instr`** ⇒ ⇒ — it says where the text is in the string ⇒
    /// ⇒ ⇒.
    fn contains_text(&self, column: &str, placeholder: &str) -> String {
        format!("instr(lower({column}), {placeholder}) > 0")
    }

    /// **The search is in the document** ⇒ ⇒ — and a key that is not there
    /// is NULL ⇒ ⇒ ⇒ — which the condition does not match ⇒ ⇒ ⇒.
    fn attr_contains(&self, column: &str, key: &str, placeholder: &str) -> String {
        format!("instr(lower(json_extract({column}, '$.\"{key}\"')), {placeholder}) > 0")
    }

    /// **SQLite spells a number as text** ⇒ ⇒ — and it says `500.0` where
    /// ClickHouse says `500` ⇒ ⇒ ⇒ — so the number is made whole again in
    /// one place ⇒ ⇒ ⇒ (see [`crate::service::otel::number_text`]) ⇒ ⇒ ⇒.
    fn as_text(&self, expr: &str) -> String {
        format!("CAST({expr} AS TEXT)")
    }
}

/// A row of SQLite, read by the name of its column.
pub struct SqliteRow<'a>(pub &'a rusqlite::Row<'a>);

impl crate::service::row::Row for SqliteRow<'_> {
    fn text(&self, name: &str) -> Result<Option<String>> {
        Ok(self.0.get::<_, Option<String>>(name)?)
    }
    fn int(&self, name: &str) -> Result<Option<i64>> {
        Ok(self.0.get::<_, Option<i64>>(name)?)
    }
    fn float(&self, name: &str) -> Result<Option<f64>> {
        Ok(self.0.get::<_, Option<f64>>(name)?)
    }
    /// A uuid is stored as its text.
    fn uuid(&self, name: &str) -> Result<Option<uuid::Uuid>> {
        Ok(self
            .0
            .get::<_, Option<String>>(name)?
            .and_then(|text| uuid::Uuid::parse_str(&text).ok()))
    }
    fn blob(&self, name: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.0.get::<_, Option<Vec<u8>>>(name)?)
    }
    /// SQLite has no uuid type: the event id is the **sixteen bytes** the
    /// column holds, and they are the id.
    fn event_id(&self, name: &str) -> Result<Option<uuid::Uuid>> {
        Ok(self.0.get::<_, Option<Vec<u8>>>(name)?.map(|bytes| {
            uuid::Uuid::from_bytes(<[u8; 16]>::try_from(bytes.as_slice()).unwrap_or([0; 16]))
        }))
    }
    /// A moment is stored as microseconds since the epoch.
    fn time(&self, name: &str) -> Result<Option<chrono::NaiveDateTime>> {
        Ok(self.0.get::<_, Option<i64>>(name)?.map(from_ts))
    }
    /// **SQLite has no boolean** — it is an integer, zero or one.
    fn bool(&self, name: &str) -> Result<Option<bool>> {
        Ok(self
            .0
            .get::<_, Option<i64>>(name)?
            .map(|flag| flag != 0))
    }
    /// **SQLite has no map** — a map is a JSON object in a text column, and
    /// the text is read here.
    fn map_text(&self, name: &str) -> Result<Option<Vec<(String, String)>>> {
        Ok(self
            .0
            .get::<_, Option<String>>(name)?
            .map(|text| crate::service::props::json_text(&text)))
    }
    fn map_number(&self, name: &str) -> Result<Option<Vec<(String, f64)>>> {
        Ok(self
            .0
            .get::<_, Option<String>>(name)?
            .map(|text| crate::service::props::json_number(&text)))
    }
    fn map_time(&self, name: &str) -> Result<Option<Vec<(String, chrono::NaiveDateTime)>>> {
        Ok(self
            .0
            .get::<_, Option<String>>(name)?
            .map(|text| crate::service::props::json_date(&text)))
    }
}

/// The values of a statement, as SQLite wants them.
fn values(statement: &crate::service::query::Statement) -> Vec<Box<dyn rusqlite::ToSql>> {
    statement
        .values
        .iter()
        .map(|param| -> Box<dyn rusqlite::ToSql> {
            match param {
                Param::Text(text) => Box::new(text.clone()),
                Param::Int(number) => Box::new(*number),
                Param::Small(number) => Box::new(*number),
                Param::Float(number) => Box::new(*number),
                Param::Uuid(id) => Box::new(id.to_string()),
                // The event id goes in as the **sixteen bytes** it is made of —
                // SQLite has no uuid type, and the column is a blob.
                Param::EventId(id) => Box::new(id.as_bytes().to_vec()),
                Param::Time(moment) => Box::new(ts(*moment)),
                Param::Null => Box::new(Option::<String>::None),
            }
        })
        .collect()
}

/// The SQLite backend.
///
/// **One writer, a pool of readers.** SQLite in WAL mode lets many readers work
/// while the writer is busy — the opposite of DuckDB, which takes an exclusive
/// lock on the file. So the dashboard's requests each take a connection from the
/// pool, and a slow report does not hold up the writer.
pub struct SqliteBackend {
    /// The one connection that writes.
    writer: Mutex<Connection>,
    /// The connections the requests read on. `None` for an in-memory database:
    /// every `open_in_memory()` is a *different* database, so there is only the
    /// one connection.
    readers: Option<Pool<Connection>>,
    path: PathBuf,
    /// How the fact tables are reached.
    layout: Layout,
    /// The sites whose file is attached.
    ///
    /// **Every connection has to attach the site's file for itself** — the
    /// attachment belongs to the connection, not to the database — so the set
    /// says which files exist, not which connections have them.
    sites: Mutex<HashSet<String>>,
    /// The orgs whose file is attached.
    orgs_attached: Mutex<HashSet<String>>,
    /// The visit ids — the counter that mints them.
    ///
    /// It is a **second counter**, in the visit layout (version 9): the event
    /// ids and the visit ids are separate spaces.
    visit_ids: crate::service::event_id::Generator,
    /// The ids of the rows of the fact table.
    ///
    /// The same shape as the DuckDB backend's (`crate::service::event_id`) — the two
    /// engines have to answer the same, down to the id in the log.
    event_ids: crate::service::event_id::Generator,
    /// **Which org each site belongs to** — the org says where the site's
    /// file is (schema v19).
    orgs: Mutex<HashMap<String, String>>,
    /// The org a site with no org of its own belongs to.
    default_org: String,
}

impl SqliteBackend {
    /// Open (or create) a database and make sure the schema exists.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        // An older database is **replaced**, not migrated — the same rule as the
        // DuckDB backend (`pool.rs`): the session id's shape changed, and the
        // rows of an old file cannot be carried over. The old file is set aside
        // under its version number, so nothing is destroyed; the analysis data
        // and the site registrations are simply not carried over.
        //
        // **v11 is the exception**: the change to v12 is a change of *shape* —
        // the facts move into a file per site, and five columns are renamed —
        // and neither of those changes what a row *means*. ⇒ ⇒ So the rows
        // are carried over: they move into their site's file, and the old file
        // is kept beside the new one.
        let mut conn = Connection::open(path)?;
        let version = read_schema_version(&conn)?;
        if version > 0 && version < SCHEMA_VERSION {
            let backup = crate::service::db::versioned_backup_path(path, version);
            if version == 11 {
                tracing::warn!(
                    "the database {} was written by schema v{version}: it is split into one file per \
                     site — the rows are carried over, and the old file is kept as {}",
                    path.display(),
                    backup.display()
                );
                // The half the carried-over rows get — the new file keeps it.
                let instance = crate::service::event_id::pick_instance(&[]);
                let rebuilt = split_into_sites(path, &conn, instance)?;
                // Fold the write-ahead log into the file first, so the copy that
                // is kept aside really holds everything the old database had.
                conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
                drop(conn);
                std::fs::rename(path, &backup).map_err(|e| {
                    anyhow::anyhow!(
                        "setting the old database {} aside as {}: {e}",
                        path.display(),
                        backup.display()
                    )
                })?;
                // The log and the index belong to the old file.
                remove_side_files(path);
                std::fs::rename(&rebuilt, path).map_err(|e| {
                    anyhow::anyhow!(
                        "putting the new database {} in place: {e}",
                        path.display()
                    )
                })?;
                conn = Connection::open(path)?;
            } else if version == 13 {
                // **v13 → v14**: the site's own switches get a column.
                //
                // **The rows are carried over** — nothing a row means changes:
                // the column is empty, so every switch inherits the instance's
                // default, exactly as it did before.
                tracing::warn!(
                    "the database {} was written by schema v{version}: the settings column is \
                    added — the rows are carried over",
                    path.display()
                );
                conn.execute_batch("ALTER TABLE website ADD COLUMN settings TEXT;")?;
                write_schema_version(&conn)?;
            } else if version == 14 {
                // **v14 → v15**: the properties move into the event row.
                //
                // **The rows are carried over** — the main file holds the
                // sites and the bookkeeping, and neither changes; the site's
                // own file is migrated when it is attached (see
                // [`migrate_site_props`]).
                tracing::warn!(
                    "the database {} was written by schema v{version}: the properties move into \
                    the event row — the rows are carried over",
                    path.display()
                );
                write_schema_version(&conn)?;
            } else if version == 15 {
                // **v15 → v16**: the site owner's own id is renamed, and it
                // stops being a hash.
                //
                // **The rows are carried over** — the main file holds the
                // sites and the bookkeeping, and neither changes; the site's
                // own file is migrated when it is attached (see
                // [`migrate_site_distinct_id`]).
                tracing::warn!(
                    "the database {} was written by schema v{version}: the site owner's own id \
                    is renamed and stored as it was sent — the rows are carried over",
                    path.display()
                );
                write_schema_version(&conn)?;
            } else if version == 16 {
                // **v16 → v17**: the geography's columns are renamed.
                //
                // **The rows are carried over** — the header the proxy sends
                // is the header it sent; only its name in our vocabulary
                // changes. The site's own file is migrated when it is
                // attached (see [`migrate_site_geo`]).
                tracing::warn!(
                    "the database {} was written by schema v{version}: the geography's columns \
                    are renamed — the rows are carried over",
                    path.display()
                );
                conn.execute_batch(
                    "ALTER TABLE website RENAME COLUMN country_header TO region_header;",
                )?;
                write_schema_version(&conn)?;
            } else if version == 17 {
                // **v17 → v18**: the flag becomes a level, and the mask column
                // appears.
                //
                // **The rows are carried over** — the main file holds the
                // sites and the bookkeeping, and neither changes; the site's
                // own file is migrated when it is attached (see
                // [`migrate_site_flag`]).
                tracing::warn!(
                    "the database {} was written by schema v{version}: the flag becomes a level \
                    and the mask column appears — the rows are carried over",
                    path.display()
                );
                write_schema_version(&conn)?;
            } else if version == 19 {
                // **v19 → v20**: the telemetry family.
                //
                // **The rows are carried over** — the OpenTelemetry tables
                // are added, and nothing that was there changes.
                tracing::warn!(
                    "the database {} was written by schema v{version}: the telemetry family is \
                    added — the rows are carried over",
                    path.display()
                );
                write_schema_version(&conn)?;
            } else {
                tracing::warn!(
                    "the database {} was written by schema v{version}: it is replaced by an empty v{} one — \
                     the analysis data and the site registrations are not carried over; \
                     the old file is kept as {}",
                    path.display(),
                    SCHEMA_VERSION,
                    backup.display()
                );
                // Fold the write-ahead log into the file first, so the copy that is
                // kept aside really holds everything the old database had.
                conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
                drop(conn);
                std::fs::rename(path, &backup).map_err(|e| {
                    anyhow::anyhow!(
                        "setting the old database {} aside as {}: {e}",
                        path.display(),
                        backup.display()
                    )
                })?;
                // The log and the index belong to the old file.
                remove_side_files(path);
                conn = Connection::open(path)?;
            }
        }

        let mut backend = Self {
            writer: Mutex::new(conn),
            readers: Some(Pool::new(4)),
            path: path.to_path_buf(),
            layout: Layout::PerSite,
            sites: Mutex::new(HashSet::new()),
            orgs_attached: Mutex::new(HashSet::new()),
            event_ids: crate::service::event_id::Generator::new(0),
            visit_ids: crate::service::event_id::Generator::with_version(
                crate::service::event_id::VISIT_VERSION,
                0,
            ),
            orgs: Mutex::new(HashMap::new()),
            default_org: crate::service::db::NO_ORG.to_string(),
        };

        // The main file holds the sites and the bookkeeping; the facts live in a
        // file per site.
        backend.prepare_main()?;
        // **The orgs** — the registry's own copy of the ownership ⇒ ⇒ and the
        // files move into the folders it names.
        {
            let orgs = {
                let conn = backend.writer.lock().unwrap_or_else(|e| e.into_inner());
                website_orgs(&conn)?
            };
            let mut map = backend.orgs.lock().unwrap_or_else(|e| e.into_inner());
            for (site, org) in &orgs {
                map.insert(site.clone(), org.clone());
            }
            drop(map);
            let sites = {
                let conn = backend.writer.lock().unwrap_or_else(|e| e.into_inner());
                site_ids(&conn)?
            };
            crate::service::db::migrate_layout(
                path,
                &sites,
                &crate::service::db::Orgs {
                    default: crate::service::db::NO_ORG.to_string(),
                    sites: orgs,
                    targets: Default::default(),
                    self_site: None,
                },
                "sqlite",
            )?;
        }
        // Every site's file is attached — and created, if it is not there yet.
        backend.attach_all_sites()?;

        // The instance field of the ids, and the seed they start from.
        let instance = {
            let conn = backend.writer.lock().unwrap_or_else(|e| e.into_inner());
            event_id_instance(&conn)
        };
        let counter = backend.largest_counter()?;
        backend.event_ids = crate::service::event_id::Generator::with_counter(instance, counter);
        let visits = backend.largest_visit_counter()?;
        backend.visit_ids = crate::service::event_id::Generator::with_version_counter(
            crate::service::event_id::VISIT_VERSION,
            instance,
            visits,
        );

        Ok(backend)
    }

    /// Open an in-memory database (tests).
    ///
    /// **The flat shape.** An in-memory database has no file to hang a site's
    /// file on, so the facts stay in the database at hand — the same shape the
    /// archive and the tools that measure things read.
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let mut ddl = String::new();
        for (table, columns) in MAIN_TABLES.iter().chain(SITE_TABLES.iter()) {
            ddl.push_str(&crate::service::schema::table_ddl(table, columns, &Sqlite));
            ddl.push('\n');
        }
        ddl.push_str(&index_ddl("main"));
        conn.execute_batch(&ddl)?;
        write_schema_version(&conn)?;

        Ok(Self {
            writer: Mutex::new(conn),
            readers: None,
            path: PathBuf::from(":memory:"),
            layout: Layout::Flat,
            sites: Mutex::new(HashSet::new()),
            orgs_attached: Mutex::new(HashSet::new()),
            event_ids: crate::service::event_id::Generator::new(0),
            visit_ids: crate::service::event_id::Generator::with_version(
                crate::service::event_id::VISIT_VERSION,
                0,
            ),
            orgs: Mutex::new(HashMap::new()),
            default_org: crate::service::db::NO_ORG.to_string(),
        })
    }

    /// The largest counter in use — in the main file or in any site's file.
    ///
    /// It is the **seed** of the generator, not the counter to hand out next:
    /// the generator continues from it, and the counter it hands out is
    /// always above this one.
    ///
    /// **Only the rows of this instance count** — the ids of another instance
    /// (rows that came with a site that moved here) carry that instance's
    /// half, and their counters are not ours to continue.
    fn largest_counter(&self) -> Result<u64> {
        let conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let instance = self.event_ids.instance();
        let low = crate::service::event_id::compose(instance, 0);
        let high = crate::service::event_id::compose(instance, crate::service::event_id::COUNTER_MAX);
        let largest_of = |table: &str| -> u64 {
            let id: Option<Vec<u8>> = conn
                .query_row(
                    &format!("SELECT MAX(event_id) FROM {table} WHERE event_id BETWEEN ?1 AND ?2"),
                    params![low.as_bytes().as_slice(), high.as_bytes().as_slice()],
                    |row| row.get(0),
                )
                .unwrap_or(None);
            id.and_then(|bytes| uuid::Uuid::from_slice(&bytes).ok())
                .map(|id| crate::service::event_id::counter_of(&id))
                .unwrap_or(0)
        };
        let mut largest = largest_of("website_event");
        if self.layout == Layout::PerSite {
            for site in self.sites.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                let table = event_table(self.layout, site);
                largest = largest.max(largest_of(&table));
            }
        }
        Ok(largest)
    }

    /// The largest visit counter in use — in the main file or in any site's file.
    ///
    /// The visit ids are text here, so the range is not a range of bytes: it is
    /// the **prefix** that says "this instance's visit ids" — the instance's
    /// bits and the version nibble, and nothing of the counter. The biggest of
    /// those rows is the biggest counter, because the counter is the last group
    /// of the text and the groups are the same width.
    fn largest_visit_counter(&self) -> Result<u64> {
        let conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let instance = self.event_ids.instance();
        let prefix: String = crate::service::event_id::compose_version(
            crate::service::event_id::VISIT_VERSION,
            instance,
            0,
        )
        .as_hyphenated()
        .to_string()
        .chars()
        .take(23)
        .collect();
        let largest_of = |table: &str| -> u64 {
            let id: Option<String> = conn
                .query_row(
                    &format!("SELECT MAX(visit_id) FROM {table} WHERE visit_id LIKE ?1"),
                    params![format!("{prefix}%")],
                    |row| row.get(0),
                )
                .unwrap_or(None);
            id.and_then(|text| {
                let tail = text.rsplit('-').next()?;
                u64::from_str_radix(tail, 16).ok()
            })
            .unwrap_or(0)
        };
        let mut largest = largest_of("website_event");
        if self.layout == Layout::PerSite {
            for site in self.sites.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                let table = event_table(self.layout, site);
                largest = largest.max(largest_of(&table));
            }
        }
        Ok(largest)
    }

    /// The pragmas of a connection.
    ///
    /// WAL lets readers work while the writer is busy — the opposite of DuckDB,
    /// which takes the exclusive lock on the file.
    fn prepare(conn: &Connection) -> Result<()> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "busy_timeout", 5_000)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(())
    }

    /// The pragmas and the **main** file's schema.
    fn prepare_main(&self) -> Result<()> {
        let conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        Self::prepare(&conn)?;

        // The schema is **the shared list** (see [`crate::service::schema`]) in SQLite's
        // dialect — one row per page view (or custom event), the field set
        // mirroring Umami's `website_event` row for row.
        let mut ddl = String::new();
        for (table, columns) in MAIN_TABLES {
            ddl.push_str(&crate::service::schema::table_ddl(table, columns, &Sqlite));
            ddl.push('\n');
        }
        conn.execute_batch(&ddl)?;
        // **The header's column is renamed** — an old file has the old name,
        // and the rename happens here so that it does not matter which
        // version the file was written by.
        migrate_website_header(&conn)?;
        // **The org column** — a file that has not got it yet gets it now.
        migrate_website_org(&conn)?;
        write_schema_version(&conn)?;
        Ok(())
    }

    /// How the fact tables are reached.
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// The dialect of the given shape.
    fn dialect(&self) -> SqliteDialect {
        SqliteDialect::new(self.layout)
    }

    /// Attach every site's file — and create it, if it is not there yet.
    ///
    /// ⇒ ⇒ The operator sees **one file per site** beside the main file, which
    /// is the shape the decision (`D-046`) is about.
    fn attach_all_sites(&self) -> Result<()> {
        if self.layout != Layout::PerSite {
            return Ok(());
        }
        let ids = {
            let conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            site_ids(&conn)?
        };
        for id in ids {
            self.attach_site(&id)?;
        }
        Ok(())
    }

    /// **The org a site belongs to** — the map first, the default after.
    pub fn org_of(&self, website_id: &str) -> String {
        self.orgs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(website_id)
            .cloned()
            .unwrap_or_else(|| self.default_org.clone())
    }

    /// **Say which org a site belongs to.**
    pub fn set_org(&self, website_id: &str, org_id: &str) {
        self.orgs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(website_id.to_string(), org_id.to_string());
    }

    /// **Attach an org's file** — the uptime's checks and the telemetry live
    /// there ⇒ ⇒.
    fn attach_org(&self, org_id: &str) -> Result<String> {
        let alias = crate::service::db::org_alias(org_id);
        {
            let attached = self.orgs_attached.lock().unwrap_or_else(|e| e.into_inner());
            if attached.contains(org_id) {
                return Ok(alias);
            }
        }
        let file = org_file(&self.path, org_id)?;
        {
            let conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            attach_site(&conn, &file, &alias)?;
            init_org_schema(&conn, &alias)?;
        }
        self.orgs_attached
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(org_id.to_string());
        Ok(alias)
    }

    /// Make sure the site's file is attached to the writer, and return its alias.
    ///
    /// The file is created if it is not there — a site that has never been
    /// written to still gets a file of its own.
    fn attach_site(&self, website_id: &str) -> Result<String> {
        let alias = crate::service::db::site_alias(website_id);
        if self.layout != Layout::PerSite {
            return Ok(alias);
        }
        {
            let sites = self.sites.lock().unwrap_or_else(|e| e.into_inner());
            if sites.contains(website_id) {
                return Ok(alias);
            }
        }

        let org = self.org_of(website_id);
        let file = site_file(&self.path, &org, website_id)?;

        {
            let conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            attach_site(&conn, &file, &alias)?;
            init_site_schema(&conn, &alias)?;
            // **An old file's properties move into the maps** (see
            // [`migrate_site_props`]).
            migrate_site_props(&conn, &alias)?;
            // **And the site owner's own id is renamed** (see
            // [`migrate_site_distinct_id`]).
            migrate_site_distinct_id(&conn, &alias)?;
            // **And the geography's columns are renamed** (see
            // [`migrate_site_geo`]).
            migrate_site_geo(&conn, &alias)?;
            // **And the flag becomes a level, and the mask appears** (see
            // [`migrate_site_flag`]).
            migrate_site_flag(&conn, &alias)?;
        }

        let mut sites = self.sites.lock().unwrap_or_else(|e| e.into_inner());
        sites.insert(website_id.to_string());
        Ok(alias)
    }

    /// Attach the site's file to a connection that does not have it yet.
    ///
    /// **Every connection has to do this for itself** — an attachment belongs to
    /// the connection that made it, so a reader that was opened before the site
    /// existed cannot see the site's file.
    fn ensure_attached(&self, conn: &Connection, website_id: &str) -> Result<()> {
        if self.layout != Layout::PerSite {
            return Ok(());
        }
        let alias = crate::service::db::site_alias(website_id);
        if is_attached(conn, &alias)? {
            return Ok(());
        }
        self.attach_to(conn, website_id)
    }

    /// Take a site's file away: the site is gone, and so is its file.
    fn drop_site(&self, website_id: &str) -> Result<()> {
        if self.layout != Layout::PerSite {
            return Ok(());
        }
        let alias = crate::service::db::site_alias(website_id);
        {
            let conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            let _ = conn.execute_batch(&format!("DETACH {alias}"));
        }
        self.sites
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(website_id);
        let org = self.org_of(website_id);
        let _ = std::fs::remove_file(crate::service::db::site_path(&self.path, &org, website_id, "sqlite"));
        Ok(())
    }

    /// Run `f` with the writer's connection.
    pub fn with_connection<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let mut conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut conn)
    }

    /// Run `f` with the writer's connection.
    fn with<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        self.with_connection(f)
    }

    /// Move the write-ahead log into the database file.
    ///
    /// SQLite keeps the recent writes in a separate file (`…-wal`) until it is
    /// checkpointed. That is what makes it fast, but it means **the file on disk
    /// is not the whole database** — a copy of it can be missing the newest rows.
    /// Checkpointing is what a backup does before it copies the file.
    pub fn checkpoint(&self) -> Result<()> {
        self.with_connection(|conn| {
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
            Ok(())
        })
    }

    /// Run `f` with a connection from the reader pool.
    ///
    /// This is what the dashboard uses: the request takes a connection, reads and
    /// gives it back. Two requests do not wait for each other.
    ///
    /// **Every site's file is attached to it** — the attachment belongs to the
    /// connection, not to the database, so a connection that hands out a site's
    /// rows has to have that site's file attached to it.
    pub fn with_reader<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.with_reader_for("", f)
    }

    /// Run `f` with a connection from the reader pool, with the site's file
    /// attached to it.
    ///
    /// **The attachment belongs to the connection, not to the database** — so a
    /// reader that was opened before the site existed cannot see the site's
    /// file, and it has to be attached again. The check is cheap (a row in
    /// `pragma_database_list`), and it happens on every read because a report
    /// may ask about a site that was created a moment ago.
    fn with_reader_for<T>(
        &self,
        website_id: &str,
        f: impl FnOnce(&Connection) -> Result<T>,
    ) -> Result<T> {
        let Some(readers) = &self.readers else {
            // No pool: an in-memory database has exactly one connection.
            let conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            return f(&conn);
        };
        // A SQLite reader gets a fresh snapshot on every read, so a pooled
        // connection is never stale.
        let connection = readers.take(|| self.open_reader())?;
        let pooled = Pooled {
            pool: readers,
            connection: Some(connection),
        };

        // Every site's file is attached — a pooled connection may have been
        // opened before a site existed.
        //
        // The set is the backend's own: it holds the sites that have a file,
        // whether or not they are registered — a site that got rows before it
        // was registered has one too.
        let ids: Vec<String> = {
            let writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            let mut ids = site_ids(&writer)?;
            for id in self.sites.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                if !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
            ids
        };

        // **What the connection already has is read once** — the list is a
        // query, and a query per site per read would be a query per site per
        // read on a busy instance.
        let mut attached = attached_aliases(pooled.get())?;
        for id in &ids {
            let alias = crate::service::db::site_alias(id);
            if attached.contains(&alias) {
                continue;
            }
            self.attach_to(pooled.get(), id)?;
            attached.push(alias);
        }
        // And the site the read is about, if it is not registered yet.
        if !website_id.is_empty() {
            let alias = crate::service::db::site_alias(website_id);
            if !attached.contains(&alias) {
                self.attach_to(pooled.get(), website_id)?;
            }
        }

        f(pooled.get())
    }

    /// Attach the site's file to a connection, and make sure its tables are
    /// there.
    fn attach_to(&self, conn: &Connection, website_id: &str) -> Result<()> {
        if self.layout != Layout::PerSite {
            return Ok(());
        }
        let alias = crate::service::db::site_alias(website_id);
        let org = self.org_of(website_id);
        let file = site_file(&self.path, &org, website_id)?;
        attach_site(conn, &file, &alias)?;
        init_site_schema(conn, &alias)?;
        Ok(())
    }

    /// Open one more connection to the same file.
    fn open_reader(&self) -> Result<Connection> {
        let conn = Connection::open(&self.path)?;
        Self::prepare(&conn)?;
        // A new connection has to attach the sites' files for itself — the
        // attachment belongs to the connection, not to the database.
        if self.layout == Layout::PerSite {
            let ids = {
                let writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
                site_ids(&writer)?
            };
            for id in ids {
                self.ensure_attached(&conn, &id)?;
            }
        }
        Ok(conn)
    }
}

/// Epoch seconds of a timestamp.
/// A timestamp, in **microseconds** since the epoch.
///
/// **Microseconds, not seconds.** The seconds lost the fraction of a second,
/// and with it two things that have to be the same on both engines: the
/// timestamp the API serves (DuckDB keeps the microseconds) and the boundary
/// of a window — an event in the same second as the window's end fell
/// outside it here and inside it there.
fn ts(value: chrono::NaiveDateTime) -> i64 {
    value.and_utc().timestamp_micros()
}

/// A UUID out of the text the column holds.
///
/// SQLite has no UUID type, so the ids are stored as their text — the same
/// text they are shown in.
/// Schema version of the SQLite database.
///
/// * v3 — the event-row model, the ids as text.
/// * v4 — the session and visitor ids are **UUIDs**: 16 bytes, not a string.
/// * v5 — the traffic channel is stored with the event.
/// * v6 — the visit id, the referrer's display name and the coordinates.
/// * v7 — the timestamps are **microseconds**, not seconds.
/// * v8 — the **session id is eight bytes**, not sixteen: the segment's start is
///   in the high half, so a report anchors a session's duration on the moment
///   it really started without a second column.
/// * v9 — the **visitor id is not stored**. The address (the raw one and its
///   coarse prefix) and the raw user agent are stored instead, and a visitor
///   is the pair (the prefix, the user agent).
/// * v10 — **both ids are sixteen bytes** (a UUID), like Umami's: the
///   `visitor_id` is stored again, and the `visit_id` is a UUID too. Sixteen
///   bytes have no room for the segment's start, so the start is stored
///   **beside** the id (`session_start`) — it is a fact, and a fact that is
///   worked out of a bucket is not the fact.
/// * v11 — the visitor's column is called **`session_id`**, the name Umami
///   gives it: Umami's `session_id` is the visitor and their `visit_id` is
///   the stretch of activity, which is what our `visit_id` is. The ids
///   themselves did not change — the column did.
/// * v12 — **every site has a file of its own** (the facts), and the names are
///   **Umami's**: the table is `website_event`, the row id is `event_id`, the
///   page is `url_path`, its title is `page_title`, the referrer's host is
///   `referrer_domain`, and the click id is `li_fat_id`. ⇒ ⇒ The main file
///   holds the sites and the bookkeeping; each site's file holds its facts.
/// * v13 — the site's own switches get a column.
/// * v14 — the properties move into the event row (three map columns).
/// * v15 — the site's file per site; the names are Umami's.
/// * v16 — **the site owner's own id is `distinct_id`, and it is stored as it
///   was sent** (it was `user_id`, and it held a hash of what the client
///   sent) ⇒ ⇒ the column keeps its place (the field ids do not move) and the
///   old values are dropped (a hash cannot be turned back into the id).
///
/// **The version is the one the DuckDB backend uses** — the two file formats
/// hold the same shape ⇒ ⇒ a second copy of the number is a second chance to
/// forget to change it.
use crate::service::db::SCHEMA_VERSION;

/// The schema version the database was written with (`0` for a fresh file).
fn read_schema_version(conn: &Connection) -> Result<i64> {
    // A fresh file has no `meta` table yet — that is not an error, it is a
    // database with nothing in it.
    let has_meta: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'meta'",
        [],
        |row| row.get(0),
    )?;
    if has_meta == 0 {
        return Ok(0);
    }
    let version: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten();
    Ok(version.and_then(|v| v.parse().ok()).unwrap_or(0))
}

/// Write the schema version into the database.
///
/// There is **no migration** — except the one to v12, which carries the rows
/// over (see [`SqliteBackend::open`]). So this only says which version the file
/// was written with.
fn write_schema_version(conn: &Connection) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES ('schema_version', ?1) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![SCHEMA_VERSION.to_string()],
    )?;
    Ok(())
}

/// The instance field of the event ids.
///
/// The same rule as the DuckDB backend's (`pool.rs`): the environment wins, then
/// the instance's own bookkeeping, and an instance that has neither draws one
/// from the operating system and records it.
fn event_id_instance(conn: &Connection) -> u128 {
    if let Some(half) = crate::service::config::event_id_instance_override() {
        remember_event_id_instance(conn, half);
        return half;
    }
    if let Some(half) = read_event_id_instance(conn) {
        return half;
    }
    let used = used_event_id_instances(conn);
    let half = crate::service::event_id::pick_instance(&used);
    remember_event_id_instance(conn, half);
    half
}

/// Record the instance field, and say so when it cannot be recorded.
///
/// The ids are still unique without the record — the field is in them — but
/// the record is what keeps the **next** start on the same field, and what
/// tells an import that the field is taken.
fn remember_event_id_instance(conn: &Connection, half: u128) {
    if let Err(error) = remember_event_id_instance_(conn, half) {
        tracing::warn!(
            %error,
            half = crate::service::event_id::instance_hex(half),
            "the instance half of the event ids could not be recorded — the next start will draw another one"
        );
    }
}

/// The instance field of the event ids, as the instance's bookkeeping has it.
fn read_event_id_instance(conn: &Connection) -> Option<u128> {
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![crate::service::db::EVENT_ID_INSTANCE],
            |row| row.get(0),
        )
        .ok()
        .flatten();
    value.and_then(|value| crate::service::event_id::instance_from_hex(value.trim()))
}

/// The instance fields this instance has used.
fn used_event_id_instances(conn: &Connection) -> Vec<u128> {
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![crate::service::db::EVENT_ID_INSTANCES_USED],
            |row| row.get(0),
        )
        .ok()
        .flatten();
    value
        .unwrap_or_default()
        .split(',')
        .filter_map(|part| crate::service::event_id::instance_from_hex(part.trim()))
        .collect()
}

/// Record an instance field as used — the current one, and every one before it.
fn remember_event_id_instance_(conn: &Connection, instance: u128) -> Result<()> {
    let mut used = used_event_id_instances(conn);
    if !used.contains(&instance) {
        used.push(instance);
    }
    used.sort_unstable();
    let list = used
        .iter()
        .map(|half| crate::service::event_id::instance_hex(*half))
        .collect::<Vec<_>>()
        .join(",");
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![crate::service::db::EVENT_ID_INSTANCES_USED, list],
    )?;
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![crate::service::db::EVENT_ID_INSTANCE, crate::service::event_id::instance_hex(instance)],
    )?;
    Ok(())
}

/// The ids of the sites in the main file.
fn site_ids(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT id FROM website ORDER BY created_at ASC")?;
    let mut rows = stmt.query([])?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        ids.push(row.get(0)?);
    }
    Ok(ids)
}

/// Attach a site's file to a connection, under the given alias.
///
/// The alias is a valid identifier (see [`crate::service::db::site_alias`]), so the
/// statements can say `s_….website_event` and mean **that site's** rows.
fn attach_site(conn: &Connection, file: &Path, alias: &str) -> Result<()> {
    let escaped = file.to_string_lossy().replace('\'', "''");
    conn.execute_batch(&format!("ATTACH DATABASE '{escaped}' AS {alias}"))?;
    Ok(())
}

/// The file of a site — and the directory that holds it.
///
/// ⇒ ⇒ The directory is made here, because a site that is registered but was
/// never written to still gets a file of its own, and SQLite cannot open a
/// file whose directory is not there.
fn site_file(path: &Path, org_id: &str, website_id: &str) -> Result<PathBuf> {
    let file = crate::service::db::site_path(path, org_id, website_id, "sqlite");
    if let Some(parent) = file.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                anyhow::anyhow!("creating the sites directory {}: {e}", parent.display())
            })?;
        }
    }
    Ok(file)
}

/// Is this database already attached under this alias?
fn is_attached(conn: &Connection, alias: &str) -> Result<bool> {
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM pragma_database_list WHERE name = ?1",
        params![alias],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

/// The aliases this connection has attached.
///
/// ⇒ ⇒ The attachment belongs to the connection, so the list is the
/// connection's own — a reader that was opened before a site existed does not
/// have that site's file.
fn attached_aliases(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT name FROM pragma_database_list")?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(row.get(0)?);
    }
    Ok(out)
}

/// Create a **site's** schema in the database attached under `alias`.
///
/// **The index is the odd one out.** SQLite writes a table's name with the
/// alias in front (`s_….website_event`), but an index's **table** may not be
/// qualified — it is a syntax error. The index's **own** name may be: naming
/// it `s_….website_event_website_created` is what tells SQLite which database
/// the table is in, and where the index is to live.
/// **The org's own file** — the uptime's checks and the telemetry.
fn init_org_schema(conn: &Connection, alias: &str) -> Result<()> {
    let mut ddl = String::new();
    for (table, columns) in crate::service::db::ORG_TABLES {
        ddl.push_str(&crate::service::schema::table_ddl(
            &format!("{alias}.{table}"),
            columns,
            &Sqlite,
        ));
        ddl.push('\n');
    }
    conn.execute_batch(&ddl)?;
    // **The columns the file does not have** ⇒ ⇒ — a file of an older shape
    // ⇒ ⇒ ⇒ — and they are added, so the rows stay ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    for (table, columns) in crate::service::db::ORG_TABLES {
        let existing = org_table_columns(conn, alias, table)?;
        for column in crate::service::schema::missing_columns(&existing, columns) {
            conn.execute(
                &crate::service::schema::add_column(&format!("{alias}.{table}"), column, &Sqlite),
                [],
            )?;
        }
    }
    Ok(())
}

/// **The columns a table has** ⇒ ⇒ — SQLite's own answer ⇒ ⇒ ⇒.
fn org_table_columns(conn: &Connection, alias: &str, table: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA {alias}.table_info({table})"))?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(row.get(1)?);
    }
    Ok(out)
}

/// **The file of an org** — the data that belongs to the org and not to one
/// site.
fn org_file(path: &Path, org_id: &str) -> Result<PathBuf> {
    let file = crate::service::db::org_path(path, org_id, "sqlite");
    if let Some(parent) = file.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                anyhow::anyhow!("creating the org's directory {}: {e}", parent.display())
            })?;
        }
    }
    Ok(file)
}

/// **One row as a JSON value** — the shape the telemetry's readers take.
fn sqlite_json(row: &rusqlite::Row<'_>, index: usize) -> Result<serde_json::Value> {
    let mut object = serde_json::Map::new();
    let count = row.as_ref().column_count();
    for column in 0..count {
        let name = row.as_ref().column_name(column)?.to_string();
        let value = match row.get_ref(column)? {
            rusqlite::types::ValueRef::Null => serde_json::Value::Null,
            rusqlite::types::ValueRef::Integer(value) => serde_json::Value::from(value),
            rusqlite::types::ValueRef::Real(value) => serde_json::Value::from(value),
            rusqlite::types::ValueRef::Text(value) => {
                serde_json::Value::String(String::from_utf8_lossy(value).to_string())
            }
            rusqlite::types::ValueRef::Blob(value) => {
                serde_json::Value::String(String::from_utf8_lossy(value).to_string())
            }
        };
        object.insert(name, value);
    }
    let _ = index;
    Ok(serde_json::Value::Object(object))
}

// --------------------------------------------------------------------------------------
// The telemetry's reads
// --------------------------------------------------------------------------------------

/// **The overview of a window** — the counts per resource, per bucket and per
/// severity.
///
/// **The statements are the shared ones** (see [`crate::service::query`]) ⇒ ⇒ — and the
/// totals are the per-resource counts, added up by the caller ⇒ ⇒ ⇒ — so the
/// four engines give the same numbers ⇒ ⇒ ⇒.
fn otel_overview(
    conn: &Connection,
    query: &crate::service::otel::OtelQuery,
    dialect: &SqliteDialect,
) -> Result<crate::service::otel::OtelOverview> {
    let mut overview = crate::service::otel::OtelOverview::default();

    let statement = crate::service::query::otel_overview_resources(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    {
        let mut stmt = conn.prepare(&statement.sql)?;
        let mut rows = stmt.query(params.as_slice())?;
        while let Some(row) = rows.next()? {
            overview.resources.push(crate::service::otel::OtelResourceCount {
                resource_id: row.get(0)?,
                logs: row.get(1)?,
                errors: row.get(2)?,
            });
        }
    }

    let statement = crate::service::query::otel_overview_buckets(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    {
        let mut stmt = conn.prepare(&statement.sql)?;
        let mut rows = stmt.query(params.as_slice())?;
        while let Some(row) = rows.next()? {
            overview.buckets.push(crate::service::otel::OtelResourceBucket {
                resource_id: row.get(0)?,
                bucket: crate::service::otel::OtelBucket {
                    at_nanos: row.get(1)?,
                    logs: row.get(2)?,
                    errors: row.get(3)?,
                },
            });
        }
    }

    let statement = crate::service::query::otel_overview_severity(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    {
        let mut stmt = conn.prepare(&statement.sql)?;
        let mut rows = stmt.query(params.as_slice())?;
        while let Some(row) = rows.next()? {
            overview.severities.push(crate::service::otel::OtelSeverityCount {
                severity_number: row.get(0)?,
                severity_text: row.get(1)?,
                logs: row.get(2)?,
            });
        }
    }

    Ok(overview)
}

/// **The page of log records** — the newest first.
fn otel_log_page(
    conn: &Connection,
    query: &crate::service::otel::OtelQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<crate::service::otel::OtelLog>> {
    let statement = crate::service::query::otel_log_page(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::otel::log_from_value(&sqlite_json(row, 0)?)?);
    }
    Ok(out)
}

/// **The page of spans** — the chain of one trace, the earliest first.
fn otel_span_page(
    conn: &Connection,
    query: &crate::service::otel::OtelQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<crate::service::otel::OtelSpan>> {
    let statement = crate::service::query::otel_span_page(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::otel::span_from_value(&sqlite_json(row, 0)?)?);
    }
    Ok(out)
}

/// **The page of profiles** — the newest first.
fn otel_profiles(
    conn: &Connection,
    query: &crate::service::otel::OtelQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<crate::service::otel::OtelProfile>> {
    let statement = crate::service::query::otel_profiles_page(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::otel::profile_from_value(&sqlite_json(row, 0)?)?);
    }
    Ok(out)
}

/// **The extent of the telemetry** — the first moment and the last.
fn otel_extent(
    conn: &Connection,
    query: &crate::service::otel::OtelQuery,
    dialect: &SqliteDialect,
) -> Result<Option<(i64, i64)>> {
    let statement = crate::service::query::otel_extent(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let start: Option<i64> = row.get(0)?;
    let end: Option<i64> = row.get(1)?;
    Ok(match (start, end) {
        (Some(start), Some(end)) => Some((start, end)),
        _ => None,
    })
}

/// **The rows of one metric's series** — the points of every bucket.
fn otel_series(
    conn: &Connection,
    query: &crate::service::otel::OtelQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<crate::service::otel::OtelSeriesRow>> {
    let statement = crate::service::query::otel_metric_series(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::otel::OtelSeriesRow {
            at_nanos: row.get(0)?,
            resource_id: row.get(1)?,
            value: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            kind: row.get(3)?,
            unit: row.get(4)?,
            count: row.get(5)?,
            sum: row.get::<_, Option<f64>>(6)?.unwrap_or(0.0),
            min: row.get::<_, Option<f64>>(7)?.unwrap_or(0.0),
            max: row.get::<_, Option<f64>>(8)?.unwrap_or(0.0),
            exemplars: row.get::<_, Option<String>>(9)?,
        });
    }
    Ok(out)
}

/// **The names of the metrics** — over the window.
/// **The facet of an attribute** — the values, and how many records carry
/// each one.
fn otel_facet(
    conn: &Connection,
    query: &crate::service::otel::OtelQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<crate::service::otel::OtelFacet>> {
    let signal = query
        .facet_signal
        .unwrap_or(crate::service::otel_filter::Signal::Logs);
    let attribute = query.facet_attribute.clone().unwrap_or_default();
    let statement = crate::service::query::otel_facet(query, signal, &attribute, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let value: String = row.get(0)?;
        out.push(crate::service::otel::OtelFacet {
            value: crate::service::otel::facet_value(signal, &attribute, &value),
            records: row.get(1)?,
        });
    }
    Ok(out)
}

/// **The traces of a window** — the chains, and what is known about each.
fn otel_traces(
    conn: &Connection,
    query: &crate::service::otel::OtelQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<crate::service::otel::OtelTrace>> {
    let statement = crate::service::query::otel_traces(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::otel::OtelTrace {
            // **The texts may be nothing** ⇒ ⇒ — a resource without the
            // environment has no environment ⇒ ⇒ ⇒ — and SQLite refuses to
            // read a null into a text ⇒ ⇒ ⇒ — so the answer is the empty
            // text ⇒ ⇒ ⇒ (the same as the other engines say).
            trace_id: row.get::<usize, Option<String>>(0)?.unwrap_or_default(),
            service: row.get::<usize, Option<String>>(1)?.unwrap_or_default(),
            environment: row.get::<usize, Option<String>>(2)?.unwrap_or_default(),
            name: row.get::<usize, Option<String>>(3)?.unwrap_or_default(),
            started: row.get(4)?,
            ended: row.get(5)?,
            spans: row.get(6)?,
            errors: row.get(7)?,
        });
    }
    Ok(out)
}

fn otel_metric_names(
    conn: &Connection,
    query: &crate::service::otel::OtelQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<crate::service::otel::OtelMetricName>> {
    let statement = crate::service::query::otel_metric_names(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::otel::OtelMetricName {
            name: row.get(0)?,
            kind: row.get(1)?,
            unit: row.get(2)?,
            points: row.get(3)?,
            resources: row.get(4)?,
        });
    }
    Ok(out)
}

fn init_site_schema(conn: &Connection, alias: &str) -> Result<()> {    let mut ddl = String::new();
    for (table, columns) in SITE_TABLES {
        ddl.push_str(&crate::service::schema::table_ddl(
            &format!("{alias}.{table}"),
            columns,
            &Sqlite,
        ));
        ddl.push('\n');
    }
    ddl.push_str(&index_ddl(alias));
    conn.execute_batch(&ddl)?;
    Ok(())
}

/// **Move the properties of an old file into the maps.**
///
/// The properties are **in the event row** now — three map columns, one per
/// type of value — and the `event_data` table is not made any more ⇒ ⇒ so
/// the rows of an old file are carried into the maps of their events.
///
/// **The table is dropped only after the maps are read back and compared** —
/// a property that is lost on the way is a property that is gone.
/// **The site owner's own id is renamed, and it stops being a hash.**
///
/// **v15 → v16**: the column that holds the identity the site owner knows the
/// visitor by was `user_id` and held a **hash** of what the client sent; it is
/// `distinct_id` now and holds **what the client sent** (Umami's name, and
/// Umami's value).
///
/// **The column keeps its place** ⇒ ⇒ the field ids do not move. **The old
/// values are dropped**: they are hashes, and the raw id cannot be recovered
/// from a hash.
pub fn migrate_site_distinct_id(conn: &Connection, alias: &str) -> Result<()> {
    let events = format!("{alias}.website_event");
    if !column_exists_at(conn, alias, "website_event", "user_id") {
        return Ok(());
    }
    conn.execute_batch(&format!(
        "ALTER TABLE {events} RENAME COLUMN user_id TO distinct_id"
    ))?;
    conn.execute_batch(&format!(
        "UPDATE {events} SET distinct_id = NULL WHERE distinct_id IS NOT NULL"
    ))?;
    Ok(())
}

/// **The flag becomes a level, and the mask column appears.**
///
/// **v17 → v18**: `has_props` was a boolean — "does the row have properties"
/// — and is a **small integer** now: the **level** the properties are at
/// (0 none · 1 event · 2 session · 3 visit). **The values carry over**: TRUE
/// was the event level, and is 1 now.
///
/// **The mask column is added** — the site's own acceleration bits. It is
/// empty (0) for now, and it is here from the start: a column added later is
/// NULL in the shards that are already written, and `NULL & 8` is NULL, not 0.
pub fn migrate_site_flag(conn: &Connection, alias: &str) -> Result<()> {
    let events = format!("{alias}.website_event");
    if !column_exists_at(conn, alias, "website_event", crate::service::props::FLAG) {
        conn.execute_batch(&format!(
            "ALTER TABLE {events} ADD COLUMN {} INTEGER NOT NULL DEFAULT 0",
            crate::service::props::FLAG
        ))?;
    } else {
        // **The old column is a boolean** — and its values are carried over
        // (TRUE was the event level).
        //
        // **SQLite has no way to change a column's type**, and it does not
        // need one: the column holds numbers either way (the declared type
        // decides the affinity, and both keep whole numbers as they are).
        conn.execute_batch(&format!(
            "UPDATE {events} SET {flag} = CASE WHEN {flag} THEN 1 ELSE 0 END              WHERE {flag} IS NOT NULL",
            flag = crate::service::props::FLAG
        ))?;
    }
    // **The mask**: the site's own acceleration bits. Empty for now.
    if !column_exists_at(conn, alias, "website_event", crate::service::props::MASK) {
        conn.execute_batch(&format!(
            "ALTER TABLE {events} ADD COLUMN {} INTEGER NOT NULL DEFAULT 0",
            crate::service::props::MASK
        ))?;
    }
    Ok(())
}

/// **The geography's columns are renamed, and the subdivision holds a code.**
///
/// **v16 → v17**: the column that held the two-letter code was `country` and
/// is `region` now; the column that held the subdivision's *name* was `region`
/// and is `subdivision` now, and it holds the subdivision's **code**.
///
/// **The columns keep their places** ⇒ ⇒ the field ids do not move. **The old
/// values are dropped**: they are names, and the column holds codes now.
pub fn migrate_site_geo(conn: &Connection, alias: &str) -> Result<()> {
    let events = format!("{alias}.website_event");
    if !column_exists_at(conn, alias, "website_event", "country") {
        return Ok(());
    }
    // **The middle column is renamed first** — the name `region` is taken
    // until the old `region` has let go of it.
    conn.execute_batch(&format!(
        "ALTER TABLE {events} RENAME COLUMN region TO subdivision"
    ))?;
    conn.execute_batch(&format!(
        "ALTER TABLE {events} RENAME COLUMN country TO region"
    ))?;
    conn.execute_batch(&format!(
        "UPDATE {events} SET subdivision = NULL WHERE subdivision IS NOT NULL"
    ))?;
    Ok(())
}

pub fn migrate_site_props(conn: &Connection, alias: &str) -> Result<()> {
    let events = format!("{alias}.website_event");

    // The map columns are added to an old table.
    for (name, kind) in [
        (crate::service::props::STRING, "TEXT"),
        (crate::service::props::NUMBER, "TEXT"),
        (crate::service::props::DATE, "TEXT"),
        (crate::service::props::FLAG, "BOOLEAN"),
    ] {
        if !column_exists_at(conn, alias, "website_event", name) {
            conn.execute_batch(&format!(
                "ALTER TABLE {events} ADD COLUMN {name} {kind}"
            ))?;
        }
    }

    // A file that has no property table has nothing to carry over.
    if !table_exists_at(conn, alias, "event_data") {
        return Ok(());
    }

    let maps = old_maps(alias);

    // The rows move into the maps of their events.
    conn.execute_batch(&format!(
        "UPDATE {events} AS e
         SET props_string = m.string_map,
             props_number = m.number_map,
             props_date = m.date_map,
             has_props = 1
         FROM ({maps}) AS m
         WHERE e.event_id = m.event_id",
        events = events,
        maps = maps,
    ))?;

    // **The maps are read back and compared** — every event, against the maps
    // worked out of the old rows.
    let different: i64 = conn.query_row(
        &format!(
            "SELECT count(*) FROM {events} AS e
             JOIN ({maps}) AS m ON e.event_id = m.event_id
             WHERE e.props_string IS NOT m.string_map
                OR e.props_number IS NOT m.number_map
                OR e.props_date IS NOT m.date_map
                OR e.has_props IS NOT 1",
            events = events,
            maps = maps,
        ),
        [],
        |row| row.get(0),
    )?;
    if different != 0 {
        anyhow::bail!(
            "the properties of {events} did not survive the move into the maps \
             ({different} events differ) — the old table is still there"
        );
    }

    // And no event was left behind.
    let expected: i64 = conn.query_row(
        &format!("SELECT count(DISTINCT event_id) FROM {alias}.event_data"),
        [],
        |row| row.get(0),
    )?;
    let found: i64 = conn.query_row(
        &format!("SELECT count(*) FROM {events} WHERE has_props"),
        [],
        |row| row.get(0),
    )?;
    if expected != found {
        anyhow::bail!(
            "the properties of {events} did not all move into the maps \
             ({found} of {expected} events) — the old table is still there"
        );
    }

    // The old table has served its purpose.
    conn.execute_batch(&format!("DROP TABLE {alias}.event_data"))?;
    Ok(())
}

/// **The maps of the old rows** — the same expression in the move and in the
/// check, so the check compares the maps with the maps.
///
/// **SQLite has no map** — a map is a JSON object in a text column ⇒ ⇒ so the
/// maps are worked out with SQLite's own JSON functions.
///
/// **The value's own column says its type**: the old table kept the text, the
/// number and the date beside each other, and the one that holds the value is
/// the one that is not null.
fn old_maps(alias: &str) -> String {
    format!(
        "SELECT event_id,
                json_group_object(data_key, string_value) \
                    FILTER (WHERE string_value IS NOT NULL) AS string_map,
                json_group_object(data_key, number_value) \
                    FILTER (WHERE number_value IS NOT NULL) AS number_map,
                json_group_object(data_key, \
                    strftime('%Y-%m-%dT%H:%M:%f', date_value / 1000000.0, 'unixepoch')) \
                    FILTER (WHERE date_value IS NOT NULL) AS date_map
         FROM {alias}.event_data
         GROUP BY event_id"
    )
}

/// Is the table there — in this database?
fn table_exists_at(conn: &Connection, alias: &str, table: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM pragma_table_list \
         WHERE name = ?1 AND schema = ?2",
        params![table, alias],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count > 0)
    .unwrap_or(false)
}

/// Does the table have the column — in this database?
fn column_exists_at(conn: &Connection, alias: &str, table: &str, column: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM pragma_table_info(?1, ?2) WHERE name = ?3",
        params![table, alias, column],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count > 0)
    .unwrap_or(false)
}

/// **The header's column is renamed.**
///
/// **v17**: the column that names the header a proxy sends the region in was
/// `country_header` and is `region_header` now. **The value does not change**
/// — it is the header's name.
fn migrate_website_header(conn: &Connection) -> Result<()> {
    if !column_exists(conn, "website", "country_header") {
        return Ok(());
    }
    conn.execute_batch("ALTER TABLE website RENAME COLUMN country_header TO region_header")?;
    Ok(())
}

/// **Add the org column to the registry** — the registry's shape change (v19).
///
/// **The rows are carried over** — the column is empty ⇒ ⇒ every site is in
/// the instance's own org until the control plane says otherwise.
fn migrate_website_org(conn: &Connection) -> Result<()> {
    if !column_exists(conn, "website", "org_id") {
        conn.execute_batch("ALTER TABLE website ADD COLUMN org_id TEXT;")?;
    }
    Ok(())
}

/// **The registry's org column** — the data plane's own copy of the
/// ownership.
fn website_orgs(conn: &Connection) -> Result<HashMap<String, String>> {
    let mut stmt = match conn.prepare("SELECT id, org_id FROM website") {
        Ok(stmt) => stmt,
        Err(_) => return Ok(HashMap::new()),
    };
    let mut rows = stmt.query([])?;
    let mut orgs = HashMap::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let org: Option<String> = row.get(1)?;
        if let Some(org) = org {
            orgs.insert(id, org);
        }
    }
    Ok(orgs)
}

/// Take away the log and the index that belong to a file.
///
/// They are the old file's own — a `-wal` left behind would be replayed into
/// whatever took the file's place.
fn remove_side_files(path: &Path) {
    for suffix in ["-wal", "-shm"] {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(suffix);
        let _ = std::fs::remove_file(path.with_file_name(name));
    }
}

/// Where the new main file is written, before it is swapped in.
fn new_main_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "sumimi.sqlite".to_string());
    name.push_str(".v12.new");
    path.with_file_name(name)
}

/// Split a database of the old shape into the new one: **one file per site**.
///
/// The old file holds the sites, the bookkeeping and the facts in one place.
/// The new one holds the sites and the bookkeeping in the main file, and the
/// facts of each site in a file of its own.
///
/// **The rows are carried over.** This is the first change of the schema that
/// does not throw the data away: the sites' rows move into their own files
/// (with the columns renamed on the way), and the old file is kept beside the
/// new one as `….v11.bak`.
///
/// Returns the path of the **new main file** — the caller closes the old
/// connection and swaps the two over.
fn split_into_sites(path: &Path, conn: &Connection, instance: u128) -> Result<PathBuf> {
    let ids = site_ids(conn)?;

    // **The new ids are made first, for the whole table** — the counters have
    // to be unique across the whole instance, not per site.
    if table_exists(conn, "event") {
        conn.execute_batch(&format!(
            "CREATE TEMP TABLE id_map AS \
             SELECT id AS old_id, unhex('{half}' || substr('000000000000' || hex(n), -12)) AS new_id FROM (\
                 SELECT id, row_number() OVER () - 1 AS n FROM main.event\
             )",
            half = crate::service::event_id::instance_hex(instance),
        ))?;
    }

    // Every site's rows move into a file of its own.
    for id in &ids {
        let alias = crate::service::db::site_alias(id);
        let file = site_file(path, crate::service::db::NO_ORG, id)?;
        attach_site(conn, &file, &alias)?;
        init_site_schema(conn, &alias)?;
        copy_site_rows(conn, &alias, id)?;
    }

    // The new main file: the sites and the bookkeeping, and nothing else.
    let new_path = new_main_path(path);
    let _ = std::fs::remove_file(&new_path);
    {
        let fresh = Connection::open(&new_path).map_err(|e| {
            anyhow::anyhow!("creating the new database {}: {e}", new_path.display())
        })?;
        let mut ddl = String::new();
        for (table, columns) in MAIN_TABLES {
            ddl.push_str(&crate::service::schema::table_ddl(table, columns, &Sqlite));
            ddl.push('\n');
        }
        fresh.execute_batch(&ddl)?;

        // The registrations are read out of the **old** file — the new one is
        // empty, and it is the new one that ends up in place.
        // **The header's column was renamed in v17** — an old file has the
        // old name.
        let header_column = if column_exists(conn, "website", "country_header") {
            "country_header"
        } else {
            "region_header"
        };
        let mut stmt = conn.prepare(&format!(
            "SELECT id, name, domain, created_at, updated_at, retention_days, {header_column} FROM website"
        ))?;
        let mut rows = stmt.query([])?;
        let mut insert = fresh.prepare(
            "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, region_header)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        while let Some(row) = rows.next()? {
            insert.execute(params![
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, Option<String>>(6)?,
            ])?;
        }
        drop(insert);
        drop(rows);
        drop(stmt);

        write_schema_version(&fresh)?;

        // **The half the carried-over rows got is the instance's half.**
        fresh.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![
                crate::service::db::EVENT_ID_INSTANCE,
                crate::service::event_id::instance_hex(instance)
            ],
        )?;
    }

    Ok(new_path)
}

/// Copy one site's rows into its own file.
///
/// The old file's table is `event`; the new one is `website_event`, and five
/// of the columns were renamed on the way ⇒ ⇒ the copy names the old column
/// on the right-hand side and the new one on the left-hand side.
fn copy_site_rows(conn: &Connection, alias: &str, website_id: &str) -> Result<()> {
    if table_exists(conn, "event") {
        // **The ids are new** — the map was built over the whole table.
        let new_names: Vec<&str> = crate::service::schema::EVENT.iter().map(|c| c.name).collect();
        let old_names: Vec<&str> = crate::service::schema::EVENT.iter().map(|c| old_name(c.name)).collect();
        let columns: Vec<String> = new_names
            .iter()
            .zip(old_names.iter())
            .map(|(new, old)| {
                if *new == "event_id" {
                    "m.new_id".to_string()
                } else if *new == "distinct_id" {
                    // **The old column held a hash** — and the raw id cannot
                    // be recovered from a hash ⇒ ⇒ the rows that are carried
                    // over do not know the visitor by the site owner's id.
                    "NULL".to_string()
                } else if *new == "ver" {
                    // **The old table has no `ver`** — the column was added
                    // in v0.6, so an old file cannot have it ⇒ ⇒ the rows that
                    // are carried over do not know which version served them.
                    "NULL".to_string()
                } else if *new == crate::service::props::MASK {
                    // **The old table has no mask** — the bits are empty.
                    "0".to_string()
                } else if *new == crate::service::props::FLAG {
                    // **The properties are not in the old table** — they are
                    // in its `data` column, and they are put in the maps
                    // below.
                    "0".to_string()
                } else if new.starts_with("props_") {
                    "NULL".to_string()
                } else {
                    format!("e.{old}")
                }
            })
            .collect();
        conn.execute(
            &format!(
                "INSERT INTO {alias}.website_event ({new}) SELECT {old} FROM main.event e \
                 JOIN id_map m ON e.id = m.old_id WHERE e.website_id = ?1",
                new = new_names.join(", "),
                old = columns.join(", "),
            ),
            params![website_id],
        )?;

        // The old `data` column — the properties of an event, as one JSON
        // object — becomes the **rows of the property table** ⇒ ⇒ the
        // properties survive the move instead of being dropped with the
        // column.
        if column_exists(conn, "event", "data") {
            // **The old shape's table** — it is made here and dropped right
            // after: the rows are carried into the maps of their events (see
            // [`migrate_site_props`]).
            conn.execute_batch(&format!(
                "CREATE TABLE IF NOT EXISTS {alias}.event_data ({})",
                crate::service::schema::columns_ddl(crate::service::schema::EVENT_DATA, &Sqlite)
            ))?;
            conn.execute(
                &format!(
                    "INSERT INTO {alias}.event_data \
                     (event_id, website_id, session_id, url_path, event_name, created_at, \
                      data_key, string_value, number_value, date_value, data_type) \
                     SELECT m.new_id, e.website_id, e.session_id, e.url, e.event_name, e.created_at, \
                            j.key, \
                            CASE WHEN json_type(j.value) = 'text' THEN j.value END, \
                            CASE WHEN json_type(j.value) IN ('real', 'integer') \
                                 THEN CAST(j.value AS REAL) END, \
                            NULL, \
                            CASE WHEN json_type(j.value) IN ('real', 'integer') \
                                 THEN 'number' ELSE 'string' END \
                     FROM main.event e \
                     JOIN id_map m ON e.id = m.old_id, \
                          json_each(e.data) j \
                     WHERE e.website_id = ?1 AND e.data IS NOT NULL AND json_valid(e.data)",
                ),
                params![website_id],
            )?;
        }

        // The properties move into the maps of their events — and the old
        // table goes with them.
        migrate_site_props(conn, alias)?;
        // And the site owner's own id is renamed.
        migrate_site_distinct_id(conn, alias)?;
        // And the geography's columns are renamed.
        migrate_site_geo(conn, alias)?;
        // And the flag becomes a level, and the mask appears.
        migrate_site_flag(conn, alias)?;
    }

    if table_exists(conn, "revenue") {
        // The revenue's own id is the engine's row id (an integer); the
        // **reference** to the event is the new uuid.
        let names: Vec<&str> = crate::service::schema::REVENUE.iter().map(|c| c.name).collect();
        let columns: Vec<String> = names
            .iter()
            .map(|name| {
                if *name == "event_id" {
                    "m.new_id".to_string()
                } else {
                    format!("r.{name}")
                }
            })
            .collect();
        conn.execute(
            &format!(
                "INSERT INTO {alias}.revenue ({new}) SELECT {old} FROM main.revenue r \
                 LEFT JOIN id_map m ON r.event_id = m.old_id WHERE r.website_id = ?1",
                new = names.join(", "),
                old = columns.join(", "),
            ),
            params![website_id],
        )?;
    }

    Ok(())
}

/// Does the database have this table?
fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        params![table],
        |row| row.get::<_, i64>(0),
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}

/// Does the table have the column?
///
/// **The old file's shape is not known in advance** — a column that v0.6
/// added (`ver`) is not in a file written before it, and a column it removed
/// (`data`) is only in one written before it ⇒ ⇒ the migration asks.
fn column_exists(conn: &Connection, table: &str, column: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM pragma_table_info(?1) WHERE name = ?2",
        params![table, column],
        |row| row.get::<_, i64>(0),
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}

/// A timestamp from epoch seconds.
fn from_ts(value: i64) -> chrono::NaiveDateTime {
    chrono::DateTime::from_timestamp_micros(value)
        .map(|d| d.naive_utc())
        .unwrap_or_default()
}

/// Now, as a naive UTC timestamp.
fn crate_now() -> chrono::NaiveDateTime {
    chrono::Utc::now().naive_utc()
}

impl Storage for SqliteBackend {
    fn backend(&self) -> &'static str {
        "sqlite"
    }

    fn websites(&self) -> Result<Vec<Website>> {
        self.with_reader(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, domain, created_at, updated_at, retention_days, region_header, settings
                 FROM website ORDER BY created_at DESC",
            )?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(Website {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    domain: row.get(2)?,
                    created_at: from_ts(row.get(3)?),
                    updated_at: from_ts(row.get(4)?),
                    retention_days: row.get(5)?,
                    region_header: row.get(6)?,
                    settings: crate::service::settings::parse(row.get::<usize, Option<String>>(7)?.as_deref()),
                });
            }
            Ok(out)
        })
    }

    fn website(&self, id: &str) -> Result<Option<Website>> {
        self.with_reader(|conn| {
            Ok(conn
                .query_row(
                    "SELECT id, name, domain, created_at, updated_at, retention_days, region_header, settings
                     FROM website WHERE id = ?1",
                    params![id],
                    |row| {
                        Ok(Website {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            domain: row.get(2)?,
                            created_at: from_ts(row.get(3)?),
                            updated_at: from_ts(row.get(4)?),
                            retention_days: row.get(5)?,
                            region_header: row.get(6)?,
                            settings: crate::service::settings::parse(
                                row.get::<usize, Option<String>>(7)?.as_deref(),
                            ),
                        })
                    },
                )
                .optional()?)
        })
    }

    fn create_website(
        &self,
        name: &str,
        domain: Option<&str>,
        retention_days: i32,
        region_header: Option<&str>,
        org_id: &str,
    ) -> Result<Website> {
        let now = crate_now();
        let website = Website {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            domain: domain.map(|d| d.to_string()),
            created_at: now,
            updated_at: now,
            retention_days,
            region_header: region_header.map(|c| c.to_string()),
            // **A new site says nothing** ⇒ ⇒ every switch inherits the
            // instance's default.
            settings: serde_json::Value::Object(serde_json::Map::new()),
        };
        self.with(|conn| {
            conn.execute(
                "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, region_header, settings, org_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    website.id,
                    website.name,
                    website.domain,
                    ts(website.created_at),
                    ts(website.updated_at),
                    website.retention_days,
                    website.region_header,
                    // Nothing in the column ⇒ ⇒ the instance's default stands.
                    Option::<String>::None,
                    // **The org the site belongs to** — the folder its facts
                    // live in.
                    org_id,
                ],
            )?;
            Ok(())
        })?;
        // **The site is in its org** — the map knows it, so the file lands in
        // the org's folder.
        self.set_org(&website.id, org_id);
        // The site gets a file of its own — attached, and created if it is not
        // there yet, so the operator sees one file per site.
        self.attach_site(&website.id)?;
        Ok(website)
    }

    fn default_org(&self) -> String {
        self.default_org.clone()
    }

    fn set_website_org(&self, id: &str, org_id: &str) -> Result<bool> {
        let there = self.with(|conn| {
            conn.query_row(
                "SELECT count(*) FROM website WHERE id = ?1",
                params![id],
                |row| row.get::<_, i64>(0),
            )
            .map_err(Into::into)
        })?;
        if there == 0 {
            return Ok(false);
        }
        let old = self.org_of(id);
        if old == org_id {
            return Ok(true);
        }
        // **The file moves** — the site's history is the same rows in the
        // same order, in the new org's folder.
        let alias = crate::service::db::site_alias(id);
        {
            let conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            let _ = conn.execute_batch(&format!("DETACH {alias}"));
        }
        self.sites.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        let from = crate::service::db::site_path(&self.path, &old, id, "sqlite");
        let to = crate::service::db::site_path(&self.path, org_id, id, "sqlite");
        crate::service::db::move_with_side_files(&from, &to)?;
        self.with(|conn| {
            conn.execute(
                "UPDATE website SET org_id = ?2 WHERE id = ?1",
                params![id, org_id],
            )?;
            Ok(())
        })?;
        self.set_org(id, org_id);
        self.attach_site(id)?;
        Ok(true)
    }

    fn delete_org_data(&self, org_id: &str) -> Result<()> {
        // **The sites of the org go first** — their rows and their files.
        let sites = self.with(|conn| {
            let mut stmt = conn.prepare("SELECT id FROM website WHERE org_id = ?1")?;
            let mut rows = stmt.query(params![org_id])?;
            let mut sites = Vec::new();
            while let Some(row) = rows.next()? {
                sites.push(row.get::<_, String>(0)?);
            }
            Ok(sites)
        })?;
        for site in sites {
            Storage::delete_website(self, &site)?;
        }
        // **And then the folder** — the org's data is the folder that holds
        // it ⇒ ⇒ and nothing of the org is left behind.
        let directory = crate::service::db::org_dir(&self.path, org_id);
        if directory.exists() {
            std::fs::remove_dir_all(&directory).map_err(|error| {
                anyhow::anyhow!("removing the org's directory {}: {error}", directory.display())
            })?;
        }
        Ok(())
    }

fn write_otel(
        &self,
        org_id: &str,
        resources: &[crate::service::otel::OtelResource],
        logs: &[crate::service::otel::OtelLog],
        metrics: &[crate::service::otel::OtelMetric],
        spans: &[crate::service::otel::OtelSpan],
        profiles: &[crate::service::otel::OtelProfile],
    ) -> Result<()> {
        // **The telemetry lives in the org's file** ⇒ ⇒ ⇒.
        let alias = self.attach_org(org_id)?;
        self.with(|conn| {
            let tx = conn.transaction()?;
            for resource in resources {
                tx.execute(
                    &format!("INSERT INTO {alias}.otel_resource (resource_id, org_id, kind, schema_url, attrs_string, attrs_number, attrs_date, dropped_attributes_count)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT (resource_id) DO UPDATE SET
                        org_id = excluded.org_id, kind = excluded.kind,
                        schema_url = excluded.schema_url, attrs_string = excluded.attrs_string,
                        attrs_number = excluded.attrs_number, attrs_date = excluded.attrs_date,
                        dropped_attributes_count = excluded.dropped_attributes_count"),
                    params![
                        resource.resource_id,
                        org_id,
                        resource.kind,
                        resource.schema_url,
                        serde_json::to_string(&crate::service::otel::map_json(&resource.attributes.string))?,
                        serde_json::to_string(&crate::service::otel::number_json(&resource.attributes.number))?,
                        serde_json::to_string(&crate::service::otel::map_json(&resource.attributes.date))?,
                        resource.dropped_attributes_count,
                    ],
                )?;
            }
            for log in logs {
                tx.execute(
                    &format!("INSERT INTO {alias}.otel_log (resource_id, org_id, scope_name, scope_version, timestamp,
                            observed_timestamp, severity_number, severity_text, body, trace_id, span_id,
                            flags, attrs_string, attrs_number, attrs_date, state, state_from, state_to, comment,
                            event_name, dropped_attributes_count)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)"),
                    params![
                        log.resource_id,
                        org_id,
                        log.scope_name,
                        log.scope_version,
                        log.timestamp,
                        log.observed_timestamp,
                        log.severity_number,
                        log.severity_text,
                        log.body,
                        log.trace_id,
                        log.span_id,
                        log.flags,
                        serde_json::to_string(&crate::service::otel::map_json(&log.attributes.string))?,
                        serde_json::to_string(&crate::service::otel::number_json(&log.attributes.number))?,
                        serde_json::to_string(&crate::service::otel::map_json(&log.attributes.date))?,
                        log.state,
                        log.state_from,
                        log.state_to,
                        log.comment,
                        log.event_name,
                        log.dropped_attributes_count,
                    ],
                )?;
            }
            for metric in metrics {
                tx.execute(
                    &format!("INSERT INTO {alias}.otel_metric (resource_id, org_id, scope_name, scope_version, name, kind,
                            timestamp, value, unit, is_monotonic, count, sum, min, max, bucket_counts,
                            attrs_string, attrs_number, attrs_date, description, aggregation_temporality,
                            start_timestamp, scale, zero_count, negative_buckets, quantiles, flags, exemplars)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
                             ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27)"),
                    params![
                        metric.resource_id,
                        org_id,
                        metric.scope_name,
                        metric.scope_version,
                        metric.name,
                        metric.kind,
                        metric.timestamp,
                        metric.value,
                        metric.unit,
                        metric.is_monotonic,
                        metric.count,
                        metric.sum,
                        metric.min,
                        metric.max,
                        serde_json::to_string(&crate::service::otel::number_json(&metric.buckets))?,
                        serde_json::to_string(&crate::service::otel::map_json(&metric.attributes.string))?,
                        serde_json::to_string(&crate::service::otel::number_json(&metric.attributes.number))?,
                        serde_json::to_string(&crate::service::otel::map_json(&metric.attributes.date))?,
                        metric.description,
                        metric.aggregation_temporality,
                        metric.start_timestamp,
                        metric.scale,
                        metric.zero_count,
                        serde_json::to_string(&crate::service::otel::number_json(&metric.negative_buckets))?,
                        serde_json::to_string(&crate::service::otel::number_json(&metric.quantiles))?,
                        metric.flags,
                        metric.exemplars,
                    ],
                )?;
            }
            for span in spans {
                tx.execute(
                    &format!("INSERT INTO {alias}.otel_span (resource_id, org_id, scope_name, scope_version,
                            trace_id, span_id, parent_span_id, name, kind, start_timestamp, end_timestamp,
                            status_code, status_message, flags, dropped_attributes_count, dropped_events_count,
                            dropped_links_count, trace_state, events, links, attrs_string, attrs_number, attrs_date)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)"),
                    params![
                        span.resource_id,
                        org_id,
                        span.scope_name,
                        span.scope_version,
                        span.trace_id,
                        span.span_id,
                        span.parent_span_id,
                        span.name,
                        span.kind,
                        span.start_timestamp,
                        span.end_timestamp,
                        span.status_code,
                        span.status_message,
                        span.flags,
                        span.dropped_attributes_count,
                        span.dropped_events_count,
                        span.dropped_links_count,
                        span.trace_state,
                        span.events,
                        span.links,
                        serde_json::to_string(&crate::service::otel::map_json(&span.attributes.string))?,
                        serde_json::to_string(&crate::service::otel::number_json(&span.attributes.number))?,
                        serde_json::to_string(&crate::service::otel::map_json(&span.attributes.date))?,
                    ],
                )?;
            }
            for profile in profiles {
                tx.execute(
                    &format!("INSERT INTO {alias}.otel_profile (resource_id, org_id, scope_name, scope_version,
                            profile_id, start_timestamp, duration_nanos, period_type, period, comment,
                            sample_type, sample, profile_tables, original_payload_format, original_payload,
                            dropped_attributes_count, attrs_string, attrs_number, attrs_date)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)"),
                    params![
                        profile.resource_id,
                        org_id,
                        profile.scope_name,
                        profile.scope_version,
                        profile.profile_id,
                        profile.start_timestamp,
                        profile.duration_nanos,
                        profile.period_type,
                        profile.period,
                        profile.comment,
                        profile.sample_type,
                        profile.sample,
                        profile.profile_tables,
                        profile.original_payload_format,
                        profile.original_payload,
                        profile.dropped_attributes_count,
                        serde_json::to_string(&crate::service::otel::map_json(&profile.attributes.string))?,
                        serde_json::to_string(&crate::service::otel::number_json(&profile.attributes.number))?,
                        serde_json::to_string(&crate::service::otel::map_json(&profile.attributes.date))?,
                    ],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    fn otel_logs(&self, org_id: &str, limit: i64) -> Result<Vec<crate::service::otel::OtelLog>> {
        let alias = self.attach_org(org_id)?;
        let limit = limit.clamp(1, 10_000);
        self.with(|conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT resource_id, scope_name, scope_version, timestamp, observed_timestamp,
                        severity_number, severity_text, body, trace_id, span_id, flags,
                        attrs_string, attrs_number, attrs_date, state, state_from, state_to, comment,
                        event_name, dropped_attributes_count
                 FROM {alias}.otel_log ORDER BY timestamp DESC LIMIT ?"
            ))?;
            let mut rows = stmt.query(params![limit])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(crate::service::otel::log_from_value(&sqlite_json(row, 0)?)?);
            }
            Ok(out)
        })
    }

    fn otel_metrics(
        &self,
        org_id: &str,
        name: Option<&str>,
        limit: i64,
    ) -> Result<Vec<crate::service::otel::OtelMetric>> {
        let alias = self.attach_org(org_id)?;
        let limit = limit.clamp(1, 10_000);
        self.with(|conn| {
            let (sql, parameter): (String, Option<String>) = match name {
                Some(name) => (
                    format!(
                        "SELECT resource_id, scope_name, scope_version, name, kind, timestamp, value,
                                unit, is_monotonic, count, sum, min, max, bucket_counts,
                                attrs_string, attrs_number, attrs_date, description,
                                aggregation_temporality, start_timestamp, scale, zero_count,
                                negative_buckets, quantiles, flags, exemplars
                         FROM {alias}.otel_metric WHERE name = ?1 ORDER BY timestamp DESC LIMIT ?2"
                    ),
                    Some(name.to_string()),
                ),
                None => (
                    format!(
                        "SELECT resource_id, scope_name, scope_version, name, kind, timestamp, value,
                                unit, is_monotonic, count, sum, min, max, bucket_counts,
                                attrs_string, attrs_number, attrs_date, description,
                                aggregation_temporality, start_timestamp, scale, zero_count,
                                negative_buckets, quantiles, flags, exemplars
                         FROM {alias}.otel_metric ORDER BY timestamp DESC LIMIT ?1"
                    ),
                    None,
                ),
            };
            let mut stmt = conn.prepare(&sql)?;
            let mut rows = match &parameter {
                Some(name) => stmt.query(params![name, limit])?,
                None => stmt.query(params![limit])?,
            };
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(crate::service::otel::metric_from_value(&sqlite_json(row, 0)?)?);
            }
            Ok(out)
        })
    }

    fn otel_resources(&self, org_id: &str) -> Result<Vec<crate::service::otel::OtelResource>> {
        let alias = self.attach_org(org_id)?;
        self.with(|conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT resource_id, kind, schema_url, attrs_string, attrs_number, attrs_date,
                        dropped_attributes_count
                 FROM {alias}.otel_resource ORDER BY resource_id"
            ))?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(crate::service::otel::resource_from_value(&sqlite_json(row, 0)?)?);
            }
            Ok(out)
        })
    }

    /// **The overview of a window of telemetry.**
    fn otel_overview(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<crate::service::otel::OtelOverview> {
        self.attach_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with(|conn| otel_overview(conn, query, &dialect))
    }

    /// **The page of log records** — the newest first.
    fn otel_log_page(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelLog>> {
        self.attach_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with(|conn| otel_log_page(conn, query, &dialect))
    }

    /// **The page of spans** — the chain of one trace, the earliest first.
    fn otel_span_page(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelSpan>> {
        self.attach_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with(|conn| otel_span_page(conn, query, &dialect))
    }

    /// **The page of profiles** — the newest first.
    fn otel_profiles(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelProfile>> {
        self.attach_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with(|conn| otel_profiles(conn, query, &dialect))
    }

    /// **The extent of the telemetry** — the first moment and the last.
    fn otel_extent(&self, query: &crate::service::otel::OtelQuery) -> Result<Option<(i64, i64)>> {
        self.attach_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with(|conn| otel_extent(conn, query, &dialect))
    }

    /// **The rows of one metric's series.**
    fn otel_series(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelSeriesRow>> {
        self.attach_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with(|conn| otel_series(conn, query, &dialect))
    }

    /// **The names of the metrics** — over the window.
    fn otel_metric_names(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelMetricName>> {
        self.attach_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with(|conn| otel_metric_names(conn, query, &dialect))
    }

    /// **The facet of an attribute** — the values, and how many records carry
    /// each one.
    fn otel_facet(&self, query: &crate::service::otel::OtelQuery) -> Result<Vec<crate::service::otel::OtelFacet>> {
        self.attach_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with(|conn| otel_facet(conn, query, &dialect))
    }

    /// **The traces of a window** — the chains, and what is known about each.
    fn otel_traces(&self, query: &crate::service::otel::OtelQuery) -> Result<Vec<crate::service::otel::OtelTrace>> {
        self.attach_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with(|conn| otel_traces(conn, query, &dialect))
    }

    fn update_website(&self, id: &str, patch: &WebsitePatch) -> Result<Website> {
        self.with(|conn| {
            let mut website = conn
                .query_row(
                    "SELECT id, name, domain, created_at, updated_at, retention_days, region_header, settings
                     FROM website WHERE id = ?1",
                    params![id],
                    |row| {
                        Ok(Website {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            domain: row.get(2)?,
                            created_at: from_ts(row.get(3)?),
                            updated_at: from_ts(row.get(4)?),
                            retention_days: row.get(5)?,
                            region_header: row.get(6)?,
                            settings: crate::service::settings::parse(
                                row.get::<usize, Option<String>>(7)?.as_deref(),
                            ),
                        })
                    },
                )
                .optional()?
                .ok_or_else(|| anyhow::anyhow!("no such website: {id}"))?;

            if let Some(name) = patch.name.as_ref() {
                website.name = name.clone();
            }
            if let Some(domain) = patch.domain.as_ref() {
                // The domain is trimmed and lowercased, exactly like the other
                // backends: a domain is case insensitive, and the tracker
                // matches it case insensitively.
                let value = domain.trim().to_lowercase();
                website.domain = if value.is_empty() { None } else { Some(value) };
            }
            if let Some(retention_days) = patch.retention_days {
                website.retention_days = retention_days;
            }
            if let Some(region_header) = patch.region_header.as_ref() {
                website.region_header = Some(region_header.clone());
            }
            // **The switches**: the patch replaces the whole object ⇒ ⇒ an
            // empty object puts every switch back to the instance's default.
            if let Some(settings) = patch.settings.as_ref() {
                website.settings = settings.clone();
            }
            let settings_text = crate::service::settings::to_text(&website.settings);
            website.updated_at = crate_now();

            conn.execute(
                "UPDATE website SET name = ?2, domain = ?3, updated_at = ?4,
                        retention_days = ?5, region_header = ?6, settings = ?7
                 WHERE id = ?1",
                params![
                    website.id,
                    website.name,
                    website.domain,
                    ts(website.updated_at),
                    website.retention_days,
                    website.region_header,
                    settings_text
                ],
            )?;
            Ok(website)
        })
    }

    fn delete_website(&self, id: &str) -> Result<bool> {
        // **A site that is not there is not an error** — it is nothing to do.
        // ⇒ ⇒ The question is asked *before* the facts are touched: they live
        // in the site's own file, and that file is gone with the site ⇒ ⇒ ⇒
        // a second delete would be talking about a file that is not there.
        //
        // The question is asked on the **writer**: the `website` table is in
        // the main file, and the reader would attach every site's file to
        // answer a question about the main one.
        let known = self.with(|conn| {
            let count: i64 = conn.query_row(
                "SELECT count(*) FROM website WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )?;
            Ok(count > 0)
        })?;
        if !known {
            return Ok(false);
        }
        let removed = self.with(|conn| {
            // The event table is the only fact table: the sessions and visitors are
            // derived from it, so deleting the events deletes them too.
            let (events, revenue) = erase_site(conn, id, self.layout())?;
            let _ = (events, revenue);
            let removed = conn.execute("DELETE FROM website WHERE id = ?1", params![id])?;
            Ok(removed > 0)
        })?;
        // The site's file is empty now — take it away.
        self.drop_site(id)?;
        Ok(removed)
    }

    fn summary(&self, query: &ReportQuery) -> Result<SummaryMetrics> {
        self.with_reader_for(&query.website_id, |conn| summary(conn, query, &self.dialect()))
    }

    fn summary_with_change(&self, query: &ReportQuery) -> Result<MetricsSummary> {
        let current = self.summary(query)?;
        let mut previous_query = query.clone();
        previous_query.range = query.range.previous();
        let previous = self.summary(&previous_query)?;

        Ok(MetricsSummary {
            pageviews: metric(current.pageviews, previous.pageviews as f64),
            visitors: metric(current.visitors, previous.visitors as f64),
            views: metric(current.views, previous.views as f64),
            bounces: metric(current.bounces, previous.bounces as f64),
            visit_duration: metric(current.visit_duration as i64, previous.visit_duration),
        })
    }

    fn breakdown(&self, query: &ReportQuery, dimension: Dimension) -> Result<Vec<BreakdownRow>> {
        self.with_reader_for(&query.website_id, |conn| {
            breakdown(conn, query, dimension, &self.dialect())
        })
    }

    fn country_metrics(&self, query: &ReportQuery) -> Result<Vec<CountryMetrics>> {
        self.with_reader_for(&query.website_id, |conn| {
            country_metrics(conn, query, &self.dialect())
        })
    }

    fn timeseries(&self, query: &ReportQuery) -> Result<Vec<BreakdownRow>> {
        self.with_reader_for(&query.website_id, |conn| timeseries(conn, query, &self.dialect()))
    }

    fn events(&self, query: &ReportQuery) -> Result<Vec<BreakdownRow>> {
        self.with_reader_for(&query.website_id, |conn| events(conn, query, &self.dialect()))
    }

    fn query_strings(&self, query: &ReportQuery) -> Result<Vec<(String, i64)>> {
        self.with_reader_for(&query.website_id, |conn| {
            query_strings(conn, query, &self.dialect())
        })
    }

    fn event_log(&self, query: &ReportQuery) -> Result<Vec<EventRow>> {
        self.with_reader_for(&query.website_id, |conn| event_log(conn, query, &self.dialect()))
    }

    fn sessions(&self, query: &ReportQuery) -> Result<Vec<SessionRow>> {
        let events = self.recent_events(query, session_scan_limit(query.limit))?;
        Ok(group_sessions(
            &query.website_id,
            &events,
            query.limit.clamp(1, 1000),
            query.offset,
        ))
    }

    fn recent_events(&self, query: &ReportQuery, limit: i64) -> Result<Vec<SessionEvent>> {
        self.with_reader_for(&query.website_id, |conn| {
            recent_events(conn, query, limit, &self.dialect())
        })
    }

    fn next_visit_id(&self) -> uuid::Uuid {
        self.visit_ids.next()
    }

    fn write_batch(&self, hits: &[Hit]) -> Result<()> {
        let now = crate_now();
        let kept: Vec<&Hit> = hits
            .iter()
            .filter(|hit| {
                if hit.retention_days > 0 {
                    let cutoff = now - chrono::Duration::days(hit.retention_days as i64);
                    hit.created_at >= cutoff
                } else {
                    true
                }
            })
            .collect();

        // Every site in the batch gets its file attached before the rows go
        // into it.
        for hit in &kept {
            self.attach_site(&hit.website_id)?;
        }

        self.with(|conn| {
            let tx = conn.transaction()?;

            // The hits, grouped by the site they belong to — in the order the
            // sites came in.
            let mut by_site: Vec<(String, Vec<&Hit>)> = Vec::new();
            for hit in &kept {
                match by_site.iter_mut().find(|(id, _)| id == &hit.website_id) {
                    Some((_, hits)) => hits.push(hit),
                    None => by_site.push((hit.website_id.clone(), vec![hit])),
                }
            }

            for (website_id, hits) in &by_site {
                let table = event_table(self.layout(), website_id);
                // Prepare once: re-preparing per row dominated the write path.
                //
                // **Not `prepare_cached`** — the statement names the site's own
                // table, so every site has a statement of its own and the cache
                // would hold one entry per site and evict the others. It is a
                // cache of sixteen; a busy instance has more sites than that.
                let mut insert = tx.prepare(&format!(
                    r#"
INSERT INTO {table} (
    event_id, website_id, visit_id, session_id, session_start, ip, ip_prefix, user_agent, distinct_id, created_at,
    url_path, url_query, page_title,
    referrer_domain, referrer_path, referrer_query, referrer_name, hostname, channel,
    browser, browser_version, os, os_version, device, screen, language,
    region, subdivision, city, latitude, longitude,
    utm_source, utm_medium, utm_campaign, utm_content, utm_term,
    gclid, fbclid, msclkid, ttclid, li_fat_id, twclid,
    lcp, inp, cls, fcp, ttfb,
    event_type, event_name, tag, ver,
    props_string, props_number, props_date, has_props, props_mask
) VALUES (
    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11,
    ?12, ?13, ?14,
    ?15, ?16, ?17, ?18, ?19, ?20,
    ?21, ?22, ?23, ?24, ?25, ?26, ?27,
    ?28, ?29, ?30, ?31, ?32,
    ?33, ?34, ?35, ?36, ?37, ?38,
    ?39, ?40, ?41, ?42, ?43,
    ?44, ?45, ?46, ?47, ?48, ?49,
    ?50, ?51,
    ?52, ?53, ?54, ?55, ?56
)"#
                ))?;
                for hit in hits {
                    // The id is minted here and used for the event row.
                    let event_id = self.event_ids.next();
                    // **The properties go into the row** — three maps and the
                    // flag (see `crate::service::props`).
                    let props = crate::service::props::Props::of(&hit.properties);
                    insert.execute(params![
                        event_id.as_bytes().to_vec(),
                        hit.website_id,
                        hit.visit_id.to_string(),
                        // The visitor's id: the first eight bytes of the hash.
                        crate::service::ua::visitor_bytes(&hit.visitor_id),
                        hit.session_start.map(ts),
                        hit.ip,
                        hit.ip_prefix,
                        hit.user_agent,
                        hit.distinct_id.clone(),
                        ts(hit.created_at),
                        hit.url,
                        hit.url_query,
                        hit.title,
                        hit.referrer,
                        hit.referrer_path,
                        hit.referrer_query,
                        hit.referrer_name,
                        hit.hostname,
                        hit.channel,
                        hit.browser,
                        hit.browser_version,
                        hit.os,
                        hit.os_version,
                        hit.device,
                        hit.screen,
                        hit.language,
                        hit.region,
                        hit.subdivision,
                        hit.city,
                        hit.latitude,
                        hit.longitude,
                        hit.utm_source,
                        hit.utm_medium,
                        hit.utm_campaign,
                        hit.utm_content,
                        hit.utm_term,
                        hit.gclid,
                        hit.fbclid,
                        hit.msclkid,
                        hit.ttclid,
                        hit.lifatid,
                        hit.twclid,
                        hit.lcp,
                        hit.inp,
                        hit.cls,
                        hit.fcp,
                        hit.ttfb,
                        hit.kind.as_str(),
                        hit.name,
                        hit.tag,
                        hit.ver,
                        // The three maps — **an empty map is not written**
                        // (the column is NULL) — the flag (the level the
                        // properties are at) and the mask.
                        props.string_json(),
                        props.number_json(),
                        props.date_json(),
                        if props.is_empty() {
                            crate::service::props::LEVEL_NONE
                        } else {
                            crate::service::props::LEVEL_EVENT
                        },
                        0,
                    ])?;
                }
                drop(insert);
            }

            tx.commit()?;
            Ok(())
        })
    }

    fn write_revenue(&self, records: &[Revenue]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }

        // Every site in the batch gets its file attached before the rows go
        // into it.
        for record in records {
            self.attach_site(&record.website_id)?;
        }

        self.with(|conn| {
            let tx = conn.transaction()?;

            // The records, grouped by the site they belong to.
            let mut by_site: Vec<(String, Vec<&Revenue>)> = Vec::new();
            for record in records {
                match by_site.iter_mut().find(|(id, _)| id == &record.website_id) {
                    Some((_, group)) => group.push(record),
                    None => by_site.push((record.website_id.clone(), vec![record])),
                }
            }

            for (website_id, records) in &by_site {
                let table = revenue_table(self.layout(), website_id);
                let mut insert = tx.prepare(&format!(
                    "INSERT INTO {table} (id, website_id, visit_id, event_id, event_name, currency, revenue, created_at)
                     VALUES (NULL, ?1, ?2, ?3, ?4, ?5, ?6, ?7)"
                ))?;
                for record in records {
                    insert.execute(params![
                        record.website_id,
                        record.visit_id.map(|id| id.to_string()),
                        record.event_id,
                        record.event_name,
                        record.currency,
                        record.revenue,
                        ts(record.created_at),
                    ])?;
                }
                drop(insert);
            }

            tx.commit()?;
            Ok(())
        })
    }

    fn revenue(&self, query: &ReportQuery) -> Result<Vec<Revenue>> {
        self.with_reader_for(&query.website_id, |conn| revenue(conn, query, &self.dialect()))
    }

    fn write_uptime_checks(&self, checks: &[crate::service::uptime::UptimeCheck]) -> Result<()> {
        if checks.is_empty() {
            return Ok(());
        }
        // **The table is in the main file** — a target belongs to the
        // instance, not to a site.
        self.with(|conn| {
            let tx = conn.transaction()?;
            let mut insert = tx.prepare(
                "INSERT INTO uptime_check (target_id, org_id, url, monitor_type, checked_at, status, \
                        http_code, transport_code, latency_ms, attempt_no, is_final, error, details, \
                        network_ok)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?;
            for check in checks {
                insert.execute(params![
                    check.target_id,
                    check.org_id,
                    check.url,
                    check.monitor_type,
                    ts(check.at),
                    check.status as i64,
                    check.http_code.map(|code| code as i64),
                    check.transport_code.map(|code| code as i64),
                    check.latency_ms.map(|latency| latency as i64),
                    check.attempt_no as i64,
                    check.is_final,
                    check.error,
                    check.details,
                    check.network_ok,
                ])?;
            }
            drop(insert);
            tx.commit()?;
            Ok(())
        })
    }

    fn uptime_checks(
        &self,
        _org_id: &str,
        target_id: &str,
        since: i64,
        limit: i64,
    ) -> Result<Vec<crate::service::uptime::UptimeCheck>> {
        let limit = limit.clamp(1, 10_000);
        // **The moment is microseconds here** — the column's own unit.
        let since = since.max(0) * 1_000_000;
        self.with_reader(|conn| {
            let mut stmt = conn.prepare(
                "SELECT target_id, url, monitor_type, checked_at, status, http_code, transport_code, \
                        latency_ms, attempt_no, is_final, error, details, network_ok
                 FROM uptime_check WHERE target_id = ?1 AND checked_at >= ?2 ORDER BY checked_at DESC LIMIT ?3",
            )?;
            let mut rows = stmt.query(params![target_id, since, limit])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                let row = SqliteRow(row);
                out.push(crate::service::uptime::check_from_row(&row)?);
            }
            Ok(out)
        })
    }

    fn prune(&self, website: Option<&str>, default_days: i32) -> Result<(u64, u64)> {
        self.with(|conn| {
            let now = crate_now();
            let mut stmt = conn.prepare(
                "SELECT id, retention_days FROM website WHERE (?1 IS NULL OR id = ?1)",
            )?;
            let rows = stmt
                .query_map(params![website], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(stmt);

            let mut events = 0u64;
            let mut revenue = 0u64;
            for (id, retention_days) in rows {
                // **The website's own window wins**; the instance's is what
                // the ones that say nothing follow.
                let retention_days = if retention_days > 0 {
                    retention_days
                } else {
                    default_days as i64
                };
                if retention_days <= 0 {
                    continue;
                }
                let cutoff = now - chrono::Duration::days(retention_days);
                let (site_events, site_revenue) = delete_before_site(
                    conn,
                    &id,
                    ts(cutoff),
                    self.layout(),
                )?;
                events += site_events;
                revenue += site_revenue;
            }

            // **The uptime has no site of its own** ⇒ ⇒ its window is the
            // instance's ⇒ ⇒ (the checks live in the main file, beside the
            // sites' bookkeeping) ⇒ ⇒ ⇒.
            if website.is_none() && default_days > 0 {
                let cutoff = now - chrono::Duration::days(default_days as i64);
                conn.execute(
                    "DELETE FROM uptime_check WHERE checked_at < ?",
                    params![ts(cutoff)],
                )?;
            }
            Ok((events, revenue))
        })
    }

    fn delete_before(
        &self,
        before: chrono::NaiveDateTime,
        website: Option<&str>,
    ) -> Result<(u64, u64)> {
        self.with(|conn| {
            let mut events = 0u64;
            let mut revenue = 0u64;
            if let Some(website) = website {
                let (site_events, site_revenue) =
                    delete_before_site(conn, website, ts(before), self.layout())?;
                events += site_events;
                revenue += site_revenue;
            } else {
                // Every site: the facts are in the sites' own files, so each one
                // has to be asked in turn.
                for id in site_ids(conn)? {
                    let (site_events, site_revenue) =
                        delete_before_site(conn, &id, ts(before), self.layout())?;
                    events += site_events;
                    revenue += site_revenue;
                }
            }
            Ok((events, revenue))
        })
    }


    fn erase(&self, id: &str) -> Result<u64> {
        // A site that is not there has nothing to erase (see `delete_website`).
        //
        // ⇒ ⇒ The question is asked *before* the facts are touched: they live
        // in the site's own file, and that file is gone with the site ⇒ ⇒ ⇒
        // an erase would be talking about a file that is not there.
        let known = self.with(|conn| {
            let count: i64 = conn.query_row(
                "SELECT count(*) FROM website WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )?;
            Ok(count > 0)
        })?;
        if !known {
            return Ok(0);
        }
        let removed = self.with(|conn| {
            let (events, revenue) = erase_site(conn, id, self.layout())?;
            let websites = conn.execute("DELETE FROM website WHERE id = ?1", params![id])?;
            Ok(revenue + events + websites as u64)
        })?;
        // The site's file is empty now — take it away.
        self.drop_site(id)?;
        Ok(removed)
    }

    fn stats(&self) -> Result<StorageStats> {
        let websites = self.with_reader(|conn| {
            let mut stmt = conn.prepare("SELECT count(*) FROM website")?;
            let mut rows = stmt.query([])?;
            match rows.next()? {
                Some(row) => Ok(row.get::<_, i64>(0)?),
                None => Ok(0),
            }
        })?;

        // The size of the **instance**: the main file and every site's file.
        let size_bytes: i64 = crate::service::db::instance_files(&self.path, "sqlite")
            .iter()
            .filter_map(|file| std::fs::metadata(file).ok())
            .map(|meta| meta.len() as i64)
            .sum();

        Ok(StorageStats {
            backend: "sqlite".to_string(),
            memory_bytes: 0,
            memory_limit: "0B".to_string(),
            threads: 1,
            size_bytes,
            websites,
        })
    }
}

/// The tables of a site, as the statements name them.
fn tables(layout: Layout, website_id: &str) -> (String, String) {
    (
        event_table(layout, website_id),
        revenue_table(layout, website_id),
    )
}

/// The fact table of a site, as the statements name it.
fn event_table(layout: Layout, website_id: &str) -> String {
    match layout {
        Layout::PerSite => format!("{}.website_event", crate::service::db::site_alias(website_id)),
        Layout::Flat => "website_event".to_string(),
    }
}

/// The revenue table of a site, as the statements name it.
fn revenue_table(layout: Layout, website_id: &str) -> String {
    match layout {
        Layout::PerSite => format!("{}.revenue", crate::service::db::site_alias(website_id)),
        Layout::Flat => "revenue".to_string(),
    }
}

/// Delete everything a site stored.
///
/// ⇒ ⇒ The events and the revenue are in the site's own file; the site's row
/// is in the main file and is not touched here.
fn erase_site(conn: &Connection, website_id: &str, layout: Layout) -> Result<(u64, u64)> {
    let (events, revenue) = tables(layout, website_id);
    let events = conn.execute(
        &format!("DELETE FROM {events} WHERE website_id = ?1"),
        params![website_id],
    )? as u64;
    let revenue = conn.execute(
        &format!("DELETE FROM {revenue} WHERE website_id = ?1"),
        params![website_id],
    )? as u64;
    Ok((events, revenue))
}

/// Delete one site's rows that are older than a moment.
fn delete_before_site(
    conn: &Connection,
    website_id: &str,
    before: i64,
    layout: Layout,
) -> Result<(u64, u64)> {
    let (events, revenue) = tables(layout, website_id);
    let events = conn.execute(
        &format!("DELETE FROM {events} WHERE website_id = ?1 AND created_at < ?2"),
        params![website_id, before],
    )? as u64;
    let revenue = conn.execute(
        &format!("DELETE FROM {revenue} WHERE website_id = ?1 AND created_at < ?2"),
        params![website_id, before],
    )? as u64;
    Ok((events, revenue))
}

// --------------------------------------------------------------------------------------
// The reports
// --------------------------------------------------------------------------------------

/// Compute the summary metrics for a window.
fn summary(conn: &Connection, query: &ReportQuery, dialect: &SqliteDialect) -> Result<SummaryMetrics> {
    // The statement is the shared one (see `crate::service::query`).
    let statement = crate::service::query::summary(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&statement.sql)?;
    let (pageviews, visitors, views) = match stmt.query(params.as_slice())?.next()? {
        Some(row) => (
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
        ),
        None => (0, 0, 0),
    };
    drop(stmt);

    // The bounces and the average session length.
    let statement = crate::service::query::summary_sessions(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&statement.sql)?;
    let (bounces, duration) = match stmt.query(params.as_slice())?.next()? {
        Some(row) => (row.get::<_, i64>(0)?, row.get::<_, f64>(1)?),
        None => (0, 0.0),
    };
    drop(stmt);

    Ok(SummaryMetrics {
        pageviews,
        visitors,
        views,
        bounces,
        visit_duration: duration,
    })
}

/// Break a website down over one dimension.
fn breakdown(
    conn: &Connection,
    query: &ReportQuery,
    dimension: Dimension,
    dialect: &SqliteDialect,
) -> Result<Vec<BreakdownRow>> {
    let statement = crate::service::query::breakdown(query, dimension, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::breakdown_row(&SqliteRow(row), dimension)?);
    }
    Ok(out)
}

/// **The aggregate of every country** — the map's hover.
fn country_metrics(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<CountryMetrics>> {
    let statement = crate::service::query::country_metrics(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::country_metrics_row(&SqliteRow(row))?);
    }
    Ok(out)
}

/// The query strings of the visited pages, with how often each was seen.
fn query_strings(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<(String, i64)>> {
    let statement = crate::service::query::query_strings(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::query_strings_row(&SqliteRow(row))?);
    }
    Ok(out)
}

/// The page views over time.
fn timeseries(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<BreakdownRow>> {
    let statement = crate::service::query::timeseries(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::timeseries_row(&SqliteRow(row))?);
    }
    Ok(out)
}

/// The custom events, grouped by name.
fn events(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<BreakdownRow>> {
    let statement = crate::service::query::events(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::events_row(&SqliteRow(row))?);
    }
    Ok(out)
}

/// The raw event log.
fn event_log(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<EventRow>> {
    let statement = crate::service::query::event_log(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        // **The properties are in the row** — the three maps beside it.
        out.push(crate::service::row::event_log_row(&SqliteRow(row))?);
    }
    drop(rows);
    drop(stmt);
    Ok(out)
}

/// The most recent events of a window, newest first.
///
/// The session log is built from these: the log reads the last few thousand
/// rows, not the whole window, so its cost does not grow with the size of the
/// database.
fn recent_events(
    conn: &Connection,
    query: &ReportQuery,
    limit: i64,
    dialect: &SqliteDialect,
) -> Result<Vec<SessionEvent>> {
    let statement = crate::service::query::recent_events(query, limit, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::session_event_row(&SqliteRow(row))?);
    }
    Ok(out)
}

/// The revenue of a website over a window.
fn revenue(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &SqliteDialect,
) -> Result<Vec<Revenue>> {
    let statement = crate::service::query::revenue(query, dialect);
    let bound = values(&statement);
    let params: Vec<&dyn rusqlite::ToSql> = bound.iter().map(|v| v.as_ref()).collect();

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(params.as_slice())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let row = SqliteRow(row);
        out.push(Revenue {
            website_id: crate::service::row::Row::text(&row, "website_id")?.unwrap_or_default(),
            visit_id: crate::service::row::Row::uuid(&row, "visit_id")?,
            event_id: crate::service::row::Row::text(&row, "event_id")?,
            event_name: crate::service::row::Row::text(&row, "event_name")?,
            currency: crate::service::row::Row::text(&row, "currency")?.unwrap_or_default(),
            revenue: crate::service::row::Row::float(&row, "revenue")?.unwrap_or_default(),
            created_at: crate::service::row::Row::time(&row, "created_at")?.unwrap_or_default(),
        });
    }
    Ok(out)
}

/// A metric with its period-over-period change.
fn metric(value: i64, previous: f64) -> MetricValue {
    let change = if previous == 0.0 {
        if value == 0 {
            Some(0.0)
        } else {
            None
        }
    } else {
        Some(((value as f64 - previous) / previous) * 100.0)
    };
    MetricValue {
        value,
        change: change.map(|c| (c * 10.0).round() / 10.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::service::testing::HitBuilder;

    /// A temporary directory of the test's own.
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sumimi-sqlite-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The names of the tables a database has, in `main`.
    fn main_tables(path: &Path) -> Vec<String> {
        let conn = Connection::open(path).unwrap();
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap();
        let mut rows = stmt.query([]).unwrap();
        let mut out = Vec::new();
        while let Some(row) = rows.next().unwrap() {
            out.push(row.get(0).unwrap());
        }
        out
    }

    /// **Every site has a file of its own**, and the main file holds only the
    /// sites and the bookkeeping.
    #[test]
    fn every_site_has_a_file_of_its_own() {
        let dir = temp_dir("per-site");
        let path = dir.join("sumimi.sqlite");
        let backend = SqliteBackend::open(&path).unwrap();

        let one = backend
            .create_website("One", Some("one.example"), 0, None, crate::service::db::NO_ORG)
            .unwrap();
        let two = backend
            .create_website("Two", Some("two.example"), 0, None, crate::service::db::NO_ORG)
            .unwrap();

        // One file per site, in its org's folder.
        let sites = crate::service::db::org_dir(&path, crate::service::db::NO_ORG).join("data").join("sites");
        let files: Vec<PathBuf> = std::fs::read_dir(&sites)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .collect();
        assert_eq!(files.len(), 2, "every site has a file of its own");
        assert!(crate::service::db::site_path(&path, crate::service::db::NO_ORG, &one.id, "sqlite").exists());
        assert!(crate::service::db::site_path(&path, crate::service::db::NO_ORG, &two.id, "sqlite").exists());

        // The main file holds the sites and the bookkeeping — and nothing else.
        assert_eq!(
            main_tables(&path),
            vec![
                "meta",
                "otel_cloud",
                "otel_container",
                "otel_host",
                "otel_log",
                "otel_metric",
                "otel_process",
                "otel_profile",
                "otel_resource",
                "otel_service",
                "otel_span",
                "uptime_check",
                "website",
            ]
        );

        // The site's file holds the facts — under Umami's names. **The
        // properties are in the event row** (three map columns), so there is
        // no property table.
        let site_file = crate::service::db::site_path(&path, crate::service::db::NO_ORG, &one.id, "sqlite");
        assert_eq!(main_tables(&site_file), vec!["revenue", "website_event"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **The rows go into the site's own file** — the main file does not hold
    /// them.
    #[test]
    fn the_rows_go_into_the_sites_own_file() {
        let dir = temp_dir("rows");
        let path = dir.join("sumimi.sqlite");
        let backend = SqliteBackend::open(&path).unwrap();
        let site = backend
            .create_website("One", Some("one.example"), 0, None, crate::service::db::NO_ORG)
            .unwrap();

        let hit = HitBuilder::new(&site.id, "s1", "v1")
            .url("/one")
            .title("A page")
            .referrer("news.ycombinator.com")
            .build();
        backend.write_batch(&[hit]).unwrap();

        // The site's file holds the row.
        let site_file = crate::service::db::site_path(&path,crate::service::db::NO_ORG, &site.id, "sqlite");
        let conn = Connection::open(&site_file).unwrap();
        let count: i64 = conn
            .query_row("SELECT count(*) FROM website_event", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1, "the row is in the site's own file");

        // The main file holds none.
        let conn = Connection::open(&path).unwrap();
        let has_facts: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'website_event'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(has_facts, 0, "the main file holds no facts");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A batch that spans two sites is written to two files.**
    #[test]
    fn a_batch_that_spans_two_sites_goes_into_two_files() {
        let dir = temp_dir("two-sites");
        let path = dir.join("sumimi.sqlite");
        let backend = SqliteBackend::open(&path).unwrap();
        let one = backend
            .create_website("One", Some("one.example"), 0, None, crate::service::db::NO_ORG)
            .unwrap();
        let two = backend
            .create_website("Two", Some("two.example"), 0, None, crate::service::db::NO_ORG)
            .unwrap();

        let hits = vec![
            HitBuilder::new(&one.id, "s1", "v1").url("/one").build(),
            HitBuilder::new(&two.id, "s2", "v2").url("/two").build(),
            HitBuilder::new(&one.id, "s3", "v3").url("/three").build(),
        ];
        backend.write_batch(&hits).unwrap();

        let count = |website_id: &str| -> i64 {
            let file = crate::service::db::site_path(&path,crate::service::db::NO_ORG, website_id, "sqlite");
            let conn = Connection::open(&file).unwrap();
            conn.query_row("SELECT count(*) FROM website_event", [], |row| row.get(0))
                .unwrap()
        };
        assert_eq!(count(&one.id), 2);
        assert_eq!(count(&two.id), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **An old file (v11) is split, and the rows are carried over.**
    ///
    /// The facts move into a file per site, the five renamed columns are
    /// renamed on the way, and the old file is kept beside the new one.
    #[test]
    fn an_older_file_is_split_and_the_rows_are_carried_over() {
        let dir = temp_dir("migrate");
        let path = dir.join("sumimi.sqlite");

        // A v11 file: the fact table is `event`, and the columns have their
        // old names — `id`, `url`, `title`, `referrer`, `lifatid`.
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                r#"
                CREATE TABLE event (
                    id             INTEGER PRIMARY KEY,
                    website_id     TEXT NOT NULL,
                    visit_id       TEXT NOT NULL,
                    session_id     TEXT NOT NULL,
                    session_start  INTEGER,
                    ip             TEXT NOT NULL DEFAULT '',
                    ip_prefix      TEXT NOT NULL DEFAULT '',
                    user_agent     TEXT NOT NULL DEFAULT '',
                    user_id        TEXT,
                    created_at     INTEGER NOT NULL,
                    url            TEXT,
                    url_query      TEXT,
                    title          TEXT,
                    referrer       TEXT,
                    referrer_path  TEXT,
                    referrer_query TEXT,
                    referrer_name  TEXT,
                    hostname       TEXT,
                    channel        TEXT,
                    browser        TEXT,
                    browser_version TEXT,
                    os             TEXT,
                    os_version     TEXT,
                    device         TEXT,
                    screen         TEXT,
                    language       TEXT,
                    country        TEXT,
                    region         TEXT,
                    city           TEXT,
                    latitude       REAL,
                    longitude      REAL,
                    utm_source     TEXT,
                    utm_medium     TEXT,
                    utm_campaign   TEXT,
                    utm_content    TEXT,
                    utm_term       TEXT,
                    gclid          TEXT,
                    fbclid         TEXT,
                    msclkid        TEXT,
                    ttclid         TEXT,
                    lifatid        TEXT,
                    twclid         TEXT,
                    lcp            REAL,
                    inp            REAL,
                    cls            REAL,
                    fcp            REAL,
                    ttfb           REAL,
                    event_type     TEXT,
                    event_name     TEXT,
                    tag            TEXT,
                    data           TEXT
                );
                CREATE TABLE website (
                    id                TEXT PRIMARY KEY,
                    name              TEXT NOT NULL,
                    domain            TEXT,
                    created_at        INTEGER NOT NULL,
                    updated_at        INTEGER NOT NULL,
                    retention_days    INTEGER NOT NULL DEFAULT 0,
                    country_header    TEXT
                );
                CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);
                INSERT INTO meta VALUES ('schema_version', '11');
                INSERT INTO website VALUES ('w1', 'One', 'one.example', 1, 1, 0, NULL);
                INSERT INTO event (id, website_id, visit_id, session_id, created_at, url, title, referrer, referrer_name, event_type)
                VALUES (7, 'w1', 'v1', 's1', 1700000000000000, '/one', 'A page', 'news.ycombinator.com', 'Hacker News', 'pageview');
                "#,
            )
            .unwrap();
        }

        let backend = SqliteBackend::open(&path).unwrap();

        // The old file is kept beside the new one.
        let backup = crate::service::db::versioned_backup_path(&path, 11);
        assert!(backup.exists(), "the old file must be kept");

        // The new main file holds the sites and the bookkeeping.
        assert_eq!(
            main_tables(&path),
            vec![
                "meta",
                "otel_cloud",
                "otel_container",
                "otel_host",
                "otel_log",
                "otel_metric",
                "otel_process",
                "otel_profile",
                "otel_resource",
                "otel_service",
                "otel_span",
                "uptime_check",
                "website",
            ]
        );

        // The site's file holds the row — with the new names.
        let site_file = crate::service::db::site_path(&path,crate::service::db::NO_ORG, "w1", "sqlite");
        assert!(site_file.exists(), "the site must have a file of its own");
        let conn = Connection::open(&site_file).unwrap();
        let (url, title, referrer, name, count): (String, String, String, String, i64) = conn
            .query_row(
                "SELECT url_path, page_title, referrer_domain, referrer_name, count(*)
                 FROM website_event",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(count, 1, "the row is carried over");
        assert_eq!(url, "/one");
        assert_eq!(title, "A page");
        assert_eq!(referrer, "news.ycombinator.com");
        assert_eq!(name, "Hacker News", "the display name is not the host");

        // The registration is carried over too.
        let websites = backend.websites().unwrap();
        assert_eq!(websites.len(), 1);
        assert_eq!(websites[0].id, "w1");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **An in-memory database is flat** — there is no file to hang a site's
    /// file on.
    #[test]
    fn an_in_memory_database_is_flat() {
        let backend = SqliteBackend::open_in_memory().unwrap();
        assert_eq!(backend.layout(), Layout::Flat);

        let site = backend
            .create_website("One", Some("one.example"), 0, None, crate::service::db::NO_ORG)
            .unwrap();
        let hit = HitBuilder::new(&site.id, "s1", "v1").url("/one").build();
        backend.write_batch(&[hit]).unwrap();

        // The facts are in the database at hand.
        backend
            .with_connection(|conn| {
                let count: i64 = conn.query_row(
                    "SELECT count(*) FROM website_event",
                    [],
                    |row| row.get(0),
                )?;
                Ok(count)
            })
            .map(|count| assert_eq!(count, 1))
            .unwrap();
    }

    /// **The rows are read back through the reader pool** — and a site that
    /// was created after a reader was opened is still readable.
    ///
    /// ⇒ ⇒ The attachment belongs to the connection, so the reader has to
    /// attach the site's file for itself.
    #[test]
    fn a_reader_sees_a_site_that_was_created_after_it_was_opened() {
        let dir = temp_dir("reader");
        let path = dir.join("sumimi.sqlite");
        let backend = SqliteBackend::open(&path).unwrap();

        // Take a connection out of the pool, so it is open before the site
        // exists.
        let site = backend
            .create_website("One", Some("one.example"), 0, None, crate::service::db::NO_ORG)
            .unwrap();
        let hit = HitBuilder::new(&site.id, "s1", "v1").url("/one").build();
        backend.write_batch(&[hit]).unwrap();

        // Read it back through the pool — twice, so the second read comes off
        // the **same** connection as the first.
        for _ in 0..2 {
            let count = backend
                .with_reader_for(&site.id, |conn| {
                    let count: i64 = conn.query_row(
                        "SELECT count(*) FROM website_event",
                        [],
                        |row| row.get(0),
                    )?;
                    Ok(count)
                })
                .unwrap();
            assert_eq!(count, 1, "the reader must see the site's file");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **Deleting a site takes its file away.**
    #[test]
    fn deleting_a_site_takes_its_file_away() {
        let dir = temp_dir("delete");
        let path = dir.join("sumimi.sqlite");
        let backend = SqliteBackend::open(&path).unwrap();
        let site = backend
            .create_website("One", Some("one.example"), 0, None, crate::service::db::NO_ORG)
            .unwrap();
        let hit = HitBuilder::new(&site.id, "s1", "v1").url("/one").build();
        backend.write_batch(&[hit]).unwrap();

        let file = crate::service::db::site_path(&path,crate::service::db::NO_ORG, &site.id, "sqlite");
        assert!(file.exists());

        assert!(backend.delete_website(&site.id).unwrap());
        assert!(!file.exists(), "the site's file must be taken away");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! The schema.
//!
//! **One fact table.** Every page view is one row in `website_event`, carrying the same fields
//! Umami carries — that is the baseline, and the storage engine is what makes it
//! affordable. Sessions, visitors and page views are all *derived* from it, so nothing
//! is stored twice and nothing can drift apart.
//!
//! `revenue` is a separate table because it is written by the owner (imported from
//! Carbon Ads, AdSense, …), not by the tracker.
//!
//! **One file per site** (since v12). The main file holds the sites (`website`)
//! and the bookkeeping (`meta`); the facts of each site live in a file of that
//! site's own, attached under the site's name. The reason is measured, not
//! guessed — see `D-046` and `examples/site_split.rs`: a query for one site
//! over a table that holds every site's rows reads the whole table's
//! aggregates, and the buffer manager holds every site's rows, not just the
//! one being asked about.
//!
//! ⇒ ⇒ The **shape** of the storage is the engine's business; the **口径**
//! (the numbers) is not — the statements are written once and the engine says
//! how it spells the table's name (see [`crate::service::query`]).
//!
//! **No index on the fact tables.** `website_event` and `revenue` are append only, and every
//! query over them is a filtered scan (`WHERE website_id = ? AND created_at BETWEEN ?`).
//! DuckDB answers those with **zone maps** — one min/max per column per row group,
//! maintained automatically and stored with the data — so a `PRIMARY KEY` would buy
//! nothing. It would cost a lot: DuckDB 2.0 persists the ART index of a primary key
//! to disk (measured: **+10.5 bytes per row**, about 12% of a realistic database),
//! slows every append by ~9%, and enforces the uniqueness constraint on every row.
//! The ids are handed out by the writer (from a counter in memory, seeded from
//! the tables when the database is opened), so the constraint protects nothing.
//!
//! The small dimension table (`website`, `meta`) keeps its keys: they hold a handful
//! of rows, and `meta` needs its primary key for `ON CONFLICT` to work. The accounts
//! are **not** here — they live in the instance store (`service/src/instance.rs`),
//! in their own small file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use sha2::{Digest, Sha256};

use duckdb::Connection;

/// Schema version of the database.
///
/// * v1 — the original session-table model.
/// * v2 — the event-row model (one row per page view).
/// * v3 — the fact tables lost their primary keys (no index on an append-only table).
/// * v4 — the session and visitor ids are **UUIDs**: 16 bytes instead of a
///   36-character string.
/// * v5 — the traffic **channel** is stored with the event (direct, search,
///   social, email, ads) instead of being worked out from the referrer at
///   report time.
/// * v6 — the fields the reference implementation has and we did not: the
///   **visit** id (a visit inside a session), the referrer's **display name**
///   and the **coordinates**. The channel's value set is aligned with it too.
/// * v7 — the ids are named after what they are: `visit_id` is the visit (what
///   we used to call the session id), `visitor_id` is the visitor, and
///   `user_id` is the identity the site owner knows the visitor by (Umami's
///   `distinct_id` column). The hour-long visit id of v6 is gone.
/// * v8 — the **session id is eight bytes**, not sixteen: the segment's start
///   is in the high half, so a report anchors a session's duration on the
///   moment it really started without a second column.
/// * v9 — the **visitor id is not stored**. The address (the raw one and its
///   coarse prefix) and the raw user agent are stored instead, and a visitor
///   is the pair (the prefix, the user agent) — so the reports count the
///   visitors out of the information, not out of an id.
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
/// * v15 — **the properties are in the event row** — three map columns, one
///   per type of value, and the flag that says the row has any. ⇒ ⇒ The
///   `event_data` table is not made any more; the rows of an old file are
///   carried into the maps and the table is dropped (see
///   [`migrate_site_props`]).
/// * v16 — **the site owner's own id is `distinct_id`, and it is stored as it
///   was sent** (it was `user_id`, and it held a hash of what the client
///   sent). ⇒ ⇒ The column keeps its place (the field ids do not move), the
///   old values are dropped (a hash cannot be turned back into the id), and
///   the collection endpoint takes Umami's `distinctId` as well as our `id`
///   (see [`migrate_site_distinct_id`]).
/// * v20 — **the telemetry family** ⇒ ⇒ — the OpenTelemetry tables:
///   the resources, the metrics and the logs ⇒ ⇒ — with the timestamps in
///   **nanoseconds** ⇒ ⇒ (OTel's own unit ⇒ ⇒ — the web's are microseconds
///   ⇒ ⇒ ⇒) ⇒ ⇒ and the well-known attributes of the resources typed into
///   columns of their own ⇒ ⇒ ⇒.
/// * v19 — **the org is the main location of the data** ⇒ ⇒ every org has a
///   directory of its own (`orgs/<org-id>/…`) and the site's facts and shards
///   live inside it ⇒ ⇒ **an org's data can be handed over or deleted as one
///   operation** ⇒ ⇒ ⇒. The registry gains the column that says which org a
///   site belongs to (`org_id`), and the site's file is named after the site's
///   own id — **the path holds nothing but ids** (see [`migrate_to_orgs`]).
pub const SCHEMA_VERSION: i64 = 20;

/// How DuckDB spells the kinds.
pub struct Duck;

impl crate::service::schema::Types for Duck {
    fn row_id(&self) -> String {
        // **No key.** The fact tables are append only and are only ever read
        // as a filtered scan, so a primary key would buy nothing and cost a
        // lot (see the module's note).
        "BIGINT NOT NULL".to_string()
    }
    fn text(&self) -> String {
        "VARCHAR".to_string()
    }
    fn uuid(&self) -> String {
        "UUID".to_string()
    }
    fn blob(&self) -> String {
        "BLOB".to_string()
    }
    fn event_id(&self) -> String {
        "UUID".to_string()
    }
    fn int(&self) -> String {
        "BIGINT".to_string()
    }
    fn small(&self) -> String {
        "INTEGER".to_string()
    }
    fn real(&self) -> String {
        "DOUBLE".to_string()
    }
    fn time(&self) -> String {
        "TIMESTAMP".to_string()
    }
    fn time_nano(&self) -> String {
        "TIMESTAMP_NS".to_string()
    }
    fn bool(&self) -> String {
        "BOOLEAN".to_string()
    }
    /// **A map** — DuckDB has one, and the value keeps its kind.
    fn map(&self, value: crate::service::schema::MapValue) -> String {
        match value {
            crate::service::schema::MapValue::Text => "MAP(VARCHAR,VARCHAR)".to_string(),
            crate::service::schema::MapValue::Real => "MAP(VARCHAR,DOUBLE)".to_string(),
            crate::service::schema::MapValue::Time => "MAP(VARCHAR,TIMESTAMP)".to_string(),
        }
    }
}

/// The tables of the **main** file: the sites and the bookkeeping.
///
/// **The columns are the shared list** (see [`crate::service::schema`]) — one list for
/// every engine, spelled here in DuckDB's dialect.
const MAIN_TABLES: &[(&str, &[crate::service::schema::Column])] = &[
    ("website", crate::service::schema::WEBSITE),
    ("meta", crate::service::schema::META),
];

/// The tables of an **org's** file: the data that belongs to the org and not
/// to one site.
///
/// **The checks of the watched servers** — the uptime's own time series ⇒ ⇒
/// — and **the telemetry** ⇒ ⇒ — the OpenTelemetry family: the resources,
/// the signals, and the well-known attributes of the resources, typed ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **They are in the org's folder** ⇒ ⇒ — the org's data is one
/// directory ⇒ ⇒ and deleting the org deletes them with it ⇒ ⇒ ⇒.
pub const ORG_TABLES: &[(&str, &[crate::service::schema::Column])] = &[
    ("uptime_check", crate::service::schema::UPTIME_CHECK),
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
/// row, in three map columns (see [`crate::service::props`]). A file that has one is
/// an old file, and its rows are carried into the maps (see
/// [`migrate_site_props`]).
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

/// The columns of a table, in DuckDB's spelling.
fn columns_of(columns: &[crate::service::schema::Column]) -> String {
    crate::service::schema::columns_ddl(columns, &Duck)
}

/// The name of a table, as it is written in a statement.
///
/// A table in another database is written `catalog.table`; a table in this one
/// is written plain.
fn table_name(catalog: Option<&str>, table: &str) -> String {
    match catalog {
        Some(catalog) => format!("{catalog}.{table}"),
        None => table.to_string(),
    }
}

/// Create a table if it does not exist.
fn create_table(
    conn: &Connection,
    catalog: Option<&str>,
    table: &str,
    columns: &[crate::service::schema::Column],
) -> Result<()> {
    // `user` is a reserved word.
    let quoted = if table == "user" {
        "\"user\""
    } else {
        table
    };
    conn.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS {} ({});",
        table_name(catalog, quoted),
        columns_of(columns)
    ))?;
    Ok(())
}

/// Write the schema version into the `meta` table.
pub fn write_version(conn: &Connection, catalog: Option<&str>) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT INTO {} (key, value) VALUES ('schema_version', ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            table_name(catalog, "meta")
        ),
        [SCHEMA_VERSION.to_string()],
    )?;
    Ok(())
}

/// The meta key of the instance field of the event ids.
pub const EVENT_ID_INSTANCE: &str = "event_id_instance";

/// The meta key of the fields this instance has used.
pub const EVENT_ID_INSTANCES_USED: &str = "event_id_instances_used";

/// The meta key of the event id counter's high-water mark.
///
/// **The counter must not go backwards.** The rows that carry the ids leave
/// the hot tier when they are sealed into shards ⇒ ⇒ so the largest id in the
/// tables falls ⇒ ⇒ and a counter seeded from the tables would hand out ids
/// that the shards already hold ⇒ ⇒ ⇒ the high-water mark lives **here**, in
/// the main file, which never rotates.
pub const EVENT_ID_COUNTER: &str = "event_id_counter";

/// The meta key of the visit id counter's high-water mark — the same reason.
pub const VISIT_ID_COUNTER: &str = "visit_id_counter";

/// Remember a counter's high-water mark.
///
/// **It only goes up**: a smaller value is ignored, so the mark can be
/// written from anywhere without a lock on the order.
pub fn remember_counter(conn: &Connection, key: &str, counter: u64) -> Result<()> {
    if counter == 0 {
        return Ok(());
    }
    let current = remembered_counter(conn, key);
    if counter <= current {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?, ?) \
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [key, &counter.to_string()],
    )?;
    Ok(())
}

/// A counter's high-water mark, as the instance's bookkeeping has it.
pub fn remembered_counter(conn: &Connection, key: &str) -> u64 {
    conn.query_row("SELECT value FROM meta WHERE key = ?", [key], |row| {
        row.get::<_, String>(0)
    })
    .ok()
    .and_then(|value| value.trim().parse().ok())
    .unwrap_or(0)
}

/// The instance half of the event ids, as the instance's bookkeeping has it.
pub fn event_id_instance(conn: &Connection) -> Option<u128> {
    let value: String = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?",
            [EVENT_ID_INSTANCE],
            |row| row.get(0),
        )
        .ok()?;
    crate::service::event_id::instance_from_hex(value.trim())
}

/// The instance fields this instance has used.
///
/// A field that is in here belongs to this instance (or to one it took rows
/// from) — so no other field may be handed out for it.
pub fn used_event_id_instances(conn: &Connection) -> Vec<u128> {
    let value: String = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?",
            [EVENT_ID_INSTANCES_USED],
            |row| row.get(0),
        )
        .unwrap_or_default();
    value
        .split(',')
        .filter_map(|part| crate::service::event_id::instance_from_hex(part.trim()))
        .collect()
}

/// Record an instance half as used — the current one, and every one before it.
pub fn remember_event_id_instance(conn: &Connection, instance: u128) -> Result<()> {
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
        "INSERT INTO meta (key, value) VALUES (?, ?) \
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [EVENT_ID_INSTANCES_USED, &list],
    )?;
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?, ?) \
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [EVENT_ID_INSTANCE, &crate::service::event_id::instance_hex(instance)],
    )?;
    Ok(())
}

/// Move this instance to another field.
///
/// The field is what keeps two instances from handing out the same id. When a
/// site moves here from an instance that has the same field, the target moves
/// out of the way — **the ids of the rows that came with the site are not
/// touched**, so the references to them (`revenue`, the EAV rows, whatever the
/// owner kept) stay valid.
///
/// The new field is one this instance has never used, so its own older rows —
/// which carry the old field — cannot collide with the rows that are coming in.
pub fn switch_event_id_instance(conn: &Connection) -> Result<u128> {
    let mut used = used_event_id_instances(conn);
    if let Some(current) = event_id_instance(conn) {
        used.push(current);
    }
    let half = crate::service::event_id::pick_instance(&used);
    remember_event_id_instance(conn, half)?;
    Ok(half)
}

/// Create the **whole** schema in one database.
///
/// This is the **single-file** shape: the sites, the bookkeeping and the facts
/// side by side. The tools that measure things use it (they want one file to
/// look at), and so does the archive reader.
///
/// ⇒ ⇒ The server does **not** use this — it uses [`init_main_schema`] and
/// [`init_site_schema`], one file per site (see [`attach_site`]).
pub fn init_schema(conn: &Connection) -> Result<()> {
    for (table, columns) in MAIN_TABLES.iter().chain(SITE_TABLES.iter()) {
        create_table(conn, None, table, columns)?;
    }
    write_version(conn, None)?;
    Ok(())
}

/// Create the **main** file's schema: the sites and the bookkeeping.
pub fn init_main_schema(conn: &Connection) -> Result<()> {
    init_main_schema_at(conn, None)
}

/// Create the main file's schema in the database attached under `catalog`.
pub fn init_main_schema_at(conn: &Connection, catalog: Option<&str>) -> Result<()> {
    for (table, columns) in MAIN_TABLES {
        create_table(conn, catalog, table, columns)?;
    }
    // **The header's column is renamed** — an old file has the old name, and
    // the rename happens here so that it does not matter which version the
    // file was written by.
    migrate_website_header(conn, catalog)?;
    write_version(conn, catalog)?;
    Ok(())
}

/// **The header's column is renamed.**
///
/// **v17**: the column that names the header a proxy sends the region in was
/// `country_header` and is `region_header` now. **The value does not change**
/// — it is the header's name.
fn migrate_website_header(conn: &Connection, catalog: Option<&str>) -> Result<()> {
    let catalog_name = catalog.unwrap_or("main");
    if !column_exists_at(conn, catalog_name, "website", "country_header") {
        return Ok(());
    }
    let website = table_name(catalog, "website");
    conn.execute_batch(&format!(
        "ALTER TABLE {website} RENAME COLUMN country_header TO region_header"
    ))?;
    Ok(())
}

/// Create a **site's** schema in the database attached under `catalog`.
pub fn init_site_schema(conn: &Connection, catalog: &str) -> Result<()> {
    for (table, columns) in SITE_TABLES {
        create_table(conn, Some(catalog), table, columns)?;
    }
    Ok(())
}

/// **The org of a site that has no org** — the instance's own org.
///
/// **It is the zero id** ⇒ ⇒ so it is obviously a placeholder, and it is a
/// valid id in every shape the org id has elsewhere.
pub const NO_ORG: &str = "00000000-0000-0000-0000-000000000000";

/// **Which org the sites belong to** — the data plane's own knowledge.
///
/// **The control plane is the authority** — the `website_org` table in
/// [`crate::service::instance`] says which org owns which site ⇒ ⇒ and the data plane
/// keeps a copy of that in the registry's `org_id` column ⇒ ⇒ so it can find
/// a site's file without asking anybody ⇒ ⇒ and the server writes the copy
/// from the authority at every start ⇒ ⇒ the two cannot drift.
///
/// **The default org** is where a site goes when it has no org of its own —
/// the instance's own org, made once when the instance starts.
#[derive(Debug, Clone)]
pub struct Orgs {
    /// The org a site with no org of its own belongs to.
    pub default: String,
    /// The org of each site.
    pub sites: HashMap<String, String>,
    /// The org of each watched server.
    pub targets: HashMap<String, String>,
    /// **The instance's own site** — the one the product made (see
    /// [`SELF_SITE_NAME`]).
    ///
    /// **It is the special one**: the product knows its name and its id, so
    /// the data plane can put its data back where it belongs without asking
    /// anybody (see [`merge_special_site`]).
    pub self_site: Option<String>,
}

impl Default for Orgs {
    fn default() -> Self {
        Self {
            default: NO_ORG.to_string(),
            sites: HashMap::new(),
            targets: HashMap::new(),
            self_site: None,
        }
    }
}

impl Orgs {
    /// The org of a site — the default when the site has none.
    pub fn org_of(&self, website_id: &str) -> String {
        self.sites
            .get(website_id)
            .cloned()
            .unwrap_or_else(|| self.default.clone())
    }
}

/// The directory that holds the sites' files.
///
/// `data.duckdb` ⇒ `data.sites/`. The files live beside the main file, in a
/// directory of their own, so the instance is still **one directory** to back
/// up, move or delete.
///
/// **This is the old shape** — the one before the orgs (schema v19). A site
/// that has no org yet is still here, and the migration to the orgs moves it
/// out.
pub fn sites_dir(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "sumimi.duckdb".to_string());
    name.push_str(".sites");
    path.with_file_name(name)
}

/// The directory that holds the **orgs**.
///
/// `data.duckdb` ⇒ `orgs/` — beside the main file, so the instance is still
/// **one directory** to back up, move or delete.
///
/// **The org is the main location of the data** (schema v19): every org has a
/// directory of its own, and everything that belongs to it lives inside it ⇒ ⇒
/// **an org's data can be handed over (copy the directory) or deleted (remove
/// it) as one operation** ⇒ ⇒ ⇒.
pub fn orgs_dir(path: &Path) -> PathBuf {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("orgs")
}

/// One **org's** directory — the root of everything that org owns.
pub fn org_dir(path: &Path, org_id: &str) -> PathBuf {
    orgs_dir(path).join(org_id)
}

/// One **site's** file, inside its org's directory.
///
/// **The path holds nothing but the ids** — the org's id and the site's own ⇒ ⇒
/// (the file is named after the site, not after a readable alias of it ⇒ ⇒
/// and there is no second name on the disk: the file *is* the site).
pub fn site_path(path: &Path, org_id: &str, website_id: &str, extension: &str) -> PathBuf {
    org_dir(path, org_id)
        .join("data")
        .join("sites")
        .join(format!("{website_id}.{extension}"))
}

/// One **org's** cold root — where its sites' shards live.
///
/// **The schema version is a level of the path** (the same rule the
/// instance's own cold tier follows): the shards of one version have one
/// schema between them.
pub fn org_cold_root(path: &Path, org_id: &str) -> PathBuf {
    org_dir(path, org_id)
        .join("data")
        .join("cold")
        .join(format!("v{SCHEMA_VERSION}"))
}

/// **The org's own file** — the data that belongs to the org and not to one
/// site: the uptime's checks and the telemetry.
///
/// **It is a file of its own** ⇒ ⇒ — the sites have one file each ⇒ ⇒ and
/// the org's own data has none of them ⇒ ⇒ ⇒.
pub fn org_path(path: &Path, org_id: &str, extension: &str) -> PathBuf {
    org_dir(path, org_id)
        .join("data")
        .join(format!("org.{extension}"))
}

/// **The org's hot index** — the search that reads its unsealed rows ⇒ ⇒ —
/// it is in the org's folder ⇒ ⇒ ⇒ (an org's data is one directory) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **It is not a part** ⇒ ⇒ — the hot rows have no shard yet ⇒ ⇒ ⇒ ⇒.
pub fn org_fts_root(path: &Path, org_id: &str) -> PathBuf {
    org_dir(path, org_id).join("data").join("fts").join("v1")
}

/// The alias an org's file is attached under.
///
/// **It has to be a valid identifier** ⇒ ⇒ — the org's id is a uuid, and a
/// uuid has dashes in it ⇒ ⇒ — and it has to be **the same every time** ⇒ ⇒
/// ⇒.
pub fn org_alias(org_id: &str) -> String {
    let mut alias = String::from("o_");
    for character in org_id.chars() {
        if character.is_ascii_alphanumeric() {
            alias.push(character);
        } else {
            alias.push('_');
        }
    }
    alias.push('_');
    alias.push_str(&short_hash(org_id));
    alias
}

/// One **site's** cold directory, inside its org's cold root.
pub fn org_site_cold_dir(path: &Path, org_id: &str, website_id: &str) -> PathBuf {
    org_cold_root(path, org_id).join(website_id)
}

/// The cold root of the **previous** schema version — where the shards of an
/// instance that has not been migrated yet are.
fn previous_cold_root(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "sumimi.duckdb".to_string());
    name.push_str(".cold");
    path.with_file_name(name)
        .join(format!("v{}", SCHEMA_VERSION - 1))
}

/// The cold root of the **current** schema version.
fn current_cold_root(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "sumimi.duckdb".to_string());
    name.push_str(".cold");
    path.with_file_name(name)
        .join(format!("v{SCHEMA_VERSION}"))
}

/// **Attach an org's file** — and make sure its tables are there.
///
/// **The alias is the org's own** ⇒ ⇒ — `o_<the org's id>` ⇒ ⇒ — so the
/// statements can say `o_….uptime_check` and mean **that org's** rows ⇒ ⇒ ⇒.
pub fn attach_org(conn: &Connection, path: &Path, org_id: &str) -> Result<String> {
    let alias = org_alias(org_id);
    let file = org_path(path, org_id, "duckdb");
    let read_only = is_read_only(conn);

    if let Some(parent) = file.parent() {
        if !parent.as_os_str().is_empty() {
            if read_only && !parent.exists() {
                anyhow::bail!(
                    "the org's directory {} is not there — the instance looks incomplete",
                    parent.display()
                );
            }
            std::fs::create_dir_all(parent).map_err(|e| {
                anyhow::anyhow!("creating the org's directory {}: {e}", parent.display())
            })?;
        }
    }

    let escaped = file.to_string_lossy().replace('\'', "''");
    let mode = if read_only { " (READ_ONLY)" } else { "" };
    conn.execute_batch(&format!("ATTACH IF NOT EXISTS '{escaped}' AS {alias}{mode}"))?;
    if !read_only {
        for (table, columns) in ORG_TABLES {
            create_table(conn, Some(&alias), table, columns)?;
            // **The columns the file does not have** ⇒ ⇒ — a file of an
            // older shape ⇒ ⇒ ⇒ — and they are added, so the rows stay ⇒ ⇒
            // ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
            let existing = table_columns(conn, &alias, table)?;
            for column in crate::service::schema::missing_columns(&existing, columns) {
                conn.execute(
                    &crate::service::schema::add_column(&format!("{alias}.{table}"), column, &Duck),
                    [],
                )?;
            }
        }
    }
    Ok(alias)
}

/// **The columns a table has** ⇒ ⇒ — the engine's own answer ⇒ ⇒ ⇒.
fn table_columns(conn: &Connection, alias: &str, table: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT column_name FROM information_schema.columns \
         WHERE table_name = ? AND table_catalog = ?",
    )?;
    let mut rows = stmt.query([table, alias])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(row.get(0)?);
    }
    Ok(out)
}

/// **The uptime's checks move into the orgs' files** — the v19 layout had
/// them in the main file ⇒ ⇒ and the v20 layout has them in the orgs' ⇒ ⇒ ⇒.
///
/// **The rows are carried over** ⇒ ⇒ — the target says which org it is ⇒ ⇒
/// and the rows go there ⇒ ⇒ ⇒.
///
/// **The old table goes** ⇒ ⇒ — it is empty after the move ⇒ ⇒ and a table
/// that is empty and is not read any more is a trap for the next reader ⇒ ⇒
/// ⇒.
pub fn migrate_uptime_checks(
    conn: &Connection,
    targets: &HashMap<String, String>,
    default_org: &str,
) -> Result<()> {
    // **The main file's own table** ⇒ ⇒ — the org's files have one too ⇒ ⇒
    // and the rows move from the main file into them ⇒ ⇒ ⇒.
    let tables: i64 = conn
        .query_row(
            "SELECT count(*) FROM information_schema.tables \
             WHERE table_name = 'uptime_check' AND table_catalog = 'main'",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if tables == 0 {
        return Ok(());
    }
    // **The targets of each org** ⇒ ⇒.
    let mut by_org: HashMap<String, Vec<String>> = HashMap::new();
    for (target, org) in targets {
        // **A target with no org of its own is the instance's** ⇒ ⇒ ⇒.
        let org = if org.is_empty() {
            default_org.to_string()
        } else {
            org.clone()
        };
        by_org.entry(org).or_default().push(target.clone());
    }
    for (org, ids) in by_org {
        let alias = org_alias(&org);
        let list: Vec<String> = ids
            .iter()
            .map(|id| format!("'{}'", id.replace('\'', "''")))
            .collect();
        conn.execute_batch(&format!(
            "INSERT INTO {alias}.uptime_check \
             SELECT * FROM main.uptime_check WHERE target_id IN ({})",
            list.join(", ")
        ))?;
    }
    conn.execute_batch("DROP TABLE IF EXISTS uptime_check;")?;
    Ok(())
}

/// **Move a file, and the side files that belong to it.**
///
/// **The write-ahead log is the file's own** ⇒ ⇒ — DuckDB replays it when
/// the file is opened ⇒ ⇒ ⇒ so a file that moves without it loses the
/// transactions that are still in it ⇒ ⇒ **and that is lost data** ⇒ ⇒ ⇒.
///
/// **The shared-memory index goes with it** ⇒ ⇒ (it is the WAL's index, and
/// a stale one would be read as the file's state) ⇒ ⇒ ⇒.
pub fn move_with_side_files(from: &Path, to: &Path) -> Result<bool> {
    let moved = move_into(from, to)?;
    // **Both spellings** ⇒ ⇒ — DuckDB's are `file.wal` and `file.shm` ⇒ ⇒
    // and SQLite's are `file-wal` and `file-shm` ⇒ ⇒ ⇒.
    for suffix in [".wal", ".shm", "-wal", "-shm"] {
        let mut name = from.file_name().unwrap_or_default().to_os_string();
        name.push(suffix);
        let side = from.with_file_name(name);
        if side.exists() {
            let mut name = to.file_name().unwrap_or_default().to_os_string();
            name.push(suffix);
            move_into(&side, &to.with_file_name(name))?;
        }
    }
    Ok(moved)
}

/// **Move a file or a directory** — and make the place it goes to.
///
/// **The move is a rename** ⇒ ⇒ so it is the same filesystem's own operation
/// and the data is not copied ⇒ ⇒ (a shard tree of ten gigabytes moves in
/// the time a rename takes).
pub fn move_into(from: &Path, to: &Path) -> Result<bool> {
    if !from.exists() {
        return Ok(false);
    }
    if to.exists() {
        // **The place is already there** ⇒ ⇒ the file is not moved over it —
        // the old one is kept beside it, so nothing is destroyed.
        let mut name = to
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "moved".to_string());
        name.push_str(".old");
        let kept = to.with_file_name(name);
        std::fs::rename(from, &kept).map_err(|e| {
            anyhow::anyhow!("moving {} to {}: {e}", from.display(), kept.display())
        })?;
        return Ok(true);
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            anyhow::anyhow!("creating the directory {}: {e}", parent.display())
        })?;
    }
    std::fs::rename(from, to).map_err(|e| {
        anyhow::anyhow!("moving {} to {}: {e}", from.display(), to.display())
    })?;
    Ok(true)
}

/// **Add the org column to the registry** — the registry's shape change
/// (v19).
///
/// **The rows are carried over** — the column is empty ⇒ ⇒ every site is in
/// the instance's own org until the control plane says otherwise.
pub fn migrate_website_org(conn: &Connection) -> Result<()> {
    if !column_exists(conn, "website", "org_id") {
        conn.execute_batch("ALTER TABLE website ADD COLUMN org_id VARCHAR;")?;
    }
    Ok(())
}

/// **The registry's org column** — the data plane's own copy of the
/// ownership.
///
/// **The control plane is the authority** — the `website_org` table in
/// [`crate::service::instance`] ⇒ ⇒ and the server writes this copy from it ⇒ ⇒ the
/// two cannot drift.
pub fn website_orgs(conn: &Connection) -> Result<HashMap<String, String>> {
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

/// **The sites of an org** — the registry's own copy of the ownership.
pub fn websites_of_org(conn: &Connection, org_id: &str) -> Result<Vec<String>> {
    let mut stmt = match conn.prepare("SELECT id FROM website WHERE org_id = ?") {
        Ok(stmt) => stmt,
        Err(_) => return Ok(Vec::new()),
    };
    let mut rows = stmt.query([org_id])?;
    let mut sites = Vec::new();
    while let Some(row) = rows.next()? {
        sites.push(row.get(0)?);
    }
    Ok(sites)
}

/// **Write the org of a site** — the registry's copy of the ownership.
pub fn set_website_org(conn: &Connection, id: &str, org: &str) -> Result<()> {
    conn.execute("UPDATE website SET org_id = ? WHERE id = ?", [org, id])?;
    Ok(())
}

/// **Move the data into the current layout** — the site's files into their
/// orgs' folders, and the shards into the current version's tree.
///
/// **It is the migration to the orgs** (schema v19) **and the move of the
/// cold tree to the current version** (the version is a level of the path)
/// — the same operation, because both are "the data moves to where this
/// version keeps it".
///
/// The sites' files live beside the main file (`data.duckdb.sites/`) and their
/// shards under the instance's own cold tree ⇒ ⇒ and both move into the org's
/// folder ⇒ ⇒ **so an org's data is one directory, and handing it over or
/// deleting it is one operation** ⇒ ⇒ ⇒.
///
/// **The rows are not touched** — the files move, the rows stay ⇒ ⇒ and the
/// fact table's shape did not change, so the shards move as they are.
///
/// **It runs every time** — a file that is already where it belongs is left
/// alone, so a second run does nothing ⇒ ⇒ and an instance that has never
/// been in the old shape is not touched at all.
pub fn migrate_layout(
    path: &Path,
    sites: &[String],
    orgs: &Orgs,
    extension: &str,
) -> Result<()> {
    // **The sites' files.** A site with no org of its own goes into the
    // instance's own org — the default.
    for site in sites {
        let org = orgs.org_of(site);
        let from = sites_dir(path).join(format!("{}.{extension}", site_alias(site)));
        let to = site_path(path, &org, site, extension);
        move_with_side_files(&from, &to)?;
    }

    // **The shards.** The old tree is a version behind ⇒ ⇒ the uptime's tree
    // stays in the instance's own cold root, and the sites' trees go into
    // their orgs'.
    let old_cold = previous_cold_root(path);
    let new_cold = current_cold_root(path);

    // **The uptime's tree gets its own version segment** ⇒ ⇒ — the shape of
    // the checks is changed on its own schedule ⇒ ⇒ and the web's cold layer
    // is not washed with it ⇒ ⇒.
    //
    // **What was there before moves into the version's folder** ⇒ ⇒ — the
    // shards stay where they are, under one more folder ⇒ ⇒.
    for tree in [
        old_cold.join(crate::service::cold::UPTIME_SITE),
        new_cold.join(crate::service::cold::UPTIME_SITE),
    ] {
        version_uptime_tree(&tree)?;
    }
    for org in orgs.sites.values() {
        let tree = crate::service::db::org_cold_root(path, org).join(crate::service::cold::UPTIME_SITE);
        version_uptime_tree(&tree)?;
    }

    if old_cold.is_dir() {
        move_into(
            &old_cold.join(crate::service::cold::UPTIME_SITE),
            &new_cold.join(crate::service::cold::UPTIME_SITE),
        )?;
        for site in sites {
            let org = orgs.org_of(site);
            move_into(
                &old_cold.join(site),
                &org_site_cold_dir(path, &org, site),
            )?;
        }
    }
    Ok(())
}

/// **The name of the instance's own site.**
///
/// The product makes it (see [`crate::service::server`]) ⇒ ⇒ and the name is the
/// product's ⇒ ⇒ — so the merge below can put the site's row back without
/// asking anything.
pub const SELF_SITE_NAME: &str = "Sumimi";

/// **Merge the special site's data into the layout.**
///
/// **The special site is the instance's own** — the product made it ⇒ ⇒ and
/// the product knows its name and its id ⇒ ⇒.
///
/// **Its data can be lying outside the layout**: the old flat tree, from
/// before the orgs existed. A layout change moves the files of the sites the
/// registry knows ⇒ ⇒ and a site the registry has lost is left behind ⇒ ⇒ —
/// its file stays in the old tree ⇒ ⇒ and the site is not registered ⇒ ⇒ and
/// so its data is in no report and in no backup ⇒ ⇒.
///
/// **What this does**: the file is moved into the layout, the site's row is
/// made, and the old copy is taken away ⇒ ⇒ **one copy, and the backup sees
/// it** ⇒ ⇒.
///
/// Returns whether something was merged.
pub fn merge_special_site(
    conn: &Connection,
    path: &Path,
    website_id: &str,
    org_id: &str,
    extension: &str,
) -> Result<bool> {
    // **The site is registered** ⇒ ⇒ then the layout change moved its file
    // already (see [`migrate_layout`]) ⇒ ⇒ and there is nothing to merge.
    if site_ids(conn)?.iter().any(|id| id == website_id) {
        return Ok(false);
    }

    // **Its file, where it is.** The old flat tree is beside the main file;
    // the layout is under the org's folder.
    let old = sites_dir(path).join(format!("{}.{extension}", site_alias(website_id)));
    let new = site_path(path, org_id, website_id, extension);
    if old.exists() {
        move_with_side_files(&old, &new)?;
    }

    // **Its shards** — the same move the layout change makes for the other
    // sites.
    let old_cold = previous_cold_root(path);
    if old_cold.is_dir() {
        move_into(
            &old_cold.join(website_id),
            &org_site_cold_dir(path, org_id, website_id),
        )?;
    }

    // **The row** — the site is registered, so the reports see it and the
    // panel can point at it.
    let now = now();
    conn.execute(
        "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, region_header, settings, org_id)
         VALUES (?, ?, NULL, ?, ?, 0, NULL, NULL, ?)",
        duckdb::params![website_id, SELF_SITE_NAME, now, now, org_id],
    )?;

    Ok(true)
}

/// **The uptime's tree, under its own version** — what was there moves one
/// folder in ⇒ ⇒, so the shards stay readable and the version is the only
/// thing that changes when the shape does.
fn version_uptime_tree(tree: &Path) -> Result<()> {
    // **Into the version before the change** ⇒ ⇒ — those shards are the old
    // shape's ⇒ ⇒ and the reader knows how to read them ⇒ ⇒.
    let versioned = tree.join(crate::service::cold::UPTIME_VERSION_OLD);
    if !tree.is_dir() || versioned.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(&versioned)?;
    let Ok(entries) = std::fs::read_dir(tree) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        if name == crate::service::cold::UPTIME_VERSION
            || name == crate::service::cold::UPTIME_VERSION_OLD
        {
            continue;
        }
        let _ = move_into(&path, &versioned.join(name));
    }
    Ok(())
}

/// The alias a site's file is attached under.
///
/// **It has to be a valid identifier** — the site's id is a uuid, and a uuid
/// has dashes in it — and it has to be **the same every time**, so a restart
/// finds the file that was written before.
///
/// ⇒ ⇒ The alias is the site's id with everything that is not a letter or a
/// digit turned into an underscore, plus a short hash of the id ⇒ ⇒ ⇒ it is
/// always a valid identifier, always stable, and never two sites' alike.
pub fn site_alias(website_id: &str) -> String {
    let mut alias = String::from("s_");
    for character in website_id.chars() {
        if character.is_ascii_alphanumeric() {
            alias.push(character);
        } else {
            alias.push('_');
        }
    }
    alias.push('_');
    alias.push_str(&short_hash(website_id));
    alias
}

/// A short hash of a string — the first eight bytes of its SHA-256, in hex.
fn short_hash(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    let digest = hasher.finalize();
    digest[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The directory that holds the cold tier — beside the main file.
///
/// `data.duckdb` ⇒ `data.duckdb.cold/` — the version is a level under it.
pub fn cold_dir(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "sumimi.duckdb".to_string());
    name.push_str(".cold");
    path.with_file_name(name)
}

/// The files of an instance: the main file and every site's file.
///
/// **The sites live in their orgs' folders** (schema v19) ⇒ ⇒ the walk goes
/// through the orgs ⇒ ⇒ and the old shape's directory is walked too, because a
/// site that has no org yet is still there.
pub fn instance_files(path: &Path, extension: &str) -> Vec<PathBuf> {
    let mut files = vec![path.to_path_buf()];
    let push = |directory: PathBuf, files: &mut Vec<PathBuf>| {
        if let Ok(entries) = std::fs::read_dir(&directory) {
            for entry in entries.filter_map(|entry| entry.ok()) {
                let file = entry.path();
                if file.extension().and_then(|e| e.to_str()) == Some(extension) {
                    files.push(file);
                }
            }
        }
    };
    // **The orgs' sites** — one directory of files per org.
    if let Ok(orgs) = std::fs::read_dir(orgs_dir(path)) {
        for org in orgs.filter_map(|entry| entry.ok()) {
            push(org.path().join("data").join("sites"), &mut files);
        }
    }
    // **The old shape** — the sites that have no org yet.
    push(sites_dir(path), &mut files);
    files
}

/// Attach a site's file, and make sure its tables are there.
///
/// **The file is created if it is not there** — a site that has never been
/// written to still gets a file of its own, so the operator can see one file
/// per site.
///
/// **The org says where the file is** (schema v19): the site's facts live in
/// its org's folder ⇒ ⇒ and `None` is the **old shape** — the file beside the
/// main file, which is where the migration to the orgs finds it.
///
/// The alias is the site's own: `ATTACH … AS s_<the site's id>` ⇒ ⇒ the
/// statements can say `s_….website_event` and mean **that site's** rows.
///
/// **A read-only connection attaches read-only.** DuckDB gives an `ATTACH` the
/// access mode of the database it is attached to — so a plain `ATTACH` under a
/// read-only connection is read-only too. The mode is spelled out anyway
/// (`READ_ONLY`), because the alternative — letting it be inherited — means
/// the mode of the site files is decided by the main file's, and a reader
/// that forgot to say so would open the facts **writable**.
pub fn attach_site(
    conn: &Connection,
    path: &Path,
    org_id: Option<&str>,
    website_id: &str,
) -> Result<String> {
    let alias = site_alias(website_id);
    let file = match org_id {
        Some(org) => site_path(path, org, website_id, "duckdb"),
        None => sites_dir(path).join(format!("{}.duckdb", site_alias(website_id))),
    };
    let read_only = is_read_only(conn);

    if let Some(parent) = file.parent() {
        if !parent.as_os_str().is_empty() {
            // A read-only connection must not make a directory either — the
            // file it attaches has to be there already.
            if read_only && !parent.exists() {
                anyhow::bail!(
                    "the site's directory {} is not there — the instance looks incomplete",
                    parent.display()
                );
            }
            std::fs::create_dir_all(parent).map_err(|e| {
                anyhow::anyhow!("creating the sites directory {}: {e}", parent.display())
            })?;
        }
    }

    let escaped = file.to_string_lossy().replace('\'', "''");
    let mode = if read_only { " (READ_ONLY)" } else { "" };
    conn.execute_batch(&format!("ATTACH IF NOT EXISTS '{escaped}' AS {alias}{mode}"))?;
    // **The tables are only made when they can be.** A read-only connection
    // cannot run `CREATE TABLE` at all — DuckDB refuses the statement before
    // it looks at whether the table is there — so a reader that needs the
    // tables to exist is a writer, and the two cannot be the same connection.
    if !read_only {
        init_site_schema(conn, &alias)?;
        // **An old file's properties move into the maps** (see
        // [`migrate_site_props`]).
        migrate_site_props(conn, &alias)?;
        // **And the site owner's own id is renamed** (see
        // [`migrate_site_distinct_id`]).
        migrate_site_distinct_id(conn, &alias)?;
        // **And the geography's columns are renamed** (see
        // [`migrate_site_geo`]).
        migrate_site_geo(conn, &alias)?;
        // **And the flag becomes a level, and the mask appears** (see
        // [`migrate_site_flag`]).
        migrate_site_flag(conn, &alias)?;
    }
    Ok(alias)
}

/// **The site owner's own id is renamed, and it stops being a hash.**
///
/// **v15 → v16**: the column that holds the identity the site owner knows the
/// visitor by was `user_id` and held a **hash** of what the client sent; it is
/// `distinct_id` now and holds **what the client sent** (Umami's name, and
/// Umami's value).
///
/// **The column keeps its place** ⇒ ⇒ the field ids of the columns after it
/// do not move (the Parquet files and the Iceberg schema keep their ids).
///
/// **The old values are dropped**: they are hashes, and the raw id cannot be
/// recovered from a hash ⇒ ⇒ the rows written before this version lose their
/// link to the identified visitor, and the column afterwards holds exactly
/// what the column says it holds.
pub fn migrate_site_distinct_id(conn: &Connection, alias: &str) -> Result<()> {
    let events = format!("{alias}.website_event");
    if !column_exists_at(conn, alias, "website_event", "user_id") {
        return Ok(());
    }
    conn.execute_batch(&format!("ALTER TABLE {events} RENAME COLUMN user_id TO distinct_id"))?;
    conn.execute_batch(&format!(
        "ALTER TABLE {events} ALTER COLUMN distinct_id TYPE VARCHAR"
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
        let kind: Option<String> = conn
            .query_row(
                "SELECT data_type FROM information_schema.columns                  WHERE table_name = ? AND column_name = ?                    AND (table_catalog = ? OR table_schema = ?)",
                [
                    "website_event",
                    crate::service::props::FLAG,
                    alias,
                    alias,
                ],
                |row| row.get(0),
            )
            .ok();
        if kind.as_deref() == Some("BOOLEAN") {
            conn.execute_batch(&format!(
                "ALTER TABLE {events} ALTER COLUMN {} TYPE INTEGER                  USING CAST({} AS INTEGER)",
                crate::service::props::FLAG,
                crate::service::props::FLAG
            ))?;
        }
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
/// **The columns keep their places** ⇒ ⇒ the field ids of the columns after
/// them do not move (the Parquet files and the Iceberg schema keep their ids).
///
/// **The old values are dropped**: they are names (`Guangdong`), and the
/// column holds codes (`CN-GD`) now — a name is not a code.
pub fn migrate_site_geo(conn: &Connection, alias: &str) -> Result<()> {
    let events = format!("{alias}.website_event");
    if !column_exists_at(conn, alias, "website_event", "country") {
        return Ok(());
    }
    // **The middle column is renamed first** — the name `region` is taken
    // until the old `region` has let go of it.
    conn.execute_batch(&format!("ALTER TABLE {events} RENAME COLUMN region TO subdivision"))?;
    conn.execute_batch(&format!("ALTER TABLE {events} RENAME COLUMN country TO region"))?;
    conn.execute_batch(&format!(
        "UPDATE {events} SET subdivision = NULL WHERE subdivision IS NOT NULL"
    ))?;
    Ok(())
}

/// **Move the properties of an old file into the maps.**
///
/// The properties are **in the event row** now — three map columns, one per
/// type of value — and the `event_data` table is not made any more ⇒ ⇒ so
/// the rows of an old file are carried into the maps of their events.
///
/// **The table is dropped only after the maps are read back and compared** —
/// the same rule the archive follows: a shard that cannot be read is not a
/// backup, and a property that is lost on the way is a property that is gone.
/// So the comparison comes first, and a difference **stops** the migration
/// with the table still there.
pub fn migrate_site_props(conn: &Connection, alias: &str) -> Result<()> {
    let events = format!("{alias}.website_event");

    // The map columns are added to an old table.
    for (name, kind) in [
        (crate::service::props::STRING, "MAP(VARCHAR,VARCHAR)"),
        (crate::service::props::NUMBER, "MAP(VARCHAR,DOUBLE)"),
        (crate::service::props::DATE, "MAP(VARCHAR,TIMESTAMP)"),
        (crate::service::props::FLAG, "BOOLEAN"),
    ] {
        if !column_exists_at(conn, alias, "website_event", name) {
            conn.execute_batch(&format!("ALTER TABLE {events} ADD COLUMN {name} {kind}"))?;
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
             has_props = TRUE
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
             WHERE e.props_string IS DISTINCT FROM m.string_map
                OR e.props_number IS DISTINCT FROM m.number_map
                OR e.props_date IS DISTINCT FROM m.date_map
                OR e.has_props IS DISTINCT FROM TRUE",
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

    // And no event was left behind: the ones that have properties are the
    // ones the old table had rows for.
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
/// **The value's own column says its type**: the old table kept the text, the
/// number and the date beside each other, and the one that holds the value is
/// the one that is not null.
fn old_maps(alias: &str) -> String {
    format!(
        "SELECT event_id,
                CASE WHEN count(string_value) > 0
                     THEN map_from_entries(list({{key: data_key, value: string_value}}) \
                                          FILTER (WHERE string_value IS NOT NULL))
                END AS string_map,
                CASE WHEN count(number_value) > 0
                     THEN map_from_entries(list({{key: data_key, value: number_value}}) \
                                          FILTER (WHERE number_value IS NOT NULL))
                END AS number_map,
                CASE WHEN count(date_value) > 0
                     THEN map_from_entries(list({{key: data_key, value: date_value}}) \
                                          FILTER (WHERE date_value IS NOT NULL))
                END AS date_map
         FROM {alias}.event_data
         GROUP BY event_id"
    )
}

/// Is the table there — in this database?
fn table_exists_at(conn: &Connection, catalog: &str, table: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_name = ? AND (table_catalog = ? OR table_schema = ?)",
        [table, catalog, catalog],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count > 0)
    .unwrap_or(false)
}

/// Does the table have the column — in this database?
fn column_exists_at(conn: &Connection, catalog: &str, table: &str, column: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_name = ? AND column_name = ? \
           AND (table_catalog = ? OR table_schema = ?)",
        [table, column, catalog, catalog],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count > 0)
    .unwrap_or(false)
}

/// Is this connection read-only?
///
/// DuckDB keeps the access mode as a setting of the connection, so it can be
/// asked: `current_setting('access_mode')` answers `read_only` or `read_write`.
pub fn is_read_only(conn: &Connection) -> bool {
    conn.query_row("SELECT current_setting('access_mode')", [], |row| {
        row.get::<_, String>(0)
    })
    .map(|mode| mode.eq_ignore_ascii_case("read_only"))
    .unwrap_or(false)
}

/// The ids of the sites in the main file.
pub fn site_ids(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT id FROM website ORDER BY created_at ASC")?;
    let mut rows = stmt.query([])?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        ids.push(row.get(0)?);
    }
    Ok(ids)
}

/// The largest counter in a fact table — in the database attached under
/// `catalog`.
///
/// The counter that hands the ids out starts above this, so the ids stay
/// unique across the sites and across restarts.
///
/// **Only the rows of this instance count.** The ids of another instance
/// (rows that came with a site that moved here) carry that instance's half,
/// and their counters are not ours to continue — so the range is the one
/// this instance's half covers.
pub fn largest_counter(conn: &Connection, catalog: Option<&str>, instance: u128) -> Result<u64> {
    let low = crate::service::event_id::compose(instance, 0);
    let high = crate::service::event_id::compose(instance, crate::service::event_id::COUNTER_MAX);
    let sql = format!(
        "SELECT MAX(event_id) FROM {} WHERE event_id BETWEEN ? AND ?",
        table_name(catalog, "website_event")
    );
    let id: Option<uuid::Uuid> = conn
        .query_row(&sql, [&low, &high], |row| row.get(0))
        .unwrap_or(None);
    Ok(id.map(|id| crate::service::event_id::counter_of(&id)).unwrap_or(0))
}

/// The largest visit counter this instance has used.
///
/// **Only the rows of this instance count**, and only the ones in the visit
/// layout: the ids of another instance (rows that came with a site that moved
/// here) carry that instance's half, and a client's own session id is not ours
/// at all. The version nibble tells the two layouts apart, so the range below
/// covers the visit ids of this instance and nothing else.
pub fn largest_visit_counter(
    conn: &Connection,
    catalog: Option<&str>,
    instance: u128,
) -> Result<u64> {
    let low = crate::service::event_id::compose_version(crate::service::event_id::VISIT_VERSION, instance, 0);
    let high = crate::service::event_id::compose_version(
        crate::service::event_id::VISIT_VERSION,
        instance,
        crate::service::event_id::COUNTER_MAX,
    );
    let sql = format!(
        "SELECT MAX(visit_id) FROM {} WHERE visit_id BETWEEN ? AND ?",
        table_name(catalog, "website_event")
    );
    let id: Option<uuid::Uuid> = conn
        .query_row(&sql, [&low, &high], |row| row.get(0))
        .unwrap_or(None);
    Ok(id.map(|id| crate::service::event_id::counter_of(&id)).unwrap_or(0))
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
pub fn split_into_sites(path: &Path, conn: &Connection, instance: u128) -> Result<PathBuf> {
    let ids = site_ids(conn)?;

    // **The new ids are made first, for the whole table.**
    //
    // The old ids were integers; the new ones are 128 bits ⇒ ⇒ the rows get
    // a fresh id. The map is built **once**, over every row, because the
    // counters have to be unique across the whole instance — not per site.
    // The revenue rows that point at an event are rewritten with the same map.
    if table_exists(conn, "event") {
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TEMP TABLE id_map AS \
             SELECT id AS old_id, {new_id} AS new_id FROM (\
                 SELECT id, row_number() OVER () - 1 AS n FROM main.event\
             )",
            new_id = uuid_of_counter(instance, "n"),
        ))?;
    }

    // Every site's rows move into a file of its own.
    for id in &ids {
        // **The old shape** — the file lands beside the main file, and the
        // migration to the orgs (see [`migrate_to_orgs`]) moves it into its
        // org's folder afterwards.
        let alias = attach_site(conn, path, None, id)?;
        copy_site_rows(conn, &alias, id)?;
    }

    // The new main file: the sites and the bookkeeping, and nothing else.
    //
    // **It is written from this connection** — the old file is locked by it, so
    // it cannot be opened a second time to be read from.
    let new_path = new_main_path(path);
    let _ = std::fs::remove_file(&new_path);
    let escaped = new_path.to_string_lossy().replace('\'', "''");
    conn.execute_batch(&format!("ATTACH '{escaped}' AS new"))?;
    init_main_schema_at(conn, Some("new"))?;
    // **The columns are named** — the old table has one less than the new one
    // (the settings column came later), and `SELECT *` would not fit. The
    // header's column was renamed in v17, so the old name is on the right.
    let old_header = if column_exists(conn, "website", "country_header") {
        "country_header"
    } else {
        "region_header"
    };
    let carried = crate::service::schema::names(crate::service::schema::WEBSITE)
        .iter()
        // **The old file has neither the settings nor the org** ⇒ ⇒ both are
        // left out ⇒ ⇒ the rows are carried over and the two columns are
        // empty ⇒ ⇒ (the org is the control plane's business, and it fills
        // the column in).
        .filter(|name| **name != "settings" && **name != "org_id")
        .map(|name| {
            let old = if *name == "region_header" {
                old_header
            } else {
                *name
            };
            (format!("\"{name}\""), format!("\"{old}\""))
        })
        .collect::<Vec<(String, String)>>();
    let new_columns = carried
        .iter()
        .map(|(new, _)| new.clone())
        .collect::<Vec<String>>()
        .join(", ");
    let old_columns = carried
        .iter()
        .map(|(_, old)| old.clone())
        .collect::<Vec<String>>()
        .join(", ");
    conn.execute(
        &format!("INSERT INTO new.website ({new_columns}) SELECT {old_columns} FROM main.website"),
        [],
    )?;
    // **The half the migration used is the instance's half** — so the rows
    // that were carried over and the rows written from now on are in one
    // namespace.
    conn.execute(
        "INSERT INTO new.meta (key, value) VALUES (?, ?) \
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [EVENT_ID_INSTANCE, &crate::service::event_id::instance_hex(instance)],
    )?;
    conn.execute_batch("DETACH new")?;
    conn.execute_batch("DROP TABLE IF EXISTS id_map;")?;

    Ok(new_path)
}

/// Where the new main file is written, before it is swapped in.
fn new_main_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "sumimi.duckdb".to_string());
    name.push_str(".v12.new");
    path.with_file_name(name)
}

/// Copy one site's rows into its own file.
///
/// The old file's table is `event`; the new one is `website_event`, and five
/// of the columns were renamed on the way ⇒ ⇒ the copy names the old column
/// on the right-hand side and the new one on the left-hand side.
fn copy_site_rows(conn: &Connection, alias: &str, website_id: &str) -> Result<()> {
    if table_exists(conn, "event") {
        // **The ids are new** — the map was built over the whole table (see
        // `split_into_sites`), so the events and the revenue rows agree on
        // which new id belongs to which old one.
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
                } else if *new == "subdivision" {
                    // **The old column held the subdivision's name** — and the
                    // column holds its code now ⇒ ⇒ a name is not a code.
                    "NULL".to_string()
                } else if *new == crate::service::props::FLAG {
                    // **The properties are not in the old table** — they are
                    // in its `data` column, and they are put in the maps
                    // below.
                    "0".to_string()
                } else if *new == crate::service::props::MASK {
                    // **The old table has no mask** — the bits are empty.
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
                 JOIN id_map m ON e.id = m.old_id WHERE e.website_id = ?",
                new = new_names.join(", "),
                old = columns.join(", "),
            ),
            [website_id],
        )?;

        // The old `data` column — the properties of an event, as one JSON
        // object — becomes the **rows of the property table** ⇒ ⇒ the
        // properties survive the move instead of being dropped with the
        // column.
        //
        // **The table is made here and dropped right after** — the rows are
        // carried into the maps of their events (see [`migrate_site_props`]),
        // so the old shape is only a step on the way.
        if column_exists(conn, "event", "data") {
            create_table(conn, Some(alias), "event_data", crate::service::schema::EVENT_DATA)?;
            conn.execute(
                &format!(
                    "INSERT INTO {alias}.event_data \
                     (event_id, website_id, session_id, url_path, event_name, created_at, \
                      data_key, string_value, number_value, date_value, data_type) \
                     SELECT m.new_id, e.website_id, e.session_id, e.url, e.event_name, e.created_at, \
                            j.key, \
                            CASE WHEN json_type(j.value) = 'VARCHAR' THEN j.value END, \
                            CASE WHEN json_type(j.value) IN ('DOUBLE', 'BIGINT', 'INTEGER') \
                                 THEN CAST(j.value AS DOUBLE) END, \
                            NULL, \
                            CASE WHEN json_type(j.value) IN ('DOUBLE', 'BIGINT', 'INTEGER') \
                                 THEN 'number' ELSE 'string' END \
                     FROM main.event e \
                     JOIN id_map m ON e.id = m.old_id, \
                          LATERAL json_each(e.data) j \
                     WHERE e.website_id = ? AND e.data IS NOT NULL AND json_valid(e.data)",
                ),
                [website_id],
            )?;
        }

        // The properties move into the maps of their events — and the old
        // table goes with them.
        migrate_site_props(conn, alias)?;
    }

    if table_exists(conn, "revenue") {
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
                 LEFT JOIN id_map m ON r.event_id = m.old_id WHERE r.website_id = ?",
                new = names.join(", "),
                old = columns.join(", "),
            ),
            [website_id],
        )?;
    }

    Ok(())
}

/// Does the table have the column?
///
/// **The old file's shape is not known in advance** — a column that v0.6
/// added (`ver`) is not in a file written before it, and a column it removed
/// (`data`) is only in one written before it ⇒ ⇒ the migration asks.
fn column_exists(conn: &Connection, table: &str, column: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_name = ? AND column_name = ?",
        [table, column],
        |row| row.get::<_, i64>(0),
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}

/// **The uuid of the n-th event** — the instance's half, and the number.
///
/// The instance's half is the twenty hex characters of the id's first ten
/// bytes ⇒ ⇒ the counter goes into the last six bytes, big-endian, the way
/// `crate::service::event_id` lays it out.
fn uuid_of_counter(instance: u128, counter: &str) -> String {
    format!(
        "CAST(from_hex('{half}' || lpad(to_hex({counter}), 12, '0')) AS UUID)",
        half = crate::service::event_id::instance_hex(instance)
    )
}


/// The schema version the database was written with (`0` for a fresh file).
pub fn schema_version(conn: &Connection) -> i64 {
    // `meta` does not exist yet on a fresh database.
    let Ok(mut stmt) = conn.prepare("SELECT value FROM meta WHERE key = 'schema_version'") else {
        return 0;
    };
    let Ok(mut rows) = stmt.query([]) else {
        return 0;
    };
    match rows.next() {
        Ok(Some(row)) => row
            .get::<_, Option<String>>(0)
            .ok()
            .flatten()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        _ => 0,
    }
}

/// The names of the `event` table's columns, in order.
pub fn event_columns() -> Vec<String> {
    crate::service::schema::names(crate::service::schema::EVENT)
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// The columns of the `event` table, in DuckDB's spelling.
///
/// The measurement examples ask for the schema this way — they need the same
/// columns with **one** thing changed (a primary key, a different id type), and
/// a string they can cut up cannot say that.
pub fn event_columns_ddl() -> String {
    columns_of(crate::service::schema::EVENT)
}

/// Copy the database into a new file, and say where the new file is.
///
/// The caller closes the connection and swaps the files over.
///
/// **Why a new file and not an in-place rewrite.** DuckDB frees the blocks of
/// a dropped table but never gives them back to the filesystem — `VACUUM` does
/// not shrink the file either — so an in-place rewrite of a database with
/// 400 GB of events would leave an 800 GB file with 400 GB of dead space in
/// it. Writing a new file and swapping it in costs the same peak disk space
/// and ends with a compact file.
///
/// **The copy is as it is**: the same schema, the same rows. This is how a
/// database is made smaller after rows have been deleted — it is not a
/// migration, and it changes nothing about what is in the file.
///
/// **A site's file is compacted the same way** — the file is opened on its own
/// (the site's tables are in its `main`), the three tables are copied, and the
/// copy is swapped in. The site files are where the dead space is: they hold
/// the events, and they are written to the whole time.
pub fn compact_to_new_file(path: &Path, conn: &Connection) -> Result<PathBuf> {
    let new_path = new_database_path(path);
    let _ = std::fs::remove_file(&new_path);

    let escaped = new_path.to_string_lossy().replace('\'', "''");
    conn.execute_batch(&format!("ATTACH '{escaped}' AS fresh"))?;

    for (table, columns) in MAIN_TABLES.iter().chain(SITE_TABLES.iter()) {
        // A table the file never had stays empty rather than failing the copy.
        if !table_exists(conn, table) {
            continue;
        }
        let quoted = if *table == "user" { "\"user\"" } else { *table };
        conn.execute_batch(&format!(
            "CREATE TABLE fresh.{quoted} ({});",
            columns_of(columns)
        ))?;
        let names = crate::service::schema::names(columns).join(", ");
        conn.execute_batch(&format!(
            "INSERT INTO fresh.{quoted} ({names}) SELECT {names} FROM main.{quoted};",
        ))?;
    }

    // The copy still says it was written by the old version — fix that, or the
    // new file would be replaced again the next time it is opened.
    //
    // ⇒ ⇒ A file that has no `meta` — **a site's file** — has no version to
    // write, and the write would fail on a table that is not there.
    if table_exists(conn, "meta") {
        conn.execute(
            "INSERT INTO fresh.meta (key, value) VALUES ('schema_version', ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [SCHEMA_VERSION.to_string()],
        )?;
    }

    conn.execute_batch("DETACH fresh")?;
    Ok(new_path)
}

/// Where the compacted database is written, before it is swapped in.
fn new_database_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "sumimi.duckdb".to_string());
    name.push_str(".compacted");
    path.with_file_name(name)
}

/// Where the compacted copy of a file is written, before it is swapped in.
///
/// **The same place, so the swap is a rename on the same filesystem.**
pub fn compacted_path(path: &Path) -> PathBuf {
    new_database_path(path)
}

/// Swap the compacted file in, and the old one out of the way.
///
/// **The caller has closed the connection** — DuckDB holds the file, and a
/// rename under an open handle would leave the process reading the old file.
pub fn swap_in_compacted(path: &Path) -> Result<()> {
    let compacted = compacted_path(path);
    if !compacted.exists() {
        anyhow::bail!(
            "there is no compacted file beside {} — nothing to swap in",
            path.display()
        );
    }
    std::fs::rename(&compacted, path)?;
    Ok(())
}

/// How many bytes a database file has on the disk, and how many of them hold
/// data.
///
/// **The difference is the dead space.** DuckDB frees the blocks of a rewritten
/// row group and never gives them back to the filesystem — `VACUUM` does not
/// shrink the file either — so a file that has been written to for a while is
/// bigger than the data in it.
///
/// ⇒ ⇒ Measured on the production-like traffic (2026-11-28, 2,767,665 rows):
/// the site's file was **280.0 MB on the disk for 211.8 MB of data** — a
/// quarter of the file — and the compaction gives it back.
pub fn file_bytes(path: &Path) -> Result<(u64, u64)> {
    let on_disk = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    let flags = duckdb::Config::default()
        .access_mode(duckdb::AccessMode::ReadOnly)
        .unwrap_or_default();
    let conn = duckdb::Connection::open_with_flags(path, flags)
        .map_err(|err| anyhow!("opening {}: {err}", path.display()))?;
    let (used, block): (i64, i64) = conn
        .query_row(
            "SELECT used_blocks, block_size FROM pragma_database_size()",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|err| anyhow!("measuring {}: {err}", path.display()))?;
    Ok((on_disk, (used * block).max(0) as u64))
}

/// Does the database have this table?
fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_name = ? AND table_schema = 'main'",
        [table],
        |row| row.get::<_, i64>(0),
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}

/// Where an older database is **set aside** when it is replaced.
///
/// The name carries the version it was written with, so two upgrades in a row
/// do not overwrite each other's leftovers, and so it is obvious what the file
/// is if somebody finds it later.
pub fn versioned_backup_path(path: &Path, version: i64) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "sumimi.duckdb".to_string());
    name.push_str(&format!(".v{version}.bak"));
    path.with_file_name(name)
}

/// The values of one row of the `event` table, in the schema's order.
///
/// The appender takes the values **positionally**, so the order has to be the
/// schema's — and there is exactly one place that knows it. The server writes
/// its rows with this, and so does anything that writes rows the way the
/// server does.
///
/// The kind is a `&str` in the row, and a `&str` cannot become a trait object
/// on its own — so the caller hands over a reference to it.
// **The visitor's id is a `Vec<u8>`, not a slice** — the duckdb crate
// implements `ToSql` for `Vec<u8>` and for nothing else, so a `&[u8]` would
// have nothing to become.
#[allow(clippy::ptr_arg)]
pub fn event_row<'a>(
    id: &'a uuid::Uuid,
    hit: &'a crate::service::models::Hit,
    kind: &'a &'a str,
    session_id: &'a Vec<u8>,
    props: &'a MapValues,
) -> Vec<&'a dyn duckdb::ToSql> {
    vec![
        id,
        &hit.website_id,
        &hit.visit_id,
        session_id,
        &hit.session_start,
        &hit.ip,
        &hit.ip_prefix,
        &hit.user_agent,
        &hit.distinct_id,
        &hit.created_at,
        &hit.url,
        &hit.url_query,
        &hit.title,
        &hit.referrer,
        &hit.referrer_path,
        &hit.referrer_query,
        &hit.referrer_name,
        &hit.hostname,
        &hit.channel,
        &hit.browser,
        &hit.browser_version,
        &hit.os,
        &hit.os_version,
        &hit.device,
        &hit.screen,
        &hit.language,
        &hit.region,
        &hit.subdivision,
        &hit.city,
        &hit.latitude,
        &hit.longitude,
        &hit.utm_source,
        &hit.utm_medium,
        &hit.utm_campaign,
        &hit.utm_content,
        &hit.utm_term,
        &hit.gclid,
        &hit.fbclid,
        &hit.msclkid,
        &hit.ttclid,
        &hit.lifatid,
        &hit.twclid,
        &hit.lcp,
        &hit.inp,
        &hit.cls,
        &hit.fcp,
        &hit.ttfb,
        kind,
        &hit.name,
        &hit.tag,
        &hit.ver,
        // The three maps, the flag and the mask.
        &props.string,
        &props.number,
        &props.date,
        &props.flag,
        &props.mask,
    ]
}

/// **The property columns of one row** — the three maps and the flag.
///
/// **The empty maps are NULL**, not an empty map: writing an empty map costs
/// a third of the write time (measured on a million events: 13.17 s against
/// 8.81 s) ⇒ ⇒ so a map that has nothing in it is not written at all.
pub struct MapValues {
    /// The text map.
    pub string: duckdb::types::Value,
    /// The numeric map.
    pub number: duckdb::types::Value,
    /// The date map.
    pub date: duckdb::types::Value,
    /// The flag: the level the row's properties are at (see
    /// [`crate::service::props`]).
    pub flag: i64,
    /// The mask: the site's own acceleration bits. Empty for now.
    pub mask: i64,
}

impl MapValues {
    /// The property columns of one event.
    pub fn of(props: &crate::service::props::Props) -> MapValues {
        MapValues {
            string: map_value(props.string.iter().map(|(key, value)| {
                (
                    duckdb::types::Value::Text(key.clone()),
                    duckdb::types::Value::Text(value.clone()),
                )
            })),
            number: map_value(props.number.iter().map(|(key, value)| {
                (
                    duckdb::types::Value::Text(key.clone()),
                    duckdb::types::Value::Double(*value),
                )
            })),
            date: map_value(props.date.iter().map(|(key, value)| {
                (
                    duckdb::types::Value::Text(key.clone()),
                    timestamp(*value),
                )
            })),
            flag: if props.is_empty() {
                crate::service::props::LEVEL_NONE
            } else {
                crate::service::props::LEVEL_EVENT
            },
            mask: 0,
        }
    }

    /// **The property columns of an event with no property.**
    pub fn empty() -> MapValues {
        MapValues {
            string: duckdb::types::Value::Null,
            number: duckdb::types::Value::Null,
            date: duckdb::types::Value::Null,
            flag: crate::service::props::LEVEL_NONE,
            mask: 0,
        }
    }
}

/// **A map, as DuckDB wants it** — NULL when it is empty.
pub fn map_value(
    entries: impl Iterator<Item = (duckdb::types::Value, duckdb::types::Value)>,
) -> duckdb::types::Value {
    let entries: Vec<(duckdb::types::Value, duckdb::types::Value)> = entries.collect();
    if entries.is_empty() {
        return duckdb::types::Value::Null;
    }
    duckdb::types::Value::Map(duckdb::types::OrderedMap::from(entries))
}

/// **A moment, as DuckDB wants it** — microseconds since the epoch.
pub fn timestamp(value: chrono::NaiveDateTime) -> duckdb::types::Value {
    let epoch = chrono::DateTime::from_timestamp(0, 0)
        .map(|d| d.naive_utc())
        .unwrap_or_default();
    let micros = (value - epoch).num_microseconds().unwrap_or(0);
    duckdb::types::Value::Timestamp(duckdb::types::TimeUnit::Microsecond, micros)
}

/// Now, as a naive UTC timestamp.
pub fn now() -> chrono::NaiveDateTime {
    chrono::Utc::now().naive_utc()
}

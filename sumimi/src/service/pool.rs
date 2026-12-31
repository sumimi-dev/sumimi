//! Database access.
//!
//! DuckDB is a single-writer, embedded database, and one of its behaviours shapes this
//! design completely: **a connection keeps the snapshot it was opened with**. A
//! connection that queried before a write never sees that write.
//!
//! That was measured, not guessed (`examples/snapshot_probe.rs`):
//!
//! | |
//! | --- |
//! | a connection that queried before the write | never sees the write — not even after a checkpoint |
//! | a connection opened after the write | sees it — until the older connection is closed, when it stops |
//! | after everything is closed and reopened | the rows are there (nothing is lost) |
//!
//! So a second connection would show the dashboard **stale numbers**, and the
//! numbers would change under the reader's feet depending on when it happened to
//! look. That is not a thing a dashboard can live with.
//! So the DuckDB backend uses **one connection**: the writer and the dashboard share
//! it, which is what makes the dashboard's numbers fresh and the writes durable.
//! The requests are serialised — that is the price of the engine, and the reason
//! the report cache (the instance store, in SQLite) matters: the dashboard's
//! repeated questions are answered without touching DuckDB at all.
//!
//! The other two engines do not have this problem and do use a pool of readers:
//! SQLite in WAL mode gives every read a fresh snapshot, and PostgreSQL has had
//! proper MVCC for thirty years.
//!
//! DuckDB's own settings (the memory limit, the thread count, the temporary
//! directory) are **global** to the database, so a pool of connections would cost
//! connections, not memory.
//!
//! The CLI opens the file read-only instead (see `cli/src/main.rs`), because a snapshot
//! is exactly what an offline analysis wants.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

use anyhow::Result;
use duckdb::Connection;

use crate::service::storage::Layout;

/// The settings every connection is opened with.
///
/// They are global in DuckDB, so setting them on one connection sets them for
/// all of them — but they are applied to each new connection anyway, so a
/// connection opened on its own behaves the same.
#[derive(Debug, Clone)]
struct Settings {
    memory_limit: String,
    flush_threshold: String,
    temp_limit: String,
    threads: usize,
}

/// A pool of connections.
///
/// The connections are opened lazily and handed out one at a time. When the
/// pool is empty and the limit is reached, the caller waits for a connection to
/// come back.
///
/// This is what the **SQLite** backend uses: in WAL mode a reader gets a fresh
/// snapshot on every read, so a pooled connection is never stale, and many
/// readers can work next to the one writer.
pub struct Pool<T> {
    /// The connections that are free.
    idle: Mutex<Vec<T>>,
    /// Woken up when a connection comes back.
    signal: Condvar,
    /// How many connections exist in total.
    live: AtomicUsize,
    /// How many there may be.
    max: usize,
}

impl<T> Pool<T> {
    /// A pool of at most `max` connections.
    pub fn new(max: usize) -> Self {
        Self {
            idle: Mutex::new(Vec::new()),
            signal: Condvar::new(),
            live: AtomicUsize::new(0),
            max: max.max(1),
        }
    }

    /// Take a connection, opening a new one if the pool allows it.
    pub fn take(&self, open: impl Fn() -> Result<T>) -> Result<T> {
        let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(connection) = idle.pop() {
                return Ok(connection);
            }
            if self.live.load(Ordering::SeqCst) < self.max {
                self.live.fetch_add(1, Ordering::SeqCst);
                drop(idle);
                return match open() {
                    Ok(connection) => Ok(connection),
                    Err(err) => {
                        self.live.fetch_sub(1, Ordering::SeqCst);
                        Err(err)
                    }
                };
            }
            // Every connection is busy: wait for one to come back.
            idle = self.signal.wait(idle).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Give a connection back.
    pub fn give(&self, connection: T) {
        self.idle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(connection);
        self.signal.notify_one();
    }
}

/// A connection that goes back into the pool when it is dropped.
///
/// The connection comes back even when the query panics — otherwise a panic
/// would quietly shrink the pool.
pub struct Pooled<'a, T> {
    /// The pool the connection goes back into.
    pub pool: &'a Pool<T>,
    /// The connection itself.
    pub connection: Option<T>,
}

impl<T> Pooled<'_, T> {
    /// The connection that was taken.
    pub fn get(&self) -> &T {
        self.connection.as_ref().expect("the connection is there")
    }
}

impl<T> Drop for Pooled<'_, T> {
    fn drop(&mut self) {
        if let Some(connection) = self.connection.take() {
            self.pool.give(connection);
        }
    }
}

/// The Sumimi database handle.
///
/// One connection, guarded by a mutex: the writer and the dashboard share it.
/// See the module documentation for why DuckDB cannot have more than one.
pub struct Db {
    /// The data file — the path the orgs' folders are found from.
    pub(crate) path: PathBuf,
    memory_limit: String,
    /// The one and only connection.
    conn: Mutex<Connection>,
    /// The ids of the rows of the fact table.
    ///
    /// The id is a **Snowflake-style** id: eight bytes, time-ordered, so the
    /// shards of the cold tier compress it away (`crate::service::event_id` has the
    /// numbers). It is handed out from memory instead of being asked for
    /// (`SELECT COALESCE(MAX(event_id), 0) + 1 FROM website_event`) on every
    /// batch. That query costs **0.24 ms**, which is 18% of the cost of a small
    /// batch, and it grows with the table (0.25 ms at a thousand rows, 0.58 ms
    /// at a million).
    ///
    /// The generator holds the last id it handed out — the id carries the clock
    /// and the sequence in it, so there is nothing else to keep. It is seeded
    /// from the tables when the database is opened, so the ids stay above the
    /// ones already in use — and across the sites, since the seed is the
    /// largest id **any** of them holds.
    pub(crate) event_ids: crate::service::event_id::Generator,
    /// The visit ids — the counter that mints them.
    ///
    /// It is a **second counter**, in the visit layout (version 9): the event
    /// ids and the visit ids are separate spaces, so the same number never
    /// means two things.
    pub(crate) visit_ids: crate::service::event_id::Generator,
    /// How the fact tables are reached.
    layout: Layout,
    /// The cold tier — the shards beside the file.
    ///
    /// It is where the rows go when they leave the hot tier, and where the
    /// reports read them from.
    cold: crate::service::cold::Cold,
    /// The sites whose file is attached.
    sites: Mutex<HashSet<String>>,
    /// The cold tier in a bucket — when the shards live there instead of
    /// beside the file.
    remote: Mutex<Option<crate::service::cold::Remote>>,
    /// **Which org each site belongs to** — the site is the key, the org is
    /// the value.
    ///
    /// **The org says where the site's file is** (schema v19): the facts of a
    /// site live in its org's folder ⇒ ⇒ and the map is what finds it ⇒ ⇒
    /// and the same map is given to the cold tier, whose shards live in the
    /// same folder.
    orgs: Mutex<HashMap<String, String>>,
    /// The org a site with no org of its own belongs to.
    pub(crate) default_org: String,
    /// The orgs whose file is attached.
    orgs_attached: Mutex<HashSet<String>>,
    /// **The org of each watched server** — the checks live in the org's
    /// file ⇒ ⇒ ⇒.
    target_orgs: Mutex<HashMap<String, String>>,
}

/// **The orgs, reconciled** — the registry's copy is refreshed from the
/// control plane's answer, and the files move into the folders it names.
///
/// **The control plane is the authority** ⇒ ⇒ the registry's `org_id` column
/// is written from it ⇒ ⇒ and the two cannot drift ⇒ ⇒ ⇒.
///
/// **The files move** ⇒ ⇒ — the site's file and its shards ⇒ ⇒ — so an
/// instance that is still in the old shape becomes one whose orgs' folders
/// hold everything ⇒ ⇒ ⇒.
///
/// **It runs on a read-only connection too** ⇒ ⇒ (the registry's column is
/// then left alone, but the files still move ⇒ ⇒ — and the map in memory is
/// enough for the reads ⇒ ⇒ ⇒).
fn reconcile_orgs(
    path: &Path,
    conn: &Connection,
    orgs: &crate::service::db::Orgs,
    extension: &str,
) -> Result<crate::service::db::Orgs> {
    let mut owned = crate::service::db::website_orgs(conn)?;
    if !crate::service::db::is_read_only(conn) {
        for (site, org) in &orgs.sites {
            if owned.get(site) != Some(org) {
                crate::service::db::set_website_org(conn, site, org)?;
            }
        }
    }
    for (site, org) in &orgs.sites {
        owned.insert(site.clone(), org.clone());
    }
    let resolved = crate::service::db::Orgs {
        default: orgs.default.clone(),
        sites: owned,
        targets: orgs.targets.clone(),
        self_site: orgs.self_site.clone(),
    };
    let site_ids = crate::service::db::site_ids(conn)?;
    // **Every site has an org** ⇒ ⇒ — the ones with none of their own go into
    // the instance's own org ⇒ ⇒ ⇒.
    //
    // **This matters for the cold tier** ⇒ ⇒: the shards of a site live in
    // its org's tree ⇒ ⇒ and a site that is in no map would be looked for in
    // the instance's own tree ⇒ ⇒ ⇒ — where it is not ⇒ ⇒ ⇒.
    let mut every = resolved.sites.clone();
    for site in &site_ids {
        every
            .entry(site.clone())
            .or_insert_with(|| resolved.default.clone());
    }
    crate::service::db::migrate_layout(path, &site_ids, &resolved, extension)?;

    // **The special site's data, if it is lying outside the layout** ⇒ ⇒ it
    // is merged in ⇒ ⇒ — one copy, and the backup sees it ⇒ ⇒.
    //
    // **The layout change moves the files of the sites the registry knows**
    // ⇒ ⇒ and a site the registry has lost is left behind ⇒ ⇒ — so this is
    // the one site that is checked on its own ⇒ ⇒ (see
    // [`crate::service::db::merge_special_site`]).
    if let Some(self_site) = resolved.self_site.as_ref() {
        let org = resolved.org_of(self_site);
        if crate::service::db::merge_special_site(conn, path, self_site, &org, extension)? {
            tracing::warn!(
                "the data of the instance's own site {} was outside the layout — it is merged in \
                 now, and the old copy is gone",
                self_site
            );
        }
    }
    Ok(crate::service::db::Orgs {
        default: resolved.default,
        sites: every,
        targets: resolved.targets,
        self_site: resolved.self_site,
    })
}

/// Where an extension is, if it is shipped with the product.
///
/// **Next to the executable** (in `extensions/`) or where
/// `SUMIMI_EXTENSIONS_DIR` says ⇒ ⇒ the product does not need the network to
/// read a remote cold tier.
pub(crate) fn extension(name: &str) -> Option<std::path::PathBuf> {
    let mut roots: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(directory) = std::env::var("SUMIMI_EXTENSIONS_DIR") {
        roots.push(std::path::PathBuf::from(directory));
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            roots.push(directory.join("extensions"));
        }
    }
    for root in roots {
        // **The compressed one first** — it is a third of the size, and
        // DuckDB loads it as it is.
        for name in [
            format!("{name}.duckdb_extension.gz"),
            format!("{name}.duckdb_extension"),
        ] {
            let path = root.join(name);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// The instance field of the event ids.
///
/// It comes from the environment when it is set — two nodes writing into the
/// same instance have to have different fields, or they hand out the same ids
/// — and from the instance's own bookkeeping otherwise. An instance that has
/// neither draws one from the operating system and records it, so the next
/// start finds the same one.
fn event_id_instance(conn: &Connection) -> u128 {
    if let Some(half) = crate::service::config::event_id_instance_override() {
        remember_event_id_instance(conn, half);
        return half;
    }
    if let Some(half) = crate::service::db::event_id_instance(conn) {
        return half;
    }
    let used = crate::service::db::used_event_id_instances(conn);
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
    if let Err(error) = crate::service::db::remember_event_id_instance(conn, half) {
        tracing::warn!(
            %error,
            half = crate::service::event_id::instance_hex(half),
            "the instance half of the event ids could not be recorded — the next start will draw another one"
        );
    }
}

impl Db {
    /// Wrap an existing connection (used by the CLI, which opens the file itself).
    ///
    /// **The layout is read from the file**: a database that holds the fact
    /// table itself is the flat shape, and one that does not is the shape of
    /// an instance — the facts are in the sites' files, and they are attached
    /// here.
    pub fn from_connection(path: &Path, conn: Connection) -> Result<Self> {
        let layout = Self::detect_layout(&conn);
        let instance = event_id_instance(&conn);
        // **The orgs** — the registry's own copy (the control plane is not
        // here: this is the CLI, opening the file on its own) ⇒ ⇒ and the
        // files move into the folders it names ⇒ ⇒ (an instance that is still
        // in the old shape becomes one whose orgs' folders hold everything).
        let orgs: std::collections::HashMap<String, String> =
            reconcile_orgs(path, &conn, &crate::service::db::Orgs::default(), "duckdb")
                .map(|orgs| orgs.sites)
                .unwrap_or_default();
        let db = Self {
            path: path.to_path_buf(),
            cold: crate::service::cold::Cold::beside(path),
            memory_limit: "0B".to_string(),
            conn: Mutex::new(conn),
            event_ids: crate::service::event_id::Generator::new(instance),
            visit_ids: crate::service::event_id::Generator::with_version(
                crate::service::event_id::VISIT_VERSION,
                instance,
            ),
            layout,
            sites: Mutex::new(HashSet::new()),
            remote: Mutex::new(None),
            orgs: Mutex::new(orgs.clone()),
            default_org: crate::service::db::NO_ORG.to_string(),
            orgs_attached: Mutex::new(HashSet::new()),
            target_orgs: Mutex::new(HashMap::new()),
        };
        db.cold.set_orgs(&orgs);
        db.attach_all_sites()?;
        let counter = db.largest_counter()?;
        let visits = db.largest_visit_counter()?;
        Ok(Self {
            event_ids: crate::service::event_id::Generator::with_counter(instance, counter),
            visit_ids: crate::service::event_id::Generator::with_version_counter(
                crate::service::event_id::VISIT_VERSION,
                instance,
                visits,
            ),
            ..db
        })
    }

    /// Is the fact table in this database, or in a file per site?
    fn detect_layout(conn: &Connection) -> Layout {
        let found = conn
            .query_row(
                "SELECT count(*) FROM information_schema.tables \
                 WHERE table_name = 'website_event' AND table_catalog = 'main'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0);
        if found > 0 {
            Layout::Flat
        } else {
            Layout::PerSite
        }
    }

    /// How the fact tables are reached.
    /// The cold tier of this instance — the shards beside the file.
    pub fn cold(&self) -> &crate::service::cold::Cold {
        &self.cold
    }

    /// The dialect the reports are written in.
    ///
    /// It knows the cold tier ⇒ ⇒ the reports read the hot rows and the cold
    /// ones as one table ⇒ ⇒ the 口径 does not know where the rows live.
    pub fn dialect(&self) -> crate::service::reports::Duck {
        let mut remote = self
            .remote
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        // **An address cannot be globbed** ⇒ ⇒ the list of the shards comes
        // from the manifest beside them ⇒ ⇒ one request per report.
        if let Some(remote) = remote.as_mut() {
            if remote.url.is_some() {
                let sites = self
                    .with_read(crate::service::db::site_ids)
                    .unwrap_or_default();
                for site in sites {
                    if let Err(error) = remote.load_manifest(&site) {
                        tracing::warn!(%error, "the manifest of the cold tier could not be read");
                    }
                }
            }
        }
        crate::service::reports::Duck::new(self.layout())
            .with_cold(Some(self.cold.clone()))
            .with_remote(remote)
    }

    /// **The uptime's rows in the cold tier** — the shards of the uptime's
    /// own tree.
    ///
    /// **The uptime is not a site** ⇒ ⇒ its checks live in the main file ⇒ ⇒
    /// but the cold tier's shape is per site (a directory, a manifest, a
    /// retention) ⇒ ⇒ so the uptime has a tree of its own (see
    /// [`crate::service::cold::UPTIME_SITE`]) ⇒ ⇒ and its manifest is its own ⇒ ⇒ ⇒.
    ///
    /// `None` when there is nothing to read — the panel then reads the hot
    /// rows alone, which is what it did before the cold tier held the
    /// uptime's checks.
    pub fn uptime_read_expr(&self, org: &str) -> Option<String> {
        let remote = self
            .remote
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(mut remote) = remote {
            // **An address cannot be globbed** ⇒ ⇒ the list of the shards comes
            // from the manifest beside them.
            if remote.url.is_some() {
                if let Err(error) = remote.load_manifest(&self.cold.cold_key(crate::service::cold::UPTIME_SITE)) {
                    tracing::warn!(%error, "the manifest of the uptime's cold tier could not be read");
                }
            }
            let expr = remote.read_expr(&self.cold.cold_key(crate::service::cold::UPTIME_SITE), "uptime_check");
            if expr.is_empty() {
                return None;
            }
            return Some(expr);
        }
        self.cold.uptime_read_expr(org, "uptime_check")
    }

    /// Read the cold tier from a bucket instead of from beside the file.
    ///
    /// **The connection learns the bucket** ⇒ ⇒ the S3 settings and the
    /// extension that speaks it. The metadata cache is turned on: without it
    /// every query fetches the footer of every shard again (measured on R2:
    /// 1.5 seconds against sixty shards, four milliseconds with it).
    pub fn set_remote(&self, remote: Option<crate::service::cold::Remote>) -> Result<()> {
        let conn = self.conn.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(remote) = &remote {
            // **The extension is shipped with the product** ⇒ ⇒ a box without
            // internet can still read a remote cold tier. The install is the
            // fallback — it needs the network.
            //
            // **A shipped extension that does not load is not the end** — it is
            // built for one DuckDB version and refuses another ⇒ ⇒ an
            // installation that kept the old file falls back to the one that
            // matches the engine.
            let shipped = extension("httpfs").filter(|path| {
                let path = path.to_string_lossy().replace('\'', "''");
                // **INSTALL from the path, then LOAD by name** — DuckDB
                // refuses to `LOAD` a file whose name does not end in
                // `.duckdb_extension`, and the shipped one is the compressed
                // form. The install decompresses it into the extension
                // directory, and the name loads from there.
                conn.execute_batch(&format!("INSTALL '{path}'")).is_ok()
                    && conn.execute_batch("LOAD httpfs").is_ok()
            });
            if shipped.is_none() {
                conn.execute_batch("LOAD httpfs").or_else(|_| {
                    conn.execute_batch("INSTALL httpfs; LOAD httpfs")
                })?;
            }
            for (name, value) in remote.settings() {
                conn.execute_batch(&format!(
                    "SET {name} = '{}'",
                    value.replace('\'', "''")
                ))?;
            }
            conn.execute_batch("SET enable_http_metadata_cache=true")?;
        }
        *self.remote.lock().unwrap_or_else(|error| error.into_inner()) = remote;
        Ok(())
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// Open the database (creating it if needed) and make sure the schema exists.
    pub fn open(path: &Path, memory_limit: &str) -> Result<Self> {
        Self::open_with(path, memory_limit, "32MB", "2GB", 0, &crate::service::db::Orgs::default())
    }

    /// Open the database and apply the full set of DuckDB settings.
    ///
    /// **The orgs say where the sites live** (schema v19): the map is the
    /// control plane's answer to "which org owns which site" ⇒ ⇒ and the
    /// files are moved into the orgs' folders ⇒ ⇒ and the registry is written
    /// from it ⇒ ⇒ so the data plane's copy of the ownership cannot drift
    /// from the control plane's.
    pub fn open_with(
        path: &Path,
        memory_limit: &str,
        flush_threshold: &str,
        temp_limit: &str,
        threads: usize,
        orgs: &crate::service::db::Orgs,
    ) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    anyhow::anyhow!("creating database directory {}: {e}", parent.display())
                })?;
            }
        }

        let settings = Settings {
            memory_limit: memory_limit.to_string(),
            flush_threshold: flush_threshold.to_string(),
            temp_limit: temp_limit.to_string(),
            threads,
        };

        let mut conn = Connection::open(path)
            .map_err(|e| anyhow::anyhow!("opening duckdb database {}: {e}", path.display()))?;
        Self::configure(&conn, &settings)?;

        // An older database is **replaced**, not migrated — with one exception.
        //
        // The shape of the session id changed (sixteen bytes → eight), and the
        // rows of an old file cannot be carried over: the id means something
        // different now, and the site's registrations live in the same file. So
        // the old file is **set aside** under its own version number and an
        // empty one takes its place — the analysis data and the registrations
        // are not carried over, but nothing is destroyed either.
        //
        // **v11 is the exception**: the change to v12 is a change of *shape* —
        // the facts move into a file per site, and five columns are renamed —
        // and neither of those changes what a row *means*. ⇒ ⇒ So the rows
        // are carried over: they move into their site's file, and the old file
        // is kept beside the new one.
        let version = crate::service::db::schema_version(&conn);
        if version > 0 && version < crate::service::db::SCHEMA_VERSION {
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
                let rebuilt = crate::service::db::split_into_sites(path, &conn, instance)?;
                // The old file is locked by this connection — close it before the swap.
                drop(conn);
                std::fs::rename(path, &backup).map_err(|e| {
                    anyhow::anyhow!(
                        "setting the old database {} aside as {}: {e}",
                        path.display(),
                        backup.display()
                    )
                })?;
                std::fs::rename(&rebuilt, path).map_err(|e| {
                    anyhow::anyhow!(
                        "putting the new database {} in place: {e}",
                        path.display()
                    )
                })?;
                conn = Connection::open(path).map_err(|e| {
                    anyhow::anyhow!("opening the new duckdb database {}: {e}", path.display())
                })?;
                Self::configure(&conn, &settings)?;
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
                conn.execute_batch("ALTER TABLE website ADD COLUMN settings VARCHAR;")?;
                crate::service::db::write_version(&conn, None)?;
            } else if version == 14 {
                // **v14 → v15**: the properties move into the event row.
                //
                // **The rows are carried over** — the main file holds the
                // sites and the bookkeeping, and neither changes; the site's
                // own file is migrated when it is attached (see
                // [`crate::service::db::migrate_site_props`]).
                tracing::warn!(
                    "the database {} was written by schema v{version}: the properties move into \
                    the event row — the rows are carried over",
                    path.display()
                );
                crate::service::db::write_version(&conn, None)?;
            } else if version == 15 {
                // **v15 → v16**: the site owner's own id is renamed, and it
                // stops being a hash.
                //
                // **The rows are carried over** — the main file holds the
                // sites and the bookkeeping, and neither changes; the site's
                // own file is migrated when it is attached (see
                // [`crate::service::db::migrate_site_distinct_id`]).
                tracing::warn!(
                    "the database {} was written by schema v{version}: the site owner's own id \
                    is renamed and stored as it was sent — the rows are carried over",
                    path.display()
                );
                crate::service::db::write_version(&conn, None)?;
            } else if version == 16 {
                // **v16 → v17**: the geography's columns are renamed.
                //
                // **The rows are carried over** — the header the proxy sends
                // is the header it sent; only its name in our vocabulary
                // changes. The site's own file is migrated when it is
                // attached (see [`crate::service::db::migrate_site_geo`]).
                tracing::warn!(
                    "the database {} was written by schema v{version}: the geography's columns \
                    are renamed — the rows are carried over",
                    path.display()
                );
                conn.execute_batch(
                    "ALTER TABLE website RENAME COLUMN country_header TO region_header;",
                )?;
                crate::service::db::write_version(&conn, None)?;
            } else if version == 17 {
                // **v17 → v18**: the flag becomes a level, and the mask column
                // appears.
                //
                // **The rows are carried over** — the main file holds the
                // sites and the bookkeeping, and neither changes; the site's
                // own file is migrated when it is attached (see
                // [`crate::service::db::migrate_site_flag`]).
                tracing::warn!(
                    "the database {} was written by schema v{version}: the flag becomes a level \
                    and the mask column appears — the rows are carried over",
                    path.display()
                );
                crate::service::db::write_version(&conn, None)?;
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
                crate::service::db::write_version(&conn, None)?;
            } else {
                tracing::warn!(
                    "the database {} was written by schema v{version}: it is replaced by an empty v{} one — \
                     the analysis data and the site registrations are not carried over; \
                     the old file is kept as {}",
                    path.display(),
                    crate::service::db::SCHEMA_VERSION,
                    backup.display()
                );
                // The old file is locked by this connection — close it before the swap.
                drop(conn);
                std::fs::rename(path, &backup).map_err(|e| {
                    anyhow::anyhow!(
                        "setting the old database {} aside as {}: {e}",
                        path.display(),
                        backup.display()
                    )
                })?;
                conn = Connection::open(path).map_err(|e| {
                    anyhow::anyhow!("opening the new duckdb database {}: {e}", path.display())
                })?;
                Self::configure(&conn, &settings)?;
            }
        }

        // The main file holds the sites and the bookkeeping; the facts live in
        // a file per site.
        crate::service::db::init_main_schema(&conn)?;
        // **The registry's org column** — a file that has not got it yet gets
        // it now (the version ladder above handles the old versions; this
        // covers the files that were written before the column existed and
        // are opened through another path).
        crate::service::db::migrate_website_org(&conn)?;

        // **The orgs** — the control plane's answer is the authority, and the
        // registry's own copy is refreshed from it ⇒ ⇒ so the two cannot
        // drift ⇒ ⇒ and the files move into the folders the answer names.
        let resolved = reconcile_orgs(path, &conn, orgs, "duckdb")?;

        let instance = event_id_instance(&conn);
        let db = Self {
            path: path.to_path_buf(),
            memory_limit: memory_limit.to_string(),
            conn: Mutex::new(conn),
            event_ids: crate::service::event_id::Generator::new(instance),
            visit_ids: crate::service::event_id::Generator::with_version(
                crate::service::event_id::VISIT_VERSION,
                instance,
            ),
            layout: Layout::PerSite,
            cold: crate::service::cold::Cold::beside(path),
            sites: Mutex::new(HashSet::new()),
            remote: Mutex::new(None),
            orgs: Mutex::new(resolved.sites.clone()),
            default_org: resolved.default.clone(),
            orgs_attached: Mutex::new(HashSet::new()),
            target_orgs: Mutex::new(resolved.targets.clone()),
        };
        // **The cold tier knows the orgs too** — the shards live in the same
        // folder as the facts.
        db.cold.set_orgs(&resolved.sites);

        // Every site's file is attached — and created, if it is not there yet.
        db.attach_all_sites()?;
        // **And every org's file** ⇒ ⇒ — the uptime's checks and the
        // telemetry live there ⇒ ⇒ ⇒.
        db.attach_all_orgs()?;
        // **The uptime's checks move into the orgs' files** ⇒ ⇒ — the v19
        // layout had them in the main file ⇒ ⇒ ⇒.
        db.with_write(|conn| {
            crate::service::db::migrate_uptime_checks(conn, &orgs.targets, &orgs.default)
        })?;

        // The ids start above every id that is in use, in any of the files.
        let counter = db.largest_counter()?;
        let visits = db.largest_visit_counter()?;
        Ok(Self {
            event_ids: crate::service::event_id::Generator::with_counter(instance, counter),
            visit_ids: crate::service::event_id::Generator::with_version_counter(
                crate::service::event_id::VISIT_VERSION,
                instance,
                visits,
            ),
            ..db
        })
    }

    /// Attach every site's file — and create it, if it is not there yet.
    ///
    /// ⇒ ⇒ The operator sees **one file per site** beside the main file, which
    /// is the shape the decision (`D-046`) is about.
    pub fn attach_all_sites(&self) -> Result<()> {
        if self.layout != Layout::PerSite {
            return Ok(());
        }
        let ids = self.with_read(crate::service::db::site_ids)?;
        for id in ids {
            self.ensure_site(&id)?;
        }
        Ok(())
    }

    /// **The orgs of the instance** — every org that has a file.
    ///
    /// **The sites' orgs and the watched servers' orgs** ⇒ ⇒ — both have data
    /// in their own folder ⇒ ⇒ ⇒.
    pub fn orgs_of(&self) -> Vec<String> {
        let mut orgs: Vec<String> = self
            .orgs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        orgs.extend(
            self.target_orgs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .cloned(),
        );
        orgs.push(self.default_org.clone());
        orgs.sort();
        orgs.dedup();
        orgs
    }

    /// **The org a site belongs to** — the map first, the default after.
    ///
    /// The map is the data plane's copy of the control plane's answer ⇒ ⇒ and
    /// the default is the instance's own org, for a site that has none.
    pub fn org_of(&self, website_id: &str) -> String {
        self.orgs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(website_id)
            .cloned()
            .unwrap_or_else(|| self.default_org.clone())
    }

    /// **Say which org a site belongs to** — the map, the cold tier and the
    /// registry all learn it at once.
    pub fn set_org(&self, website_id: &str, org_id: &str) {
        self.orgs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(website_id.to_string(), org_id.to_string());
        self.cold.set_org(website_id, org_id);
    }

    /// **Attach every org's file** — the uptime's checks and the telemetry
    /// live there ⇒ ⇒.
    pub fn attach_all_orgs(&self) -> Result<()> {
        for org in self.orgs_of() {
            self.ensure_org(&org)?;
        }
        Ok(())
    }

    /// **The orgs whose file is attached** — the ones that may hold data.
    pub fn attached_orgs(&self) -> Vec<String> {
        let mut orgs: Vec<String> = self
            .orgs_attached
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect();
        orgs.sort();
        orgs
    }

    /// Make sure the org's file is attached, and return its alias.
    pub fn ensure_org(&self, org_id: &str) -> Result<String> {
        // **An empty org is the instance's own** ⇒ ⇒ — the org of a target
        // that has none yet ⇒ ⇒ ⇒.
        let org_id = if org_id.is_empty() {
            self.default_org.as_str()
        } else {
            org_id
        };
        let alias = crate::service::db::org_alias(org_id);
        let mut attached = self.orgs_attached.lock().unwrap_or_else(|e| e.into_inner());
        if attached.contains(org_id) {
            return Ok(alias);
        }
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        crate::service::db::attach_org(&conn, &self.path, org_id)?;
        attached.insert(org_id.to_string());
        Ok(alias)
    }

    /// Make sure the site's file is attached, and return its alias.
    ///
    /// The file is created if it is not there — a site that has never been
    /// written to still gets a file of its own.
    pub fn ensure_site(&self, website_id: &str) -> Result<String> {
        if self.layout != Layout::PerSite {
            return Ok(crate::service::db::site_alias(website_id));
        }
        let mut sites = self.sites.lock().unwrap_or_else(|e| e.into_inner());
        if sites.contains(website_id) {
            return Ok(crate::service::db::site_alias(website_id));
        }
        let org = self.org_of(website_id);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let alias = crate::service::db::attach_site(&conn, &self.path, Some(&org), website_id)?;
        sites.insert(website_id.to_string());
        Ok(alias)
    }

    /// Forget a site — its file is gone.
    pub fn forget_site(&self, website_id: &str) {
        self.sites
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(website_id);
    }

    /// Take a site's file away: the site is gone, and so is its file.
    ///
    /// The file is attached, so it is let go first — and the empty file is
    /// taken away afterwards, so the operator does not see a leftover.
    pub fn drop_site(&self, website_id: &str) -> Result<()> {
        if self.layout != Layout::PerSite {
            return Ok(());
        }
        let alias = crate::service::db::site_alias(website_id);
        // The file is attached — let it go before the file is taken away.
        let _ = self.with_write(|conn| Ok(conn.execute_batch(&format!("DETACH {alias}"))?));
        self.forget_site(website_id);
        let org = self.org_of(website_id);
        let _ = std::fs::remove_file(crate::service::db::site_path(&self.path, &org, website_id, "duckdb"));
        Ok(())
    }

    /// **Move a site to another org** — its file, its shards and its place in
    /// the registry.
    ///
    /// **The files move, the rows do not** ⇒ ⇒ the site's history is the same
    /// rows in the same order ⇒ ⇒ and the site's folder is the org's folder
    /// ⇒ ⇒ which is what makes an org's data one directory ⇒ ⇒ ⇒.
    pub fn move_site(&self, website_id: &str, org_id: &str) -> Result<()> {
        let old = self.org_of(website_id);
        if old == org_id {
            return Ok(());
        }
        // The file is attached — let it go before it is moved.
        let alias = crate::service::db::site_alias(website_id);
        let _ = self.with_write(|conn| Ok(conn.execute_batch(&format!("DETACH {alias}"))?));
        self.forget_site(website_id);

        let from = crate::service::db::site_path(&self.path, &old, website_id, "duckdb");
        let to = crate::service::db::site_path(&self.path, org_id, website_id, "duckdb");
        if from.is_file() {
            crate::service::db::move_with_side_files(&from, &to)?;
        }
        // **The shards move too** — they are the site's history as well.
        let from = crate::service::db::org_site_cold_dir(&self.path, &old, website_id);
        let to = crate::service::db::org_site_cold_dir(&self.path, org_id, website_id);
        if from.is_dir() {
            crate::service::db::move_into(&from, &to)?;
        }
        // **And the registry says so.**
        self.with_write(|conn| crate::service::db::set_website_org(conn, website_id, org_id))?;
        self.set_org(website_id, org_id);
        // The file is attached again — at its new place.
        self.ensure_site(website_id)?;
        Ok(())
    }

    /// The largest counter in use — in the main file or in any site's file.
    ///
    /// It is the **seed** of the generator, not the counter to hand out next:
    /// the generator continues from it, and the counter it hands out is
    /// always above this one.
    fn largest_counter(&self) -> Result<u64> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let instance = self.event_ids.instance();
        // **The high-water mark the instance remembers** — the rows that carry
        // the ids leave the hot tier when they are sealed into shards ⇒ ⇒ the
        // largest id in the tables falls ⇒ ⇒ the counter is seeded from both.
        let mut largest =
            crate::service::db::remembered_counter(&conn, crate::service::db::EVENT_ID_COUNTER);
        largest = largest.max(crate::service::db::largest_counter(&conn, None, instance).unwrap_or(0));
        if self.layout == Layout::PerSite {
            for site in self.sites.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                let alias = crate::service::db::site_alias(site);
                largest = largest.max(
                    crate::service::db::largest_counter(&conn, Some(&alias), instance).unwrap_or(0),
                );
            }
        }
        Ok(largest)
    }

    /// The largest visit counter this instance has used, in any of the files.
    fn largest_visit_counter(&self) -> Result<u64> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let instance = self.event_ids.instance();
        // **The high-water mark the instance remembers** — the same reason as
        // the event ids'.
        let mut largest =
            crate::service::db::remembered_counter(&conn, crate::service::db::VISIT_ID_COUNTER);
        largest = largest.max(
            crate::service::db::largest_visit_counter(&conn, None, instance).unwrap_or(0),
        );
        if self.layout == Layout::PerSite {
            for site in self.sites.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                let alias = crate::service::db::site_alias(site);
                largest = largest.max(
                    crate::service::db::largest_visit_counter(&conn, Some(&alias), instance).unwrap_or(0),
                );
            }
        }
        Ok(largest)
    }

    /// Apply the full set of DuckDB settings.
    fn configure(conn: &Connection, settings: &Settings) -> Result<()> {
        conn.execute_batch(&format!("SET memory_limit='{}'", settings.memory_limit))?;
        // Hand freed memory back to the OS sooner than DuckDB's 128 MB default, so a
        // small box does not stay big after a traffic burst.
        conn.execute_batch(&format!(
            "SET allocator_flush_threshold='{}'",
            settings.flush_threshold
        ))?;
        // A query that spills must not fill the disk.
        conn.execute_batch(&format!(
            "SET max_temp_directory_size='{}'",
            settings.temp_limit
        ))?;
        // A small WAL keeps a crash from losing the last flush, without huge files.
        //
        // Measured (2026-11-09): the threshold does **not** move the peak — over a
        // 60-second run 16 MB and 32 MB both peak at ~235 MB, because the peak is
        // the ingestion's own memory and the WAL's size only decides how often it
        // is written. See `MEMORY.md` §6.
        conn.execute_batch("SET checkpoint_threshold='16MB'")?;

        // Threads are derived from the memory budget: a parallel DISTINCT aggregate
        // needs one hash table per thread.
        let threads = if settings.threads > 0 {
            settings.threads
        } else {
            crate::service::config::threads_for(
                &settings.memory_limit,
                std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
            )
        };
        conn.execute_batch(&format!("SET threads={threads}"))?;
        Ok(())
    }

    /// The database path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The configured DuckDB memory limit.
    pub fn memory_limit(&self) -> &str {
        &self.memory_limit
    }

    /// Open a Parquet archive as an in-memory database.
    ///
    /// The archive is queried in place through `read_parquet()`; it is never imported.
    /// The views carry the same names as the tables, so the DuckDB backend's SQL runs
    /// over an archive unchanged.
    pub fn open_archive(pattern: &str) -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let escape = |value: &str| value.replace('\'', "''");
        let root = pattern.trim_end_matches("/*").trim_end_matches('/');

        for (table, sub, columns) in [
            ("website_event", "events", crate::service::schema::EVENT),
            // The properties are a table of their own ⇒ ⇒ the archive holds
            // them as one too, or the events would come back without what
            // they were about.
            ("event_data", "event_data", crate::service::schema::EVENT_DATA),
            ("revenue", "revenue", crate::service::schema::REVENUE),
        ] {
            let directory = format!("{root}/{sub}");
            if !has_parquet_files(std::path::Path::new(&directory)) {
                // **The table is made anyway, empty** — a site without custom
                // events has no property rows, and a site without revenue has
                // no revenue rows ⇒ ⇒ the archive has no files for them ⇒ ⇒
                // but the reports still ask for them ⇒ ⇒ and a missing table
                // is an error, where an empty one is the answer.
                let ddl = crate::service::schema::columns_ddl(columns, &crate::service::db::Duck);
                conn.execute_batch(&format!("CREATE TABLE {table} ({ddl});"))?;
                continue;
            }
            let glob = format!("{directory}/**/*.parquet");
            conn.execute_batch(&format!(
                "CREATE VIEW {table} AS SELECT * FROM read_parquet('{}')",
                escape(&glob)
            ))?;
        }

        let websites = format!("{root}/websites.parquet");
        let _ = conn.execute_batch(&format!(
            "CREATE VIEW website AS SELECT * FROM read_parquet('{}')",
            escape(&websites)
        ));

        Ok(Self {
            path: PathBuf::from(pattern),
            memory_limit: "0B".to_string(),
            conn: Mutex::new(conn),
            // An archive is read-only; nothing is ever appended to it.
            event_ids: crate::service::event_id::Generator::new(0),
            visit_ids: crate::service::event_id::Generator::with_version(
                crate::service::event_id::VISIT_VERSION,
                0,
            ),
            // The archive is one flat set of files — there is no file per site.
            layout: Layout::Flat,
            // An archive is read-only: it has no cold tier of its own.
            cold: crate::service::cold::Cold::beside(Path::new(&pattern)),
            sites: Mutex::new(HashSet::new()),
            remote: Mutex::new(None),
            // An archive is flat — one set of files, no orgs.
            orgs: Mutex::new(HashMap::new()),
            default_org: crate::service::db::NO_ORG.to_string(),
            orgs_attached: Mutex::new(HashSet::new()),
            target_orgs: Mutex::new(HashMap::new()),
        })
    }

    /// The id of the next row of the `event` table.
    ///
    /// Handed out from memory: the writer is the only one that writes, so the
    /// generator cannot race.
    pub fn next_event_id(&self) -> uuid::Uuid {
        self.event_ids.next()
    }

    /// Run `f` with the connection.
    ///
    /// The dashboard reads on the same connection the writer appends on, so the
    /// numbers it shows are the numbers that were just written.
    pub fn with_read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        f(&conn)
    }

    /// Run `f` with the connection.
    ///
    /// The same as [`Db::with_read`], under the name the archival job uses.
    pub fn with_reader<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.with_read(f)
    }

    /// Run `f` with the connection.
    ///
    /// This is the one that appends. Everything that writes goes through it, so
    /// there is exactly one writer — DuckDB's model anyway.
    pub fn with_write<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        f(&conn)
    }

    /// Run `f` with the connection.
    ///
    /// DuckDB connections cannot be shared between threads, and the database file
    /// is locked by this process anyway.
    pub fn with_connection<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.with_write(f)
    }
}

/// Does a directory (recursively) hold any parquet file?
fn has_parquet_files(directory: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return false;
    };
    for entry in entries.filter_map(|entry| entry.ok()) {
        let path = entry.path();
        if path.is_dir() {
            if has_parquet_files(&path) {
                return true;
            }
        } else if path.extension().and_then(|e| e.to_str()) == Some("parquet") {
            return true;
        }
    }
    false
}

//! The instance store — everything an instance keeps that is **not** analytics.
//!
//! The data plane (the events) is append-only and read as aggregations: a column
//! store is right for it. Everything else an instance holds is the opposite shape:
//!
//! | | |
//! | --- | --- |
//! | **accounts and logins** | small, mutated, needs a transaction and a unique constraint |
//! | **the log** | appended, but read by time and by actor |
//! | **the GSC import** | a bulk dump that must land in one transaction or not at all |
//! | **the query cache** | small, written and read constantly, expires |
//! | **query snapshots** | a saved report, edited and re-run |
//! | **the AI chat** | sessions and messages, appended and read in order |
//!
//! All of that belongs in a **row store with transactions** — SQLite — not in the
//! column store that holds the events. It also means the accounts live in their own
//! small file, so they survive an analytics rebuild and can be backed up in a
//! second.
//!
//! The private edition replaces this store with a PostgreSQL one; the trait is the
//! same, so the API layer does not know which it is talking to.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

/// The instance store — the small, transactional half of an instance.
///
/// The open-source build stores it in SQLite. The private edition can store it in
/// PostgreSQL instead; the trait is the same, so the API layer does not care.
pub trait Instance: Send + Sync {
    /// The account with this name.
    fn account(&self, username: &str) -> Result<Option<Account>>;
    /// Every account.
    fn accounts(&self) -> Result<Vec<Account>>;
    /// Create the account, or replace its password.
    fn set_password(&self, username: &str, password_hash: &str) -> Result<Account>;
    /// Record a sign-in attempt.
    fn record_login(
        &self,
        username: &str,
        ok: bool,
        ip: Option<&str>,
        agent: Option<&str>,
    ) -> Result<()>;
    /// The sign-in attempts, newest first.
    fn logins(&self, limit: i64) -> Result<Vec<LoginRecord>>;

    /// Append a line to the log.
    fn log(&self, entry: &LogEntry) -> Result<()>;
    /// The log, newest first.
    fn logs(&self, kind: Option<&str>, limit: i64) -> Result<Vec<LogEntry>>;

    /// Import a Search Console export — all of it, or none of it.
    fn import_gsc(
        &self,
        website_id: &str,
        rows: &[GscRow],
        source: Option<&str>,
    ) -> Result<ImportReport>;
    /// The imported Search Console rows, newest day first.
    fn gsc_rows(&self, website_id: &str, limit: i64) -> Result<Vec<GscRow>>;
    /// The imports of a website.
    fn gsc_imports(&self, website_id: &str) -> Result<Vec<ImportReport>>;

    /// A cached value, if it is still fresh.
    /// One sample of the instance's health.
    fn put_sample(&self, sample: &crate::service::models::Sample) -> Result<()>;
    /// The samples since a moment, the oldest first.
    fn samples(&self, since: i64, limit: i64) -> Result<Vec<crate::service::models::Sample>>;
    /// The newest sample.
    fn last_sample(&self) -> Result<Option<crate::service::models::Sample>>;
    /// A setting of the instance's own.
    fn setting(&self, key: &str) -> Result<Option<String>>;
    /// Set a setting of the instance's own.
    fn set_setting(&self, key: &str, value: &str) -> Result<()>;
    fn cache_get(&self, key: &str) -> Result<Option<String>>;
    /// Put a value in the cache.
    fn cache_put(&self, key: &str, value: &str, ttl: Option<i64>) -> Result<()>;
    /// Drop the expired entries.
    fn cache_purge(&self) -> Result<u64>;
    /// How many entries the cache holds.
    fn cache_len(&self) -> Result<usize>;

    /// Save a report under a name.
    fn save_snapshot(&self, name: &str, query: &str, result: &str) -> Result<Snapshot>;
    /// The saved reports.
    fn snapshots(&self) -> Result<Vec<Snapshot>>;
    /// Delete a saved report.
    fn delete_snapshot(&self, name: &str) -> Result<bool>;

    /// Start a conversation.
    fn chat_session(&self, website_id: Option<&str>, title: Option<&str>) -> Result<ChatSession>;
    /// Add a message to a conversation.
    fn chat_message(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        data: Option<&str>,
    ) -> Result<ChatMessage>;
    /// The conversations, newest first.
    fn chat_sessions(&self) -> Result<Vec<ChatSession>>;
    /// The messages of a conversation, oldest first.
    fn chat_messages(&self, session_id: &str) -> Result<Vec<ChatMessage>>;

    /// The teams of this instance.
    fn teams(&self) -> Result<Vec<Team>>;
    /// One team.
    fn team(&self, id: &str) -> Result<Option<Team>>;
    /// Create a team.
    fn create_team(&self, name: &str) -> Result<Team>;
    /// **The team an access code opens** — the join by code.
    fn team_by_access_code(&self, code: &str) -> Result<Option<Team>>;
    /// Delete a team, and every membership in it.
    fn delete_team(&self, id: &str) -> Result<bool>;
    /// The members of a team.
    fn members(&self, team_id: &str) -> Result<Vec<Member>>;
    /// Add a member to a team, or change their role.
    fn add_member(&self, team_id: &str, username: &str, role: &str) -> Result<Member>;
    /// Remove a member from a team.
    fn remove_member(&self, team_id: &str, username: &str) -> Result<bool>;
    /// Put an account in a team, or take it out of it.
    fn set_account_team(&self, username: &str, team_id: Option<&str>) -> Result<Account>;

    /// **The org a website belongs to** — the tenant it is part of.
    ///
    /// The accounts that are the org's members are the ones who see it.
    fn website_org(&self, website_id: &str) -> Result<Option<String>>;
    /// Put a website in an org.
    fn set_website_org(&self, website_id: &str, org_id: &str) -> Result<()>;
    /// **Every website and the org it belongs to** — the whole map.
    ///
    /// **This is the authority** ⇒ ⇒ the data plane writes its own copy from
    /// it ⇒ ⇒ and the two cannot drift.
    fn website_orgs(&self) -> Result<Vec<(String, String)>>;
    /// The orgs an account belongs to.
    fn account_orgs(&self, username: &str) -> Result<Vec<String>>;
    /// The API keys of an account — **without the keys themselves.**
    fn api_keys(&self, username: &str) -> Result<Vec<ApiKey>>;
    /// Make an API key for an account — **the key comes back once, and only
    /// then.**
    fn create_api_key(&self, username: &str, name: &str) -> Result<(ApiKey, String)>;
    /// Delete an API key of an account.
    fn delete_api_key(&self, username: &str, id: &str) -> Result<bool>;
    /// **The account an API key belongs to** — the key is the account's name
    /// for as long as it lives (Umami's rule: the key is the user's, and the
    /// permissions are the member's).
    fn account_of_api_key(&self, key: &str) -> Result<Option<String>>;
    /// The websites of the given orgs.
    fn websites_in_orgs(&self, org_ids: &[String]) -> Result<Vec<String>>;

    /// The things that are watched — **the servers.**
    fn uptime_targets(&self) -> Result<Vec<crate::service::uptime::UptimeTarget>>;
    /// Watch another server.
    fn add_uptime_target(&self, target: &crate::service::uptime::UptimeTarget) -> Result<()>;
    /// **The org of every target** — the map the data plane finds the files
    /// with.
    fn uptime_target_orgs(&self) -> Result<Vec<(String, String)>>;
    /// Stop watching a server.
    fn remove_uptime_target(&self, id: &str) -> Result<bool>;
    /// Watch another address of a server — the health check, the login page.
    fn add_uptime_endpoint(&self, target_id: &str, url: &str) -> Result<()>;
    /// The extra addresses of a server.
    fn uptime_endpoints(&self, target_id: &str) -> Result<Vec<String>>;
    /// Stop watching an address.
    fn remove_uptime_endpoint(&self, target_id: &str, url: &str) -> Result<bool>;

    /// **The maintenance windows** — when a target is not judged.
    fn uptime_maintenances(&self) -> Result<Vec<crate::service::uptime::UptimeMaintenance>>;
    /// **Save a window** — and the targets it covers.
    fn save_uptime_maintenance(&self, window: &crate::service::uptime::UptimeMaintenance) -> Result<()>;
    /// **Take a window away.**
    fn remove_uptime_maintenance(&self, id: &str) -> Result<bool>;

    /// **The status page** — its own settings.
    fn uptime_status_page(&self) -> Result<Option<crate::service::uptime::UptimeStatusPage>>;
    /// **Save the status page.**
    fn save_uptime_status_page(&self, page: &crate::service::uptime::UptimeStatusPage) -> Result<()>;

    /// Make sure everything is in the file itself.
    ///
    /// SQLite keeps the newest writes in a **write-ahead log** next to the
    /// database, and PostgreSQL keeps them in the server's memory. A backup
    /// that copies only the database file would miss them — so the store is
    /// asked to put everything back into the file before it is copied.
    ///
    /// Doing nothing is the right answer for a store that has no such file.
    fn checkpoint(&self) -> Result<()> {
        Ok(())
    }
}

/// **A list out of a comma-separated text** — the tags and the weekdays.
fn split_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

/// The instance store, in SQLite.
pub struct SqliteInstance {
    conn: Mutex<Connection>,
    path: PathBuf,
}

impl SqliteInstance {
    /// Open (or create) the store and make sure the schema exists.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        Self::prepare(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
        })
    }

    /// Open an in-memory store (tests).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::prepare(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: PathBuf::from(":memory:"),
        })
    }

    /// The file the store lives in.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Run `f` with the connection.
    pub fn with_connection<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut conn)
    }

    /// Move the write-ahead log into the database file.
    ///
    /// Without this, the file on disk is missing whatever was written since the
    /// last checkpoint — and a backup of that file is missing it too.
    pub fn checkpoint(&self) -> Result<()> {
        self.with_connection(|conn| {
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
            Ok(())
        })
    }

    /// The schema.
    fn prepare(conn: &Connection) -> Result<()> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "busy_timeout", 5_000)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;

        conn.execute_batch(
            r#"
-- The accounts. The password hash never leaves this table.
CREATE TABLE IF NOT EXISTS "user" (
    id            TEXT PRIMARY KEY,
    username      TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    role          TEXT NOT NULL DEFAULT 'admin',
    team_id       TEXT
);

-- A team: several people, several websites, one set of permissions.
CREATE TABLE IF NOT EXISTS team (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    access_code  TEXT,
    created_at   INTEGER NOT NULL
);


CREATE TABLE IF NOT EXISTS membership (
    team_id   TEXT NOT NULL,
    username  TEXT NOT NULL,
    role      TEXT NOT NULL DEFAULT 'team-member',
    PRIMARY KEY (team_id, username)
);

-- Every sign-in attempt, successful or not.
CREATE TABLE IF NOT EXISTS login (
    id        INTEGER PRIMARY KEY,
    username  TEXT NOT NULL,
    at        INTEGER NOT NULL,
    ok        INTEGER NOT NULL,
    ip        TEXT,
    agent     TEXT
);
CREATE INDEX IF NOT EXISTS login_at ON login (at);
CREATE INDEX IF NOT EXISTS login_username ON login (username);

-- The instance log: what happened, who did it.
CREATE TABLE IF NOT EXISTS log (
    id          INTEGER PRIMARY KEY,
    at          INTEGER NOT NULL,
    level       TEXT NOT NULL,
    kind        TEXT NOT NULL,
    actor       TEXT,
    website_id  TEXT,
    message     TEXT NOT NULL,
    data        TEXT
);
CREATE INDEX IF NOT EXISTS log_at ON log (at);

-- The Google Search Console import. A dump lands in one transaction: either the
-- whole file is in, or none of it is.
CREATE TABLE IF NOT EXISTS gsc_import (
    id          INTEGER PRIMARY KEY,
    website_id  TEXT NOT NULL,
    at          INTEGER NOT NULL,
    rows        INTEGER NOT NULL,
    source      TEXT
);

CREATE TABLE IF NOT EXISTS gsc_row (
    id           INTEGER PRIMARY KEY,
    import_id    INTEGER NOT NULL,
    website_id   TEXT NOT NULL,
    date         TEXT NOT NULL,
    query        TEXT,
    page         TEXT,
    clicks       INTEGER NOT NULL DEFAULT 0,
    impressions  INTEGER NOT NULL DEFAULT 0,
    ctr          REAL,
    position     REAL
);
CREATE INDEX IF NOT EXISTS gsc_row_website_date ON gsc_row (website_id, date);

-- The query cache. Small, hot, and it expires.
CREATE TABLE IF NOT EXISTS cache (
    key         TEXT PRIMARY KEY,
    value       TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER
);

-- The instance's own settings: what the dashboard remembers for it.
CREATE TABLE IF NOT EXISTS setting (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- The instance's own health, sampled once a minute.
--
-- **A week of minutes** is what it keeps ⇒ ⇒ ⇒ (10,080 rows ⇒ a few hundred
-- kilobytes ⇒ ⇒ ⇒ and the older ones are pruned as the new ones arrive).
CREATE TABLE IF NOT EXISTS sample (
    moment      INTEGER PRIMARY KEY,
    load        REAL,
    disk_free   INTEGER,
    disk_total  INTEGER,
    ram_total   INTEGER,
    rss         INTEGER,
    peak_rss    INTEGER,
    queued      INTEGER NOT NULL DEFAULT 0,
    dropped     INTEGER NOT NULL DEFAULT 0,
    flushes     INTEGER NOT NULL DEFAULT 0
);

-- A saved report: the query and the result it produced.
CREATE TABLE IF NOT EXISTS snapshot (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE,
    created_at  INTEGER NOT NULL,
    query       TEXT NOT NULL,
    result      TEXT NOT NULL
);

-- The AI assistant's conversations.
CREATE TABLE IF NOT EXISTS chat_session (
    id          TEXT PRIMARY KEY,
    website_id  TEXT,
    title       TEXT,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS chat_message (
    id          INTEGER PRIMARY KEY,
    session_id  TEXT NOT NULL,
    at          INTEGER NOT NULL,
    role        TEXT NOT NULL,
    content     TEXT NOT NULL,
    data        TEXT
);
CREATE INDEX IF NOT EXISTS chat_message_session ON chat_message (session_id, at);

-- **The API keys** — a way in that is not a session.
--
-- **The key itself is never stored** — only its hash ✓ (the same rule the
-- passwords follow). The prefix is stored so a reader can tell the keys
-- apart in a list.
CREATE TABLE IF NOT EXISTS api_key (
    id           TEXT PRIMARY KEY,
    username     TEXT NOT NULL,
    name         TEXT NOT NULL,
    key_hash     TEXT NOT NULL,
    prefix       TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    last_used_at INTEGER
);
CREATE INDEX IF NOT EXISTS api_key_username ON api_key (username);

-- **Which org a website belongs to.**
--
-- The org is the tenant: the accounts that are its members are the ones who
-- see it. **The website's own facts stay in the data plane** — this table is
-- the ownership, and ownership is the control plane's business.
CREATE TABLE IF NOT EXISTS website_org (
    website_id  TEXT PRIMARY KEY,
    org_id      TEXT NOT NULL
);

-- The uptime is its own kind of thing: **what is watched is a server.**
--
-- **Only the watched servers and their addresses are here** — the checks
-- themselves are a time series, and a time series lives in the data plane
-- (see `crate::service::storage::Storage`): 174.9 B a row in this file against 7.93 B
-- a row in DuckDB, and 91.9 MB a target a year against 4.17 MB.
CREATE TABLE IF NOT EXISTS uptime_target (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    url         TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    -- **The org the target belongs to** — the tenant. The checks live in the
    -- org's folder, so the target has to say which one.
    org_id      TEXT NOT NULL DEFAULT '',
    -- **The monitor's own knobs** — Kuma's words (see `crate::service::uptime`).
    monitor_type        TEXT NOT NULL DEFAULT 'http',
    interval_secs       INTEGER NOT NULL DEFAULT 0,
    timeout_secs        INTEGER NOT NULL DEFAULT 0,
    max_retries         INTEGER NOT NULL DEFAULT 0,
    retry_interval_secs INTEGER NOT NULL DEFAULT 0,
    -- **The rules** — what counts as up — and **the tags**, as JSON.
    rules               TEXT NOT NULL DEFAULT '',
    tags                TEXT NOT NULL DEFAULT '',
    -- **The group it belongs to** — empty means it belongs to none. The
    -- tree: a target that holds other targets.
    parent_id           TEXT NOT NULL DEFAULT ''
);

-- The extra addresses of a server: the health check, the login page, the API.
CREATE TABLE IF NOT EXISTS uptime_target_endpoint (
    target_id   TEXT NOT NULL,
    url         TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (target_id, url)
);

-- **The maintenance windows** — when a target is not judged.
--
-- **The strategy is Kuma's** ⇒ ⇒ (one time · by hand · a cron · every N days
-- ⇒ ⇒ · on the weekdays ⇒ ⇒ · on the days of the month ⇒ ⇒) ⇒ ⇒.
CREATE TABLE IF NOT EXISTS uptime_maintenance (
    id            TEXT PRIMARY KEY,
    title         TEXT NOT NULL,
    description   TEXT NOT NULL DEFAULT '',
    active        INTEGER NOT NULL DEFAULT 1,
    -- single · manual · cron · recurring-interval · recurring-weekday ·
    -- recurring-day-of-month
    strategy      TEXT NOT NULL DEFAULT 'single',
    start_date    INTEGER,
    end_date      INTEGER,
    start_time    TEXT NOT NULL DEFAULT '',
    end_time      TEXT NOT NULL DEFAULT '',
    weekdays      TEXT NOT NULL DEFAULT '',
    days_of_month TEXT NOT NULL DEFAULT '',
    interval_day  INTEGER NOT NULL DEFAULT 1,
    cron          TEXT NOT NULL DEFAULT '',
    timezone      TEXT NOT NULL DEFAULT 'UTC',
    -- **How long one turn lasts** — in minutes (the cron strategy).
    duration      INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL DEFAULT 0
);

-- **The targets a window covers** — one window can cover several.
CREATE TABLE IF NOT EXISTS uptime_maintenance_target (
    maintenance_id TEXT NOT NULL,
    target_id      TEXT NOT NULL,
    PRIMARY KEY (maintenance_id, target_id)
);

-- **The status page** — the outside's answer, and its own settings.
CREATE TABLE IF NOT EXISTS uptime_status_page (
    id          TEXT PRIMARY KEY,
    slug        TEXT NOT NULL,
    title       TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    published   INTEGER NOT NULL DEFAULT 1,
    created_at  INTEGER NOT NULL DEFAULT 0
);
"#,
        )?;

        // **The access code** — a new column on a table that may already be
        // there. SQLite has no "ADD COLUMN IF NOT EXISTS", so it is asked
        // first.
        let columns = {
            let mut stmt = conn.prepare("PRAGMA table_info(team)")?;
            let mut rows = stmt.query([])?;
            let mut names = Vec::new();
            while let Some(row) = rows.next()? {
                names.push(row.get::<_, String>(1)?);
            }
            names
        };
        if !columns.iter().any(|name| name == "access_code") {
            conn.execute("ALTER TABLE team ADD COLUMN access_code TEXT", [])?;
        }
        // **The org a watched server belongs to** ⇒ ⇒ — the checks live in the
        // org's folder ⇒ ⇒ so the target has to say which one ⇒ ⇒ ⇒.
        //
        // **The column comes after the fact** ⇒ ⇒ (SQLite has no
        // `ADD COLUMN IF NOT EXISTS` ⇒ ⇒) ⇒ ⇒ ⇒.
        let columns = {
            let mut stmt = conn.prepare("PRAGMA table_info(uptime_target)")?;
            let mut names = Vec::new();
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                names.push(row.get::<_, String>(1)?);
            }
            names
        };
        if !columns.iter().any(|name| name == "org_id") {
            conn.execute(
                "ALTER TABLE uptime_target ADD COLUMN org_id TEXT NOT NULL DEFAULT ''",
                [],
            )?;
        }
        // **The monitor's knobs** ⇒ ⇒ — they come after the fact too ⇒ ⇒ (an
        // older table has none of them ⇒ ⇒).
        for (name, kind) in [
            ("monitor_type", "TEXT NOT NULL DEFAULT 'http'"),
            ("interval_secs", "INTEGER NOT NULL DEFAULT 0"),
            ("timeout_secs", "INTEGER NOT NULL DEFAULT 0"),
            ("max_retries", "INTEGER NOT NULL DEFAULT 0"),
            ("retry_interval_secs", "INTEGER NOT NULL DEFAULT 0"),
            ("rules", "TEXT NOT NULL DEFAULT ''"),
            ("tags", "TEXT NOT NULL DEFAULT ''"),
            ("parent_id", "TEXT NOT NULL DEFAULT ''"),
            ("description", "TEXT NOT NULL DEFAULT ''"),
            ("weight", "INTEGER NOT NULL DEFAULT 2000"),
            ("settings", "TEXT NOT NULL DEFAULT ''"),
        ] {
            if !columns.iter().any(|existing| existing == name) {
                conn.execute(
                    &format!("ALTER TABLE uptime_target ADD COLUMN {name} {kind}"),
                    [],
                )?;
            }
        }
        // **The index comes after the column** — an existing table has neither
        // until the line above.
        conn.execute(
            "CREATE INDEX IF NOT EXISTS team_access_code ON team (access_code)",
            [],
        )?;

        // **The roles are Umami's** — the ones the migration target uses.
        // The three we had before are renamed, not kept: nobody uses the old
        // build, and two sets of names for one thing is how a model drifts.
        conn.execute("UPDATE membership SET role = 'team-owner' WHERE role = 'owner'", [])?;
        conn.execute(
            "UPDATE membership SET role = 'team-member' WHERE role = 'member'",
            [],
        )?;
        conn.execute(
            "UPDATE membership SET role = 'team-view-only' WHERE role = 'viewer'",
            [],
        )?;

        Ok(())
    }
}

// --------------------------------------------------------------------------------------
// The accounts
// --------------------------------------------------------------------------------------

/// An account.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    /// The account id.
    pub id: String,
    /// The login name.
    pub username: String,
    /// The hashed password.
    pub password_hash: String,
    /// When the account was created.
    pub created_at: chrono::NaiveDateTime,
    /// The instance role: `admin` (everything) or `member`.
    ///
    /// This is **not** the role in a team — that one belongs to the membership
    /// and is `owner`, `member` or `viewer`.
    pub role: String,
    /// The team the account belongs to.
    pub team_id: Option<String>,
}

/// A sign-in attempt.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRecord {
    /// When it happened.
    pub at: chrono::NaiveDateTime,
    /// The login name that was tried.
    pub username: String,
    /// Whether it worked.
    pub ok: bool,
    /// The client address.
    pub ip: Option<String>,
    /// The user agent.
    pub agent: Option<String>,
}

impl SqliteInstance {
    /// The account with this name.
    pub fn account(&self, username: &str) -> Result<Option<Account>> {
        self.with_connection(|conn| {
            Ok(conn
                .query_row(
                    "SELECT id, username, password_hash, created_at, role, team_id
                     FROM \"user\" WHERE username = ?1",
                    params![username],
                    |row| account_from(row),
                )
                .optional()?)
        })
    }

    /// Every account.
    pub fn accounts(&self) -> Result<Vec<Account>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, username, password_hash, created_at, role, team_id
                 FROM \"user\" ORDER BY username",
            )?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(account_from(row)?);
            }
            Ok(out)
        })
    }

    /// Create the account, or replace its password.
    ///
    /// This is how the admin account comes to exist on the first run.
    pub fn set_password(&self, username: &str, password_hash: &str) -> Result<Account> {
        self.with_connection(|conn| {
            let existing: Option<String> = {
                let mut stmt = conn.prepare("SELECT id FROM \"user\" WHERE username = ?1")?;
                let mut rows = stmt.query(params![username])?;
                match rows.next()? {
                    Some(row) => Some(row.get(0)?),
                    None => None,
                }
            };

            match existing {
                Some(_) => {
                    // Only the password changes. The role and the team are the
                    // instance's business, not the password's: resetting the
                    // password of a team member must not make them an admin
                    // again.
                    conn.execute(
                        "UPDATE \"user\" SET password_hash = ?2 WHERE username = ?1",
                        params![username, password_hash],
                    )?;
                    let account = conn.query_row(
                        "SELECT id, username, password_hash, created_at, role, team_id
                         FROM \"user\" WHERE username = ?1",
                        params![username],
                        |row| account_from(row),
                    )?;
                    Ok(account)
                }
                None => {
                    let id = uuid::Uuid::new_v4().to_string();
                    let now = ts(crate_now());
                    conn.execute(
                        "INSERT INTO \"user\" (id, username, password_hash, created_at, role)
                         VALUES (?1, ?2, ?3, ?4, 'admin')",
                        params![id, username, password_hash, now],
                    )?;
                    Ok(Account {
                        id,
                        username: username.to_string(),
                        password_hash: password_hash.to_string(),
                        created_at: from_ts(now),
                        role: "admin".to_string(),
                        team_id: None,
                    })
                }
            }
        })
    }

    /// Record a sign-in attempt.
    pub fn record_login(
        &self,
        username: &str,
        ok: bool,
        ip: Option<&str>,
        agent: Option<&str>,
    ) -> Result<()> {
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO login (username, at, ok, ip, agent) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![username, ts(crate_now()), ok as i64, ip, agent],
            )?;
            Ok(())
        })
    }

    /// The sign-in attempts, newest first.
    pub fn logins(&self, limit: i64) -> Result<Vec<LoginRecord>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT username, at, ok, ip, agent FROM login
                 ORDER BY at DESC, id DESC LIMIT ?1",
            )?;
            let mut rows = stmt.query(params![limit.clamp(1, 1000)])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(LoginRecord {
                    at: from_ts(row.get(1)?),
                    username: row.get(0)?,
                    ok: row.get::<_, i64>(2)? != 0,
                    ip: row.get(3)?,
                    agent: row.get(4)?,
                });
            }
            Ok(out)
        })
    }
}

// --------------------------------------------------------------------------------------
// The log
// --------------------------------------------------------------------------------------

/// One line of the instance log.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    /// When it happened.
    pub at: chrono::NaiveDateTime,
    /// `info`, `warn` or `error`.
    pub level: String,
    /// What kind of thing it was (`login`, `website`, `import`, `cache`, …).
    pub kind: String,
    /// Who did it.
    pub actor: Option<String>,
    /// Which website it was about.
    pub website_id: Option<String>,
    /// The message.
    pub message: String,
    /// Anything else, as JSON.
    pub data: Option<String>,
}

impl SqliteInstance {
    /// Append a line to the log.
    pub fn log(&self, entry: &LogEntry) -> Result<()> {
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO log (at, level, kind, actor, website_id, message, data)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    ts(entry.at),
                    entry.level,
                    entry.kind,
                    entry.actor,
                    entry.website_id,
                    entry.message,
                    entry.data
                ],
            )?;
            Ok(())
        })
    }

    /// The log, newest first.
    pub fn logs(&self, kind: Option<&str>, limit: i64) -> Result<Vec<LogEntry>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT at, level, kind, actor, website_id, message, data FROM log
                 WHERE (?1 IS NULL OR kind = ?1)
                 ORDER BY at DESC, id DESC LIMIT ?2",
            )?;
            let mut rows = stmt.query(params![kind, limit.clamp(1, 1000)])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(log_from(row)?);
            }
            Ok(out)
        })
    }
}

// --------------------------------------------------------------------------------------
// The Google Search Console import
// --------------------------------------------------------------------------------------

/// One row of a Search Console export.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GscRow {
    /// The day (`YYYY-MM-DD`).
    pub date: String,
    /// The search query.
    pub query: Option<String>,
    /// The landing page.
    pub page: Option<String>,
    /// The clicks.
    pub clicks: i64,
    /// The impressions.
    pub impressions: i64,
    /// The click-through rate.
    pub ctr: Option<f64>,
    /// The average position.
    pub position: Option<f64>,
}

/// What an import did.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    /// The import id.
    pub id: i64,
    /// How many rows landed.
    pub rows: usize,
    /// When it happened.
    pub at: chrono::NaiveDateTime,
}

impl SqliteInstance {
    /// Import a Search Console export.
    ///
    /// **All or nothing**: the whole file lands in one transaction, so a dump that
    /// fails halfway does not leave half a week of rows behind.
    pub fn import_gsc(
        &self,
        website_id: &str,
        rows: &[GscRow],
        source: Option<&str>,
    ) -> Result<ImportReport> {
        let now = ts(crate_now());
        self.with_connection(|conn| {
            let tx = conn.transaction()?;

            tx.execute(
                "INSERT INTO gsc_import (website_id, at, rows, source) VALUES (?1, ?2, ?3, ?4)",
                params![website_id, now, rows.len() as i64, source],
            )?;
            let import_id = tx.last_insert_rowid();

            {
                let mut insert = tx.prepare(
                    "INSERT INTO gsc_row (import_id, website_id, date, query, page, clicks, impressions, ctr, position)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                )?;
                for row in rows {
                    insert.execute(params![
                        import_id,
                        website_id,
                        row.date,
                        row.query,
                        row.page,
                        row.clicks,
                        row.impressions,
                        row.ctr,
                        row.position
                    ])?;
                }
            }

            tx.commit()?;
            Ok(ImportReport {
                id: import_id,
                rows: rows.len(),
                at: from_ts(now),
            })
        })
    }

    /// The imported Search Console rows of a website, newest day first.
    pub fn gsc_rows(&self, website_id: &str, limit: i64) -> Result<Vec<GscRow>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT date, query, page, clicks, impressions, ctr, position FROM gsc_row
                 WHERE website_id = ?1 ORDER BY date DESC, id DESC LIMIT ?2",
            )?;
            let mut rows = stmt.query(params![website_id, limit.clamp(1, 1000)])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(GscRow {
                    date: row.get(0)?,
                    query: row.get(1)?,
                    page: row.get(2)?,
                    clicks: row.get(3)?,
                    impressions: row.get(4)?,
                    ctr: row.get(5)?,
                    position: row.get(6)?,
                });
            }
            Ok(out)
        })
    }

    /// The imports of a website.
    pub fn gsc_imports(&self, website_id: &str) -> Result<Vec<ImportReport>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, at, rows FROM gsc_import WHERE website_id = ?1 ORDER BY at DESC",
            )?;
            let mut rows = stmt.query(params![website_id])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(ImportReport {
                    id: row.get(0)?,
                    at: from_ts(row.get(1)?),
                    rows: row.get::<_, i64>(2)? as usize,
                });
            }
            Ok(out)
        })
    }
}

// --------------------------------------------------------------------------------------
// The query cache
// --------------------------------------------------------------------------------------

impl SqliteInstance {
    /// One sample of the instance's health.
    pub fn put_sample(&self, sample: &crate::service::models::Sample) -> Result<()> {
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO sample (moment, load, disk_free, disk_total, ram_total, rss, peak_rss, queued, dropped, flushes)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(moment) DO UPDATE SET
                    load = excluded.load,
                    disk_free = excluded.disk_free,
                    disk_total = excluded.disk_total,
                    ram_total = excluded.ram_total,
                    rss = excluded.rss,
                    peak_rss = excluded.peak_rss,
                    queued = excluded.queued,
                    dropped = excluded.dropped,
                    flushes = excluded.flushes",
                params![
                    sample.moment,
                    sample.load,
                    sample.disk_free.map(|v| v as i64),
                    sample.disk_total.map(|v| v as i64),
                    sample.ram_total.map(|v| v as i64),
                    sample.rss.map(|v| v as i64),
                    sample.peak_rss.map(|v| v as i64),
                    sample.queued as i64,
                    sample.dropped as i64,
                    sample.flushes as i64,
                ],
            )?;
            // **A week is what it keeps** ⇒ ⇒ ⇒ the older samples go as the
            // new ones arrive ⇒ ⇒ ⇒ (the table is a window, not a history ⇒
            // ⇒ ⇒ and it never grows without a bound ✓).
            //
            // **The moments are in seconds** ⇒ ⇒ ⇒ and so is the week ✓ ⇒ ⇒
            // (a minute here would have kept two hours and a half ✗).
            conn.execute(
                "DELETE FROM sample WHERE moment < ?1",
                params![sample.moment - 7 * 24 * 60 * 60],
            )?;
            Ok(())
        })
    }

    /// The samples since a moment, the oldest first.
    pub fn samples(&self, since: i64, limit: i64) -> Result<Vec<crate::service::models::Sample>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT moment, load, disk_free, disk_total, ram_total, rss, peak_rss, queued, dropped, flushes
                 FROM sample WHERE moment >= ?1 ORDER BY moment ASC LIMIT ?2",
            )?;
            let mut rows = stmt.query(params![since, limit.max(1)])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(crate::service::models::Sample {
                    moment: row.get(0)?,
                    load: row.get(1)?,
                    disk_free: row.get::<_, Option<i64>>(2)?.map(|v| v as u64),
                    disk_total: row.get::<_, Option<i64>>(3)?.map(|v| v as u64),
                    ram_total: row.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                    rss: row.get::<_, Option<i64>>(5)?.map(|v| v as u64),
                    peak_rss: row.get::<_, Option<i64>>(6)?.map(|v| v as u64),
                    queued: row.get::<_, i64>(7)? as u64,
                    dropped: row.get::<_, i64>(8)? as u64,
                    flushes: row.get::<_, i64>(9)? as u64,
                });
            }
            Ok(out)
        })
    }

    /// The newest sample.
    pub fn last_sample(&self) -> Result<Option<crate::service::models::Sample>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT moment, load, disk_free, disk_total, ram_total, rss, peak_rss, queued, dropped, flushes
                 FROM sample ORDER BY moment DESC LIMIT 1",
            )?;
            let mut rows = stmt.query([])?;
            let Some(row) = rows.next()? else {
                return Ok(None);
            };
            Ok(Some(crate::service::models::Sample {
                moment: row.get(0)?,
                load: row.get(1)?,
                disk_free: row.get::<_, Option<i64>>(2)?.map(|v| v as u64),
                disk_total: row.get::<_, Option<i64>>(3)?.map(|v| v as u64),
                ram_total: row.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                rss: row.get::<_, Option<i64>>(5)?.map(|v| v as u64),
                peak_rss: row.get::<_, Option<i64>>(6)?.map(|v| v as u64),
                queued: row.get::<_, i64>(7)? as u64,
                dropped: row.get::<_, i64>(8)? as u64,
                flushes: row.get::<_, i64>(9)? as u64,
            }))
        })
    }

    /// A setting of the instance's own.
    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        self.with_connection(|conn| {
            Ok(conn
                .query_row(
                    "SELECT value FROM setting WHERE key = ?1",
                    params![key],
                    |row| row.get(0),
                )
                .optional()?)
        })
    }

    /// Set a setting of the instance's own.
    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO setting (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
            Ok(())
        })
    }

    /// A cached value, if it is still fresh.
    pub fn cache_get(&self, key: &str) -> Result<Option<String>> {
        self.with_connection(|conn| {
            Ok(conn
                .query_row(
                    "SELECT value FROM cache WHERE key = ?1 AND (expires_at IS NULL OR expires_at > ?2)",
                    params![key, ts(crate_now())],
                    |row| row.get(0),
                )
                .optional()?)
        })
    }

    /// Put a value in the cache. `ttl` is in seconds; `None` means it never expires.
    pub fn cache_put(&self, key: &str, value: &str, ttl: Option<i64>) -> Result<()> {
        let now = ts(crate_now());
        let expires = ttl.map(|seconds| now + seconds);
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO cache (key, value, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(key) DO UPDATE SET
                    value = excluded.value,
                    created_at = excluded.created_at,
                    expires_at = excluded.expires_at",
                params![key, value, now, expires],
            )?;
            Ok(())
        })
    }

    /// Drop the entries that have expired. Returns how many went.
    pub fn cache_purge(&self) -> Result<u64> {
        self.with_connection(|conn| {
            let removed = conn.execute(
                "DELETE FROM cache WHERE expires_at IS NOT NULL AND expires_at <= ?1",
                params![ts(crate_now())],
            )?;
            Ok(removed as u64)
        })
    }

    /// How many entries the cache holds.
    pub fn cache_len(&self) -> Result<usize> {
        self.with_connection(|conn| {
            Ok(conn.query_row("SELECT count(*) FROM cache", [], |row| row.get::<_, i64>(0))? as usize)
        })
    }
}

// --------------------------------------------------------------------------------------
// The query snapshots
// --------------------------------------------------------------------------------------

/// A saved report.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// The snapshot id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// When it was taken.
    pub created_at: chrono::NaiveDateTime,
    /// The query that produced it.
    pub query: String,
    /// The result, as JSON.
    pub result: String,
}

impl SqliteInstance {
    /// Save a report under a name, replacing the one with that name.
    pub fn save_snapshot(&self, name: &str, query: &str, result: &str) -> Result<Snapshot> {
        let now = ts(crate_now());
        self.with_connection(|conn| {
            let id: String = conn
                .query_row(
                    "SELECT id FROM snapshot WHERE name = ?1",
                    params![name],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            conn.execute(
                "INSERT INTO snapshot (id, name, created_at, query, result) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(name) DO UPDATE SET
                    query = excluded.query,
                    result = excluded.result,
                    created_at = excluded.created_at",
                params![id, name, now, query, result],
            )?;
            Ok(Snapshot {
                id,
                name: name.to_string(),
                created_at: from_ts(now),
                query: query.to_string(),
                result: result.to_string(),
            })
        })
    }

    /// The saved reports.
    pub fn snapshots(&self) -> Result<Vec<Snapshot>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, created_at, query, result FROM snapshot ORDER BY name",
            )?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(Snapshot {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    created_at: from_ts(row.get(2)?),
                    query: row.get(3)?,
                    result: row.get(4)?,
                });
            }
            Ok(out)
        })
    }

    /// Delete a saved report.
    pub fn delete_snapshot(&self, name: &str) -> Result<bool> {
        self.with_connection(|conn| {
            let removed = conn.execute("DELETE FROM snapshot WHERE name = ?1", params![name])?;
            Ok(removed > 0)
        })
    }
}

// --------------------------------------------------------------------------------------
// The AI chat
// --------------------------------------------------------------------------------------

/// One message of a conversation.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    /// The message id.
    pub id: i64,
    /// When it was said.
    pub at: chrono::NaiveDateTime,
    /// `user`, `assistant` or `tool`.
    pub role: String,
    /// What was said.
    pub content: String,
    /// Anything else, as JSON.
    pub data: Option<String>,
}

/// One conversation.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSession {
    /// The session id.
    pub id: String,
    /// The website the conversation is about.
    pub website_id: Option<String>,
    /// Its title.
    pub title: Option<String>,
    /// When it started.
    pub created_at: chrono::NaiveDateTime,
    /// When it was last touched.
    pub updated_at: chrono::NaiveDateTime,
}

impl SqliteInstance {
    /// Start a conversation.
    pub fn chat_session(
        &self,
        website_id: Option<&str>,
        title: Option<&str>,
    ) -> Result<ChatSession> {
        let id = uuid::Uuid::new_v4().to_string();
        let now = ts(crate_now());
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO chat_session (id, website_id, title, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![id, website_id, title, now],
            )?;
            Ok(())
        })?;
        Ok(ChatSession {
            id,
            website_id: website_id.map(str::to_string),
            title: title.map(str::to_string),
            created_at: from_ts(now),
            updated_at: from_ts(now),
        })
    }

    /// Add a message to a conversation.
    pub fn chat_message(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        data: Option<&str>,
    ) -> Result<ChatMessage> {
        let now = ts(crate_now());
        self.with_connection(|conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO chat_message (session_id, at, role, content, data)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![session_id, now, role, content, data],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "UPDATE chat_session SET updated_at = ?2 WHERE id = ?1",
                params![session_id, now],
            )?;
            tx.commit()?;
            Ok(ChatMessage {
                id,
                at: from_ts(now),
                role: role.to_string(),
                content: content.to_string(),
                data: data.map(str::to_string),
            })
        })
    }

    /// The conversations, newest first.
    pub fn chat_sessions(&self) -> Result<Vec<ChatSession>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, website_id, title, created_at, updated_at FROM chat_session
                 ORDER BY updated_at DESC",
            )?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(ChatSession {
                    id: row.get(0)?,
                    website_id: row.get(1)?,
                    title: row.get(2)?,
                    created_at: from_ts(row.get(3)?),
                    updated_at: from_ts(row.get(4)?),
                });
            }
            Ok(out)
        })
    }

    /// The messages of a conversation, oldest first.
    pub fn chat_messages(&self, session_id: &str) -> Result<Vec<ChatMessage>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, at, role, content, data FROM chat_message
                 WHERE session_id = ?1 ORDER BY at ASC, id ASC",
            )?;
            let mut rows = stmt.query(params![session_id])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(ChatMessage {
                    id: row.get(0)?,
                    at: from_ts(row.get(1)?),
                    role: row.get(2)?,
                    content: row.get(3)?,
                    data: row.get(4)?,
                });
            }
            Ok(out)
        })
    }
}

// --------------------------------------------------------------------------------------
// The uptime checks
// --------------------------------------------------------------------------------------

impl SqliteInstance {
    /// The servers that are watched.
    pub fn uptime_targets(&self) -> Result<Vec<crate::service::uptime::UptimeTarget>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, url, created_at, org_id, monitor_type, interval_secs, \
                 timeout_secs, max_retries, retry_interval_secs, rules, tags, parent_id, \
                 description, weight, settings \
                 FROM uptime_target ORDER BY weight, created_at, id",
            )?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(crate::service::uptime::UptimeTarget {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    url: row.get(2)?,
                    created_at: from_ts(row.get(3)?),
                    org_id: row.get(4)?,
                    monitor_type: row.get(5)?,
                    interval_secs: row.get(6)?,
                    timeout_secs: row.get(7)?,
                    max_retries: row.get(8)?,
                    retry_interval_secs: row.get(9)?,
                    rules: row.get(10)?,
                    tags: row.get(11)?,
                    parent_id: row.get(12)?,
                    description: row.get(13)?,
                    weight: row.get(14)?,
                    settings: row.get(15)?,
                });
            }
            Ok(out)
        })
    }

    /// **The org of every target** — the map the data plane finds the files
    /// with.
    pub fn uptime_target_orgs(&self) -> Result<Vec<(String, String)>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare("SELECT id, org_id FROM uptime_target")?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push((row.get(0)?, row.get(1)?));
            }
            Ok(out)
        })
    }

    /// Watch a server.
    pub fn add_uptime_target(&self, target: &crate::service::uptime::UptimeTarget) -> Result<()> {
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO uptime_target (id, name, url, created_at, org_id, monitor_type, \
                 interval_secs, timeout_secs, max_retries, retry_interval_secs, rules, tags, \
                 parent_id, description, weight, settings) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) \
                 ON CONFLICT (id) DO UPDATE SET name = ?2, url = ?3, org_id = ?5, \
                 monitor_type = ?6, interval_secs = ?7, timeout_secs = ?8, max_retries = ?9, \
                 retry_interval_secs = ?10, rules = ?11, tags = ?12, parent_id = ?13, \
                 description = ?14, weight = ?15, settings = ?16",
                params![
                    target.id,
                    target.name,
                    target.url,
                    ts(target.created_at),
                    target.org_id,
                    target.monitor_type,
                    target.interval_secs,
                    target.timeout_secs,
                    target.max_retries,
                    target.retry_interval_secs,
                    target.rules,
                    target.tags,
                    target.parent_id,
                    target.description,
                    target.weight,
                    target.settings,
                ],
            )?;
            Ok(())
        })
    }

    /// Stop watching a server.
    pub fn remove_uptime_target(&self, id: &str) -> Result<bool> {
        self.with_connection(|conn| {
            conn.execute("DELETE FROM uptime_target WHERE id = ?1", params![id])?;
            conn.execute(
                "DELETE FROM uptime_target_endpoint WHERE target_id = ?1",
                params![id],
            )?;
            Ok(true)
        })
    }

    /// Watch another address of a server.
    pub fn add_uptime_endpoint(&self, target_id: &str, url: &str) -> Result<()> {
        let url = url.trim();
        if url.is_empty() {
            return Err(anyhow::anyhow!("the endpoint needs a URL"));
        }
        let now = ts(crate_now());
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO uptime_target_endpoint (target_id, url, created_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (target_id, url) DO NOTHING",
                params![target_id, url, now],
            )?;
            Ok(())
        })
    }

    /// The extra addresses of a server.
    pub fn uptime_maintenances(&self) -> Result<Vec<crate::service::uptime::UptimeMaintenance>> {
        let mut out: Vec<crate::service::uptime::UptimeMaintenance> = Vec::new();
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, title, description, active, strategy, start_date, end_date, \
                 start_time, end_time, weekdays, days_of_month, interval_day, cron, timezone, \
                 duration, created_at FROM uptime_maintenance ORDER BY created_at, id",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let mut window = crate::service::uptime::UptimeMaintenance {
                    id: id.clone(),
                    title: row.get(1)?,
                    description: row.get(2)?,
                    active: row.get::<_, i64>(3)? != 0,
                    strategy: row.get(4)?,
                    start_date: row
                        .get::<_, Option<i64>>(5)?
                        .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
                        .map(|at| at.naive_utc())
                        .map(|at| at.date()),
                    end_date: row
                        .get::<_, Option<i64>>(6)?
                        .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
                        .map(|at| at.naive_utc())
                        .map(|at| at.date()),
                    start_time: row.get(7)?,
                    end_time: row.get(8)?,
                    weekdays: split_list(&row.get::<_, String>(9)?),
                    days_of_month: split_list(&row.get::<_, String>(10)?)
                        .iter()
                        .filter_map(|day| day.parse().ok())
                        .collect(),
                    interval_day: row.get(11)?,
                    cron: row.get(12)?,
                    timezone: row.get(13)?,
                    duration: row.get(14)?,
                    created_at: chrono::DateTime::from_timestamp(row.get::<_, i64>(15)?, 0)
                        .map(|at| at.naive_utc())
                        .unwrap_or_default(),
                    targets: Vec::new(),
                };
                // **The targets it covers.**
                let mut targets = conn.prepare(
                    "SELECT target_id FROM uptime_maintenance_target WHERE maintenance_id = ?1 \
                     ORDER BY target_id",
                )?;
                let mut found = targets.query(params![id])?;
                while let Some(row) = found.next()? {
                    window.targets.push(row.get(0)?);
                }
                out.push(window);
            }
            Ok::<(), anyhow::Error>(())
        })?;
        Ok(out)
    }

    pub fn save_uptime_maintenance(&self, window: &crate::service::uptime::UptimeMaintenance) -> Result<()> {
        let id = window.id.clone();
        let days = |day: Option<chrono::NaiveDate>| {
            day.and_then(|day| day.and_hms_opt(0, 0, 0))
                .map(|day| day.and_utc().timestamp())
        };
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO uptime_maintenance (id, title, description, active, strategy, \
                 start_date, end_date, start_time, end_time, weekdays, days_of_month, \
                 interval_day, cron, timezone, duration, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) \
                 ON CONFLICT (id) DO UPDATE SET title = ?2, description = ?3, active = ?4, \
                 strategy = ?5, start_date = ?6, end_date = ?7, start_time = ?8, end_time = ?9, \
                 weekdays = ?10, days_of_month = ?11, interval_day = ?12, cron = ?13, \
                 timezone = ?14, duration = ?15",
                params![
                    id,
                    window.title,
                    window.description,
                    if window.active { 1 } else { 0 },
                    window.strategy,
                    days(window.start_date),
                    days(window.end_date),
                    window.start_time,
                    window.end_time,
                    window.weekdays.join(","),
                    window
                        .days_of_month
                        .iter()
                        .map(|day| day.to_string())
                        .collect::<Vec<_>>()
                        .join(","),
                    window.interval_day,
                    window.cron,
                    window.timezone,
                    window.duration,
                    window.created_at.and_utc().timestamp(),
                ],
            )?;
            conn.execute(
                "DELETE FROM uptime_maintenance_target WHERE maintenance_id = ?1",
                params![id],
            )?;
            for target in &window.targets {
                conn.execute(
                    "INSERT INTO uptime_maintenance_target (maintenance_id, target_id) \
                     VALUES (?1, ?2)",
                    params![id, target],
                )?;
            }
            Ok(())
        })
    }

    pub fn uptime_status_page(&self) -> Result<Option<crate::service::uptime::UptimeStatusPage>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, slug, title, description, published FROM uptime_status_page \
                 ORDER BY created_at, id LIMIT 1",
            )?;
            let mut rows = stmt.query([])?;
            let Some(row) = rows.next()? else {
                return Ok(None);
            };
            Ok(Some(crate::service::uptime::UptimeStatusPage {
                id: row.get(0)?,
                slug: row.get(1)?,
                title: row.get(2)?,
                description: row.get(3)?,
                published: row.get::<_, i64>(4)? != 0,
            }))
        })
    }

    pub fn save_uptime_status_page(&self, page: &crate::service::uptime::UptimeStatusPage) -> Result<()> {
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO uptime_status_page (id, slug, title, description, published, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT (id) DO UPDATE SET slug = ?2, title = ?3, description = ?4, published = ?5",
                params![
                    page.id,
                    page.slug,
                    page.title,
                    page.description,
                    if page.published { 1 } else { 0 },
                    crate::service::db::now().and_utc().timestamp(),
                ],
            )?;
            Ok(())
        })
    }

    pub fn remove_uptime_maintenance(&self, id: &str) -> Result<bool> {
        self.with_connection(|conn| {
            conn.execute(
                "DELETE FROM uptime_maintenance WHERE id = ?1",
                params![id],
            )?;
            conn.execute(
                "DELETE FROM uptime_maintenance_target WHERE maintenance_id = ?1",
                params![id],
            )?;
            Ok(true)
        })
    }

    pub fn uptime_endpoints(&self, target_id: &str) -> Result<Vec<String>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT url FROM uptime_target_endpoint WHERE target_id = ?1 ORDER BY url",
            )?;
            let mut rows = stmt.query(params![target_id])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(row.get(0)?);
            }
            Ok(out)
        })
    }

    /// Stop watching an address.
    pub fn remove_uptime_endpoint(&self, target_id: &str, url: &str) -> Result<bool> {
        self.with_connection(|conn| {
            let removed = conn.execute(
                "DELETE FROM uptime_target_endpoint WHERE target_id = ?1 AND url = ?2",
                params![target_id, url],
            )?;
            Ok(removed > 0)
        })
    }
}

// --------------------------------------------------------------------------------------
// The teams
// --------------------------------------------------------------------------------------

/// A team: several people, several websites, one set of permissions.
///
/// The teams live in the **control plane**, next to the accounts — not in the
/// analytics database. The events of a site belong to the site; who may see
/// them is a question about the instance, and it belongs with the accounts.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    /// The team id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// **The code that lets somebody join it** — Umami's `access_code`.
    ///
    /// It is a secret of the org: the people who have it can join. The owner
    /// and the manager are the ones who see it.
    pub access_code: Option<String>,
    /// When it was created.
    pub created_at: chrono::NaiveDateTime,
}

/// An API key — **the account it opens the door for.**
///
/// The key itself is not here: only its hash is, and the prefix that lets a
/// reader tell two keys apart.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKey {
    /// The key's id.
    pub id: String,
    /// The account it belongs to.
    pub username: String,
    /// The name the owner gave it.
    pub name: String,
    /// The first few characters — enough to recognise it.
    pub prefix: String,
    /// When it was made.
    pub created_at: chrono::NaiveDateTime,
    /// When it was last used.
    pub last_used_at: Option<chrono::NaiveDateTime>,
}

/// One member of a team.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    /// The team the membership belongs to.
    pub team_id: String,
    /// The account.
    pub username: String,
    /// The role in that team: `team-owner`, `team-manager`, `team-member` or `team-view-only`.
    pub role: String,
}

/// The roles a member of an org can have.
///
/// **Umami's four** — the names are the ones the migration target uses, so a
/// user who comes from umami finds the same words here:
///
/// | role | what they may do |
/// | --- | --- |
/// | `team-owner` | everything, including managing the org and deleting it |
/// | `team-manager` | manages the org and its websites, but cannot delete it |
/// | `team-member` | reads and writes the data |
/// | `team-view-only` | reads only |
///
/// The instance admin (`admin` on the account) is above all of them.
pub const TEAM_ROLES: [&str; 4] = [
    TEAM_OWNER,
    TEAM_MANAGER,
    TEAM_MEMBER,
    TEAM_VIEW_ONLY,
];

/// **The instance role that may only read** — Umami's `view-only`.
///
/// It is above every org role: an account that is view-only everywhere may
/// not write, not even as the owner of an org.
pub const VIEW_ONLY: &str = "view-only";

/// The role that owns the org.
pub const TEAM_OWNER: &str = "team-owner";
/// The role that manages the org.
pub const TEAM_MANAGER: &str = "team-manager";
/// The role that reads and writes the data.
pub const TEAM_MEMBER: &str = "team-member";
/// The role that only reads.
pub const TEAM_VIEW_ONLY: &str = "team-view-only";

/// Is this a role a member can have?
pub fn is_team_role(role: &str) -> bool {
    TEAM_ROLES.contains(&role)
}

/// **The rank of a role** — the higher it is, the more the member may do.
///
/// **A member may only change or remove a member of a lower rank than their
/// own** (Umami's rule): an owner cannot touch another owner, and a manager
/// cannot touch an owner.
pub fn team_role_rank(role: &str) -> i32 {
    match role {
        TEAM_VIEW_ONLY => 0,
        TEAM_MEMBER => 1,
        TEAM_MANAGER => 2,
        TEAM_OWNER => 3,
        _ => -1,
    }
}

impl SqliteInstance {
    /// The teams of this instance.
    pub fn teams(&self) -> Result<Vec<Team>> {
        self.with_connection(|conn| {
            let mut stmt =
                conn.prepare("SELECT id, name, access_code, created_at FROM team ORDER BY name")?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(team_from(row)?);
            }
            Ok(out)
        })
    }

    /// One team.
    pub fn team(&self, id: &str) -> Result<Option<Team>> {
        self.with_connection(|conn| {
            Ok(conn
                .query_row(
                    "SELECT id, name, access_code, created_at FROM team WHERE id = ?1",
                    params![id],
                    |row| team_from(row),
                )
                .optional()?)
        })
    }

    /// Create a team.
    pub fn create_team(&self, name: &str) -> Result<Team> {
        let name = name.trim();
        if name.is_empty() {
            return Err(anyhow::anyhow!("the team needs a name"));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let now = ts(crate_now());
        // **The access code** — the code that lets somebody join the org
        // without being invited one by one (Umami's `access_code`).
        let access_code = crate::service::config::random_secret()[..12].to_string();
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO team (id, name, access_code, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, name, access_code, now],
            )?;
            Ok(())
        })?;
        Ok(Team {
            id,
            name: name.to_string(),
            access_code: Some(access_code),
            created_at: from_ts(now),
        })
    }

    /// **The team an access code opens** — the join by code.
    pub fn team_by_access_code(&self, code: &str) -> Result<Option<Team>> {
        let code = code.trim();
        if code.is_empty() {
            return Ok(None);
        }
        self.with_connection(|conn| {
            Ok(conn
                .query_row(
                    "SELECT id, name, access_code, created_at FROM team WHERE access_code = ?1",
                    params![code],
                    |row| team_from(row),
                )
                .optional()?)
        })
    }

    /// Delete a team, and every membership in it.
    ///
    /// The accounts that were in it keep their accounts; they just are not in a
    /// team any more.
    pub fn delete_team(&self, id: &str) -> Result<bool> {
        self.with_connection(|conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE \"user\" SET team_id = NULL WHERE team_id = ?1",
                params![id],
            )?;
            tx.execute("DELETE FROM membership WHERE team_id = ?1", params![id])?;
            // **The org's sites go with it** — the ownership rows are the
            // org's, and the org is gone ⇒ ⇒ so nothing points at it any more.
            tx.execute("DELETE FROM website_org WHERE org_id = ?1", params![id])?;
            let removed = tx.execute("DELETE FROM team WHERE id = ?1", params![id])?;
            tx.commit()?;
            Ok(removed > 0)
        })
    }

    /// The members of a team.
    pub fn members(&self, team_id: &str) -> Result<Vec<Member>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT team_id, username, role FROM membership WHERE team_id = ?1
                 ORDER BY username",
            )?;
            let mut rows = stmt.query(params![team_id])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(Member {
                    team_id: row.get(0)?,
                    username: row.get(1)?,
                    role: row.get(2)?,
                });
            }
            Ok(out)
        })
    }

    /// Add a member to a team, or change their role.
    ///
    /// The account has to exist: a membership of an account that is not there
    /// would be a row nobody can use.
    ///
    /// **Two roles, not one.** The account keeps its instance role (`admin`),
    /// and the *team* role lives in the membership — that is what the
    /// `membership.role` column is for. Putting an account in a team therefore
    /// never takes its instance rights away, and taking it out of the team
    /// never gives it any back.
    pub fn add_member(&self, team_id: &str, username: &str, role: &str) -> Result<Member> {
        if !is_team_role(role) {
            return Err(anyhow::anyhow!(
                "'{role}' is not a role (team-owner, team-manager, team-member, team-view-only)"
            ));
        }
        let now = ts(crate_now());
        self.with_connection(|conn| {
            let tx = conn.transaction()?;

            let exists: i64 = tx.query_row(
                "SELECT count(*) FROM team WHERE id = ?1",
                params![team_id],
                |row| row.get(0),
            )?;
            if exists == 0 {
                return Err(anyhow::anyhow!("no team '{team_id}'"));
            }

            let account: i64 = tx.query_row(
                "SELECT count(*) FROM \"user\" WHERE username = ?1",
                params![username],
                |row| row.get(0),
            )?;
            if account == 0 {
                return Err(anyhow::anyhow!("no account '{username}'"));
            }

            tx.execute(
                "INSERT INTO membership (team_id, username, role) VALUES (?1, ?2, ?3)
                 ON CONFLICT(team_id, username) DO UPDATE SET role = excluded.role",
                params![team_id, username, role],
            )?;
            tx.execute(
                "UPDATE \"user\" SET team_id = ?2 WHERE username = ?1",
                params![username, team_id],
            )?;
            tx.commit()?;
            Ok(())
        })?;

        let _ = now;
        Ok(Member {
            team_id: team_id.to_string(),
            username: username.to_string(),
            role: role.to_string(),
        })
    }

    /// Remove a member from a team.
    pub fn remove_member(&self, team_id: &str, username: &str) -> Result<bool> {
        self.with_connection(|conn| {
            let tx = conn.transaction()?;
            let removed = tx.execute(
                "DELETE FROM membership WHERE team_id = ?1 AND username = ?2",
                params![team_id, username],
            )?;
            // The account stays, but it is not in a team any more.
            tx.execute(
                "UPDATE \"user\" SET team_id = NULL WHERE username = ?1 AND team_id = ?2",
                params![username, team_id],
            )?;
            tx.commit()?;
            Ok(removed > 0)
        })
    }

    /// Put an account in a team, or take it out of it.
    pub fn set_account_team(&self, username: &str, team_id: Option<&str>) -> Result<Account> {
        self.with_connection(|conn| {
            if let Some(team_id) = team_id {
                let exists: i64 = conn.query_row(
                    "SELECT count(*) FROM team WHERE id = ?1",
                    params![team_id],
                    |row| row.get(0),
                )?;
                if exists == 0 {
                    return Err(anyhow::anyhow!("no team '{team_id}'"));
                }
            }
            conn.execute(
                "UPDATE \"user\" SET team_id = ?2 WHERE username = ?1",
                params![username, team_id],
            )?;
            conn.query_row(
                "SELECT id, username, password_hash, created_at, role, team_id
                 FROM \"user\" WHERE username = ?1",
                params![username],
                |row| {
                    Ok(Account {
                        id: row.get(0)?,
                        username: row.get(1)?,
                        password_hash: row.get(2)?,
                        created_at: from_ts(row.get(3)?),
                        role: row.get(4)?,
                        team_id: row.get(5)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| anyhow::anyhow!("no account '{username}'"))
        })
    }

    /// **The org a website belongs to.**
    pub fn website_orgs(&self) -> Result<Vec<(String, String)>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare("SELECT website_id, org_id FROM website_org")?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push((row.get(0)?, row.get(1)?));
            }
            Ok(out)
        })
    }

    pub fn website_org(&self, website_id: &str) -> Result<Option<String>> {
        self.with_connection(|conn| {
            let org = conn
                .query_row(
                    "SELECT org_id FROM website_org WHERE website_id = ?1",
                    params![website_id],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(org)
        })
    }

    /// Put a website in an org.
    pub fn set_website_org(&self, website_id: &str, org_id: &str) -> Result<()> {
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO website_org (website_id, org_id) VALUES (?1, ?2)
                 ON CONFLICT(website_id) DO UPDATE SET org_id = excluded.org_id",
                params![website_id, org_id],
            )?;
            Ok(())
        })
    }

    /// The orgs an account belongs to.
    ///
    /// **The membership is the many-to-many** — an account can be in several
    /// orgs, and the `user.team_id` column is only the one it was created with.
    pub fn account_orgs(&self, username: &str) -> Result<Vec<String>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT team_id FROM membership WHERE username = ?1 ORDER BY team_id",
            )?;
            let mut rows = stmt.query(params![username])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(row.get(0)?);
            }
            Ok(out)
        })
    }

    /// The API keys of an account — **without the keys themselves.**
    pub fn api_keys(&self, username: &str) -> Result<Vec<ApiKey>> {
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, username, name, prefix, created_at, last_used_at
                 FROM api_key WHERE username = ?1 ORDER BY created_at DESC",
            )?;
            let mut rows = stmt.query(params![username])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(ApiKey {
                    id: row.get(0)?,
                    username: row.get(1)?,
                    name: row.get(2)?,
                    prefix: row.get(3)?,
                    created_at: from_ts(row.get(4)?),
                    last_used_at: row.get::<_, Option<i64>>(5)?.map(from_ts),
                });
            }
            Ok(out)
        })
    }

    /// Make an API key for an account.
    ///
    /// **The key comes back once** — only its hash is kept, so a lost key is
    /// a new key and not a recovered one.
    pub fn create_api_key(&self, username: &str, name: &str) -> Result<(ApiKey, String)> {
        let name = name.trim();
        if name.is_empty() {
            return Err(anyhow::anyhow!("the key needs a name"));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let secret = crate::service::config::random_secret();
        let prefix = secret[..8].to_string();
        let hash = hash_key(&secret);
        let now = ts(crate_now());
        self.with_connection(|conn| {
            conn.execute(
                "INSERT INTO api_key (id, username, name, key_hash, prefix, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, username, name, hash, prefix, now],
            )?;
            Ok(())
        })?;
        Ok((
            ApiKey {
                id,
                username: username.to_string(),
                name: name.to_string(),
                prefix,
                created_at: from_ts(now),
                last_used_at: None,
            },
            secret,
        ))
    }

    /// Delete an API key of an account.
    pub fn delete_api_key(&self, username: &str, id: &str) -> Result<bool> {
        self.with_connection(|conn| {
            let removed = conn.execute(
                "DELETE FROM api_key WHERE id = ?1 AND username = ?2",
                params![id, username],
            )?;
            Ok(removed > 0)
        })
    }

    /// **The account an API key belongs to.**
    pub fn account_of_api_key(&self, key: &str) -> Result<Option<String>> {
        let hash = hash_key(key);
        self.with_connection(|conn| {
            let username = conn
                .query_row(
                    "SELECT username FROM api_key WHERE key_hash = ?1",
                    params![hash],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(username)
        })
    }

    /// The websites of the given orgs.
    pub fn websites_in_orgs(&self, org_ids: &[String]) -> Result<Vec<String>> {
        if org_ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = vec!["?"; org_ids.len()].join(", ");
        let sql = format!(
            "SELECT website_id FROM website_org WHERE org_id IN ({placeholders}) ORDER BY website_id"
        );
        self.with_connection(|conn| {
            let mut stmt = conn.prepare(&sql)?;
            let mut rows = stmt.query(rusqlite::params_from_iter(org_ids.iter()))?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(row.get(0)?);
            }
            Ok(out)
        })
    }
}

// --------------------------------------------------------------------------------------
// Helpers
// --------------------------------------------------------------------------------------

/// Epoch seconds of a timestamp.
fn ts(value: chrono::NaiveDateTime) -> i64 {
    value.and_utc().timestamp()
}

/// A timestamp from epoch seconds.
/// A row of the instance store.
///
/// The store has two implementations — SQLite and PostgreSQL — and both read
/// the same rows in the same order. The order is what the mappings below are
/// made of, so it lives here, once; each implementation says how to read a
/// column.
pub trait Row {
    /// The error a column read can fail with.
    type Error;

    /// The text of a column.
    fn text(&self, index: usize) -> std::result::Result<String, Self::Error>;
    /// The text of a column that may be empty.
    fn opt_text(&self, index: usize) -> std::result::Result<Option<String>, Self::Error>;
    /// A number column.
    fn number(&self, index: usize) -> std::result::Result<i64, Self::Error>;
    /// A timestamp column, in milliseconds.
    fn timestamp(&self, index: usize) -> std::result::Result<i64, Self::Error>;
}

/// An account, from a row.
pub fn account_from<R: Row>(row: R) -> std::result::Result<Account, R::Error> {
    Ok(Account {
        id: row.text(0)?,
        username: row.text(1)?,
        password_hash: row.text(2)?,
        created_at: from_ts(row.timestamp(3)?),
        role: row.text(4)?,
        team_id: row.opt_text(5)?,
    })
}

/// A team, from a row.
pub fn team_from<R: Row>(row: R) -> std::result::Result<Team, R::Error> {
    Ok(Team {
        id: row.text(0)?,
        name: row.text(1)?,
        access_code: row.opt_text(2)?,
        created_at: from_ts(row.timestamp(3)?),
    })
}

/// **The hash of an API key** — what is stored instead of the key.
///
/// The key is a secret of the account; the hash is what the server looks up.
pub fn hash_key(key: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A log line, from a row.
pub fn log_from<R: Row>(row: R) -> std::result::Result<LogEntry, R::Error> {
    Ok(LogEntry {
        at: from_ts(row.timestamp(0)?),
        level: row.text(1)?,
        kind: row.text(2)?,
        actor: row.opt_text(3)?,
        website_id: row.opt_text(4)?,
        message: row.text(5)?,
        data: row.opt_text(6)?,
    })
}

/// A row of the SQLite instance store.
impl Row for &rusqlite::Row<'_> {
    type Error = rusqlite::Error;

    fn text(&self, index: usize) -> std::result::Result<String, Self::Error> {
        (*self).get(index)
    }

    fn opt_text(&self, index: usize) -> std::result::Result<Option<String>, Self::Error> {
        (*self).get(index)
    }

    fn number(&self, index: usize) -> std::result::Result<i64, Self::Error> {
        (*self).get(index)
    }

    fn timestamp(&self, index: usize) -> std::result::Result<i64, Self::Error> {
        (*self).get(index)
    }
}

fn from_ts(value: i64) -> chrono::NaiveDateTime {
    chrono::DateTime::from_timestamp(value, 0)
        .map(|d| d.naive_utc())
        .unwrap_or_default()
}

/// Now, as a naive UTC timestamp.
fn crate_now() -> chrono::NaiveDateTime {
    chrono::Utc::now().naive_utc()
}

// --------------------------------------------------------------------------------------
// The trait
// --------------------------------------------------------------------------------------

impl Instance for SqliteInstance {
    fn account(&self, username: &str) -> Result<Option<Account>> {
        SqliteInstance::account(self, username)
    }

    fn accounts(&self) -> Result<Vec<Account>> {
        SqliteInstance::accounts(self)
    }

    fn set_password(&self, username: &str, password_hash: &str) -> Result<Account> {
        SqliteInstance::set_password(self, username, password_hash)
    }

    fn record_login(
        &self,
        username: &str,
        ok: bool,
        ip: Option<&str>,
        agent: Option<&str>,
    ) -> Result<()> {
        SqliteInstance::record_login(self, username, ok, ip, agent)
    }

    fn logins(&self, limit: i64) -> Result<Vec<LoginRecord>> {
        SqliteInstance::logins(self, limit)
    }

    fn log(&self, entry: &LogEntry) -> Result<()> {
        SqliteInstance::log(self, entry)
    }

    fn logs(&self, kind: Option<&str>, limit: i64) -> Result<Vec<LogEntry>> {
        SqliteInstance::logs(self, kind, limit)
    }

    fn import_gsc(
        &self,
        website_id: &str,
        rows: &[GscRow],
        source: Option<&str>,
    ) -> Result<ImportReport> {
        SqliteInstance::import_gsc(self, website_id, rows, source)
    }

    fn gsc_rows(&self, website_id: &str, limit: i64) -> Result<Vec<GscRow>> {
        SqliteInstance::gsc_rows(self, website_id, limit)
    }

    fn gsc_imports(&self, website_id: &str) -> Result<Vec<ImportReport>> {
        SqliteInstance::gsc_imports(self, website_id)
    }

    fn put_sample(&self, sample: &crate::service::models::Sample) -> Result<()> {
        SqliteInstance::put_sample(self, sample)
    }

    fn samples(&self, since: i64, limit: i64) -> Result<Vec<crate::service::models::Sample>> {
        SqliteInstance::samples(self, since, limit)
    }

    fn last_sample(&self) -> Result<Option<crate::service::models::Sample>> {
        SqliteInstance::last_sample(self)
    }

    fn setting(&self, key: &str) -> Result<Option<String>> {
        SqliteInstance::setting(self, key)
    }

    fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        SqliteInstance::set_setting(self, key, value)
    }

    fn cache_get(&self, key: &str) -> Result<Option<String>> {
        SqliteInstance::cache_get(self, key)
    }

    fn cache_put(&self, key: &str, value: &str, ttl: Option<i64>) -> Result<()> {
        SqliteInstance::cache_put(self, key, value, ttl)
    }

    fn cache_purge(&self) -> Result<u64> {
        SqliteInstance::cache_purge(self)
    }

    fn cache_len(&self) -> Result<usize> {
        SqliteInstance::cache_len(self)
    }

    fn save_snapshot(&self, name: &str, query: &str, result: &str) -> Result<Snapshot> {
        SqliteInstance::save_snapshot(self, name, query, result)
    }

    fn snapshots(&self) -> Result<Vec<Snapshot>> {
        SqliteInstance::snapshots(self)
    }

    fn delete_snapshot(&self, name: &str) -> Result<bool> {
        SqliteInstance::delete_snapshot(self, name)
    }

    fn chat_session(&self, website_id: Option<&str>, title: Option<&str>) -> Result<ChatSession> {
        SqliteInstance::chat_session(self, website_id, title)
    }

    fn chat_message(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        data: Option<&str>,
    ) -> Result<ChatMessage> {
        SqliteInstance::chat_message(self, session_id, role, content, data)
    }

    fn chat_sessions(&self) -> Result<Vec<ChatSession>> {
        SqliteInstance::chat_sessions(self)
    }

    fn chat_messages(&self, session_id: &str) -> Result<Vec<ChatMessage>> {
        SqliteInstance::chat_messages(self, session_id)
    }

    fn teams(&self) -> Result<Vec<Team>> {
        SqliteInstance::teams(self)
    }

    fn team(&self, id: &str) -> Result<Option<Team>> {
        SqliteInstance::team(self, id)
    }

    fn create_team(&self, name: &str) -> Result<Team> {
        SqliteInstance::create_team(self, name)
    }

    fn team_by_access_code(&self, code: &str) -> Result<Option<Team>> {
        SqliteInstance::team_by_access_code(self, code)
    }

    fn delete_team(&self, id: &str) -> Result<bool> {
        SqliteInstance::delete_team(self, id)
    }

    fn members(&self, team_id: &str) -> Result<Vec<Member>> {
        SqliteInstance::members(self, team_id)
    }

    fn add_member(&self, team_id: &str, username: &str, role: &str) -> Result<Member> {
        SqliteInstance::add_member(self, team_id, username, role)
    }

    fn remove_member(&self, team_id: &str, username: &str) -> Result<bool> {
        SqliteInstance::remove_member(self, team_id, username)
    }

    fn set_account_team(&self, username: &str, team_id: Option<&str>) -> Result<Account> {
        SqliteInstance::set_account_team(self, username, team_id)
    }

    fn website_org(&self, website_id: &str) -> Result<Option<String>> {
        SqliteInstance::website_org(self, website_id)
    }

    fn website_orgs(&self) -> Result<Vec<(String, String)>> {
        SqliteInstance::website_orgs(self)
    }

    fn set_website_org(&self, website_id: &str, org_id: &str) -> Result<()> {
        SqliteInstance::set_website_org(self, website_id, org_id)
    }

    fn account_orgs(&self, username: &str) -> Result<Vec<String>> {
        SqliteInstance::account_orgs(self, username)
    }

    fn api_keys(&self, username: &str) -> Result<Vec<ApiKey>> {
        SqliteInstance::api_keys(self, username)
    }

    fn create_api_key(&self, username: &str, name: &str) -> Result<(ApiKey, String)> {
        SqliteInstance::create_api_key(self, username, name)
    }

    fn delete_api_key(&self, username: &str, id: &str) -> Result<bool> {
        SqliteInstance::delete_api_key(self, username, id)
    }

    fn account_of_api_key(&self, key: &str) -> Result<Option<String>> {
        SqliteInstance::account_of_api_key(self, key)
    }

    fn websites_in_orgs(&self, org_ids: &[String]) -> Result<Vec<String>> {
        SqliteInstance::websites_in_orgs(self, org_ids)
    }

    fn uptime_targets(&self) -> Result<Vec<crate::service::uptime::UptimeTarget>> {
        SqliteInstance::uptime_targets(self)
    }

    fn add_uptime_target(&self, target: &crate::service::uptime::UptimeTarget) -> Result<()> {
        SqliteInstance::add_uptime_target(self, target)
    }

    fn uptime_target_orgs(&self) -> Result<Vec<(String, String)>> {
        SqliteInstance::uptime_target_orgs(self)
    }

    fn remove_uptime_target(&self, id: &str) -> Result<bool> {
        SqliteInstance::remove_uptime_target(self, id)
    }

    fn add_uptime_endpoint(&self, website_id: &str, url: &str) -> Result<()> {
        SqliteInstance::add_uptime_endpoint(self, website_id, url)
    }

    fn uptime_endpoints(&self, website_id: &str) -> Result<Vec<String>> {
        SqliteInstance::uptime_endpoints(self, website_id)
    }

    fn remove_uptime_endpoint(&self, website_id: &str, url: &str) -> Result<bool> {
        SqliteInstance::remove_uptime_endpoint(self, website_id, url)
    }

    fn uptime_maintenances(&self) -> Result<Vec<crate::service::uptime::UptimeMaintenance>> {
        SqliteInstance::uptime_maintenances(self)
    }

    fn save_uptime_maintenance(&self, window: &crate::service::uptime::UptimeMaintenance) -> Result<()> {
        SqliteInstance::save_uptime_maintenance(self, window)
    }

    fn remove_uptime_maintenance(&self, id: &str) -> Result<bool> {
        SqliteInstance::remove_uptime_maintenance(self, id)
    }

    fn uptime_status_page(&self) -> Result<Option<crate::service::uptime::UptimeStatusPage>> {
        SqliteInstance::uptime_status_page(self)
    }

    fn save_uptime_status_page(&self, page: &crate::service::uptime::UptimeStatusPage) -> Result<()> {
        SqliteInstance::save_uptime_status_page(self, page)
    }

    fn checkpoint(&self) -> Result<()> {
        SqliteInstance::checkpoint(self)
    }
}

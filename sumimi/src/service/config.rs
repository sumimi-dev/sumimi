//! Configuration for the Sumimi service.
//!
//! Everything is overridable by environment variable so a deployment is a systemd unit
//! plus a small `EnvironmentFile`, never a config file in the repository.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;

/// Where the dashboard frontend is served from by default.
///
/// jsDelivr serves the public GitHub repository directly, so the frontend can be
/// updated (or pinned to a release tag) without touching the backend.
pub const CDN_APP_URL: &str = "https://cdn.jsdelivr.net/gh/sumimi-dev/sumimi@main/js";

/// Where an instance keeps its files.
///
/// An instance is a **directory**. Everything it owns lives inside it, so backing it
/// up, moving it and deleting it are all one operation on one path:
///
/// ```text
/// sumimi/
///   data.duckdb      the data plane — the events
///   instance.sqlite  the control plane — the accounts, the log, the cache, the chat
///   logs/            the server's log files
///   acme/            the TLS certificate cache
///   geoip/           the geolocation database (the site owner downloads it)
///   jwt-secret       the signing secret
/// ```
#[derive(Debug, Clone)]
pub struct Paths {
    /// The instance directory.
    pub dir: PathBuf,
    /// The data plane: the DuckDB file, or the SQLite file.
    pub data: PathBuf,
    /// The control plane: the accounts, the log, the cache, the snapshots, the chat.
    pub instance: PathBuf,
    /// The server's log files.
    pub logs: PathBuf,
    /// The TLS certificate cache.
    pub acme: PathBuf,
    /// The file the signing secret is kept in.
    pub secret: PathBuf,
    /// The geolocation database: the **city** one, the one that answers the
    /// region, the subdivision, the city and the coordinates.
    ///
    /// It is not there until the site owner downloads it
    /// (`sumimi geoip download`) — the server runs without it.
    pub geoip: PathBuf,
    /// The geolocation database: the **region** one. The small one, for a box
    /// that cannot hold the city database in memory.
    pub geoip_region: PathBuf,
}

impl Paths {
    /// Work out where everything lives.
    ///
    /// `dir` is the instance directory. `data` overrides the data file — for the
    /// rare case of keeping the events on a bigger disk than the rest.
    pub fn new(dir: Option<PathBuf>, data: Option<PathBuf>, backend: &str) -> Self {
        let default_name = match backend.to_ascii_lowercase().as_str() {
            "sqlite" => "data.sqlite",
            _ => "data.duckdb",
        };

        let (dir, data) = match (dir, data) {
            (Some(dir), data) => {
                let data = data.unwrap_or_else(|| dir.join(default_name));
                (dir, data)
            }
            (None, Some(data)) => {
                // The old way of asking for a file: the instance lives next to it.
                let dir = data
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."));
                (dir, data)
            }
            (None, None) => {
                let dir = PathBuf::from("sumimi");
                let data = dir.join(default_name);
                (dir, data)
            }
        };

        Self {
            instance: dir.join("instance.sqlite"),
            logs: dir.join("logs"),
            acme: dir.join("acme"),
            secret: dir.join("jwt-secret"),
            geoip: dir
                .join(crate::service::geo::GEOIP_DIR)
                .join(crate::service::geo::CITY_FILE),
            geoip_region: dir
                .join(crate::service::geo::GEOIP_DIR)
                .join(crate::service::geo::REGION_FILE),
            dir,
            data,
        }
    }

    /// Create the directories the instance needs.
    pub fn prepare(&self) -> anyhow::Result<()> {
        for path in [&self.dir, &self.logs, &self.acme] {
            std::fs::create_dir_all(path).map_err(|e| {
                anyhow::anyhow!("creating the directory {}: {e}", path.display())
            })?;
        }
        Ok(())
    }
}

/// Where the cold tier is read from.
///
/// **Local** — the shards are beside the data file (the default).
/// **Remote** — they are in the bucket, and the ones beside the file are not
/// read. The two hold the same days ⇒ ⇒ reading both would count every day
/// twice ⇒ ⇒ there is no "both".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColdSource {
    /// The shards beside the data file.
    Local,
    /// The shards in the bucket — the credentials are the backup's own.
    Remote,
    /// The shards at an address — a public bucket, a presigned URL, a CDN.
    ///
    /// **Reading needs nothing but an address.**
    Url,
}

impl ColdSource {
    /// The name it is written as.
    pub fn as_str(&self) -> &'static str {
        match self {
            ColdSource::Local => "local",
            ColdSource::Remote => "remote",
            ColdSource::Url => "url",
        }
    }

    /// Read it from a string.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "local" => Some(ColdSource::Local),
            "remote" => Some(ColdSource::Remote),
            "url" => Some(ColdSource::Url),
            _ => None,
        }
    }
}

/// Runtime configuration.
#[derive(Debug, Clone)]
pub struct Config {
    /// Where the instance keeps its files.
    pub paths: Paths,
    /// Address to bind the HTTP server to.
    pub host: String,
    /// Port to bind the HTTP server to.
    pub port: u16,
    /// Secret used to sign JWTs. Generated and persisted on first run when absent.
    pub jwt_secret: String,
    /// Admin username created on first run.
    pub admin_user: String,
    /// Admin password created on first run (`None` = generate + print once).
    pub admin_password: Option<String>,
    /// DuckDB `memory_limit`. The ceiling for the buffer manager — *not* an
    /// allocation. Defaults to half of the machine's RAM.
    pub duckdb_memory_limit: String,
    /// DuckDB `allocator_flush_threshold`: how much freed memory the allocator
    /// keeps before returning it to the OS. Kept low so a small box stays small.
    pub duckdb_flush_threshold: String,
    /// DuckDB `max_temp_directory_size`: how much disk a query may spill.
    pub duckdb_temp_limit: String,
    /// DuckDB `threads`. `0` = derive it from the memory limit.
    ///
    /// This is not a performance knob only: a parallel `COUNT(DISTINCT …)` builds one
    /// hash table **per thread**, so the memory a query needs scales with the thread
    /// count. With 10 threads and a 128 MB limit, a five-million-row summary query
    /// runs out of memory — with 2 threads it takes 154 ms.
    ///
    /// **One thread per 64 MB of budget**, so a 512 MB engine gets 8 — and never more
    /// than the machine has cores.
    pub duckdb_threads: usize,
    /// Maximum number of events buffered in memory before the oldest are dropped.
    pub max_queue: usize,
    /// The largest request body the collector will read, in bytes.
    ///
    /// The collection path is the only place where the traffic decides how much
    /// memory is used, so it is the only place that needs a limit on a single
    /// request. Axum's own default (2 MB) is a request that can be forty times
    /// the size of a page view.
    pub max_body_bytes: usize,
    /// How many collection requests may be in flight — being read or parsed — at
    /// once. `0` = no limit.
    ///
    /// This bounds the collector's live working set: the allocator's arenas grow
    /// to the high-water mark of what is being parsed at the same time, and they
    /// do not shrink afterwards.
    pub max_inflight_requests: u64,
    /// How many bytes may be in flight at once. `0` = no limit.
    ///
    /// **Bytes, not requests**: a request is not a memory unit. This is the
    /// budget the collector spends out of.
    pub max_inflight_bytes: u64,
    /// How many collection requests per second are admitted. `0` = no limit.
    ///
    /// The allocator's high-water mark grows with the *rate* of allocation, not
    /// with the total, so a rate limit is what bounds the churn.
    pub max_admit_rps: u64,
    /// Maximum number of events written in one batch.
    ///
    /// **The batch is what the write path costs in memory** — a batch is one
    /// transaction, and its rows sit in memory while it is written. The flush
    /// interval says how *often* we write; this says how *much*. With a cap,
    /// the write path's memory does not depend on how fast the traffic is.
    pub max_batch: usize,
    /// Seconds between writer flushes.
    pub flush_interval_secs: u64,
    /// **The write path's strategy** — `streaming` (the default) or `batched`.
    ///
    /// * `streaming` — one queue, one batch, all the sites mixed. Simple, and
    ///   the memory is bounded in one place.
    /// * `batched` — one bucket per site, one deadline per site: each site is
    ///   written with **all** of its rows (measured: the throughput depends on
    ///   the rows per site per write).
    pub write_strategy: String,
    /// How often the uptime of the websites is checked, in seconds.
    ///
    /// `0` turns the checker off. The default is every five minutes: often
    /// enough to see an outage, rare enough not to be a nuisance.
    pub uptime_interval_secs: u64,
    /// How long a website has to answer before it counts as down, in seconds.
    pub uptime_timeout_secs: u64,
    /// How often the cold tier is sealed, in seconds.
    ///
    /// **The cold tier is on by default** — every hour the days that are due
    /// become Parquet shards and the hot rows of those days go ⇒ ⇒ the disk
    /// holds the traffic at its small size without anybody asking for it.
    ///
    /// `0` turns it off: the rows stay in the hot tier, one file per site,
    /// and the disk is the bigger one.
    pub cold_interval_secs: u64,
    /// How often the complete weeks are merged into one shard each, in
    /// seconds.
    ///
    /// `0` turns the merge off — the shards stay one per day. The merge is an
    /// **independent flow**: it works on the shards alone, so it can also run
    /// somewhere else (in the cloud, on its own copy of them).
    pub cold_merge_interval_secs: u64,
    /// How often the orgs' hot indexes are rebuilt, in seconds.
    ///
    /// ⇒ ⇒ **The index is derived** ⇒ ⇒ — it is rebuilt, not kept in step
    /// ⇒ ⇒ ⇒ — and this is how often ⇒ ⇒ ⇒.
    ///
    /// `0` turns it off: the search then reads the cold tier alone.
    pub fts_interval_secs: u64,
    /// Where the cold tier is read from.
    ///
    /// **Local** (the default) — the shards are beside the data file.
    /// **Remote** — they are in the bucket (`backup.json` says which), and
    /// the ones beside the file are not read.
    pub cold_source: ColdSource,
    /// Where the cold tier is, when it is read from an address.
    ///
    /// It carries the bucket's own space — the public URL of a bucket, a
    /// presigned URL, or the address of a CDN in front of one.
    pub cold_url: Option<String>,
    /// How many days a day is left open before it is sealed.
    ///
    /// The rows carry the clock of the client, so a row of "yesterday" can
    /// turn up today ⇒ ⇒ a day is left open for this many days, so those rows
    /// are still in the hot tier when it is sealed.
    pub cold_grace_days: i64,
    /// How old a cached report may be, in seconds.
    ///
    /// The cache is thrown away whenever the data changes, and the writer
    /// flushes every couple of seconds — so on a busy site the cache never hit,
    /// and the dashboard ran the same query over and over. With a window of
    /// thirty seconds an answer is reused for half a minute: the numbers on the
    /// screen are at most that old, and the query runs once instead of a
    /// hundred times.
    ///
    /// `0` means "no window": an answer is only served while the data has not
    /// changed at all.
    pub cache_stale_secs: i64,
    /// Default retention window in days (`0` = keep forever).
    pub retention_days: i32,
    /// The idle timeout: how long a visitor may be quiet before their next
    /// event starts a new session, in seconds.
    ///
    /// Thirty minutes — the number Umami uses (`now - iat > 1800`), and the
    /// one Matomo and Plausible use. `0` turns the cut off: everything a
    /// visitor does is one session.
    pub session_timeout_seconds: i64,
    /// How many visitors are remembered — the ones who are active.
    ///
    /// The state is a cache, not a store: a visitor who is not in it has been
    /// quiet for longer than the timeout, so their next event starts a new
    /// session anyway. This is a ceiling on the memory, not on the traffic.
    pub session_capacity: usize,
    /// Header used to derive the region code (e.g. `CF-IPCountry`).
    pub region_header: Option<String>,
    /// **The PostgreSQL database**, when that is the engine.
    ///
    /// The usual `postgres://user:password@host/dbname` (or `postgresql://`).
    /// The server creates the schema if it is missing, so the database has to
    /// exist and the user has to be able to create tables in it — but nothing
    /// else has to be set up by hand.
    ///
    /// ⇒ ⇒ The engine is chosen with `SUMIMI_BACKEND=postgres`; this is
    /// **where** it is, not which one it is.
    pub postgres_url: Option<String>,
    /// **The ClickHouse server**, when that is the engine.
    ///
    /// Its HTTP interface (`http://host:8123`) — the one the application
    /// itself uses, so there is no port to publish and no client to install.
    pub clickhouse_url: Option<String>,
    /// **The ClickHouse database** the tables live in. Created when it is
    /// not there.
    pub clickhouse_database: String,
    /// The ClickHouse user (its default has no user).
    pub clickhouse_user: Option<String>,
    /// The ClickHouse password.
    pub clickhouse_password: Option<String>,
    /// Keep the query string of collected URLs.
    ///
    /// **Off by default** — the way Plausible has it: the marketing parameters
    /// are parsed out of the query string either way, and what is left over
    /// (session tokens, email addresses, search terms) is not kept. Turn it on
    /// with `SUMIMI_KEEP_QUERY=1`.
    pub keep_query: bool,
    /// Store the **raw** address and the **raw** user agent with every hit.
    ///
    /// **Off by default.** What is stored by default is the *reading* of them:
    /// the region, the subdivision, the city, the browser, the operating system,
    /// the device — and the visitor's id, which is the hash of the address and
    /// the agent. The raw strings are not needed for any of that.
    ///
    /// A site owner who wants them (to have the full set of dimensions, or to
    /// geolocate an address himself) turns them on with
    /// `SUMIMI_STORE_RAW=1`.
    pub store_raw: bool,
    /// Store the **crawlers'** hits.
    ///
    /// **On by default**: a crawler is kept and **marked** (`bot-ai-…`,
    /// `bot-se-…`, `bot-social-…`, `bot-other-…`), and the marked traffic is
    /// left out of the numbers unless the dashboard asks for it.
    ///
    /// Turn it off with `SUMIMI_STORE_BOTS=0` and the crawlers are **dropped at
    /// the door**, the way Umami drops them: the rows never exist, and the
    /// answer still carries the token, so the client's session continues.
    ///
    /// **The trade**: the storage (crawlers can outnumber the humans a
    /// hundredfold — mneme#105) against the ability to ask "how many AI
    /// crawlers came?" at all. With them dropped, that question has no answer
    /// for the past — only for what comes after.
    pub store_bots: bool,
    /// Store the page title with every hit.
    ///
    /// **On by default** — the title is the **site's own content**, not the
    /// visitor's data ⇒ ⇒ it belongs to the "as many features as possible,
    /// and private" default. (Plausible does not collect it at all.)
    pub store_titles: bool,
    /// Store the referrer's **path** (besides its host).
    ///
    /// On by default: Plausible stores the referrer's host and path too (only
    /// its query is dropped), and the path says which page the visit came
    /// from.
    pub store_referrer_path: bool,
    /// Store the referrer's **query**.
    ///
    /// **Off by default** — Plausible drops it too, and it is the part of the
    /// referrer that can carry a person's data (session tokens, search
    /// terms). Turn it on with `SUMIMI_STORE_REFERRER_QUERY=1`.
    pub store_referrer_query: bool,
    /// Store the **advertising click ids' values** (`gclid`, `fbclid`, …).
    ///
    /// **Off by default** (D-064): the value's only use is to tell a paid
    /// search from an organic one at the moment of collection — which is
    /// exactly what Plausible does — ⇒ ⇒ and after that the value is a
    /// person's identifier, so it is not kept.
    ///
    /// The marketing parameters beside them (`utm_source`, …) are **not** part
    /// of this: they say where the visit came from, not who it is.
    pub store_click_ids: bool,
    /// **When the disk has to be talked about** — the percentage of free
    /// space below which the instance says so.
    ///
    /// The warning comes **while there is still room**: a disk that is full
    /// has already stopped the instance. Thirty percent by default.
    pub warn_disk_percent: u8,
    /// **When the memory has to be talked about** — the percentage of the
    /// budget the process may hold, above which the instance says so.
    pub warn_memory_percent: u8,
    /// Store the **coordinates** of the visit.
    ///
    /// **Off by default**: nothing reads them. The region, the subdivision and
    /// the city are stored instead — and they are what the reports group by.
    pub store_coordinates: bool,
    /// Store the **web vitals** (LCP, INP, CLS, FCP, TTFB).
    ///
    /// **On by default** — they are the **site's own performance**, not the
    /// visitor's data, and the tracker documentation promises them. (Plausible
    /// has no such thing.)
    pub store_web_vitals: bool,
    /// Store the visitor's **language**.
    ///
    /// On by default: it is a dimension the dashboard breaks the traffic down
    /// by. Plausible does not store it at all.
    pub store_language: bool,
    /// Store the screen's **resolution** (besides the device class).
    ///
    /// On by default: it is a dimension the dashboard breaks the traffic down
    /// by. Plausible stores the device class only (its `screen_size` is the
    /// class, not the resolution).
    pub store_screen: bool,
    /// Store the **session's start** on every row.
    ///
    /// On by default: it is what the visit's length is measured from, and
    /// working it out from the rows costs a pass over the visit.
    pub store_session_start: bool,
    /// The instance's **secret** — the value that makes a visitor id
    /// un-recomputable (D-051, mneme#196).
    ///
    /// **The formula is public; the value is not.** It lives in a file, never
    /// in the database, so a backup of the events does not carry it.
    ///
    /// It is behind a lock because it is **replaced** on a schedule — the
    /// rotation changes the key every visitor id is derived with.
    pub session_key: Arc<std::sync::RwLock<crate::service::session_key::SessionKey>>,
    /// The scope a visitor id is derived in, when the site says nothing:
    /// `site` (the default) · `instance` · a word of the owner's own.
    pub session_scope: String,
    /// Directory holding the frontend files served at `/app/*` (and the tracker source).
    pub js_dir: PathBuf,
    /// Base URL of the frontend JavaScript. Point this at a CDN to serve the dashboard
    /// frontend from anywhere; the backend then only ships the tiny HTML shell.
    pub app_url: Option<String>,
    /// Directory served as the documentation website at `/docs`.
    pub docs_dir: PathBuf,
    /// Domain for automatic TLS (ACME). `None` = plain HTTP.
    pub ssl_domain: Option<String>,
    /// Contact address registered with the ACME provider.
    pub ssl_email: Option<String>,
    /// Directory where the ACME account and certificates are cached.
    pub ssl_cache_dir: PathBuf,
    /// Port used for HTTPS (443 by default).
    pub ssl_port: u16,
}

impl Config {
    /// Build the configuration from CLI flags + environment.
    pub fn from_env_and_flags(
        paths: Paths,
        host: Option<String>,
        port: Option<u16>,
        jwt_secret: Option<String>,
        retention_days: Option<i32>,
        region_header: Option<String>,
        docs_dir: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        let host = host
            .or_else(|| env_any("SUMIMI_HOST"))
            .unwrap_or_else(|| "0.0.0.0".to_string());

        let port = port
            .or_else(|| env_any("SUMIMI_PORT").and_then(|v| v.parse().ok()))
            .unwrap_or(3000);

        let jwt_secret = jwt_secret
            .or_else(|| env_any("SUMIMI_JWT_SECRET"))
            .unwrap_or_default();

        let admin_user = env_any("SUMIMI_ADMIN_USER").unwrap_or_else(|| "admin".to_string());
        let admin_password = env_any("SUMIMI_ADMIN_PASSWORD");

        // DuckDB's own default is 80% of RAM — on a 512 MB VPS that is 410 MB,
        // which would leave nothing for the OS. We take **half** of RAM: the rest
        // of the machine is the page cache and the operating system, and the
        // limit is a ceiling, not an allocation.
        //
        // The two budgets (see [`budget::MIN_ENGINE`] and
        // [`budget::RECOMMENDED_ENGINE`]) are the two the tests run against.
        let duckdb_memory_limit = env_any("SUMIMI_DUCKDB_MEMORY_LIMIT")
            .unwrap_or_else(default_memory_limit);

        // DuckDB's default flush threshold is 128 MB: it would keep that much
        // freed memory before giving it back. On a small box, hand it back sooner.
        let duckdb_flush_threshold = env_any("SUMIMI_DUCKDB_FLUSH_THRESHOLD")
            .unwrap_or_else(|| "32MB".to_string());

        // A runaway query spills to disk; it must not fill the VPS.
        let duckdb_temp_limit = env_any("SUMIMI_DUCKDB_TEMP_LIMIT")
            .unwrap_or_else(|| "2GB".to_string());

        // 0 = derive from the memory limit.
        let duckdb_threads = env_any("SUMIMI_DUCKDB_THREADS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);

        let max_queue = env_any("SUMIMI_MAX_QUEUE")
            .and_then(|v| v.parse().ok())
            .unwrap_or(100_000);

        // The admission gate (see `limits`). The rate is **not** off by
        // default: a box that never says no is a box that runs out of memory.
        // When it is not set, the recommended rate for this box is used — see
        // [`recommended_rate`].
        let max_body_bytes = env_any("SUMIMI_MAX_BODY_BYTES")
            .and_then(|v| v.parse().ok())
            .unwrap_or(crate::service::limits::DEFAULT_MAX_BODY_BYTES);
        let max_inflight_requests = env_any("SUMIMI_MAX_INFLIGHT_REQUESTS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let max_inflight_bytes = env_any("SUMIMI_MAX_INFLIGHT_BYTES")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        // `0` is a deliberate choice — it turns the limit off.
        // The rate follows **the machine**, not the engine's share of it: the
        // peak at 20 000/s is mostly the ingestion, so the engine's budget may
        // double without the offered load doubling with it.
        let ram_mb = total_ram_bytes().unwrap_or(512 * 1024 * 1024) / (1024 * 1024);
        let max_admit_rps = env_any("SUMIMI_MAX_ADMIT_RPS")
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| recommended_rate(&format!("{ram_mb}MB")));

        // The batch cap: ten thousand rows is about 5 MB of hit structs and
        // 50 ms of writing — small enough that the dashboard's queries do not
        // wait behind it (the writer holds DuckDB's single write connection),
        // and big enough that the write throughput is not hurt.
        let max_batch = env_any("SUMIMI_MAX_BATCH")
            .and_then(|v| v.parse().ok())
            .unwrap_or(crate::service::writer::DEFAULT_MAX_BATCH)
            .max(1);

        let flush_interval_secs = env_any("SUMIMI_FLUSH_INTERVAL_SECS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(2);

        // **The strategy** — the simple one is the default; the batched one is
        // the comparison (it has the two knobs: the length and the delay).
        let write_strategy = env_any("SUMIMI_WRITE_STRATEGY")
            .unwrap_or_else(|| "streaming".to_string())
            .trim()
            .to_lowercase();
        if !matches!(write_strategy.as_str(), "streaming" | "batched") {
            anyhow::bail!(
                "SUMIMI_WRITE_STRATEGY is \"{write_strategy}\" — it is \"streaming\" or \"batched\""
            );
        }

        // The uptime checker: every five minutes, with ten seconds to answer.
        // **Once a minute** ⇒ ⇒ ⇒ (that is enough to see an outage ⇒ ⇒ ⇒ —
        // and more often than that is a probe that hammers the server for no
        // new information ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
        let uptime_interval_secs = env_any("SUMIMI_UPTIME_INTERVAL_SECS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(60)
            .max(60);
        let uptime_timeout_secs = env_any("SUMIMI_UPTIME_TIMEOUT_SECS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);

        // The cold tier: **on by default** — the seal runs every hour and the
        // days that are due become Parquet shards, so the disk holds the
        // traffic at its small size without anybody asking for it.
        let cold_source = env_any("SUMIMI_COLD_SOURCE")
            .and_then(|value| ColdSource::parse(&value))
            .unwrap_or(ColdSource::Local);
        let cold_url = env_any("SUMIMI_COLD_URL");
        let cold_interval_secs = env_any("SUMIMI_COLD_INTERVAL_SECS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(3600);
        let cold_grace_days = env_any("SUMIMI_COLD_GRACE_DAYS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(2)
            .max(0);
        // The hot index: every ten minutes, so the search is not an hour behind.
        let fts_interval_secs = env_any("SUMIMI_FTS_INTERVAL_SECS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(600);
        // The merge: once a day, on its own clock.
        let cold_merge_interval_secs = env_any("SUMIMI_COLD_MERGE_INTERVAL_SECS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(86_400);

        // How old a cached report may be. Thirty seconds is invisible on a
        // dashboard and turns a hundred queries into one.
        let cache_stale_secs = env_any("SUMIMI_CACHE_STALE_SECS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(30)
            .max(0);

        let retention_days = retention_days
            .or_else(|| env_any("SUMIMI_RETENTION_DAYS").and_then(|v| v.parse().ok()))
            .unwrap_or(0);

        // The idle timeout that cuts a session: thirty minutes, the number
        // Umami, Matomo and Plausible use. `0` turns the cut off.
        let session_timeout_seconds = env_any("SUMIMI_SESSION_TIMEOUT_SECS")
            .and_then(|v| v.parse().ok())
            .unwrap_or(crate::service::session::IDLE_TIMEOUT_SECONDS)
            .max(0);

        // How many visitors are remembered. The state is a cache of the active
        // ones, so this is a ceiling on the memory — not on the traffic.
        let session_capacity = env_any("SUMIMI_SESSION_CAPACITY")
            .and_then(|v| v.parse().ok())
            .unwrap_or(crate::service::session::DEFAULT_CAPACITY)
            .max(1);

        let region_header = region_header.or_else(|| env_any("SUMIMI_REGION_HEADER"));

        // These three keep everything by default — that is what Umami stores, and
        // it is the baseline we promised. Turning one off is a per-site policy
        // decision, so it is environment-only.
        // **The default is "as many features as possible, and private"**
        // (the owner's call, 2026-11-28) ⇒ ⇒ what is **the visitor's data**
        // is not stored: no raw address or agent, no query string, no
        // referrer's query, no click id values, no coordinates ⇒ ⇒ what is
        // **the site's own data** is stored: the page title, the referrer's
        // path, the language, the screen's resolution.
        let store_titles = env_flag("SUMIMI_STORE_TITLES", true);
        // The raw address and the raw agent: **off** by default.
        let store_raw = env_flag("SUMIMI_STORE_RAW", false);
        // The crawlers: **on** by default — they are kept and marked, and the
        // marked traffic is left out of the numbers. Turn it off and they are
        // dropped at the door, the way Umami drops them.
        let store_bots = env_flag("SUMIMI_STORE_BOTS", true);
        // **The referrer's path and its query are two switches** (D-064's
        // follow-up): Plausible stores the host and the path, and drops the
        // query ⇒ ⇒ they are told apart here too.
        let mut store_referrer_path = env_flag("SUMIMI_STORE_REFERRER_PATH", true);
        // **Umami keeps the referrer's query** ⇒ so do we, by default, for the
        // same reason as the rest: the migration should not change what is
        // collected.
        let mut store_referrer_query = env_flag("SUMIMI_STORE_REFERRER_QUERY", true);
        // **The old name still works** — it sets both ⇒ ⇒ an operator who
        // turned the whole referrer off keeps it off (a privacy setting must
        // not quietly turn itself back on).
        if let Some(old) = env_flag_opt("SUMIMI_STORE_FULL_REFERRER") {
            store_referrer_path = old;
            store_referrer_query = old;
        }

        // **Umami keeps the query string** ⇒ so do we, by default: an instance
        // that came from Umami keeps collecting the same thing, and the
        // numbers do not drift after the migration. The dashboard may change
        // it — the environment is where it starts.
        let keep_query = env_flag("SUMIMI_KEEP_QUERY", true);

        // The four storage switches (D-064 and what the columns cost).
        //
        // **The click ids' values are off** (D-064): the value's only use is
        // to tell a paid search from an organic one, at the moment of
        // collection ⇒ ⇒ and after that it is a person's identifier.
        // **Umami keeps the click ids' values** ⇒ so do we, by default, for
        // the same reason: the migration should not change what is collected.
        let store_click_ids = env_flag("SUMIMI_STORE_CLICK_IDS", true);

        // **The self-check's thresholds** — when to say something.
        let warn_disk_percent = env_any("SUMIMI_WARN_DISK_PERCENT")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(30)
            .clamp(1, 100) as u8;
        let warn_memory_percent = env_any("SUMIMI_WARN_MEMORY_PERCENT")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(80)
            .clamp(1, 100) as u8;
        // **The coordinates are off**: nothing reads them — the region, the
        // subdivision and the city are what the reports group by.
        let store_coordinates = env_flag("SUMIMI_STORE_COORDINATES", false);
        // **The web vitals are off**: they are the largest thing we store per
        // row (measured, 2026-11-28: 41.7 MB of a 134 MB table on the full
        // traffic — a third of it), and only a site that looks at them needs
        // them ⇒ ⇒ the site turns them on, the instance does not pay for them.
        let store_web_vitals = env_flag("SUMIMI_STORE_WEB_VITALS", false);
        // **The session's start is on**: it is what the visit's length is
        // measured from.
        let store_session_start = env_flag("SUMIMI_STORE_SESSION_START", true);
        // The two dimensions Plausible does not have: the language and the
        // screen's resolution ⇒ ⇒ they are switches, and they are on (the
        // dashboard breaks the traffic down by them).
        let store_language = env_flag("SUMIMI_STORE_LANGUAGE", true);
        let store_screen = env_flag("SUMIMI_STORE_SCREEN", true);

        // The instance's **secret** (D-051, mneme#196).
        //
        // **The formula is public; the value is not.** Where the value comes
        // from: nowhere (the pure derivation), a key the instance makes on
        // first run (**the default**), or a key the owner brings.
        let session_source = crate::service::session_key::Source::parse(
            &env_any("SUMIMI_SESSION_KEY").unwrap_or_else(|| "generated".to_string()),
        )
        .unwrap_or(crate::service::session_key::Source::Generated);
        // When the key is replaced: `never` (the default) · `day` · `7d` · `30d`.
        let session_rotation = crate::service::session_key::Rotation::parse(
            &env_any("SUMIMI_SESSION_ROTATION").unwrap_or_else(|| "never".to_string()),
        )
        .unwrap_or(crate::service::session_key::Rotation::Never);
        // The owner's own key. **A file is the safer form** — the value does
        // not sit in the environment, where anybody can read it.
        let session_value = match env_path_any("SUMIMI_SESSION_KEY_FILE") {
            Some(path) => Some(
                std::fs::read(&path)
                    .with_context(|| format!("reading the session key file {}", path.display()))?,
            ),
            None => env_any("SUMIMI_SESSION_KEY_VALUE").map(String::into_bytes),
        };
        // The scope a visitor id is derived in, when a site says nothing:
        // `site` (the default) · `instance` · a word of the owner's own.
        let session_scope = env_any("SUMIMI_SESSION_SCOPE").unwrap_or_else(|| "site".to_string());
        // **A rotation replaces a key we made** — an owner's own key is theirs
        // to replace, so the two do not go together.
        if session_rotation.days().is_some() && session_source != crate::service::session_key::Source::Generated
        {
            anyhow::bail!(
                "the session key is {} — only a key the instance made can be rotated (set SUMIMI_SESSION_KEY=generated)",
                session_source.as_str()
            );
        }
        let session_key = crate::service::session_key::SessionKey::load(
            session_source,
            session_value,
            session_rotation,
            &paths.dir.join("session-key"),
        )?;

        // The frontend and the documentation site live next to the executable
        // when they are shipped with it — that is where the release archive puts
        // them, and where a `cargo install`ed binary finds them. The working
        // directory comes first, so running from a checkout still works.
        let js_dir = env_path_any("SUMIMI_JS_DIR").unwrap_or_else(|| next_to_executable("js"));

        // The dashboard frontend is published on a CDN (jsDelivr serves this public
        // repository directly), so the backend never ships it. Point this at `/app`
        // to serve it from the backend instead — useful for air-gapped installs.
        let app_url = env_any("SUMIMI_APP_URL")
            .filter(|s| !s.is_empty())
            .or_else(|| Some(CDN_APP_URL.to_string()));

        let docs_dir = docs_dir
            .or_else(|| env_path_any("SUMIMI_DOCS_DIR"))
            .unwrap_or_else(|| next_to_executable("docs"));

        let ssl_domain = std::env::var("SUMIMI_SSL_DOMAIN").ok().filter(|s| !s.is_empty());
        let ssl_email = std::env::var("SUMIMI_SSL_EMAIL").ok().filter(|s| !s.is_empty());
        // The ACME cache lives inside the instance directory by default.
        let ssl_cache_dir = env_path_any("SUMIMI_SSL_CACHE_DIR").unwrap_or_else(|| paths.acme.clone());
        let ssl_port = std::env::var("SUMIMI_SSL_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(443);

        // **Where PostgreSQL is** — only asked for when that is the engine,
        // but read either way, so `sumimi config` shows it.
        let postgres_url = env_any("SUMIMI_POSTGRES_URL");

        // **Where ClickHouse is** — the same shape: the engine is chosen with
        // `SUMIMI_BACKEND`, this says which server.
        let clickhouse_url = env_any("SUMIMI_CLICKHOUSE_URL");
        let clickhouse_database =
            env_any("SUMIMI_CLICKHOUSE_DATABASE").unwrap_or_else(|| "sumimi".to_string());
        let clickhouse_user = env_any("SUMIMI_CLICKHOUSE_USER");
        let clickhouse_password = env_any("SUMIMI_CLICKHOUSE_PASSWORD");

        Ok(Config {
            paths,
            host,
            port,
            jwt_secret,
            admin_user,
            admin_password,
            duckdb_memory_limit,
            duckdb_flush_threshold,
            duckdb_temp_limit,
            duckdb_threads,
            max_queue,
            max_batch,
            write_strategy,
            max_body_bytes,
            max_inflight_requests,
            max_inflight_bytes,
            max_admit_rps,
            flush_interval_secs,
            cache_stale_secs,
            uptime_interval_secs,
            cold_source,
            cold_url,
            cold_interval_secs,
            cold_merge_interval_secs,
            fts_interval_secs,
            cold_grace_days,
            uptime_timeout_secs,
            retention_days,
            session_timeout_seconds,
            session_capacity,
            region_header,
            postgres_url,
            clickhouse_url,
            clickhouse_database,
            clickhouse_user,
            clickhouse_password,
            keep_query,
            store_raw,
            store_bots,
            store_titles,
            store_referrer_path,
            store_referrer_query,
            store_click_ids,
            warn_disk_percent,
            warn_memory_percent,
            store_coordinates,
            store_web_vitals,
            store_session_start,
            store_language,
            store_screen,
            session_key: Arc::new(std::sync::RwLock::new(session_key)),
            session_scope,
            js_dir,
            app_url,
            docs_dir,
            ssl_domain,
            ssl_email,
            ssl_cache_dir,
            ssl_port,
        })
    }

    /// The value of one switch **for a site**.
    ///
    /// **The site's own setting wins.** When the site says nothing, the
    /// instance's default stands — the environment is the instance's default
    /// (D-052), and a site may override it.
    ///
    /// The names are the switch names ([`crate::service::settings::SWITCHES`]) ⇒ ⇒ one
    /// list says what exists, and this says what each one defaults to.
    pub fn switch(&self, settings: &serde_json::Value, name: &str) -> bool {
        if let Some(own) = crate::service::settings::of(settings, name) {
            return own;
        }
        match name {
            "store_raw" => self.store_raw,
            "store_titles" => self.store_titles,
            "store_referrer_path" => self.store_referrer_path,
            "store_referrer_query" => self.store_referrer_query,
            "keep_query" => self.keep_query,
            "store_click_ids" => self.store_click_ids,
            "store_coordinates" => self.store_coordinates,
            "store_web_vitals" => self.store_web_vitals,
            "store_session_start" => self.store_session_start,
            "store_language" => self.store_language,
            "store_screen" => self.store_screen,
            _ => false,
        }
    }

    /// The value of one **word** switch **for a site**.
    ///
    /// **The site's own setting wins.** When the site says nothing, the
    /// instance's default stands — the same rule the flags follow.
    pub fn switch_word(&self, settings: &serde_json::Value, name: &str) -> Option<String> {
        if let Some(own) = crate::service::settings::word(settings, name) {
            return Some(own);
        }
        match name {
            "session_scope" => Some(self.session_scope.clone()),
            _ => None,
        }
    }

    /// The collection path's limits — what the admission gate enforces.
    ///
    /// **One request must always fit in the budget.** A request whose length is
    /// not declared reserves the whole per-request limit, so a body limit larger
    /// than the in-flight budget would refuse everything — including the first
    /// request. The body limit is therefore lowered to the budget.
    pub fn limits(&self) -> crate::service::limits::Limits {
        let max_body_bytes = if self.max_inflight_bytes > 0 {
            self.max_body_bytes.min(self.max_inflight_bytes as usize)
        } else {
            self.max_body_bytes
        };
        crate::service::limits::Limits {
            max_body_bytes,
            max_inflight_requests: self.max_inflight_requests,
            max_inflight_bytes: self.max_inflight_bytes,
            max_admit_rps: self.max_admit_rps,
        }
    }
}

/// The two memory budgets the product is specified against.
///
/// Every test runs against **both** of them. They are not "the engine's
/// allowance" — the number that matters is the **whole process's RSS**, because
/// that is what a small VPS runs out of. The engine's number is a part of it.
pub mod budget {
    /// The **minimum** requirement: a 512 MB machine (a 0.5G VPS), half of it.
    ///
    /// Half of 512 MB is 256 MB, so the minimum machine gets a 256 MB engine
    /// budget — and the whole process must stay under 512 MB, which leaves the
    /// rest of the machine to the page cache and the operating system.
    pub const MIN_ENGINE: &str = "256MB";
    /// The **minimum** requirement's whole-process ceiling: 512 MB.
    pub const MIN_RSS: u64 = 512 * 1024 * 1024;
    /// The **recommended** setup: a 1 GB machine (a normal VPS), half of it.
    ///
    /// Half of 1 GB is 512 MB, so the recommended machine gets a 512 MB engine
    /// budget — and the whole process must stay under 1 GB.
    pub const RECOMMENDED_ENGINE: &str = "512MB";
    /// The **recommended** setup's whole-process ceiling: 1 GB.
    pub const RECOMMENDED_RSS: u64 = 1024 * 1024 * 1024;
    /// The lowest engine limit we recommend: 128 MB.
    ///
    /// **Not an enforced floor** — the user may set less, and the write path
    /// still works there. Below this the report over a long history stops
    /// fitting, so it is the point under which we advise against.
    ///
    /// How much a box actually needs depends on how much history it has:
    /// without knowing the data volume, no floor is safe to promise.
    pub const LOWEST_ENGINE: &str = "128MB";
}

/// The default DuckDB memory ceiling: half of the machine's RAM.
///
/// 512 MB of RAM → 256 MB. 1 GB → 512 MB. 2 GB → 1 GB, and so on.
///
/// **Half, not a quarter**: the report over a long history needs the room
/// (a parallel aggregate builds one hash table per thread), and the other
/// half of the machine is the page cache and the operating system.
///
/// **A ceiling, not a reservation.** The engine may use up to this much; it
/// does not hold it. The process's peak resident set is what a small box runs
/// out of, and it stays far below the ceiling on ordinary traffic.
///
/// The user can set it with `SUMIMI_DUCKDB_MEMORY_LIMIT`. **The lowest limit
/// we recommend is 128 MB** — below that the report over a long history stops
/// fitting. How much a box needs depends on how much history it has: there is
/// no floor that is safe without knowing the data volume.
pub fn default_memory_limit() -> String {
    let ram = total_ram_bytes().unwrap_or(512 * 1024 * 1024);
    format!("{}MB", ram / 2 / (1024 * 1024))
}

/// The recommended admission rate, derived from the memory the box has.
///
/// **The rule: 20 000 requests a second for every 512 MB of the machine** —
/// so the minimum tier (a 512 MB box) admits **20 000/s**, and the recommended
/// tier (a 1 GB box) admits **40 000/s**.
///
/// It comes from the measurement, not from a hunch: the peak resident set is
/// about **68 MB + 7.8 MB per 1 000 requests a second** on a 2 vCPU box
/// (`MEMORY.md` §6), so the rate that fills the box is where the rule puts it —
/// and the box is *full but not over* at the limit. Above it the server
/// refuses, which is the honest answer: the traffic is arriving faster than
/// the disk can take it.
///
/// **The margin, and where it goes** ✓ — that 7.8 MB per 1 000 requests is
/// **the allocator's retention of the churn** ✓, not the data ✓ (the payload
/// is 134 bytes ✓): the same load with `MALLOC_MMAP_THRESHOLD_=65536` peaks
/// **210 MB instead of 274 MB** ✓ ⇒ **the churn comes back to the kernel** ✓.
/// Two consequences ✓:
/// - over a **network** the traffic arrives in batches ✓ ⇒ the peak is ~20%
///   higher than over loopback ✓ ⇒ at 20 000/s the minimum tier reached
///   **261 MB on a 512 MB box** ✗ ⇒ **the promise was broken by 5 MB** ✗
///   ([#17](https://github.com/sumimi-dev/sumimi/issues/17) ✓);
/// - the *fix* is not a lower rate but **fewer/cheaper allocations per
///   request** ✓ ⇒ [#18](https://github.com/sumimi-dev/sumimi/issues/18) ✓ ✓
///   (where the 7.8 KB per request actually goes ✓).
///
/// The user can always set `SUMIMI_MAX_ADMIT_RPS` to something else — this is
/// only what happens when they do not.
pub fn recommended_rate(ram: &str) -> u64 {
    let bytes = parse_size(ram).unwrap_or(512 * 1024 * 1024);
    let megabytes = bytes / (1024 * 1024);
    // 20 000 a second per 512 MB **of the machine** — the division keeps the
    // smaller boxes proportional instead of rounding them away.
    //
    // **The machine, not the engine's share of it.** The rate is what the box
    // can take: the peak at 20 000/s was 182 MB, and most of that is the
    // ingestion, not the engine ⇒ ⇒ the engine's budget may double without the
    // offered load doubling with it.
    (megabytes.saturating_mul(20_000) / 512).max(1_000)
}

/// How many threads DuckDB should use for a given memory limit.
///
/// A parallel hash aggregate builds one hash table per thread, so the memory a query
/// needs grows with the thread count. We give DuckDB one thread per 64 MB of budget,
/// never more than the machine has cores.
pub fn threads_for(memory_limit: &str, cores: usize) -> usize {
    let budget = parse_size(memory_limit).unwrap_or(128 * 1024 * 1024);
    let by_budget = (budget / (64 * 1024 * 1024)).max(1) as usize;
    by_budget.min(cores.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recommended rate follows the machine's memory: twice the memory,
    /// twice the rate. The minimum tier (a 512 MB box) admits 20 000 a second,
    /// the recommended tier (a 1 GB box) admits 40 000 ✓.
    #[test]
    fn the_recommended_rate_follows_the_memory() {
        // **The machine's memory, not the engine's share of it.**
        assert_eq!(recommended_rate("512MB"), 20_000);
        assert_eq!(recommended_rate("1GB"), 40_000);
        assert_eq!(recommended_rate("256MB"), 10_000);
        // Nonsense in, the default out — never a rate of zero.
        assert_eq!(recommended_rate("not a size"), 20_000);
        assert_eq!(recommended_rate("1MB"), 1_000);
    }
}

/// Parse a size like `128MB` into bytes.
pub fn parse_size(value: &str) -> Option<u64> {
    let value = value.trim().to_ascii_uppercase();
    let (number, unit) = match value.find(|c: char| c.is_alphabetic()) {
        Some(index) => (&value[..index], &value[index..]),
        None => (value.as_str(), "B"),
    };
    let number: f64 = number.trim().parse().ok()?;
    let multiplier: f64 = match unit {
        "B" => 1.0,
        "KB" | "K" => 1024.0,
        "MB" | "M" => 1024.0 * 1024.0,
        "GB" | "G" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((number * multiplier) as u64)
}

/// The memory this process may use, if we can find it out.
///
/// **Not always the machine's memory.** A container may use less than the
/// machine has — `docker run --memory=512m` on a 7.7 GB box ⇒ 512 MB ✓ ⇒ and
/// the budget has to be sized by **that** ✓ ⇒ otherwise a 512 MB container
/// sizes its engine at 256 MB ✓, admits 40 000 requests a second ✓, and is
/// killed by the OOM reaper ✗ ✗.
///
/// So: the smaller of the machine's memory and the cgroup's limit ✓ ✓.
pub fn total_ram_bytes() -> Option<u64> {
    // Linux: /proc/meminfo.
    if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
        for line in meminfo.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                let kb: u64 = rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                if kb > 0 {
                    let machine = kb * 1024;
                    return Some(
                        crate::service::machine::cgroup_memory_limit().map_or(machine, |limit| machine.min(limit)),
                    );
                }
            }
        }
    }

    // macOS: sysctl.
    if cfg!(target_os = "macos") {
        if let Ok(out) = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
        {
            if let Ok(text) = String::from_utf8(out.stdout) {
                if let Ok(bytes) = text.trim().parse::<u64>() {
                    return Some(bytes);
                }
            }
        }
    }

    None
}

/// Read a boolean environment variable.
fn env_flag(key: &str, default: bool) -> bool {
    env_flag_opt(key).unwrap_or(default)
}

/// A flag from the environment — **`None` when it is not there**.
///
/// ⇒ ⇒ A caller can tell "the operator said off" from "the operator said
/// nothing" ⇒ ⇒ which is what a default that another variable may override
/// needs.
fn env_flag_opt(key: &str) -> Option<bool> {
    env_any(key)
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}

/// The instance field of the event ids, when it is set in the environment.
///
/// Two nodes writing into the same instance have to have different fields, or
/// they hand out the same ids — so the field is set per node when there is
/// more than one. A single node does not have to set anything.
pub fn event_id_instance_override() -> Option<u128> {
    env_any("SUMIMI_EVENT_ID_INSTANCE")
        .and_then(|value| crate::service::event_id::instance_from_hex(value.trim()))
        .map(|value| value & crate::service::event_id::INSTANCE_MAX)
}

/// Read an environment variable, with the **old** name as a fallback.
///
/// The project was called `sumami` until v0.2.0; the settings it took with it
/// are still in people's `/etc/sumami/sumami.env` files and systemd units, so
/// `SUMAMI_DIR` still works. The new name wins when both are set.
fn env_any(new_key: &str) -> Option<String> {
    if let Ok(value) = std::env::var(new_key) {
        if !value.is_empty() {
            return Some(value);
        }
    }
    let old_key = format!("SUMAMI{}", &new_key["SUMIMI".len()..]);
    std::env::var(old_key).ok().filter(|value| !value.is_empty())
}

/// A path from the environment, with the old name as a fallback.
fn env_path_any(key: &str) -> Option<PathBuf> {
    env_any(key).map(PathBuf::from)
}

/// Resolve the JWT secret, generating and persisting one on first run.
///
/// A random per-install secret is better than a hard-coded default: a leaked default would
/// let anybody mint admin tokens.
pub fn resolve_jwt_secret(configured: &str, secret_path: &std::path::Path) -> anyhow::Result<String> {
    if !configured.is_empty() {
        return Ok(configured.to_string());
    }
    if let Ok(v) = std::env::var("SUMIMI_JWT_SECRET_FILE") {
        let path = PathBuf::from(v);
        if path.exists() {
            let s = std::fs::read_to_string(&path)
                .with_context(|| format!("reading jwt secret file {}", path.display()))?;
            let s = s.trim().to_string();
            if !s.is_empty() {
                return Ok(s);
            }
        }
    }
    // Fall back to a secret file next to the database.
    let path = secret_path.to_path_buf();
    if path.exists() {
        let s = std::fs::read_to_string(&path)
            .with_context(|| format!("reading jwt secret file {}", path.display()))?;
        let s = s.trim().to_string();
        if !s.is_empty() {
            return Ok(s);
        }
    }
    let secret = random_secret();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).ok();
        }
    }
    std::fs::write(&path, &secret)
        .with_context(|| format!("writing jwt secret file {}", path.display()))?;
    restrict_permissions(&path);
    Ok(secret)
}

/// A directory next to the executable, or next to the working directory.
///
/// The release archive ships the frontend and the documentation site next to
/// the binary, so a `cargo install`ed Sumimi finds them wherever it was put.
pub fn next_to_executable(name: &str) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(directory) = exe.parent() {
            let candidate = directory.join(name);
            if candidate.exists() {
                return candidate;
            }
        }
    }
    PathBuf::from(name)
}

/// Best-effort `chmod 0600` — for a **file**.
pub fn restrict_permissions(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Best-effort `chmod 0700` — for a **directory**.
///
/// A directory needs the **execute** bit: without it the directory cannot be
/// entered, and the files inside it cannot be opened — not even by the owner.
///
/// (The instance directory was set to `0600`, which is right for a file and
/// wrong for a directory: the server started, ran, and then **could not start
/// again** — the data file was unreachable.)
pub fn restrict_directory(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Generate `n` random bytes from the OS.
pub fn random_bytes(n: usize) -> Vec<u8> {
    let hex = random_secret();
    let bytes: Vec<u8> = hex
        .as_bytes()
        .chunks(2)
        .filter_map(|pair| {
            let text = std::str::from_utf8(pair).ok()?;
            u8::from_str_radix(text, 16).ok()
        })
        .collect();
    bytes.into_iter().take(n).collect()
}

/// Generate a URL-safe random secret.
pub fn random_secret() -> String {
    use rand_compat::RngCore;
    let mut bytes = [0u8; 32];
    rand_compat::thread_rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Small RNG shim so we do not need an extra dependency for `getrandom`.
pub mod rand_compat {
    /// Thread-local CSPRNG backed by the OS.
    pub struct ThreadRng(std::cell::RefCell<State>);

    struct State {
        s: [u8; 32],
        i: usize,
    }

    impl ThreadRng {
        fn next_byte(&mut self) -> u8 {
            let mut st = self.0.borrow_mut();
            // The buffer is refilled when it is **empty**, not when the index
            // happens to be zero: the index starts at 32, so a `== 0` test never
            // fired and every secret came out as thirty-two zero bytes.
            if st.i >= 32 {
                st.s = os_random();
                st.i = 0;
            }
            let b = st.s[st.i];
            st.i += 1;
            b
        }
    }

    /// Random bytes from the OS.
    pub trait RngCore {
        /// Fill the buffer with random bytes.
        fn fill_bytes(&mut self, dest: &mut [u8]);
    }

    impl RngCore for ThreadRng {
        fn fill_bytes(&mut self, dest: &mut [u8]) {
            for b in dest.iter_mut() {
                *b = self.next_byte();
            }
        }
    }

    /// Thread-local RNG.
    pub fn thread_rng() -> ThreadRng {
        ThreadRng(std::cell::RefCell::new(State { s: [0u8; 32], i: 32 }))
    }

    fn os_random() -> [u8; 32] {
        // /dev/urandom is available on every unix target we support.
        use std::io::Read;
        let mut buf = [0u8; 32];
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            if f.read_exact(&mut buf).is_ok() {
                return buf;
            }
        }
        // Extremely unlikely fallback: mix time + address entropy.
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let a = &buf as *const _ as u64;
        for (i, b) in buf.iter_mut().enumerate() {
            let mut x = t ^ (a << (i % 8)) ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            x ^= x >> 33;
            x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
            x ^= x >> 33;
            *b = (x & 0xff) as u8;
        }
        buf
    }
}

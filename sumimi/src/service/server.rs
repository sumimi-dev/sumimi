//! The server entry point: argument parsing and startup.
//!
//! Lives in the library so that the combined `sumimi` binary can offer the same
//! `serve` / `admin` / `config` commands as the standalone `sumimi-server`.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

use crate::service::api::{self, AppState};
use crate::service::auth;
use crate::service::config;
use crate::service::config::Config;
use crate::service::pool::Db;
use crate::service::storage::Storage;
use crate::service::writer::Writer;

/// The Sumimi analytics service.
#[derive(Debug, Parser)]
#[command(name = "sumimi-server", version, about = "Sumimi analytics service")]
pub struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run the HTTP server.
    Serve(ServeArgs),
    /// Create or update the admin user, then exit.
    Admin(AdminArgs),
    /// Print the resolved configuration, then exit.
    Config(ConfigArgs),
}

/// The flags of the `config` command — the same ones `serve` takes, so the
/// printed configuration is the one that would be used.
#[derive(Debug, clap::Args)]
pub struct ConfigArgs {
    /// Address to bind to.
    #[arg(long, env = "SUMIMI_HOST")]
    host: Option<String>,
    /// Port to bind to.
    #[arg(long, env = "SUMIMI_PORT")]
    port: Option<u16>,
    /// Secret used to sign tokens (generated and stored on first run when omitted).
    #[arg(long, env = "SUMIMI_JWT_SECRET")]
    jwt_secret: Option<String>,
    /// Default retention window in days (0 = keep forever).
    #[arg(long, env = "SUMIMI_RETENTION_DAYS")]
    retention_days: Option<i32>,
    /// Header carrying the region code (e.g. `CF-IPCountry`).
    #[arg(long, env = "SUMIMI_REGION_HEADER")]
    region_header: Option<String>,
    /// Directory holding the documentation site.
    #[arg(long, env = "SUMIMI_DOCS_DIR")]
    docs_dir: Option<std::path::PathBuf>,
    /// The instance directory.
    #[arg(long, env = "SUMIMI_DIR", default_value = "sumimi")]
    dir: std::path::PathBuf,
    /// The data file, when it should not be the default one.
    #[arg(long, env = "SUMIMI_DB")]
    db: Option<std::path::PathBuf>,
    /// The data engine: `duckdb` (the default), `sqlite`, `postgres` or `clickhouse`.
    #[arg(long, env = "SUMIMI_BACKEND", default_value = "duckdb")]
    backend: String,
}

#[derive(Debug, clap::Args)]
pub struct ServeArgs {
    /// The instance directory: everything the instance owns lives inside it.
    #[arg(long, env = "SUMIMI_DIR", default_value = "sumimi")]
    dir: std::path::PathBuf,
    /// The data file, when it should not be the default one inside the instance
    /// directory — for keeping the events on a bigger disk than the rest.
    #[arg(long, env = "SUMIMI_DB")]
    db: Option<std::path::PathBuf>,
    /// The data engine: `duckdb` (the default), `sqlite` or `postgres`.
    ///
    /// All three store the same tables and answer the same reports; they differ in
    /// everything else. DuckDB is a column store: it stores the events in far fewer
    /// bytes and aggregates them faster. SQLite is a row store in a single ordinary
    /// file: it takes more space and is slower on the heavy aggregations, but it
    /// allows many readers next to one writer and it is what most other tools
    /// already know how to open.
    ///
    /// PostgreSQL is the **shared** one: several instances write to the same
    /// database, so it is the natural choice for a team that already runs one.
    /// Where it is comes from `SUMIMI_POSTGRES_URL`.
    ///
    /// The trade has four axes, and they were measured on the same machine: the
    /// same three-year history (6.2 million page views) seeded into both, and the
    /// same load for the ingestion.
    ///
    /// | | DuckDB | SQLite |
    /// | --- | ---: | ---: |
    /// | the peak memory under load | 214 MB | **33 MB** |
    /// | the data on disk (3 years) | **372 MB** | 3 086 MB |
    /// | the summary of the last year | **145 ms** | 17 452 ms |
    /// | the summary of the last three years | **186 ms** | 24 162 ms |
    /// | the memory a 3-year summary needs | 322 MB | **54 MB** |
    ///
    /// So DuckDB wins the disk and the latency and **loses the memory**: its
    /// ingestion is the peak, and a long aggregate grows with the range. The
    /// engine's own `memory_limit` has to fit both — the traffic and the reports.
    /// SQLite wins the memory and the concurrent readers.
    #[arg(long, env = "SUMIMI_BACKEND", default_value = "duckdb")]
    backend: String,
    /// Address to bind to.
    #[arg(long, env = "SUMIMI_HOST")]
    host: Option<String>,
    /// Port to bind to.
    #[arg(long, env = "SUMIMI_PORT")]
    port: Option<u16>,
    /// Secret used to sign tokens (generated and stored on first run when omitted).
    #[arg(long, env = "SUMIMI_JWT_SECRET")]
    jwt_secret: Option<String>,
    /// Default retention window in days (0 = keep forever).
    #[arg(long, env = "SUMIMI_RETENTION_DAYS")]
    retention_days: Option<i32>,
    /// Header carrying the region code (e.g. `CF-IPCountry`).
    #[arg(long, env = "SUMIMI_REGION_HEADER")]
    region_header: Option<String>,
    /// Directory holding the frontend files.
    #[arg(long, env = "SUMIMI_JS_DIR")]
    js_dir: Option<std::path::PathBuf>,
    /// Directory holding the documentation site.
    #[arg(long, env = "SUMIMI_DOCS_DIR")]
    docs_dir: Option<std::path::PathBuf>,
    /// Serve HTTPS with an automatically issued (and renewed) certificate.
    #[arg(long = "ssl", alias = "ssl-domain", env = "SUMIMI_SSL_DOMAIN")]
    ssl_domain: Option<String>,
    /// Contact address registered with the ACME provider (Let's Encrypt).
    #[arg(long, env = "SUMIMI_SSL_EMAIL")]
    ssl_email: Option<String>,
    /// Directory where the ACME account and certificates are cached.
    #[arg(long, env = "SUMIMI_SSL_CACHE_DIR")]
    ssl_cache_dir: Option<std::path::PathBuf>,
    /// Port used for HTTPS.
    #[arg(long, env = "SUMIMI_SSL_PORT", default_value_t = 443)]
    ssl_port: u16,
}

#[derive(Debug, clap::Args)]
pub struct AdminArgs {
    /// Admin username.
    #[arg(long, env = "SUMIMI_ADMIN_USER", default_value = "admin")]
    username: String,
    /// Admin password (generated and printed when omitted).
    #[arg(long, env = "SUMIMI_ADMIN_PASSWORD")]
    password: Option<String>,
    /// The instance directory.
    #[arg(long, env = "SUMIMI_DIR", default_value = "sumimi")]
    dir: std::path::PathBuf,
    /// The data file, when it should not be the default one.
    #[arg(long, env = "SUMIMI_DB")]
    db: Option<std::path::PathBuf>,
    /// The data engine: `duckdb` (the default), `sqlite`, `postgres` or `clickhouse`.
    #[arg(long, env = "SUMIMI_BACKEND", default_value = "duckdb")]
    backend: String,
}

/// Parse the command line and run the server.
pub async fn run() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,sumimi=debug")),
        )
        .with_target(false)
        .init();

    let cli = Cli::parse();

    match cli.command {
        Command::Serve(args) => serve(args).await,
        Command::Admin(args) => admin(args),
        Command::Config(args) => {
            let config = Config::from_env_and_flags(
                crate::service::config::Paths::new(
                    Some(args.dir),
                    args.db,
                    &args.backend,
                ),
                args.host,
                args.port,
                args.jwt_secret,
                args.retention_days,
                args.region_header,
                args.docs_dir,
            )?;
            println!("{config:#?}");
            Ok(())
        }
    }
}

/// The instance's own website — **the dashboard, watched by the dashboard.**
///
/// **It is made once** ⇒ ⇒ (the id is kept in the instance's settings ⇒ ⇒)
/// and it is the site the panel collects its own visits for ⇒ ⇒ ⇒ — so the
/// instance knows who looked at it, with the same numbers as any other site
/// ⇒ ⇒ ⇒.
fn ensure_self_site(
    storage: &dyn crate::service::storage::Storage,
    instance: &dyn crate::service::instance::Instance,
    org_id: &str,
) -> anyhow::Result<String> {
    const KEY: &str = "self_site";
    if let Some(id) = instance.setting(KEY)? {
        if !id.is_empty() {
            return Ok(id);
        }
    }
    let website = storage.create_website(crate::service::db::SELF_SITE_NAME, None, 0, None, org_id)?;
    instance.set_website_org(&website.id, org_id)?;
    instance.set_setting(KEY, &website.id)?;
    Ok(website.id)
}

/// **Make sure there is an admin account to log in with**.
///
/// The accounts live in the instance store, not in the analytics file ⇒ ⇒ and
/// the instance's org is owned by the admin ⇒ ⇒ so the account has to be
/// there before the org is made.
pub fn ensure_admin(
    instance: &dyn crate::service::instance::Instance,
    config: &Config,
) -> anyhow::Result<()> {
    let has_admin = instance.account(&config.admin_user)?.is_some();
    if !has_admin {
        let password = config
            .admin_password
            .clone()
            .unwrap_or_else(config::random_secret);
        let generated = config.admin_password.is_none();
        instance.set_password(&config.admin_user, &auth::hash_password(&password)?)?;
        println!("[sumimi] created the admin user '{}'", config.admin_user);
        if generated {
            println!("[sumimi] password: {password}");
            println!("[sumimi] store it now — it is not shown again");
        }
    }
    Ok(())
}

/// **The instance's own org** — the tenant the instance's accounts live in.
///
/// **One org is made for the instance** ⇒ ⇒ (the admin is its owner ⇒ ⇒ —
/// and every website that has no org yet is put in it ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
///
/// **The websites that have no org are the ones from before the orgs
/// existed** ⇒ ⇒ ⇒ — they belong to the instance's org ⇒ ⇒ ⇒ ⇒ ⇒.
pub fn ensure_default_org(
    storage: &dyn crate::service::storage::Storage,
    instance: &dyn crate::service::instance::Instance,
    admin: &str,
) -> anyhow::Result<String> {
    let org = default_org(instance, admin)?;

    // **The websites that have no org belong to it** — the ones that were
    // there before the orgs existed.
    for website in storage.websites()? {
        if instance.website_org(&website.id)?.is_none() {
            instance.set_website_org(&website.id, &org)?;
            // **And the data plane learns it** ⇒ ⇒ the site's files move into
            // the org's folder.
            storage.set_website_org(&website.id, &org)?;
        }
    }
    Ok(org)
}

/// **The instance's own org** — made once, and the admin owns it.
///
/// **It does not need the data plane** ⇒ ⇒ so it can be made *before* the
/// data plane opens ⇒ ⇒ and a site with no org yet knows where it goes ⇒ ⇒.
pub fn default_org(
    instance: &dyn crate::service::instance::Instance,
    admin: &str,
) -> anyhow::Result<String> {
    let org = match instance.teams()?.into_iter().next() {
        Some(org) => org,
        None => {
            let org = instance.create_team(admin)?;
            println!("[sumimi] created the org '{}'", org.name);
            org
        }
    };

    // **The admin owns it** — the instance's accounts are its members.
    let members = instance.members(&org.id)?;
    if !members.iter().any(|member| member.username == admin) {
        instance.add_member(&org.id, admin, crate::service::instance::TEAM_OWNER)?;
    }
    Ok(org.id)
}

/// Open the storage backend the configuration asks for.
///
/// The build has DuckDB, SQLite and PostgreSQL. They store the same tables and
/// answer the same reports — the numbers are the same on all three.
fn open_storage(
    config: &Config,
    backend: &str,
    orgs: &crate::service::db::Orgs,
) -> Result<Arc<dyn Storage>> {
    let storage: Arc<dyn Storage> = match backend.to_ascii_lowercase().as_str() {
        "duckdb" => {
            let db = Db::open_with(
                &config.paths.data,
                &config.duckdb_memory_limit,
                &config.duckdb_flush_threshold,
                &config.duckdb_temp_limit,
                config.duckdb_threads,
                orgs,
            )?;
            // **The cold tier in a bucket** — the reports read the shards
            // there instead of the ones beside the file. The credentials are
            // the backup's own (`backup.json`).
            match config.cold_source {
                crate::service::config::ColdSource::Local => {}
                crate::service::config::ColdSource::Remote => {
                    match crate::service::backup::Target::load(&config.paths.dir)? {
                        Some(target) => {
                            db.set_remote(Some(target.remote())).map_err(|error| {
                                anyhow::anyhow!(
                                    "the cold tier is set to be read from the bucket, but the \
                                     bucket could not be opened: {error}"
                                )
                            })?;
                            tracing::info!("the cold tier is read from the bucket");
                        }
                        None => anyhow::bail!(
                            "the cold tier is set to be read from the bucket, but there is no \
                             backup.json beside the instance"
                        ),
                    }
                }
                crate::service::config::ColdSource::Url => {
                    let url = config.cold_url.clone().ok_or_else(|| {
                        anyhow::anyhow!(
                            "the cold tier is set to be read from an address, but \
                             SUMIMI_COLD_URL is not set"
                        )
                    })?;
                    db.set_remote(Some(crate::service::cold::Remote::at(url.clone())))?;
                    tracing::info!("the cold tier is read from {url}");
                }
            }
            Arc::new(db)
        }
        "sqlite" => Arc::new(crate::service::sqlite::SqliteBackend::open(&config.paths.data)?),
        "postgres" => {
            // **Where the database is** — the engine is chosen with
            // `SUMIMI_BACKEND`, this says which database.
            let url = config.postgres_url.clone().ok_or_else(|| {
                anyhow::anyhow!(
                    "the backend is postgres, but there is no database to use \
                     (set SUMIMI_POSTGRES_URL)"
                )
            })?;
            Arc::new(crate::service::postgres::PostgresBackend::connect(&url)?)
        }
        "clickhouse" => {
            // **The same shape** — the engine is chosen with `SUMIMI_BACKEND`,
            // this says which server.
            let url = config.clickhouse_url.clone().ok_or_else(|| {
                anyhow::anyhow!(
                    "the backend is clickhouse, but there is no server to use \
                     (set SUMIMI_CLICKHOUSE_URL)"
                )
            })?;
            Arc::new(crate::service::clickhouse::ClickHouseBackend::connect(
                &url,
                &config.clickhouse_database,
                &config.paths.dir,
                config.clickhouse_user.as_deref(),
                config.clickhouse_password.as_deref(),
            )?)
        }
        other => anyhow::bail!("unknown backend '{other}' (duckdb, sqlite, postgres, clickhouse)"),
    };
    Ok(storage)
}

/// Open the instance store — the accounts, the log, the cache and the rest.
///
/// It lives in its own small file next to the data, so the accounts survive an
/// analytics rebuild and can be backed up in a second.
fn open_instance(config: &Config) -> Result<Arc<dyn crate::service::instance::Instance>> {
    let instance: Arc<dyn crate::service::instance::Instance> =
        Arc::new(crate::service::instance::SqliteInstance::open(&config.paths.instance)?);
    Ok(instance)
}

/// Build the configuration from the serve arguments.
fn config_from(args: &ServeArgs) -> Result<Config> {
    let paths = crate::service::config::Paths::new(
        Some(args.dir.clone()),
        args.db.clone(),
        &args.backend,
    );
    let config = Config::from_env_and_flags(
        paths,
        args.host.clone(),
        args.port,
        args.jwt_secret.clone(),
        args.retention_days,
        args.region_header.clone(),
        args.docs_dir.clone(),
    )?;
    Ok(config)
}

/// Create (or update) the admin user.
fn admin(args: AdminArgs) -> Result<()> {
    let config = Config::from_env_and_flags(
        crate::service::config::Paths::new(
            Some(args.dir.clone()),
            args.db.clone(),
            &args.backend,
        ),
        None,
        None,
        None,
        None,
        None,
        None,
    )?;

    config.paths.prepare()?;
    let instance = open_instance(&config)?;
    let password = args
        .password
        .clone()
        .or_else(|| config.admin_password.clone())
        .unwrap_or_else(config::random_secret);
    let generated = args.password.is_none() && config.admin_password.is_none();

    instance.set_password(&args.username, &auth::hash_password(&password)?)?;

    println!("admin user '{}' ready", args.username);
    if generated {
        println!("password: {password}");
        println!("(store it now — it is not shown again)");
    }

    Ok(())
}


/// Run the HTTP server with the default (DuckDB) backend.
pub async fn serve(args: ServeArgs) -> Result<()> {
    let mut config = config_from(&args)?;
    if let Some(js_dir) = args.js_dir.clone() {
        config.js_dir = js_dir;
    }
    if let Some(domain) = args.ssl_domain.clone() {
        config.ssl_domain = Some(domain);
    }
    if let Some(email) = args.ssl_email.clone() {
        config.ssl_email = Some(email);
    }
    if let Some(dir) = args.ssl_cache_dir.clone() {
        config.ssl_cache_dir = dir;
    }
    config.ssl_port = args.ssl_port;

    config.paths.prepare()?;
    // **The control plane comes first** — it says which org owns which site
    // ⇒ ⇒ and the data plane needs that to know where the files are ⇒ ⇒.
    let instance = open_instance(&config)?;
    // **The admin account comes first** — the instance's org is owned by the
    // admin ⇒ ⇒ so the account has to be there before the org is made.
    ensure_admin(instance.as_ref(), &config)?;
    // **The instance's own org** — made before the data plane opens, so a
    // site with no org yet knows where it goes.
    let default_org = default_org(instance.as_ref(), &config.admin_user)?;
    // **The watched servers with no org get one** ⇒ ⇒ — the ones from before
    // the orgs existed ⇒ ⇒ — and the checks land in its folder ⇒ ⇒ ⇒.
    for target in instance.uptime_targets()? {
        if target.org_id.is_empty() {
            let mut target = target;
            target.org_id = default_org.clone();
            instance.add_uptime_target(&target)?;
        }
    }
    // **The org map** — the control plane's answer, and the authority.
    let orgs = crate::service::db::Orgs {
        default: default_org.clone(),
        // **The instance's own site** ⇒ ⇒ — the data plane merges its data
        // into the layout by itself ⇒ ⇒ (see
        // [`crate::service::db::merge_special_site`]) ⇒ ⇒.
        self_site: instance
            .setting("self_site")?
            .filter(|id| !id.is_empty()),
        sites: instance
            .website_orgs()?
            .into_iter()
            .collect::<std::collections::HashMap<_, _>>(),
        // **The watched servers have orgs too** ⇒ ⇒ — the checks live in the
        // org's folder ⇒ ⇒ ⇒.
        targets: instance
            .uptime_target_orgs()?
            .into_iter()
            // **A target with no org of its own is the instance's** ⇒ ⇒ —
            // the ones from before the orgs existed ⇒ ⇒ ⇒.
            .map(|(target, org)| {
                let org = if org.is_empty() {
                    default_org.clone()
                } else {
                    org
                };
                (target, org)
            })
            .collect::<std::collections::HashMap<_, _>>(),
    };
    let storage = open_storage(&config, &args.backend, &orgs)?;

    // **The instance watches itself** ⇒ ⇒ ⇒ (the dashboard is a website of
    // the instance ⇒ ⇒ ⇒ — the panel collects its own visits ⇒ ⇒ ⇒, so the
    // instance knows who looked at it ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    ensure_self_site(storage.as_ref(), instance.as_ref(), &default_org)?;

    // The geolocation database, if the site owner downloaded one.
    //
    // The environment variable wins (it points at a file whatever its name);
    // then the city database in the instance directory; then the region one.
    // **No database is not an error**: the region comes from the header then.
    let geo = crate::service::geo::from_env()
        .or_else(|| crate::service::geo::open_if_present(&config.paths.geoip))
        .or_else(|| crate::service::geo::open_if_present(&config.paths.geoip_region))
        .map(|resolver| Arc::new(resolver) as Arc<dyn crate::service::geo::Resolver>);

    serve_with_geo(Arc::new(config), storage, instance, geo).await
}

/// Run the HTTP server with a given storage backend.
///
/// The open-source build only has DuckDB; the private `sumimi-pro` build passes a
/// SQLite or PostgreSQL backend here.
pub async fn serve_with(
    config: Arc<Config>,
    storage: Arc<dyn Storage>,
    instance: Arc<dyn crate::service::instance::Instance>,
) -> Result<()> {
    serve_with_geo(config, storage, instance, None).await
}

/// Serve, with a geolocation resolver.
///
/// The open-source build has none: it uses the region header a proxy sends.
/// The private edition passes one — a MaxMind database, read in memory.
pub async fn serve_with_geo(
    config: Arc<Config>,
    storage: Arc<dyn Storage>,
    instance: Arc<dyn crate::service::instance::Instance>,
    geo: Option<Arc<dyn crate::service::geo::Resolver>>,
) -> Result<()> {
    let jwt_secret = config::resolve_jwt_secret(&config.jwt_secret, &config.paths.secret)?;
    let jwt_secret = Arc::new(jwt_secret);

    // The instance directory holds the accounts and the events: nobody else reads it.
    // (A **directory** — 0700, not 0600: without the execute bit nobody could
    // open the files inside it, and the server could not start a second time.)
    config::restrict_directory(&config.paths.dir);

    // Make sure there is always an admin account to log in with. The accounts live
    // in the instance store, not in the analytics file.
    ensure_admin(instance.as_ref(), &config)?;

    // **The instance's org** — the tenant the accounts live in. It is made
    // once, the admin owns it, and the websites that have no org yet (the
    // ones from before the orgs existed) are put in it.
    ensure_default_org(storage.as_ref(), instance.as_ref(), &config.admin_user)?;

    // **The orgs are the control plane's business** ⇒ ⇒ and the data plane
    // keeps a copy of the ownership ⇒ ⇒ so the copy is refreshed from the
    // authority here ⇒ ⇒ and a site whose org is not where its files are
    // moves them ⇒ ⇒ ⇒.
    for (site, org) in instance.website_orgs()? {
        storage.set_website_org(&site, &org)?;
    }

    // **The write path's strategy** — the streaming one by default; the
    // batched one (one bucket per site) is the comparison.
    let interval = std::time::Duration::from_secs(config.flush_interval_secs);
    let strategy: std::sync::Arc<dyn crate::service::writer::Strategy> =
        match config.write_strategy.as_str() {
            "batched" => std::sync::Arc::new(crate::service::writer::batched::Batched::new(
                config.max_queue,
                config.max_batch,
                interval,
            )),
            _ => std::sync::Arc::new(crate::service::writer::streaming::Streaming::new(
                config.max_queue,
                config.max_batch,
                interval,
            )),
        };
    let (writer, _writer_handle) = Writer::spawn_with_strategy(
        storage.clone(),
        strategy,
        config.max_batch,
    );

    let state = AppState::new(
        storage,
        instance.clone(),
        writer.clone(),
        config.clone(),
        jwt_secret,
    );

    // **The instance's own switch defaults**, if the dashboard has changed
    // them: the environment is where they start, and what the dashboard set
    // is what the collection path reads.
    if let Some(stored) = instance.setting("switches").ok().flatten() {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&stored) {
            if let Some(map) = value.as_object() {
                if let Ok(mut current) = state.switch_defaults.write() {
                    *current = map.clone();
                }
            }
        }
    }

    // **The instance watches itself** — a sample a minute, with the health of
    // the box the data is on.
    crate::service::status::spawn(state.clone(), config.paths.data.clone());

    // The geolocation resolver, when the edition has one.
    let state = match geo {
        Some(resolver) => state.with_geo(resolver),
        None => state,
    };

    let app = api::router(state.clone());

    let addr: SocketAddr = format!("{}:{}", config.host, config.port)
        .parse()
        .context("invalid bind address")?;

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("binding {addr}"))?;

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        dir = %config.paths.dir.display(),
        "sumimi is listening on http://{addr}"
    );
    println!(
        "[sumimi] listening on http://{addr} (instance: {})",
        config.paths.dir.display()
    );

    // **The secret is replaced on its schedule** (mneme#196) — a background
    // task that wakes up now and then and swaps the key when the period is
    // over. It is off by default: the key stays, and a visitor's id is the
    // same across days.
    {
        let rotation = config
            .session_key
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .rotation();
        if rotation.days().is_some() {
            let key = config.session_key.clone();
            tokio::spawn(async move {
                let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
                loop {
                    ticker.tick().await;
                    let now = chrono::Utc::now().timestamp();
                    let mut key = key.write().unwrap_or_else(|e| e.into_inner());
                    if key.rotate_if_due(now) {
                        tracing::info!("the session key was replaced — the visitor ids change with it");
                    }
                }
            });
        }
    }

    // **The cold tier.** Every hour the days that are due become shards, and
    // the hot rows of those days go — but only after the shard has been read
    // back.
    //
    // ⇒ ⇒ It is a background job, not a command: the operator does not have
    // to remember to run it, and the data does not wait for them.
    if config.cold_interval_secs > 0 {
        let state = state.clone();
        let interval = std::time::Duration::from_secs(config.cold_interval_secs);
        let grace_days = config.cold_grace_days;
        let config_retention_days = config.retention_days;
        tokio::spawn(async move {
            // **The tick is the interval the operator asked for** ⇒ ⇒ — the
            // seal writes files and deletes rows ⇒ ⇒ ⇒ — and it counts what
            // is due every time ⇒ ⇒ ⇒ (so a tick that comes too often is
            // work that is thrown away) ⇒ ⇒ ⇒.
            let tick = interval;
            let mut ticker = tokio::time::interval(tick);
            loop {
                ticker.tick().await;
                let storage = state.storage.clone();
                // The seal writes files and deletes rows — it is a blocking
                // job, so it does not sit on the runtime's threads.
                let sealed = tokio::task::spawn_blocking(move || {
                    storage.seal_cold(grace_days)
                })
                .await;
                match sealed {
                    Ok(Ok(sealed)) => {
                        tracing::info!(
                            shards = sealed.shards.len(),
                            rows = sealed.rows,
                            "the cold tier took the old rows into shards"
                        );
                        // **The backup, and only then the delete.** The hot
                        // rows of a day go **after** its shard has been
                        // uploaded and read back — a shard that is not in the
                        // bucket is not a backup.
                        if let Err(error) = back_up(&state, &sealed).await {
                            tracing::warn!(%error, "the backup did not finish — the hot rows stay");
                            continue;
                        }
                        // **Now the hot rows go — and the shards become
                        // visible.** Both in one lock: a report never sees
                        // the day twice (once in the shard, once in the hot
                        // tier) and never misses it.
                        let storage = state.storage.clone();
                        let shards = sealed.shards.clone();
                        let retention = config_retention_days;
                        let deleted = tokio::task::spawn_blocking(move || {
                            storage.finish_cold(&shards)?;
                            // **The retention rides along with the export.**
                            // Every export is a chance to delete what is out
                            // of the window ⇒ ⇒ ⇒ (no timer of its own ⇒ ⇒ ⇒
                            // and the delete happens where the work happens
                            // anyway ✓).
                            let (events, revenue) = storage.prune(None, retention)?;
                            Ok::<(u64, u64), anyhow::Error>((events, revenue))
                        })
                        .await;
                        match deleted {
                            Ok(Ok((events, revenue))) => {
                                if events > 0 || revenue > 0 {
                                    tracing::info!(
                                        events,
                                        revenue,
                                        "the data out of the retention window is gone"
                                    );
                                }
                            }
                            Ok(Err(error)) => {
                                tracing::warn!(%error, "the hot rows could not be deleted")
                            }
                            Err(error) => tracing::warn!(%error, "the delete did not finish"),
                        }
                    }
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "the cold tier could not be sealed")
                    }
                    Err(error) => {
                        tracing::warn!(%error, "the cold tier's job did not finish")
                    }
                }
            }
        });
    }

    // **The merge is a separate flow, on a clock of its own.** It works on
    // the shards alone ⇒ ⇒ so it can also run in the cloud, on its own copy
    // of them.
    if config.cold_interval_secs > 0 && config.cold_merge_interval_secs > 0 {
        let state = state.clone();
        let interval = std::time::Duration::from_secs(config.cold_merge_interval_secs);
        let grace_days = config.cold_grace_days;
        tokio::spawn(async move {
            // **The tick is the interval the operator asked for** ⇒ ⇒ — the
            // fold rewrites a week ⇒ ⇒ ⇒ — and a fold that comes too often
            // rewrites it again for nothing ⇒ ⇒ ⇒.
            let tick = interval;
            let mut ticker = tokio::time::interval(tick);
            loop {
                ticker.tick().await;
                let storage = state.storage.clone();
                let grace = grace_days;
                let merged =
                    tokio::task::spawn_blocking(move || storage.merge_cold(grace)).await;
                match merged {
                    Ok(Ok(files)) if !files.is_empty() => tracing::info!(
                        shards = files.len(),
                        "the cold tier merged the weeks that were complete"
                    ),
                    Ok(Ok(_)) => {}
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "the cold tier could not be merged")
                    }
                    Err(error) => {
                        tracing::warn!(%error, "the cold tier's merge did not finish")
                    }
                }
            }
        });
    }

    // The hot index: the search over the rows that are not sealed yet.
    if config.fts_interval_secs > 0 {
        let state = state.clone();
        let interval = std::time::Duration::from_secs(config.fts_interval_secs);
        tokio::spawn(async move {
            // **The index is rebuilt** ⇒ ⇒ — it is derived from the rows ⇒
            // ⇒ ⇒ — and this is how often ⇒ ⇒ ⇒.
            let mut ticker = tokio::time::interval(interval);
            loop {
                ticker.tick().await;
                let storage = state.storage.clone();
                let built = tokio::task::spawn_blocking(move || storage.reindex_hot()).await;
                match built {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "the hot index could not be rebuilt")
                    }
                    Err(error) => {
                        tracing::warn!(%error, "the hot index's rebuild did not finish")
                    }
                }
            }
        });
    }

    // The uptime checker: every website, every few minutes.
    if config.uptime_interval_secs > 0 {
        let state = state.clone();
        let interval = std::time::Duration::from_secs(config.uptime_interval_secs);
        let timeout = std::time::Duration::from_secs(config.uptime_timeout_secs.clamp(1, 60));
        tokio::spawn(async move {
            // **When each target was last asked** — in memory ⇒ ⇒ — so a
            // target with its own rhythm is asked on it ⇒ ⇒.
            let last: std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>> =
                std::sync::Mutex::new(std::collections::HashMap::new());
            // **The tick is short** ⇒ ⇒ — a target with its own rhythm is
            // asked on it ⇒ ⇒ — and the tick itself asks nothing ⇒ ⇒ (the
            // target's own clock decides ⇒ ⇒).
            let tick = interval.min(std::time::Duration::from_secs(10));
            let mut ticker = tokio::time::interval(tick);
            loop {
                ticker.tick().await;
                check_the_websites(&state, timeout, &last).await;
            }
        });
    }

    // Make sure the writer thread is told to stop when the server does, and that
    // the instance store puts everything into its file — so a backup taken
    // right after the server stops is complete.
    let writer_for_shutdown = state.writer.clone();
    let instance_for_shutdown = state.instance.clone();

    // HTTPS with an automatically managed certificate, or plain HTTP.
    #[cfg(feature = "tls")]
    if let Some(domain) = config.ssl_domain.clone() {
        drop(listener);
        let ssl_addr: SocketAddr = format!("{}:{}", config.host, config.ssl_port)
            .parse()
            .context("invalid ssl bind address")?;
        let app = app;
        tokio::select! {
            result = crate::service::tls::serve(
                app,
                domain,
                config.ssl_email.clone(),
                config.ssl_cache_dir.clone(),
                ssl_addr,
            ) => result?,
            _ = shutdown_signal() => {}
        }
        writer_for_shutdown.shutdown();
        let _ = instance_for_shutdown.checkpoint();
        return Ok(());
    }

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    writer_for_shutdown.shutdown();
    // The instance store keeps its newest writes in a write-ahead log: put them
    // into the file, so a backup of that file is the whole instance.
    let _ = instance_for_shutdown.checkpoint();
    Ok(())
}


/// Check every server that is watched and record the answers.
///
/// **What is watched is a server** ⇒ ⇒ ⇒ (the uptime is its own kind of thing
/// ⇒ ⇒ ⇒ — the websites have their own question ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
///
/// The check is a blocking HTTP call, so it happens on a thread that is allowed
/// to block. A server that cannot be reached is recorded too — with the note
/// that **our** network was the problem, when that is what it was.
async fn check_the_websites(
    state: &AppState,
    timeout: std::time::Duration,
    last: &std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>,
) {
    let targets = state.instance.uptime_targets().unwrap_or_default();
    // **The windows** — the ones that cover a target are not judged.
    let windows = state.instance.uptime_maintenances().unwrap_or_default();
    let wall_now = crate::service::db::now();
    let now = std::time::Instant::now();
    // **The checks of one round go in together** — the table is append only,
    // and a batch is one transaction (see `crate::service::storage::Storage`).
    let mut checks: Vec<crate::service::uptime::UptimeCheck> = Vec::new();
    for target in targets {
        let id = target.id.clone();
        // **A group is not watched** — it holds other targets, and its state
        // is the worst of theirs (Kuma's rule).
        if crate::service::uptime::is_group(&target) {
            continue;
        }

        // **The target's own rhythm** — Kuma's `interval` ⇒ ⇒ — and the
        // instance's interval when the target says nothing ⇒ ⇒.
        //
        // **The clock is in memory** ⇒ ⇒ — the loop knows when it last asked
        // ⇒ ⇒ — so a target with a short rhythm is asked on its own rhythm
        // ⇒ ⇒ and the others wait for theirs ⇒ ⇒.
        let interval = std::time::Duration::from_secs(
            target
                .interval_secs
                .max(0) as u64,
        );
        let interval = if interval.is_zero() {
            std::time::Duration::from_secs(state.config.uptime_interval_secs.max(1))
        } else {
            interval
        };
        {
            let mut last = last.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(previous) = last.get(&id) {
                if now.duration_since(*previous) < interval {
                    continue;
                }
            }
            last.insert(id.clone(), now);
        }

        // The server itself, plus every address that was configured for it —
        // the health check, the login page, the API.
        //
        // **The kind of monitor decides how the address is read** — an HTTP
        // monitor is given a scheme when it has none, a port is not a URL.
        let kind = {
            let kind = target.monitor_type.trim();
            if kind.is_empty() {
                "http".to_string()
            } else {
                kind.to_string()
            }
        };
        let mut urls: Vec<(String, String)> = Vec::new();
        let url = target.url.trim();
        if !url.is_empty() {
            urls.push((
                crate::service::uptime::address_for(&kind, url),
                kind.clone(),
            ));
        }
        // **The endpoints are HTTP addresses** — the health check, the login
        // page, the API — so they are asked over HTTP even when the monitor
        // itself is a port or a name.
        for endpoint in state.instance.uptime_endpoints(&id).unwrap_or_default() {
            urls.push((endpoint, "http".to_string()));
        }

        // **The rules are the target's own** — what counts as up is the
        // monitor's business, not the instance's.
        let rules = crate::service::uptime::Rules::of(&target);
        // **And what the monitor does about itself** — paused, and the
        // windows in which it is not judged.
        let control = crate::service::uptime::Control::of(&target);
        // **And so is the timeout** — Kuma's `timeout` — the instance's when
        // the monitor does not say.
        let timeout = crate::service::uptime::timeout_of(&target, timeout);
        for (url, kind) in urls {
            let checker = crate::service::uptime::Checker::with_timeout(timeout);
            let ask = crate::service::uptime::UptimeAsk {
                target_id: id.clone(),
                url,
                org_id: target.org_id.clone(),
                rules: rules.clone(),
                control: control.clone(),
                kind,
                settings: crate::service::uptime::Settings::of(&target),
                maintenance: windows
                    .iter()
                    .find(|window| {
                        window.covers(wall_now)
                            && window.targets.iter().any(|one| one == &id)
                    })
                    .map(|window| format!("a maintenance window covers it ({})", window.title)),
                max_retries: target.max_retries,
                retry_interval_secs: target.retry_interval_secs,
            };
            let checked = tokio::task::spawn_blocking(move || checker.record_round(&ask)).await;
            let Ok(rows) = checked else {
                continue;
            };
            checks.extend(rows);
        }
    }

    if !checks.is_empty() {
        // **The checks live in the data plane** — with the events, not in the
        // control plane's SQLite.
        if let Err(err) = state.storage.write_uptime_checks(&checks) {
            tracing::error!(error = %err, "could not record the uptime checks");
        }
    }
}

/// Wait for Ctrl-C (or SIGTERM) and shut down gracefully.
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
        _ = stdin_closed() => {},
    }

    println!("[sumimi] shutting down");
}

/// Wait for the end of standard input.
///
/// The supervisor (`sumimi service start`) starts the server with a pipe on its
/// standard input and closes it to ask for a graceful stop — the same path a
/// SIGTERM takes, without anybody having to send a signal.
///
/// It is **opt-in**: with a terminal on standard input, an end-of-file would be a
/// surprise, so the server only listens when `SUMIMI_EXIT_ON_STDIN_EOF` is set.
async fn stdin_closed() {
    if std::env::var_os("SUMIMI_EXIT_ON_STDIN_EOF").is_none() {
        std::future::pending::<()>().await;
    }

    // The read blocks, so it goes onto a thread that is allowed to block.
    let _ = tokio::task::spawn_blocking(|| {
        use std::io::Read;
        let mut stdin = std::io::stdin();
        let mut buffer = [0u8; 256];
        loop {
            match stdin.read(&mut buffer) {
                // The end of the pipe: the request to stop.
                Ok(0) => return,
                Ok(_) => continue,
                Err(_) => return,
            }
        }
    })
    .await;
}

/// Copy the shards to the bucket, and read them back.
///
/// **There is no bucket ⇒ there is nothing to do** ⇒ ⇒ the hot rows are
/// deleted on the strength of the local shard alone (which the seal has
/// already read back).
async fn back_up(state: &AppState, sealed: &crate::service::cold::Sealed) -> anyhow::Result<()> {
    let target = match crate::service::backup::Target::load(&state.config.paths.dir)? {
        Some(target) => target,
        None => return Ok(()),
    };
    let store = target.store()?;
    for shard in &sealed.shards {
        let key = target.key_of(&shard.site, &shard.relative);
        let bytes = std::fs::metadata(&shard.path)?.len();
        let attributes = crate::service::backup::Attributes {
            epoch_start: shard.start.and_utc().timestamp(),
            epoch_end: shard.end.and_utc().timestamp(),
            schema_version: crate::service::db::SCHEMA_VERSION,
            rows: shard.rows,
            bytes,
            checksum: crate::service::backup::checksum(&shard.path)?,
        };
        crate::service::backup::upload(&store, &key, &shard.path, &attributes).await?;
        crate::service::backup::verify(&store, &key, &attributes).await?;
        tracing::info!(%key, rows = shard.rows, bytes, "the shard is in the bucket");
    }

    // **The manifest** — the list of the shards, beside them ⇒ ⇒ a reader
    // that has only an address knows which files are there.
    let mut sites: Vec<String> = sealed.shards.iter().map(|shard| shard.site.clone()).collect();
    sites.sort();
    sites.dedup();
    for site in sites {
        let keys = state.storage.cold_shards(&site)?;
        if keys.is_empty() {
            continue;
        }
        let key = format!(
            "{}/{site}/manifest.json",
            target.prefix.trim_matches('/')
        );
        let key = if target.prefix.trim_matches('/').is_empty() {
            format!("{site}/manifest.json")
        } else {
            key
        };
        crate::service::backup::write_manifest(&store, &key, &keys).await?;
        tracing::info!(%key, shards = keys.len(), "the manifest is in the bucket");
    }
    Ok(())
}

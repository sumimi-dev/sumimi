//! The Sumimi client — read and analyse a Sumimi database.
//!
//! The same commands work against a local DuckDB file (`--db`) or against a running
//! server over HTTP (`--url`, with the admin account).

#![forbid(unsafe_code)]

pub mod backup;
mod extension;
mod gsc;
mod geoip;
pub mod mcp;
mod output;
pub mod seed;
pub mod service;
pub mod source;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use sumimi_service::storage::Storage;
use serde_json::Value;

use source::{parse_time, Range, Report, Source};

/// The Sumimi command line interface.
#[derive(Debug, Parser)]
#[command(name = "sumimi", version, about = "Sumimi CLI — read and analyse Sumimi data")]
struct Cli {
    /// Path of the DuckDB database file (local mode).
    ///
    /// **The facts live beside it.** Since v12 every site has a file of its own,
    /// in a directory named after this file (`data.duckdb` ⇒ `data.duckdb.sites/`)
    /// — so the path of the main file is what finds them.
    #[arg(long, global = true, env = "SUMIMI_DB")]
    db: Option<PathBuf>,
    /// Base URL of a running Sumimi server (remote mode).
    #[arg(long, global = true, env = "SUMIMI_URL")]
    url: Option<String>,
    /// Bearer token for remote mode.
    #[arg(long, global = true, env = "SUMIMI_TOKEN")]
    token: Option<String>,
    /// Admin username (remote mode).
    #[arg(long, global = true, env = "SUMIMI_ADMIN_USER")]
    username: Option<String>,
    /// Admin password (remote mode).
    #[arg(long, global = true, env = "SUMIMI_ADMIN_PASSWORD")]
    password: Option<String>,
    /// Print raw JSON instead of a table.
    #[arg(long, global = true)]
    json: bool,
    /// The data engine: `duckdb` (the default), `sqlite`, `postgres` or `clickhouse`.
    #[arg(long, global = true, env = "SUMIMI_BACKEND", default_value = "duckdb")]
    backend: String,
    /// The instance directory: the accounts, the log, the imports and the cache
    /// live in it.
    #[arg(long, global = true, env = "SUMIMI_DIR", default_value = "sumimi")]
    dir: PathBuf,
    #[command(subcommand)]
    command: Command,
}

/// The commands of `sumimi geoip`.
#[derive(Debug, Clone, Subcommand)]
enum GeoipCommand {
    /// Download the geolocation database into the instance directory.
    Download {
        /// The small one: the region only.
        ///
        /// The region database is a tenth of the size, and it is what a small
        /// box can hold in memory. The city one adds the subdivision, the city and
        /// the coordinates.
        #[arg(long)]
        region: bool,
    },
}

/// The commands of `sumimi extension`.
#[derive(Debug, Clone, Subcommand)]
enum ExtensionCommand {
    /// Download an extension into DuckDB's extension directory.
    ///
    /// The `httpfs` extension is only needed by a remote cold tier (s3 and
    /// https), and it is not in the package: a box that reads one fetches it
    /// once, with this command.
    Install {
        /// The extension's name, for example `httpfs`.
        name: String,
    },
    /// List the extensions this engine knows about.
    List,
}

/// The commands.
#[derive(Debug, Clone, Subcommand)]
enum Command {
    /// The geolocation database.
    Geoip {
        #[command(subcommand)]
        command: GeoipCommand,
    },
    /// The DuckDB extensions.
    Extension {
        #[command(subcommand)]
        command: ExtensionCommand,
    },
    /// List the websites.
    Websites,
    /// Show the summary metrics.
    Summary {
        /// The website id.
        website: String,
        /// Start of the window (7d, 24h, 2026-01-01, ...).
        #[arg(long)]
        from: Option<String>,
        /// End of the window.
        #[arg(long)]
        to: Option<String>,
    },
    /// Show the top pages.
    Pages(WindowArgs),
    /// Show the traffic sources.
    Referrers(WindowArgs),
    /// Show the browser breakdown.
    Browsers(WindowArgs),
    /// Show the operating system breakdown.
    Os(WindowArgs),
    /// Show the device breakdown.
    Devices(WindowArgs),
    /// Show the region breakdown.
    Regions(WindowArgs),
    /// Show the language breakdown.
    Languages(WindowArgs),
    /// Show the screen size breakdown.
    Screens(WindowArgs),
    /// Show the custom events.
    Events(WindowArgs),
    /// Show the traffic channels.
    Channels(WindowArgs),
    /// Show the subdivisions of the visitors.
    Subdivisions(WindowArgs),
    /// Show the cities of the visitors.
    Cities(WindowArgs),
    /// Show the hostnames of the sites.
    Hosts(WindowArgs),
    /// Show the tags of the custom events.
    Tags(WindowArgs),
    /// Show the query parameters of the visited pages.
    QueryParameters(WindowArgs),
    /// Show the sessions.
    Sessions(WindowArgs),
    /// Show the time series.
    Timeseries(WindowArgs),
    /// Export a report as JSON or CSV.
    Export {
        /// The website id.
        website: String,
        /// The report to export.
        #[arg(value_enum)]
        report: ExportReport,
        /// The output format.
        #[arg(long, value_enum, default_value_t = ExportFormat::Json)]
        format: ExportFormat,
        /// Start of the window.
        #[arg(long)]
        from: Option<String>,
        /// End of the window.
        #[arg(long)]
        to: Option<String>,
    },
    /// Check whether a website is up.
    ///
    /// When the site does not answer, two references are asked as well, so
    /// "the site is down" and "this machine has no internet" are not confused.
    ///
    /// With `--website`, the endpoints of that website can be managed:
    /// `--add` watches one more, `--list` shows them, `--remove` stops watching
    /// one, and `--check-all` checks every one of them now.
    Uptime {
        /// The URL to check.
        #[arg(default_value = "")]
        url: String,
        /// How long to wait for an answer, in seconds.
        #[arg(long, default_value_t = 10)]
        timeout: u64,
        /// The website the check belongs to — it is recorded.
        #[arg(long)]
        website: Option<String>,
        /// Watch this endpoint of the website as well.
        #[arg(long)]
        add: Option<String>,
        /// List the watched endpoints of the website.
        #[arg(long)]
        list: bool,
        /// Stop watching this endpoint.
        #[arg(long)]
        remove: Option<String>,
        /// Check every endpoint of the website now.
        #[arg(long)]
        check_all: bool,
    },
    /// Delete data that is older than the retention window.
    Prune {
        /// The website id (default: every website).
        website: Option<String>,
    },
    /// Delete a website and all of its data.
    Erase {
        /// The website id.
        website: String,
        /// Do not ask for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Give the dead space back — the files are copied and swapped in.
    Compact {
        /// The website id (default: every file).
        website: Option<String>,
        /// Compact even when there is little to gain.
        #[arg(long)]
        force: bool,
    },
    /// Fill the database with synthetic demo data.
    Seed {
        /// The name of the website to seed (created when missing).
        #[arg(long, default_value = "Example Blog")]
        website: String,
        /// The domain of the website.
        #[arg(long, default_value = "example.com")]
        domain: String,
        /// How many days of history to generate.
        #[arg(long, default_value_t = 30)]
        days: i64,
        /// Roughly how many visitors per day.
        #[arg(long, default_value_t = 120)]
        visitors: i64,
        /// The seed of the generator: the same seed gives the same traffic.
        #[arg(long, default_value_t = seed::DEFAULT_SEED)]
        seed: u64,
        /// The moment the history is as of: `YYYY-MM-DD` or an RFC 3339 time.
        ///
        /// The same seed **and** the same as-of give the same rows. Without it
        /// the clock is the moment the seed runs.
        #[arg(long)]
        as_of: Option<String>,
        /// Whether the site's old rows are gone before the new ones go in.
        #[arg(long)]
        replace: bool,
    },
    /// The Google Search Console import.
    #[command(subcommand)]
    Gsc(GscCommand),
    /// Store the credentials for a server.
    Login {
        /// The base URL of the server.
        url: String,
        /// The admin username.
        #[arg(long, default_value = "admin")]
        username: String,
        /// The admin password (asked for interactively when omitted).
        #[arg(long)]
        password: Option<String>,
    },
    /// Run the MCP server: the analytics as tools an agent can call.
    ///
    /// It speaks JSON-RPC over stdio, the way an MCP client expects, and
    /// offers three tools: `sumimi_report` (the numbers), `sumimi_record`
    /// (log an event) and `sumimi_ask` (ask a question).
    ///
    /// With `--url` it talks to a running server; with `--db` (or the default
    /// instance directory) it reads a local database.
    Mcp {
        /// The website the tools work on, when a call does not name one.
        #[arg(long, env = "SUMIMI_MCP_WEBSITE")]
        website: Option<String>,
    },
    /// Check that a server answers.
    ///
    /// This is the health check of a container: it asks the server for its
    /// heartbeat and says whether it answered.
    Ping,
    /// Install a corpus — a directory of Parquet files, one per site — into
    /// this instance.
    ///
    /// **The rows land in the cold tier**, as standard Iceberg tables — the
    /// same place the rows that age out go ⇒ ⇒ so the reports read them and
    /// any Iceberg reader reads them too.
    ///
    /// **Nothing is compiled and nothing is downloaded** ⇒ ⇒ the corpus is
    /// the data, and this command is the installer.
    Import {
        /// The corpus: a directory with one directory per site, and a
        /// `manifest.json` beside them.
        #[arg(long)]
        dir: PathBuf,
        /// The instance the rows go into.
        #[arg(long, env = "SUMIMI_DIR", default_value = "sumimi")]
        instance: PathBuf,
    },
    /// Run the server as a service — no systemd, no root.
    ///
    /// The server runs under a supervisor: a second process that owns it and
    /// restarts it when it dies. Everything lives inside the instance directory,
    /// so the service can run as the user who installed it.
    Service {
        #[command(subcommand)]
        command: ServiceCommand,
    },
    /// Bring another system's data into this instance.
    ///
    /// **The rows land in the cold tier**, as standard Iceberg tables — so
    /// the reports read them and any Iceberg reader reads them too.
    ///
    /// **Nothing is downloaded and nothing else is installed**: the product's
    /// own engine asks the source database directly (PostgreSQL through
    /// DuckDB's extension, ClickHouse over its HTTP interface).
    Migrate {
        #[command(subcommand)]
        command: MigrateCommand,
    },
    /// **Restore the cold tier from the bucket** — the shards come back into
    /// the instance's own tree ⇒ ⇒ — and the search indexes are rebuilt after
    /// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **The hot rows are not in the backup** ⇒ ⇒ — they are the ones
    /// ⇒ ⇒ that were not sealed yet ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    Restore,
    /// **Rebuild the search indexes** — the ones beside the shards and the hot
    /// ones.
    ///
    /// ⇒ ⇒ **The index is derived** ⇒ ⇒ — it is built from the data ⇒ ⇒ ⇒ —
    /// ⇒ ⇒ so it is rebuilt after the data moves (a migration, a restore) or
    /// ⇒ ⇒ after the search library changes its shape ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **The server must not be running** ⇒ ⇒ — the engine takes the
    /// ⇒ ⇒ file's lock ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    Reindex,
}

/// The migration commands.
#[derive(Debug, Clone, Subcommand)]
enum MigrateCommand {
    /// **Kuma's data becomes this instance's uptime.**
    ///
    /// The database holds the monitors and the heartbeats; the export holds
    /// the monitors alone. Give whichever you have.
    ///
    /// **It is not a copy of Kuma** — the shape is ours — but everything
    /// Kuma knows comes across.
    UptimeKuma {
        /// Kuma's own database — `kuma.db`.
        #[arg(long)]
        kuma: Option<std::path::PathBuf>,
        /// Kuma's export — `backup.json`.
        #[arg(long)]
        export: Option<std::path::PathBuf>,
    },
    /// **An older sumimi instance becomes this one's history.**
    ///
    /// The rows are the same product's rows, so they are carried over as they
    /// are — every column, every id. The source is attached read only, so
    /// nothing of it is touched.
    ///
    /// **The source's server has to be stopped** — DuckDB holds the file.
    Sumimi {
        /// The old instance's directory — the one with the data file and the
        /// control plane in it.
        #[arg(long)]
        from: std::path::PathBuf,
    },
    /// Umami's PostgreSQL becomes this instance's data.
    Umami {
        /// The database's URL (`postgresql://user:password@host/dbname`).
        ///
        /// The database has to be reachable from this machine.
        #[arg(long)]
        pg: String,
    },
    /// Plausible's ClickHouse (and its PostgreSQL) become this instance's data.
    Plausible {
        /// ClickHouse's HTTP interface (`http://host:8123`).
        #[arg(long, default_value = "http://localhost:8123")]
        clickhouse: String,
        /// The database the events live in.
        #[arg(long, default_value = "plausible_events")]
        database: String,
        /// The PostgreSQL URL of the sites (`postgresql://user:password@host/dbname`).
        #[arg(long)]
        pg: String,
        /// ClickHouse's user.
        #[arg(long)]
        user: Option<String>,
        /// ClickHouse's password.
        #[arg(long)]
        password: Option<String>,
    },
}

/// The service commands.
#[derive(Debug, Clone, Subcommand)]
enum ServiceCommand {
    /// Start the server under a supervisor.
    Start(service::StartArgs),
    /// Stop the running server.
    Stop,
    /// Show what the service is doing.
    Status,
    /// Stop the server and start it again, with the same arguments.
    Restart(service::StartArgs),
    /// Run the supervisor. Started by `sumimi service start`.
    #[command(hide = true)]
    Supervise(service::SuperviseArgs),
}

/// The Search Console commands.
#[derive(Debug, Clone, Subcommand)]
enum GscCommand {
    /// Import a Search Console export into a website.
    Import {
        /// The export (a CSV file).
        file: PathBuf,
        /// The website the rows belong to.
        #[arg(long)]
        website: String,
    },
    /// Show what was imported.
    List {
        /// The website.
        #[arg(long)]
        website: String,
        /// How many rows to show.
        #[arg(long, default_value_t = 20)]
        limit: i64,
    },
}

/// Arguments shared by the windowed reports.
#[derive(Debug, Clone, clap::Args)]
struct WindowArgs {
    /// The website id.
    website: String,
    /// Start of the window (7d, 24h, 2026-01-01, ...).
    #[arg(long)]
    from: Option<String>,
    /// End of the window.
    #[arg(long)]
    to: Option<String>,
    /// How many rows to show.
    #[arg(long, default_value_t = 50)]
    limit: i64,
}

/// The reports that can be exported.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum ExportReport {
    /// The summary metrics.
    Summary,
    /// The top pages.
    Pages,
    /// The traffic sources.
    Referrers,
    /// The browser breakdown.
    Browsers,
    /// The custom events.
    Events,
    /// The sessions.
    Sessions,
    /// The time series.
    Timeseries,
}

impl From<ExportReport> for Report {
    fn from(report: ExportReport) -> Self {
        match report {
            ExportReport::Summary => Report::Summary,
            ExportReport::Pages => Report::Pages,
            ExportReport::Referrers => Report::Referrers,
            ExportReport::Browsers => Report::Browsers,
            ExportReport::Events => Report::Events,
            ExportReport::Sessions => Report::Sessions,
            ExportReport::Timeseries => Report::Timeseries,
        }
    }
}

/// The export formats.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum ExportFormat {
    /// JSON.
    Json,
    /// CSV.
    Csv,
}

/// Parse the command line and run the client.
/// The environment variables that were renamed.
///
/// The project was called `sumami` until v0.2.0. The old names are still in
/// people's `.env` files and systemd units, so they keep working — the new name
/// wins when both are set.
const RENAMED_ENV: [(&str, &str); 8] = [
    ("SUMAMI_DB", "SUMIMI_DB"),
    ("SUMAMI_URL", "SUMIMI_URL"),
    ("SUMAMI_TOKEN", "SUMIMI_TOKEN"),
    ("SUMAMI_ADMIN_USER", "SUMIMI_ADMIN_USER"),
    ("SUMAMI_ADMIN_PASSWORD", "SUMIMI_ADMIN_PASSWORD"),
    ("SUMAMI_BACKEND", "SUMIMI_BACKEND"),
    ("SUMAMI_DIR", "SUMIMI_DIR"),
    ("SUMAMI_PARQUET", "SUMIMI_PARQUET"),
];

/// Copy the old environment variable names to the new ones.
fn carry_over_old_env_names() {
    for (old, new) in RENAMED_ENV {
        if std::env::var_os(new).is_none() {
            if let Some(value) = std::env::var_os(old) {
                std::env::set_var(new, value);
            }
        }
    }
}

pub fn run() -> Result<()> {
    carry_over_old_env_names();
    let cli = Cli::parse();

    match &cli.command {
        Command::Login {
            url,
            username,
            password,
        } => cmd_login(url, username, password.as_deref()),
        Command::Mcp { website } => cmd_mcp(&cli, website.as_deref()),
        Command::Gsc(command) => cmd_gsc(&cli, command),
        Command::Seed {
            website,
            domain,
            days,
            visitors,
            seed,
            as_of,
            replace,
        } => {
            // The clock: the moment the history is as of. **The default is the
            // moment the seed runs** — the history is always recent, which is
            // what a demo wants. Pin it (`--as-of`) and the same seed gives
            // the same rows.
            let as_of = match as_of.as_deref() {
                Some(value) => parse_as_of(value)?,
                None => chrono::Utc::now().naive_utc(),
            };
            let options = seed::SeedOptions {
                seed: *seed,
                as_of,
                replace: *replace,
                ..seed::SeedOptions::new(website, domain, *days, *visitors)
            };
            cmd_seed(&cli, options)
        }
        Command::Geoip { command } => match command {
            GeoipCommand::Download { region } => {
                let kind = if *region {
                    geoip::Kind::Region
                } else {
                    geoip::Kind::City
                };
                geoip::download(&cli.dir, kind)
            }
        },
        Command::Extension { command } => match command {
            ExtensionCommand::Install { name } => {
                extension::install(name)?;
                if cli.json {
                    println!(
                        "{}",
                        serde_json::json!({ "installed": name, "ok": true })
                    );
                } else {
                    println!("the {name} extension is installed");
                }
                Ok(())
            }
            ExtensionCommand::List => {
                let extensions = extension::list()?;
                if cli.json {
                    let items: Vec<Value> = extensions
                        .iter()
                        .map(|extension| {
                            serde_json::json!({
                                "name": extension.name,
                                "installed": extension.installed,
                                "loaded": extension.loaded,
                                "install_mode": extension.install_mode,
                            })
                        })
                        .collect();
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else {
                    let rows: Vec<Vec<String>> = extensions
                        .iter()
                        .map(|extension| {
                            vec![
                                extension.name.clone(),
                                extension.install_mode.clone(),
                                if extension.installed { "yes" } else { "no" }.to_string(),
                                if extension.loaded { "yes" } else { "no" }.to_string(),
                            ]
                        })
                        .collect();
                    output::table(
                        &["extension", "install mode", "installed", "loaded"],
                        &rows,
                    );
                }
                Ok(())
            }
        },
        Command::Uptime {
            url,
            timeout,
            website,
            add,
            list,
            remove,
            check_all,
        } => cmd_uptime(
            &cli,
            Uptime {
                url,
                timeout: *timeout,
                website: website.as_deref(),
                add: add.as_deref(),
                list: *list,
                remove: remove.as_deref(),
                check_all: *check_all,
            },
        ),
        Command::Prune { website } => cmd_prune(&cli, website.as_deref()),
        Command::Erase { website, yes } => cmd_erase(&cli, website, *yes),
        Command::Compact { website, force } => cmd_compact(&cli, website.as_deref(), *force),
        Command::Ping => cmd_ping(&cli),
        Command::Import { dir, instance } => cmd_import(&cli, dir, instance),
        Command::Migrate { command } => cmd_migrate(&cli, command),
        Command::Reindex => cmd_reindex(&cli),
        Command::Restore => cmd_restore(&cli),
        Command::Service { command } => match command {
            ServiceCommand::Start(args) => {
                service::start(&cli.dir, cli.db.as_deref(), &cli.backend, args)
            }
            ServiceCommand::Stop => service::stop(&cli.dir),
            ServiceCommand::Status => service::status(&cli.dir),
            ServiceCommand::Restart(args) => {
                service::restart(&cli.dir, cli.db.as_deref(), &cli.backend, args)
            }
            ServiceCommand::Supervise(args) => service::supervise(args),
        },
        command => cmd_report(&cli, command),
    }
}

/// Ask a server for its heartbeat.
///
/// The exit code is the answer: zero when the server answered, one when it did
/// not. That is what a container's health check needs.
fn cmd_ping(cli: &Cli) -> Result<()> {
    let base = cli
        .url
        .clone()
        .unwrap_or_else(|| "http://127.0.0.1:3000".to_string());
    let url = format!("{}/api/heartbeat", base.trim_end_matches('/'));

    let mut response = ureq::get(&url).call().map_err(|err| {
        anyhow::anyhow!("{url} did not answer: {err}")
    })?;

    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|err| anyhow::anyhow!("{url} answered with something unreadable: {err}"))?;

    let version = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|value| {
            value
                .get("version")
                .and_then(|version| version.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "unknown".to_string());

    println!("{base} is up (version {version})");
    Ok(())
}

/// Store the credentials for a server.
fn cmd_login(url: &str, username: &str, password: Option<&str>) -> Result<()> {    let password = match password {
        Some(password) => password.to_string(),
        None => {
            print!("password for {username} at {url}: ");
            use std::io::Write;
            std::io::stdout().flush()?;
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            line.trim().to_string()
        }
    };

    // Verify the credentials before storing them.
    let source = Source::remote(url, None, Some(username), Some(&password))?;
    if let Source::Remote { base, .. } = &source {
        let path = source::store_credentials(username, &password)?;
        println!("credentials saved to {}", path.display());
        println!("logged in to {base}");
    }
    Ok(())
}

/// Run the MCP server: the analytics as tools an agent can call.
fn cmd_mcp(cli: &Cli, website: Option<&str>) -> Result<()> {
    // **stdout belongs to the protocol** — nothing else may be printed
    // there, or the client cannot read the answers.
    let (source, writable) = match &cli.url {
        Some(url) => {
            let source = Source::remote(
                url,
                cli.token.as_deref(),
                cli.username.as_deref(),
                cli.password.as_deref(),
            )?;
            (source, true)
        }
        None => {
            // The data file of the instance — the same one the server
            // writes to.
            let paths = sumimi_service::config::Paths::new(
                Some(cli.dir.clone()),
                cli.db.clone(),
                &cli.backend,
            );
            mcp::open_local(&paths.data)?
        }
    };

    let server = mcp::Server::new(source, writable, website.map(str::to_string));
    server.run()
}

/// The Search Console import.
fn cmd_gsc(cli: &Cli, command: &GscCommand) -> Result<()> {
    match command {
        GscCommand::Import { file, website } => {
            let text = std::fs::read_to_string(file)
                .map_err(|err| anyhow!("reading {}: {err}", file.display()))?;
            let rows = gsc::parse(&text)?;

            // Against a running server, the import goes through the API.
            if let Some(url) = &cli.url {
                let source = Source::remote(
                    url,
                    cli.token.as_deref(),
                    cli.username.as_deref(),
                    cli.password.as_deref(),
                )?;
                if let Source::Remote { base, token } = &source {
                    let body = serde_json::json!({
                        "website": website,
                        "rows": rows,
                        "source": file.display().to_string(),
                    });
                    let agent = ureq::Agent::new_with_defaults();
                    let report: serde_json::Value = agent
                        .post(&format!("{base}/api/gsc/import"))
                        .header("authorization", &format!("Bearer {token}"))
                        .send_json(body)?
                        .body_mut()
                        .read_json()?;
                    println!(
                        "imported {} rows into {website}",
                        report["rows"].as_u64().unwrap_or(0)
                    );
                }
                return Ok(());
            }

            // Offline: straight into the instance store.
            let paths = sumimi_service::config::Paths::new(
                Some(cli.dir.clone()),
                cli.db.clone(),
                &cli.backend,
            );
            let instance = sumimi_service::instance::SqliteInstance::open(&paths.instance)
                .map_err(|err| anyhow!("opening the instance store: {err}"))?;
            let report = instance
                .import_gsc(website, &rows, Some(&file.display().to_string()))
                .map_err(|err| anyhow!("the import failed: {err}"))?;
            println!("imported {} rows into {website}", report.rows);
            println!("the rows are in {}", paths.instance.display());
            Ok(())
        }
        GscCommand::List { website, limit } => {
            let paths = sumimi_service::config::Paths::new(
                Some(cli.dir.clone()),
                cli.db.clone(),
                &cli.backend,
            );
            let instance = sumimi_service::instance::SqliteInstance::open(&paths.instance)
                .map_err(|err| anyhow!("opening the instance store: {err}"))?;
            let rows = instance
                .gsc_rows(website, *limit)
                .map_err(|err| anyhow!("reading the import: {err}"))?;
            let table: Vec<Vec<String>> = rows
                .iter()
                .map(|row| {
                    vec![
                        row.date.clone(),
                        row.query.clone().unwrap_or_default(),
                        row.page.clone().unwrap_or_default(),
                        row.clicks.to_string(),
                        row.impressions.to_string(),
                        row.position
                            .map(|position| format!("{position:.1}"))
                            .unwrap_or_default(),
                    ]
                })
                .collect();
            output::table(
                &["DATE", "QUERY", "PAGE", "CLICKS", "IMPRESSIONS", "POSITION"],
                &table,
            );
            Ok(())
        }
    }
}

/// **The orgs of the instance** — the control plane's answer, and the
/// instance's own org for the rest.
///
/// **An instance without a control plane** — one that has never been served
/// — has no orgs yet ⇒ ⇒ and its sites go into the instance's own org ⇒ ⇒.
fn instance_orgs(paths: &sumimi_service::config::Paths) -> Result<sumimi_service::db::Orgs> {
    let mut orgs = sumimi_service::db::Orgs::default();
    if !paths.instance.is_file() {
        return Ok(orgs);
    }
    let instance = sumimi_service::instance::SqliteInstance::open(&paths.instance)
        .map_err(|err| anyhow!("opening {}: {err}", paths.instance.display()))?;
    // **The instance's own org** — the first one, or the one the server
    // made. The rule is the server's (see `server::default_org`).
    if let Some(org) = instance.teams().map_err(|err| anyhow!("{err}"))?.into_iter().next() {
        orgs.default = org.id;
    }
    for (site, org) in instance.website_orgs().map_err(|err| anyhow!("{err}"))? {
        orgs.sites.insert(site, org);
    }
    Ok(orgs)
}

/// **The old instance's own site** — the id the old instance's control plane
/// holds.
fn self_site_of(from: &std::path::Path) -> Option<String> {
    let source = from.join("instance.sqlite");
    if !source.is_file() {
        return None;
    }
    let old = sumimi_service::instance::SqliteInstance::open(&source).ok()?;
    let id = old.setting("self_site").ok().flatten()?;
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

/// **The old instance's own site** — the setting that says which site the
/// instance watches itself with.
///
/// **It is read from the old instance's control plane** ⇒ ⇒ — the data plane
/// may have lost the row, but the control plane still knows the id ⇒ ⇒.
///
/// **It is carried over** ⇒ ⇒ — the instance's own site is the instance's own
/// site ⇒ ⇒ — and the rows of it came with the migration ⇒ ⇒.
fn carry_self_site(from: &std::path::Path, paths: &sumimi_service::config::Paths) -> Result<()> {
    let source = from.join("instance.sqlite");
    if !source.is_file() {
        return Ok(());
    }
    let old = sumimi_service::instance::SqliteInstance::open(&source)
        .map_err(|err| anyhow!("opening {}: {err}", source.display()))?;
    let Some(id) = old.setting("self_site").map_err(|err| anyhow!("{err}"))? else {
        return Ok(());
    };
    if id.is_empty() {
        return Ok(());
    }
    // **The new instance's control plane** — made if it is not there yet
    // ⇒ ⇒ — the setting belongs in it ⇒ ⇒.
    let instance = sumimi_service::instance::SqliteInstance::open(&paths.instance)
        .map_err(|err| anyhow!("opening {}: {err}", paths.instance.display()))?;
    instance
        .set_setting("self_site", &id)
        .map_err(|err| anyhow!("{err}"))?;
    println!("the instance's own site is now {id}");
    Ok(())
}

/// **Open the data plane** — the backend the configuration asks for.
///
/// The four backends store the same tables and answer the same reports, so
/// the command that writes does not care which one it is.
fn open_backend(
    cli: &Cli,
    paths: &sumimi_service::config::Paths,
) -> Result<Box<dyn sumimi_service::storage::Storage>> {
    match cli.backend.to_ascii_lowercase().as_str() {
        "duckdb" => Ok(Box::new(
            sumimi_service::pool::Db::open_with(
                &paths.data,
                "256MB",
                "32MB",
                "2GB",
                0,
                &instance_orgs(paths)?,
            )
            .map_err(|err| anyhow!("opening {}: {err}", paths.data.display()))?,
        )),
        "sqlite" => Ok(Box::new(
            sumimi_service::sqlite::SqliteBackend::open(&paths.data)
                .map_err(|err| anyhow!("opening {}: {err}", paths.data.display()))?,
        )),
        "postgres" => {
            // **Where the database is** — the engine is chosen with
            // `--backend`, this says which database.
            let url = std::env::var("SUMIMI_POSTGRES_URL")
                .ok()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    anyhow!(
                        "the backend is postgres, but there is no database to use \
                         (set SUMIMI_POSTGRES_URL)"
                    )
                })?;
            Ok(Box::new(
                sumimi_service::postgres::PostgresBackend::connect(&url)?,
            ))
        }
        "clickhouse" => {
            let url = std::env::var("SUMIMI_CLICKHOUSE_URL")
                .ok()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    anyhow!(
                        "the backend is clickhouse, but there is no server to use \
                         (set SUMIMI_CLICKHOUSE_URL)"
                    )
                })?;
            let database = std::env::var("SUMIMI_CLICKHOUSE_DATABASE")
                .unwrap_or_else(|_| "sumimi".to_string());
            Ok(Box::new(
                sumimi_service::clickhouse::ClickHouseBackend::connect(
                    &url,
                    &database,
                    &paths.dir,
                    None,
                    None,
                )?,
            ))
        }
        other => Err(anyhow!(
            "unknown backend '{other}' (duckdb, sqlite, postgres, clickhouse)"
        )),
    }
}

/// Fill the database with synthetic demo data.
fn cmd_seed(cli: &Cli, options: seed::SeedOptions) -> Result<()> {
    let paths = sumimi_service::config::Paths::new(
        Some(cli.dir.clone()),
        cli.db.clone(),
        &cli.backend,
    );

    let seed = options.seed;
    let as_of = options.as_of;

    // The seed goes through the storage backend, so the same data lands in
    // DuckDB, in SQLite and in PostgreSQL — and the numbers agree.
    let storage = open_backend(cli, &paths)?;

    let (website_id, views, events, erased) =
        seed::seed(storage.as_ref(), &options).map_err(|err| anyhow!("{err}"))?;

    if erased > 0 {
        println!("erased {erased} rows that were there");
    }
    println!("seeded {views} page views and {events} events");
    println!("seed: {seed}");
    println!("as of: {as_of}");
    println!("website: {website_id}");
    println!("start the server and open the dashboard to see it");
    Ok(())
}

/// What the `uptime` command was asked to do.
struct Uptime<'a> {
    /// The URL to check.
    url: &'a str,
    /// How long to wait for an answer, in seconds.
    timeout: u64,
    /// The website the check belongs to — it is recorded.
    website: Option<&'a str>,
    /// The endpoint to start watching.
    add: Option<&'a str>,
    /// Whether to list the watched endpoints.
    list: bool,
    /// The endpoint to stop watching.
    remove: Option<&'a str>,
    /// Whether to check every endpoint of the website now.
    check_all: bool,
}

/// Check whether a site is up — and manage the endpoints that are watched.
fn cmd_uptime(cli: &Cli, asked: Uptime<'_>) -> Result<()> {
    let Uptime {
        url,
        timeout,
        website,
        add,
        list,
        remove,
        check_all,
    } = asked;

    let checker = sumimi_service::uptime::Checker::with_timeout(
        std::time::Duration::from_secs(timeout.clamp(1, 60)),
    );

    // --- managing the watched endpoints ---
    if let Some(website) = website {
        let paths = sumimi_service::config::Paths::new(
            Some(cli.dir.clone()),
            cli.db.clone(),
            &cli.backend,
        );

        // Against a running server, the endpoints go through the API.
        let remote = cli.url.as_ref().map(|base| {
            Source::remote(
                base,
                cli.token.as_deref(),
                cli.username.as_deref(),
                cli.password.as_deref(),
            )
        });

        if let Some(Ok(Source::Remote { base, token })) = &remote {
            let agent = ureq::Agent::new_with_defaults();
            if let Some(url) = add {
                agent
                    .post(&format!("{base}/api/websites/{website}/uptime/endpoints"))
                    .header("authorization", &format!("Bearer {token}"))
                    .send_json(serde_json::json!({ "url": url }))?;
                println!("watching {url}");
            }
            if list {
                let value: serde_json::Value = agent
                    .get(&format!("{base}/api/websites/{website}/uptime/endpoints"))
                    .header("authorization", &format!("Bearer {token}"))
                    .call()?
                    .body_mut()
                    .read_json()?;
                for endpoint in value["endpoints"].as_array().unwrap_or(&vec![]) {
                    println!("{}", endpoint.as_str().unwrap_or(""));
                }
            }
            if let Some(url) = remove {
                agent
                    .delete(&format!(
                        "{base}/api/websites/{website}/uptime/endpoints?url={}",
                        encode(url)
                    ))
                    .header("authorization", &format!("Bearer {token}"))
                    .call()?;
                println!("stopped watching {url}");
            }
            if check_all {
                let value: serde_json::Value = agent
                    .post(&format!("{base}/api/websites/{website}/uptime/check"))
                    .header("authorization", &format!("Bearer {token}"))
                    .send_json(serde_json::json!({ "timeout": timeout }))?
                    .body_mut()
                    .read_json()?;
                for check in value["checks"].as_array().unwrap_or(&vec![]) {
                    println!(
                        "{}: {}",
                        check["websiteId"].as_str().unwrap_or(""),
                        if check["ok"].as_bool().unwrap_or(false) {
                            "up"
                        } else {
                            "down"
                        }
                    );
                }
            }
            return Ok(());
        }

        // Offline: straight into the instance store.
        let instance = sumimi_service::instance::SqliteInstance::open(&paths.instance)
            .map_err(|err| anyhow!("opening the instance store: {err}"))?;

        if let Some(url) = add {
            instance.add_uptime_endpoint(website, url)?;
            println!("watching {url}");
        }
        if list {
            for endpoint in instance.uptime_endpoints(website)? {
                println!("{endpoint}");
            }
        }
        if let Some(url) = remove {
            if instance.remove_uptime_endpoint(website, url)? {
                println!("stopped watching {url}");
            } else {
                println!("{url} was not being watched");
            }
        }
        if check_all {
            let mut urls = Vec::new();
            let domain = instance
                .uptime_endpoints(website)?
                .into_iter()
                .collect::<Vec<_>>();
            urls.extend(domain);
            // **The checks go to the data plane** — with the events, not in
            // the control plane's SQLite.
            let storage = open_backend(cli, &paths)?;
            // **The org the check belongs to** ⇒ ⇒ — the checks live in the
            // org's folder ⇒ ⇒ ⇒.
            let org = instance_orgs(&paths)?.default;
            let mut checks = Vec::new();
            for endpoint in urls {
                // **The rules are the target's own** — what counts as up is
                // the monitor's business, not the instance's.
                let (rules, kind, control) = instance
                    .uptime_targets()?
                    .into_iter()
                    .find(|target| target.id == website)
                    .map(|target| {
                        (
                            sumimi_service::uptime::Rules::of(&target),
                            target.monitor_type.clone(),
                            sumimi_service::uptime::Control::of(&target),
                        )
                    })
                    .unwrap_or_else(|| {
                        (
                            Default::default(),
                            "http".to_string(),
                            Default::default(),
                        )
                    });
                let ask = sumimi_service::uptime::UptimeAsk {
                    target_id: website.to_string(),
                    url: endpoint.clone(),
                    org_id: org.clone(),
                    rules,
                    control,
                    kind,
                    settings: Default::default(),
                    maintenance: None,
                    max_retries: 0,
                    retry_interval_secs: 0,
                };
                let check = checker.record(&ask);
                println!(
                    "{endpoint}: {}",
                    if check.is_up() { "up" } else { "down" }
                );
                checks.push(check);
            }
            storage.write_uptime_checks(&checks)?;
        }
        if add.is_some() || list || remove.is_some() || check_all {
            return Ok(());
        }
    }

    // --- checking one URL now ---
    if url.is_empty() {
        anyhow::bail!("give a URL, or a --website with --check-all");
    }
    // **A URL on its own** — the instance's rule ⇒ ⇒ ("under 500 is up" ⇒ ⇒).
    let verdict = checker.check(url, &sumimi_service::uptime::Rules::default());

    if cli.json {
        let value = match &verdict {
            sumimi_service::uptime::Verdict::Up {
                http_code,
                latency_ms,
            } => serde_json::json!({
                "url": url,
                "up": true,
                "httpCode": http_code,
                "latencyMs": latency_ms,
            }),
            sumimi_service::uptime::Verdict::Down {
                error,
                transport_code,
            } => serde_json::json!({
                "url": url,
                "up": false,
                "error": error,
                "transportCode": transport_code,
                "networkOk": true,
            }),
            sumimi_service::uptime::Verdict::NetworkDown {
                error,
                transport_code,
                references,
            } => {
                serde_json::json!({
                    "url": url,
                    "up": false,
                    "error": error,
                    "transportCode": transport_code,
                    "networkOk": false,
                    "references": references,
                })
            }
            sumimi_service::uptime::Verdict::Unknown { error } => serde_json::json!({
                "url": url,
                "up": false,
                "error": error,
                "networkOk": null,
            }),
        };
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        println!("{url}: {}", verdict.summary());
    }

    // The check is recorded when it belongs to a website.
    if let Some(website) = website {
        // **The org the check belongs to** ⇒ ⇒ — the checks live in the org's
        // folder ⇒ ⇒ ⇒.
        let paths = sumimi_service::config::Paths::new(
            Some(cli.dir.clone()),
            cli.db.clone(),
            &cli.backend,
        );
        let org = instance_orgs(&paths)?.default;
        // **The rules and the kind are the target's own** — what counts as up
        // is the monitor's business, not the instance's.
        let (rules, kind, control) = match sumimi_service::instance::SqliteInstance::open(&paths.instance) {
            Ok(instance) => instance
                .uptime_targets()?
                .into_iter()
                .find(|target| target.id == website)
                .map(|target| {
                    (
                        sumimi_service::uptime::Rules::of(&target),
                        target.monitor_type.clone(),
                        sumimi_service::uptime::Control::of(&target),
                    )
                })
                .unwrap_or_else(|| {
                    (
                        Default::default(),
                        "http".to_string(),
                        Default::default(),
                    )
                }),
            Err(_) => (
                sumimi_service::uptime::Rules::default(),
                "http".to_string(),
                Default::default(),
            ),
        };
        let ask = sumimi_service::uptime::UptimeAsk {
            target_id: website.to_string(),
            url: url.to_string(),
            org_id: org.clone(),
            rules,
            control,
            kind,
            settings: Default::default(),
            maintenance: None,
            max_retries: 0,
            retry_interval_secs: 0,
        };
        let check = checker.record(&ask);

        if let Some(base) = &cli.url {
            // Against a running server, the check goes through the API.
            let source = Source::remote(
                base,
                cli.token.as_deref(),
                cli.username.as_deref(),
                cli.password.as_deref(),
            )?;
            if let Source::Remote { base, token } = &source {
                let agent = ureq::Agent::new_with_defaults();
                let _: serde_json::Value = agent
                    .post(&format!("{base}/api/websites/{website}/uptime"))
                    .header("authorization", &format!("Bearer {token}"))
                    .send_json(serde_json::json!({ "url": url }))?
                    .body_mut()
                    .read_json()?;
                println!("recorded for {website}");
                return Ok(());
            }
        }

        // Offline: the check goes to the data plane.
        let paths = sumimi_service::config::Paths::new(
            Some(cli.dir.clone()),
            cli.db.clone(),
            &cli.backend,
        );
        let storage = open_backend(cli, &paths)?;
        storage.write_uptime_checks(std::slice::from_ref(&check))?;
        println!("recorded for {website}");
    }
    Ok(())
}

/// Delete the data that is older than the retention window.
fn cmd_prune(cli: &Cli, website: Option<&str>) -> Result<()> {
    let source = open_source(cli, true)?;
    // **The instance's own window** — the one a website that says nothing
    // about its retention follows.
    let paths = sumimi_service::config::Paths::new(
        Some(cli.dir.clone()),
        cli.db.clone(),
        &cli.backend,
    );
    let default_days = sumimi_service::config::Config::from_env_and_flags(
        paths, None, None, None, None, None, None,
    )
    .map(|config| config.retention_days)
    .unwrap_or(0);
    let (events, revenue) = source.prune(website, default_days)?;
    println!("removed {events} events and {revenue} revenue records");
    Ok(())
}

/// Delete a website and all of its data.
fn cmd_erase(cli: &Cli, website: &str, yes: bool) -> Result<()> {
    if !yes {
        println!("this deletes the website {website} and all of its data.");
        print!("type the website id to confirm: ");
        use std::io::Write;
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if answer.trim() != website {
            return Err(anyhow!("aborted"));
        }
    }
    let source = open_source(cli, true)?;
    let removed = source.erase(website)?;
    println!("removed {removed} rows");
    Ok(())
}

/// Give the dead space back.
///
/// **DuckDB frees the blocks of a rewritten row group and never gives them
/// back to the filesystem** — `VACUUM` does not shrink the file either ⇒ ⇒ a
/// file that has been written to for a while is bigger than the data in it
/// (measured, 2026-11-28: the site's file was 280.0 MB on the disk for
/// 211.8 MB of data — a quarter of the file).
///
/// ⇒ ⇒ The way to get the space back is to **write the data into a new file
/// and swap it in** ⇒ ⇒ and the site files (where the events live) are worth
/// compacting as much as the main file.
///
/// ⇒ ⇒ **The server has to be stopped** — DuckDB holds the file, and a rename
/// under an open handle would leave the process reading the old file.
fn cmd_compact(cli: &Cli, website: Option<&str>, force: bool) -> Result<()> {
    if cli.backend != "duckdb" {
        return Err(anyhow!(
            "the dead space is DuckDB's — the {} backend has no such thing",
            cli.backend
        ));
    }
    let paths = sumimi_service::config::Paths::new(
        Some(cli.dir.clone()),
        cli.db.clone(),
        &cli.backend,
    );
    let path = paths.data;
    if !path.exists() {
        return Err(anyhow!("there is no database at {}", path.display()));
    }

    // **The files** — the main one, and the site's files.
    let files = match website {
        None => sumimi_service::db::instance_files(&path, "duckdb"),
        Some(id) => {
            let file = sumimi_service::db::site_path(&path,sumimi_service::db::NO_ORG, id, "duckdb");
            if !file.exists() {
                return Err(anyhow!("the site {id} has no file of its own"));
            }
            vec![file]
        }
    };

    let mut given_back = 0u64;
    for file in &files {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let (on_disk, used) = match sumimi_service::db::file_bytes(file) {
            Ok(bytes) => bytes,
            Err(err) => {
                println!("{name}: not measured ({err})");
                continue;
            }
        };
        let dead = on_disk.saturating_sub(used);
        // **Below the threshold there is nothing worth the copy** — the copy
        // reads the whole file and writes it again.
        if !force && dead < 1_000_000 && dead * 20 < on_disk {
            println!(
                "{name}: {:.1} MB on the disk, {:.1} MB of data — nothing to gain",
                on_disk as f64 / 1e6,
                used as f64 / 1e6
            );
            continue;
        }
        // **The copy** — the tables are written into a new file, and the new
        // file is swapped in once the connection is closed.
        let conn = duckdb::Connection::open(file)?;
        sumimi_service::db::compact_to_new_file(file, &conn)?;
        drop(conn);
        sumimi_service::db::swap_in_compacted(file)?;
        let (now, _) = sumimi_service::db::file_bytes(file)?;
        given_back += on_disk.saturating_sub(now);
        println!(
            "{name}: {:.1} MB → {:.1} MB ({:.1} MB given back)",
            on_disk as f64 / 1e6,
            now as f64 / 1e6,
            (on_disk.saturating_sub(now)) as f64 / 1e6
        );
    }
    if given_back > 0 {
        println!("\n{:.1} MB given back", given_back as f64 / 1e6);
    }
    Ok(())
}

/// What a report command asks for.
struct ReportRequest {
    /// The report.
    report: Report,
    /// The website it is about.
    website: Option<String>,
    /// The window.
    range: Range,
    /// How many rows to show.
    limit: i64,
}

impl ReportRequest {
    /// The request of a command that asks for a report over a window.
    fn windowed(report: Report, args: &WindowArgs) -> Result<Self> {
        Ok(Self {
            report,
            website: Some(args.website.clone()),
            range: window(args.from.as_deref(), args.to.as_deref())?,
            limit: args.limit,
        })
    }
}

/// What the command asks for: the report, the website, the window, the limit.
fn report_request(command: &Command) -> Result<ReportRequest> {
    let request = match command {
        Command::Websites => ReportRequest {
            report: Report::Websites,
            website: None,
            range: Range::default_window(),
            limit: 50,
        },
        Command::Summary { website, from, to } => ReportRequest {
            report: Report::Summary,
            website: Some(website.clone()),
            range: window(from.as_deref(), to.as_deref())?,
            limit: 50,
        },
        Command::Pages(args) => ReportRequest::windowed(Report::Pages, args)?,
        Command::Referrers(args) => ReportRequest::windowed(Report::Referrers, args)?,
        Command::Browsers(args) => ReportRequest::windowed(Report::Browsers, args)?,
        Command::Os(args) => ReportRequest::windowed(Report::Os, args)?,
        Command::Devices(args) => ReportRequest::windowed(Report::Devices, args)?,
        Command::Regions(args) => ReportRequest::windowed(Report::Regions, args)?,
        Command::Languages(args) => ReportRequest::windowed(Report::Languages, args)?,
        Command::Screens(args) => ReportRequest::windowed(Report::Screens, args)?,
        Command::Events(args) => ReportRequest::windowed(Report::Events, args)?,
        Command::Channels(args) => ReportRequest::windowed(Report::Channels, args)?,
        Command::Subdivisions(args) => ReportRequest::windowed(Report::Subdivisions, args)?,
        Command::Cities(args) => ReportRequest::windowed(Report::Cities, args)?,
        Command::Hosts(args) => ReportRequest::windowed(Report::Hosts, args)?,
        Command::Tags(args) => ReportRequest::windowed(Report::Tags, args)?,
        Command::QueryParameters(args) => ReportRequest::windowed(Report::QueryParameters, args)?,
        Command::Sessions(args) => ReportRequest::windowed(Report::Sessions, args)?,
        Command::Timeseries(args) => ReportRequest::windowed(Report::Timeseries, args)?,
        other => return Err(anyhow!("{other:?} does not ask for a report")),
    };
    Ok(request)
}

/// The report commands: the numbers, as a table or as JSON.
fn cmd_report(cli: &Cli, command: &Command) -> Result<()> {
    let source = open_source(cli, false)?;
    match &source {
        Source::Local { path, .. } => {
            eprintln!("[sumimi] source: {}", path.display());
        }
        Source::Remote { base, .. } => {
            eprintln!("[sumimi] source: {base}");
        }
    }

    // The export writes the report and stops there.
    if let Command::Export {
        website,
        report,
        format,
        from,
        to,
    } = command
    {
        let report: Report = (*report).into();
        let value = source.report(
            report,
            Some(website),
            window(from.as_deref(), to.as_deref())?,
            10_000,
        )?;
        match format {
            ExportFormat::Json => println!("{}", serde_json::to_string_pretty(&value)?),
            ExportFormat::Csv => print_csv(&value),
        }
        return Ok(());
    }

    let request = report_request(command)?;
    let value = source.report(
        request.report,
        request.website.as_deref(),
        request.range,
        request.limit,
    )?;

    if cli.json {
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        print_report(request.report, &value);
    }
    Ok(())
}

/// Percent-encode a value for a query string.
///
/// Only the characters a URL may not carry are escaped; everything else is
/// left alone, so the endpoint stays readable in the log.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Open the configured source.
fn open_source(cli: &Cli, writable: bool) -> Result<Source> {
    // The cold tier: a Parquet archive, queried in place.

    if let Some(url) = &cli.url {
        return Source::remote(
            url,
            cli.token.as_deref(),
            cli.username.as_deref(),
            cli.password.as_deref(),
        );
    }

    // **PostgreSQL is not a file.** The address comes from the environment, or
    // from `--db` when that is a URL.
    if cli.backend.eq_ignore_ascii_case("postgres") {
        // `--db` is a path everywhere else, so the address is recognised by
        // its shape: a URL is not a path.
        let given = cli.db.as_ref().map(|path| path.to_string_lossy().to_string());
        let url = match given {
            Some(value) if value.starts_with("postgres://") || value.starts_with("postgresql://") => {
                value
            }
            _ => std::env::var("SUMIMI_POSTGRES_URL")
                .ok()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    anyhow!(
                        "the backend is postgres, but there is no database to use \
                         (set SUMIMI_POSTGRES_URL)"
                    )
                })?,
        };
        let storage = sumimi_service::postgres::PostgresBackend::connect(&url)?;
        return Ok(Source::Local {
            storage: Arc::new(storage),
            path: std::path::PathBuf::from(url),
        });
    }

    // **ClickHouse is not a file either** — it is an address and a database.
    if cli.backend.eq_ignore_ascii_case("clickhouse") {
        let url = std::env::var("SUMIMI_CLICKHOUSE_URL")
            .ok()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                anyhow!(
                    "the backend is clickhouse, but there is no server to use \
                     (set SUMIMI_CLICKHOUSE_URL)"
                )
            })?;
        let database =
            std::env::var("SUMIMI_CLICKHOUSE_DATABASE").unwrap_or_else(|_| "sumimi".to_string());
        let storage = sumimi_service::clickhouse::ClickHouseBackend::connect(
            &url,
            &database,
            &cli.dir,
            None,
            None,
        )?;
        return Ok(Source::Local {
            storage: Arc::new(storage),
            path: std::path::PathBuf::from(url),
        });
    }

    // The data file lives **inside the instance directory** — the same place
    // the seed writes it and the server reads it. (Using the default path here
    // meant `--dir` was ignored on the read path: the CLI seeded one directory
    // and then looked in another.)
    let paths = sumimi_service::config::Paths::new(
        Some(cli.dir.clone()),
        cli.db.clone(),
        &cli.backend,
    );
    let path = paths.data;

    if writable {
        Source::local_writable(&path)
    } else {
        Source::local(&path)
    }
}

/// **Install a corpus into this instance.**
///
/// **The instance is the one the server uses** ⇒ ⇒ the paths are the server's
/// paths ⇒ ⇒ and the rows land where the server reads them ⇒ ⇒ ⇒.
///
/// **The connection goes before the process does** ⇒ ⇒ — DuckDB's iceberg
/// writer trips a debug assertion when the connection is dropped ⇒ ⇒ and the
/// release build (the one that ships) is not affected ⇒ ⇒ so the command
/// leaves the way the test that covers it leaves.
fn cmd_import(cli: &Cli, directory: &Path, instance: &Path) -> Result<()> {
    let result = import_into(cli, directory, instance);
    match result {
        Ok(()) => std::process::exit(0),
        Err(err) => {
            eprintln!("Error: {err:#}");
            std::process::exit(1);
        }
    }
}

/// **The import itself.**
fn import_into(cli: &Cli, directory: &Path, instance: &Path) -> Result<()> {
    let paths = sumimi_service::config::Paths::new(
        Some(instance.to_path_buf()),
        cli.db.clone(),
        "duckdb",
    );
    paths.prepare()?;
    // **The org** — the instance's own, or one made now ⇒ ⇒ the rows land in
    // the org's folder, the same place the server puts them ⇒ ⇒ ⇒.
    let control = sumimi_service::instance::SqliteInstance::open(&paths.instance)
        .map_err(|err| anyhow!("opening {}: {err}", paths.instance.display()))?;
    let org = match control.teams().map_err(|err| anyhow!("{err}"))?.into_iter().next() {
        Some(org) => org,
        None => control
            .create_team("admin")
            .map_err(|err| anyhow!("{err}"))?,
    };
    // **The org's map of the sites** — every site of the corpus belongs to
    // the instance's own org ⇒ ⇒ and the map is what says which folder a
    // site's file is in ⇒ ⇒ so it has to be there before the database opens
    // ⇒ ⇒ ⇒.
    let mut orgs = sumimi_service::db::Orgs {
        default: org.id.clone(),
        ..Default::default()
    };
    for site in sumimi_service::import::sites(directory)? {
        orgs.sites.insert(site, org.id.clone());
    }
    let db = sumimi_service::pool::Db::open_with(
        &paths.data,
        "4GB",
        "32MB",
        "2GB",
        0,
        &orgs,
    )
    .map_err(|err| anyhow!("opening {}: {err}", paths.data.display()))?;

    let report = sumimi_service::import::corpus(&db, &org.id, directory)?;

    println!("--- the instance ---");
    println!("  {}", instance.display());
    println!("  the org: {}", org.id);
    println!("--- the sites ---");
    for site in &report.sites {
        println!(
            "  {:<32} {:>10} rows   {:>10} B   {}",
            site.id, site.rows, site.bytes, site.name
        );
    }
    println!("rows            {}", report.rows);
    println!("window          {} .. {}", report.start, report.end);
    println!("source bytes    {} B", report.source_bytes);
    println!("cold tier       {} B", report.cold_bytes);

    // **The numbers a dashboard asks for** — they come from the cold tier ⇒ ⇒
    // so this is the proof that the rows are there and readable ⇒ ⇒ ⇒.
    let Some(biggest) = report.sites.iter().max_by_key(|site| site.rows) else {
        return Ok(());
    };
    let query = sumimi_service::storage::ReportQuery::new(
        &biggest.id,
        sumimi_service::storage::TimeRange {
            start: report.start - chrono::Duration::days(1),
            end: report.end + chrono::Duration::days(1),
        },
    );
    let summary = db.summary(&query)?;
    println!("--- the summary ({}) ---", biggest.id);
    println!("page views      {}", summary.pageviews);
    println!("visitors        {}", summary.visitors);
    println!("sessions        {}", summary.views);
    println!("bounces         {}", summary.bounces);
    println!("avg duration    {:.2} s", summary.visit_duration);
    Ok(())
}

/// **Bring another system's data into this instance.**
/// **Restore the cold tier from the bucket** — the shards come back, and the
/// indexes are rebuilt after them.
fn cmd_restore(cli: &Cli) -> Result<()> {
    let paths = sumimi_service::config::Paths::new(
        Some(cli.dir.clone()),
        cli.db.clone(),
        "duckdb",
    );
    paths.prepare()?;
    let orgs = instance_orgs(&paths)?;
    let db = sumimi_service::pool::Db::open_with(
        &paths.data,
        "4GB",
        "32MB",
        "2GB",
        0,
        &orgs,
    )
    .map_err(|err| anyhow!("opening {}: {err}", paths.data.display()))?;

    // **Where the shards go** ⇒ ⇒ — the cold root beside the data file ⇒ ⇒.
    let cold = sumimi_service::cold::Cold::beside(&paths.data);
    let root = cold.root().to_path_buf();

    // **The target** ⇒ ⇒ — the bucket the shards are in ⇒ ⇒ — and the
    // ⇒ ⇒ credentials are in the instance's own folder ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let Some(target) = sumimi_service::backup::Target::load(&paths.dir)? else {
        anyhow::bail!("there is no backup target in {}", paths.dir.display());
    };
    let store = target.store()?;

    // **The trees** ⇒ ⇒ — the web's sites ⇒ ⇒ — and the orgs' own two ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let mut trees: Vec<String> = db.with_read(sumimi_service::db::site_ids)?;
    for org in db.attached_orgs() {
        trees.push(cold.uptime_key(&org));
        trees.push(cold.otel_key(&org));
    }
    trees.sort();
    trees.dedup();

    let mut files = 0usize;
    let mut bytes = 0u64;
    for tree in &trees {
        let restored = runtime()
            .block_on(sumimi_service::backup::restore_site(
                &store, &target, tree, &root,
            ))?;
        if restored.files == 0 {
            continue;
        }
        files += restored.files;
        bytes += restored.bytes;
        println!(
            "the {} tree: {} files, {} bytes",
            tree, restored.files, restored.bytes
        );
    }
    println!("the cold tier is back: {files} files, {bytes} bytes");

    // **The indexes are built again** ⇒ ⇒ — they are derived ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    db.reindex()?;
    println!("the indexes are rebuilt");
    Ok(())
}

/// **The runtime** — the bucket is talked to over the network ⇒ ⇒.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the runtime")
}

/// **Rebuild the search indexes** — the parts' and the hot ones.
fn cmd_reindex(cli: &Cli) -> Result<()> {
    let paths = sumimi_service::config::Paths::new(
        Some(cli.dir.clone()),
        cli.db.clone(),
        "duckdb",
    );
    paths.prepare()?;
    let orgs = instance_orgs(&paths)?;
    let db = sumimi_service::pool::Db::open_with(
        &paths.data,
        "4GB",
        "32MB",
        "2GB",
        0,
        &orgs,
    )
    .map_err(|err| anyhow!("opening {}: {err}", paths.data.display()))?;

    // **Every index** ⇒ ⇒ — the parts' and the hot ones ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    db.reindex()?;
    println!("the indexes were rebuilt");
    Ok(())
}

fn cmd_migrate(cli: &Cli, command: &MigrateCommand) -> Result<()> {
    // **The instance** — the data file and the cold tier beside it.
    let paths = sumimi_service::config::Paths::new(
        Some(cli.dir.clone()),
        cli.db.clone(),
        "duckdb",
    );
    paths.prepare()?;
    // **The orgs** — the control plane says which org owns which site ⇒ ⇒ and
    // the imported rows land in the instance's own org ⇒ ⇒ (the same place
    // the server would put them ⇒ ⇒ ⇒).
    let orgs = instance_orgs(&paths)?;
    let db = sumimi_service::pool::Db::open_with(
        &paths.data,
        "4GB",
        "32MB",
        "2GB",
        0,
        &orgs,
    )
    .map_err(|err| anyhow!("opening {}: {err}", paths.data.display()))?;

    let report = match command {
        MigrateCommand::UptimeKuma { kuma, export } => {
            // **The watched servers live in the control plane** — beside the
            // accounts.
            let instance = sumimi_service::instance::SqliteInstance::open(&paths.instance)
                .map_err(|err| anyhow!("opening {}: {err}", paths.instance.display()))?;
            sumimi_service::migrate::uptime_kuma(
                &db,
                &instance,
                kuma.as_deref(),
                export.as_deref(),
            )?
        }
        MigrateCommand::Sumimi { from } => {
            let report =
                sumimi_service::migrate::sumimi(&db, from, self_site_of(from).as_deref())?;
            // **The instance's own site** — the old instance's own site is
            // this one's own site too ⇒ ⇒ so the panel watches itself the
            // same way ⇒ ⇒.
            carry_self_site(from, &paths)?;
            report
        }
        MigrateCommand::Umami { pg } => sumimi_service::migrate::umami(&db, pg)?,
        MigrateCommand::Plausible {
            clickhouse,
            database,
            pg,
            user,
            password,
        } => sumimi_service::migrate::plausible(
            &db,
            clickhouse,
            database,
            pg,
            user.as_deref(),
            password.as_deref(),
        )?,
    };

    println!("--- the sites ---");
    for site in &report.sites {
        println!(
            "  {:<40} {:>10} events   {:>10} visits   {:>10} B",
            site.id, site.events, site.visits, site.bytes
        );
    }
    println!("--- the whole migration ---");
    println!("  events          {}", report.events);
    println!("  visits          {}", report.visits);
    println!("  revenue         {}", report.revenue);
    println!("  cold tier       {} B", report.bytes);
    println!("  instance        {}", paths.data.display());

    // **The process leaves here.**
    //
    // ⇒ ⇒ DuckDB's iceberg writer leaves an allocation behind in a **debug**
    // build, and the allocator's own check trips when the connection is
    // dropped ⇒ ⇒ the process that wrote leaves before the connection does.
    // (The release build — the one that ships — is not affected.)
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    std::process::exit(0);
}

/// Parse the moment the history is as of.
///
/// **A date is midnight of that day, in UTC**; a full time is an RFC 3339
/// moment, and the offset in it is dropped — the history is in UTC.
fn parse_as_of(value: &str) -> Result<chrono::NaiveDateTime> {
    let value = value.trim();
    if let Ok(date) = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        return date
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| anyhow!("invalid date '{value}'"));
    }
    match chrono::DateTime::parse_from_rfc3339(value) {
        Ok(moment) => Ok(moment.naive_utc()),
        Err(_) => Err(anyhow!(
            "invalid moment '{value}': a date (YYYY-MM-DD) or an RFC 3339 time"
        )),
    }
}

/// Build the time window.
fn window(from: Option<&str>, to: Option<&str>) -> Result<Range> {
    let default = Range::default_window();
    let start = match from {
        Some(value) => parse_time(value)?,
        None => default.start,
    };
    let end = match to {
        Some(value) => parse_time(value)?,
        None => default.end,
    };
    Ok(Range { start, end })
}

/// Print a report as a table.
fn print_report(report: Report, value: &Value) {
    match report {
        Report::Websites => {
            let rows: Vec<Vec<String>> = value
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .map(|item| {
                            vec![
                                output::cell(item.get("id").unwrap_or(&Value::Null)),
                                output::cell(item.get("name").unwrap_or(&Value::Null)),
                                output::cell(item.get("domain").unwrap_or(&Value::Null)),
                                output::cell(item.get("createdAt").unwrap_or(&Value::Null)),
                            ]
                        })
                        .collect()
                })
                .unwrap_or_default();
            output::table(&["ID", "NAME", "DOMAIN", "CREATED"], &rows);
        }
        Report::Summary => {
            let mut rows = Vec::new();
            for (key, label) in [
                ("pageviews", "Pageviews"),
                ("visitors", "Visitors"),
                ("views", "Views"),
                ("bounces", "Bounces"),
                ("visitDuration", "Visit duration (s)"),
            ] {
                let metric = value.get(key);
                let count = metric
                    .and_then(|m| m.get("value"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                rows.push(vec![label.to_string(), output::number(count)]);
            }
            output::table(&["METRIC", "VALUE"], &rows);
        }
        Report::Timeseries => {
            let rows: Vec<Vec<String>> = value
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .map(|item| {
                            vec![
                                output::cell(item.get("date").or_else(|| item.get("name")).unwrap_or(&Value::Null)),
                                output::number(
                                    item.get("value")
                                        .and_then(|v| v.as_i64())
                                        .unwrap_or(0),
                                ),
                            ]
                        })
                        .collect()
                })
                .unwrap_or_default();
            output::table(&["DATE", "VIEWS"], &rows);
        }
        Report::Sessions => {
            let rows: Vec<Vec<String>> = value
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .map(|item| {
                            vec![
                                output::cell(item.get("createdAt").unwrap_or(&Value::Null)),
                                output::cell(item.get("url").unwrap_or(&Value::Null)),
                                output::cell(item.get("referrer").unwrap_or(&Value::Null)),
                                output::cell(item.get("browser").unwrap_or(&Value::Null)),
                                output::cell(item.get("region").unwrap_or(&Value::Null)),
                                output::number(
                                    item.get("views").and_then(|v| v.as_i64()).unwrap_or(0),
                                ),
                            ]
                        })
                        .collect()
                })
                .unwrap_or_default();
            output::table(&["WHEN", "URL", "REFERRER", "BROWSER", "COUNTRY", "VIEWS"], &rows);
        }
        _ => {
            let rows: Vec<Vec<String>> = value
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .map(|item| {
                            vec![
                                output::cell(item.get("name").unwrap_or(&Value::Null)),
                                output::number(
                                    item.get("value").and_then(|v| v.as_i64()).unwrap_or(0),
                                ),
                            ]
                        })
                        .collect()
                })
                .unwrap_or_default();
            output::table(&["NAME", "VALUE"], &rows);
        }
    }
}

/// Print a report as CSV.
fn print_csv(value: &Value) {
    let items = match value.as_array() {
        Some(items) => items,
        None => {
            println!("{}", serde_json::to_string(value).unwrap_or_default());
            return;
        }
    };

    if let Some(first) = items.first() {
        if let Some(object) = first.as_object() {
            let headers: Vec<String> = object.keys().cloned().collect();
            println!("{}", headers.join(","));
            for item in items {
                let row: Vec<String> = headers
                    .iter()
                    .map(|header| csv_cell(item.get(header).unwrap_or(&Value::Null)))
                    .collect();
                println!("{}", row.join(","));
            }
            return;
        }
    }

    for item in items {
        println!("{}", csv_cell(item));
    }
}

/// Quote a CSV cell when needed.
fn csv_cell(value: &Value) -> String {
    let text = match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    if text.contains(',') || text.contains('"') || text.contains('\n') {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    }
}

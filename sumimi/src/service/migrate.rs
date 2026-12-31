//! The migration: **Umami's or Plausible's data becomes an instance's cold
//! tier**.
//!
//! **One command, one process, nothing to download.** The customer has the
//! product; the product has its own engine; and the engine can ask the source
//! database directly:
//!
//! * **PostgreSQL** — DuckDB's own `postgres` extension reads it. No `psql`,
//!   no CSV pipe, no second tool.
//! * **ClickHouse** — its HTTP interface. There is no DuckDB extension for
//!   it, and the product already has an HTTP client in the tree ⇒ ⇒ nothing is
//!   installed either.
//!
//! # Where the rows go
//!
//! **The cold tier, as standard Iceberg tables** — one per site. The reports
//! read them (the cold tier is read as one table with the hot rows), and any
//! Iceberg reader reads them too (`iceberg_scan`, Spark, Snowflake).
//!
//! ⇒ ⇒ The rows are **not** loaded into the DuckDB file: the product's path
//! from a competitor's data to a running instance does not turn it into
//! DuckDB rows; the rows go where the rows that age out go anyway.
//!
//! # How it runs
//!
//! **The shape is computed once**, into a Parquet file ⇒ ⇒ the source is read
//! **once**, and the sites are cut out of the result. (The source is read
//! once per site otherwise, and a database with eight sites is read eight
//! times.)
//!
//! # The ids
//!
//! **They are ours, and they are made by the product's own function.**
//!
//! ⇒ ⇒ The instance half comes from `event_id::compose_version` — the same
//! half every id of this instance carries — and the SQL only appends the
//! counter, which is what `compose_version` does with it too. ⇒ ⇒ The ids of
//! the imported rows are the ids the product would have written itself, and
//! the two id spaces (the events' and the visits') cannot collide.
//!
//! ⇒ ⇒ The counters **start above** the ones the instance has already used
//! and are **raised** to the last one the migration used ⇒ ⇒ the rows that
//! come after the import do not repeat its ids.

use std::io::BufRead as _;

use anyhow::{Context, Result};
use duckdb::types::Value;
use duckdb::Connection;

use crate::service::pool::Db;

/// The script that shapes Umami's rows.
const UMAMI_SQL: &str = include_str!("migrate/umami.sql");

/// The script that shapes Plausible's rows.
const PLAUSIBLE_SQL: &str = include_str!("migrate/plausible.sql");

/// **The name the source database is attached under.**
const UMAMI_ALIAS: &str = "umami_source";

/// **The name the sites' database is attached under.**
const PLAUSIBLE_ALIAS: &str = "plausible_sites";

/// **The table Plausible's events are read into.**
const PLAUSIBLE_EVENTS: &str = "plausible_events";

/// What the migration did, for one site.
#[derive(Debug, Clone)]
pub struct Site {
    /// The site's id — the one the rows carry.
    pub id: String,
    /// The site's name.
    pub name: String,
    /// The site's domain.
    pub domain: Option<String>,
    /// How many events went in.
    pub events: i64,
    /// How many visits went in.
    pub visits: i64,
    /// How many revenue records went in.
    pub revenue: i64,
    /// How many bytes the site's Iceberg table took.
    pub bytes: u64,
}

/// What the migration did.
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// The sites, one by one.
    pub sites: Vec<Site>,
    /// How many events went in — of all the sites.
    pub events: i64,
    /// How many visits went in — of all the sites.
    pub visits: i64,
    /// How many revenue records went in — of all the sites.
    pub revenue: i64,
    /// How many bytes the cold tier took.
    pub bytes: u64,
}

/// **Umami's PostgreSQL becomes the instance's cold tier.**
///
/// The database is asked through DuckDB's `postgres` extension ⇒ ⇒ the URL is
/// the usual `postgresql://user:password@host/dbname`, and the database has
/// to be reachable from the machine the product runs on.
pub fn umami(db: &Db, source: &str) -> Result<Report> {
    let half = Half::of(db);
    let work = Work::new("umami")?;

    // **The sites and the shape** — read once, out of Umami's own database.
    let (sites, shaped) = db.with_write(|conn| {
        room(conn)?;
        attach_postgres(conn, UMAMI_ALIAS, source)?;
        read_umami(conn)?;

        // **The sites** — Umami's own rows, minus the ones that were deleted.
        let sites: Result<Vec<(String, String, Option<String>)>> = {
            let mut stmt = conn.prepare(&format!(
                "SELECT website_id::VARCHAR, name, domain FROM {UMAMI_ALIAS}.website \
                 WHERE deleted_at IS NULL ORDER BY created_at"
            ))?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        };

        // **The shape** — computed once, into a Parquet file.
        let script = shape(
            UMAMI_SQL,
            &[
                ("{umami}", UMAMI_ALIAS),
                ("{event_hex}", &half.events),
                ("{visit_hex}", &half.visits),
                ("{event_offset}", &half.event_offset.to_string()),
                ("{visit_offset}", &half.visit_offset.to_string()),
            ],
        );
        let shaped = work.events();
        conn.execute_batch(&format!(
            "COPY ({script}) TO '{shaped}' (FORMAT PARQUET, COMPRESSION zstd)"
        ))
        .context("shaping Umami's rows")?;
        Ok((sites?, shaped))
    })?;

    // **The sites are registered** ⇒ ⇒ — before their rows are cut ⇒ ⇒ —
    // because the rows land in the site's **cold tree** ⇒ ⇒ and that tree is
    // in the org's folder ⇒ ⇒ ⇒.
    for (id, name, domain) in &sites {
        register_site(db, id, name, domain.as_deref())?;
    }

    // **The rows are cut**, site by site.
    let mut report = Report::default();
    db.with_write(|conn| {
        let run = Run {
            conn,
            db,
            half: &half,
            work: &work,
            shaped: shaped.clone(),
        };
        for (id, name, domain) in sites {
            let site = cut_site(&run, &id, &name, domain)?;
            report.events += site.events;
            report.visits += site.visits;
            report.revenue += site.revenue;
            report.sites.push(site);
        }
        Ok(())
    })?;

    raise(db, &half, &report)?;
    report.bytes = db.cold().roots().iter().map(|root| size_of_tree(root)).sum();
    for site in &mut report.sites {
        site.bytes = size_of_tree(&db.cold().iceberg_table_dir(&site.id, "website_event"));
    }
    Ok(report)
}

/// **Plausible's ClickHouse and PostgreSQL become the instance's cold tier.**
///
/// The events are in ClickHouse and the sites in PostgreSQL ⇒ ⇒ both are
/// asked: the events over ClickHouse's HTTP interface, the sites through
/// DuckDB's `postgres` extension.
pub fn plausible(
    db: &Db,
    clickhouse: &str,
    database: &str,
    sites: &str,
    user: Option<&str>,
    password: Option<&str>,
) -> Result<Report> {
    let half = Half::of(db);
    let work = Work::new("plausible")?;

    // **The sites and the shape** — read once, out of Plausible's own
    // databases.
    let (site_list, shaped) = db.with_write(|conn| {
        room(conn)?;
        attach_postgres(conn, PLAUSIBLE_ALIAS, sites)?;
        read_sites(conn)?;
        read_clickhouse(conn, clickhouse, database, user, password)?;

        // **The sites** — Plausible's own rows, and the ones its events
        // mention but its database does not have.
        //
        // ⇒ ⇒ A site that was deleted (or a database that was moved) still
        // has rows ⇒ ⇒ those rows keep their number as their name ⇒ ⇒ the
        // rows are not lost.
        let site_list: Result<Vec<(String, String)>> = {
            let mut stmt = conn.prepare(&format!(
                "SELECT id::VARCHAR, domain FROM {PLAUSIBLE_ALIAS}.sites ORDER BY id"
            ))?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }

            let mut stmt = conn.prepare(&format!(
                "SELECT DISTINCT site_id::VARCHAR AS id FROM {PLAUSIBLE_EVENTS} ORDER BY 1"
            ))?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            for row in rows {
                let id = row?;
                // **The site's own number** — the database has it under
                // another name, and that name is the one the rows carry.
                if !out.iter().any(|(known, _)| *known == id) {
                    out.push((id.clone(), format!("site-{id}")));
                }
            }
            Ok(out)
        };

        // **The shape** — computed once, into a Parquet file.
        let script = shape(
            PLAUSIBLE_SQL,
            &[
                ("{events}", PLAUSIBLE_EVENTS),
                ("{pg}", PLAUSIBLE_ALIAS),
                ("{event_hex}", &half.events),
                ("{visit_hex}", &half.visits),
                ("{event_offset}", &half.event_offset.to_string()),
                ("{visit_offset}", &half.visit_offset.to_string()),
            ],
        );
        let shaped = work.events();
        conn.execute_batch(&format!(
            "COPY ({script}) TO '{shaped}' (FORMAT PARQUET, COMPRESSION zstd)"
        ))
        .context("shaping Plausible's rows")?;
        Ok((site_list?, shaped))
    })?;

    // **The sites are registered** ⇒ ⇒ — before their rows are cut ⇒ ⇒ —
    // because the rows land in the site's **cold tree** ⇒ ⇒ and that tree is
    // in the org's folder ⇒ ⇒ ⇒.
    for (_id, domain) in &site_list {
        register_site(db, domain, domain, Some(domain.as_str()))?;
    }

    // **The rows are cut**, site by site.
    let mut report = Report::default();
    db.with_write(|conn| {
        let run = Run {
            conn,
            db,
            half: &half,
            work: &work,
            shaped: shaped.clone(),
        };
        for (_id, domain) in site_list {
            let site = cut_site(&run, &domain, &domain, Some(domain.clone()))?;
            report.events += site.events;
            report.visits += site.visits;
            report.revenue += site.revenue;
            report.sites.push(site);
        }
        Ok(())
    })?;

    raise(db, &half, &report)?;
    report.bytes = db.cold().roots().iter().map(|root| size_of_tree(root)).sum();
    for site in &mut report.sites {
        site.bytes = size_of_tree(&db.cold().iceberg_table_dir(&site.id, "website_event"));
    }
    Ok(report)
}

/// **Cut one site's rows out of the shaped file** — the events and the
/// revenue — and write them as the site's Iceberg tables.
fn cut_site(run: &Run, id: &str, name: &str, domain: Option<String>) -> Result<Site> {
    let escaped = id.replace('\'', "''");
    let shaped = run.shaped();
    let events = crate::service::cold::write_iceberg(
        run.conn,
        run.db.cold(),
        id,
        "website_event",
        &format!("SELECT * FROM read_parquet('{shaped}') WHERE website_id = '{escaped}'"),
    )?;

    // **The visits** — how many the site's rows hold.
    let glob = run
        .db
        .cold()
        .iceberg_data_glob(id, "website_event")
        .to_string_lossy()
        .replace('\'', "''");
    let visits: i64 = run
        .conn
        .query_row(
            &format!("SELECT count(DISTINCT visit_id) FROM read_parquet('{glob}')"),
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);

    // **The revenue** — the rows that earn something.
    let revenue_source = revenue_source(run.work, id, run.half);
    let revenue = crate::service::cold::write_iceberg(
        run.conn,
        run.db.cold(),
        id,
        "revenue",
        &format!("SELECT * FROM ({revenue_source}) WHERE website_id = '{escaped}'"),
    )?;

    Ok(Site {
        id: id.to_string(),
        name: name.to_string(),
        domain,
        events,
        visits,
        revenue,
        bytes: 0,
    })
}

/// **The migration's own state** — the connection, the instance, the ids and
/// the working directory.
struct Run<'a> {
    /// The connection the whole migration runs on.
    conn: &'a Connection,
    /// The instance the rows go into.
    db: &'a Db,
    /// The instance's halves and the counters.
    half: &'a Half,
    /// The working directory.
    work: &'a Work,
    /// The shaped file — the rows, in our shape.
    shaped: String,
}

impl Run<'_> {
    /// **The shaped file**, quoted for the SQL.
    fn shaped(&self) -> &str {
        &self.shaped
    }
}

/// **The revenue rows of one site** — the source's own revenue table, with
/// the ids rewritten with the numbering the events got.
fn revenue_source(work: &Work, id: &str, half: &Half) -> String {
    let escaped = id.replace('\'', "''");
    let events = work.events_escaped();
    match work.kind {
        Source::Umami => format!(
            r#"SELECT
                   row_number() OVER (ORDER BY r.created_at) AS id,
                   r.website_id::VARCHAR AS website_id,
                   p.visit_id AS visit_id,
                   p.event_id AS event_id,
                   r.event_name,
                   r.currency,
                   r.revenue,
                   CAST(r.created_at AS TIMESTAMP) AS created_at
               FROM postgres_query('{UMAMI_ALIAS}', 'SELECT * FROM revenue') r
               LEFT JOIN read_parquet('{events}') p ON p.old_event_id = r.event_id
               WHERE r.website_id = '{escaped}'"#
        ),
        Source::Plausible => format!(
            r#"SELECT
                   row_number() OVER (ORDER BY created_at, event_id) AS id,
                   website_id,
                   visit_id,
                   event_id,
                   CASE WHEN event_name IS NULL THEN NULL ELSE event_name END AS event_name,
                   revenue_currency AS currency,
                   revenue_amount AS revenue,
                   created_at
               FROM read_parquet('{events}')
               WHERE revenue_amount IS NOT NULL AND website_id = '{escaped}'"#
        ),
    }
    .replace("{event_hex}", &half.events)
    .replace("{visit_hex}", &half.visits)
}

/// **Which source the migration is reading.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Umami,
    Plausible,
}

/// **The working directory of one migration** — the shaped file, and whatever
/// else it needs.
struct Work {
    /// Which source it is.
    kind: Source,
    /// The directory.
    dir: std::path::PathBuf,
}

impl Work {
    /// **A working directory** — under the system's temporary directory, and
    /// gone when the migration is.
    fn new(kind: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!(
            "sumimi-migrate-{kind}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Work {
            kind: match kind {
                "plausible" => Source::Plausible,
                _ => Source::Umami,
            },
            dir,
        })
    }

    /// **The shaped file** — the rows, in our shape.
    fn events(&self) -> String {
        self.dir
            .join("website_event.parquet")
            .to_string_lossy()
            .replace('\'', "''")
    }

    /// **The shaped file, quoted for the SQL.**
    fn events_escaped(&self) -> String {
        self.events()
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// **The two halves of the instance** — and the counters the import starts at.
struct Half {
    /// The event ids' half (version 8), as twenty hex characters.
    events: String,
    /// The visit ids' half (version 9), as twenty hex characters.
    visits: String,
    /// The counter the imported event ids start at.
    event_offset: u64,
    /// The counter the imported visit ids start at.
    visit_offset: u64,
}

impl Half {
    /// **The halves of this instance** — the product's own composition.
    ///
    /// ⇒ ⇒ The ten bytes are the first ten of an id the product minted, so
    /// the variant bits and the version nibble are the product's ⇒ ⇒ the SQL
    /// cannot get them wrong.
    fn of(db: &Db) -> Self {
        let instance = db.event_ids.instance();
        Half {
            events: hex_half(crate::service::event_id::compose_version(
                crate::service::event_id::VERSION,
                instance,
                0,
            )),
            visits: hex_half(crate::service::event_id::compose_version(
                crate::service::event_id::VISIT_VERSION,
                instance,
                0,
            )),
            // **The counters start above the ones in use** — the imported
            // ids and the ones the instance writes are one space.
            event_offset: db.event_ids.counter(),
            visit_offset: db.visit_ids.counter(),
        }
    }
}

/// **The first ten bytes of an id, as hex.**
fn hex_half(id: uuid::Uuid) -> String {
    id.as_bytes()[..10]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// **Put the values into a script.**
fn shape(script: &str, values: &[(&str, &str)]) -> String {
    let mut out = script.to_string();
    for (name, value) in values {
        out = out.replace(name, &value.replace('\'', "''"));
    }
    out
}

/// **Attach a PostgreSQL database** — through DuckDB's own extension.
///
/// **The extension is installed when it is not there** — it is downloaded the
/// first time it is needed, and the migration is the one moment where a
/// network is acceptable.
fn attach_postgres(conn: &Connection, alias: &str, url: &str) -> Result<()> {
    let url = url.replace('\'', "''");
    conn.execute_batch("LOAD postgres")
        .or_else(|_| conn.execute_batch("INSTALL postgres; LOAD postgres"))
        .context(
            "the PostgreSQL source is read through DuckDB's postgres extension \
             (it is downloaded the first time it is needed)",
        )?;
    conn.execute_batch(&format!(
        "ATTACH '{url}' AS {alias} (TYPE postgres, READ_ONLY)"
    ))
    .with_context(|| format!("attaching {url} as {alias}"))?;
    Ok(())
}

/// **Give the migration room.**
///
/// ⇒ ⇒ The shape sorts millions of rows and joins two of them, and the spill
/// goes to the temporary directory ⇒ ⇒ the directory's ceiling (two gigabytes
/// by default) is too small for a database with millions of rows ⇒ ⇒ it is
/// lifted here, for this one statement.
///
/// ⇒ ⇒ **The insertion order is turned off** — the rows are numbered by an
/// explicit order (`row_number() OVER (ORDER BY …)`) ⇒ ⇒ the order they are
/// written in does not matter ⇒ ⇒ and keeping it costs memory.
fn room(conn: &Connection) -> Result<()> {
    conn.execute_batch("SET max_temp_directory_size='64GB'")?;
    conn.execute_batch("SET preserve_insertion_order=false")?;
    Ok(())
}

/// **Read Umami's tables** — into tables of our own.
///
/// ⇒ ⇒ **The source is read once.** The shape reads the events twice (the
/// rows and the visits), and DuckDB's postgres extension mis-reads a uuid when
/// the same table is scanned twice in one statement ⇒ ⇒ so the rows are read
/// into DuckDB first, and everything after that is DuckDB's own work.
fn read_umami(conn: &Connection) -> Result<()> {
    for table in ["website_event", "session", "event_data"] {
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TEMP TABLE {UMAMI_ALIAS}_{table} AS \
             SELECT * FROM postgres_query('{UMAMI_ALIAS}', 'SELECT * FROM {table}')"
        ))
        .with_context(|| format!("reading Umami's {table}"))?;
    }
    Ok(())
}

/// **Read Plausible's sites** — into a table of our own.
///
/// ⇒ ⇒ The same reason as [`read_umami`]: the source is read once, and the
/// shape reads it twice.
fn read_sites(conn: &Connection) -> Result<()> {
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE {PLAUSIBLE_ALIAS}_sites AS \
         SELECT * FROM postgres_query('{PLAUSIBLE_ALIAS}', 'SELECT * FROM sites')"
    ))
    .context("reading Plausible's sites")?;
    Ok(())
}

/// **Read Plausible's events from ClickHouse**, into a table of our own.
///
/// **The rows come over HTTP, in ClickHouse's own JSON format** — the way a
/// client that has no driver writes ⇒ ⇒ and they go into a DuckDB table, so
/// the shaping is still SQL.
fn read_clickhouse(
    conn: &Connection,
    url: &str,
    database: &str,
    user: Option<&str>,
    password: Option<&str>,
) -> Result<()> {
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE {PLAUSIBLE_EVENTS} (\
           created_at BIGINT, name VARCHAR, site_id UBIGINT, user_id UBIGINT, \
           session_id UBIGINT, hostname VARCHAR, pathname VARCHAR, referrer VARCHAR, \
           referrer_source VARCHAR, country_code VARCHAR, subdivision1_code VARCHAR, \
           city VARCHAR, screen_size VARCHAR, operating_system VARCHAR, \
           operating_system_version VARCHAR, browser VARCHAR, browser_version VARCHAR, \
           utm_medium VARCHAR, utm_source VARCHAR, utm_campaign VARCHAR, \
           utm_content VARCHAR, utm_term VARCHAR, prop_keys VARCHAR, prop_values VARCHAR, \
           revenue_amount DOUBLE, revenue_currency VARCHAR)"
    ))?;

    // **The city's name** — the dictionary that holds it. A server whose data
    // directory was moved cannot read it ⇒ ⇒ the city falls back to its
    // number, and the rows are not lost.
    let query = |city: &str| {
        format!(
            "SELECT toUnixTimestamp(timestamp) AS created_at, name, site_id, user_id, session_id, \
             hostname, pathname, referrer, referrer_source, country_code, subdivision1_code, \
             {city} AS city, screen_size, operating_system, operating_system_version, browser, \
             browser_version, utm_medium, utm_source, utm_campaign, utm_content, utm_term, \
             arrayStringConcat(meta.key, '\\x1F') AS prop_keys, \
             arrayStringConcat(meta.value, '\\x1F') AS prop_values, \
             revenue_reporting_amount AS revenue_amount, \
             revenue_reporting_currency AS revenue_currency \
             FROM {database}.events_v2 \
             FORMAT JSONEachRow"
        )
    };

    // **The rows go in** — as they come, one line at a time.
    //
    // ⇒ ⇒ The answer is **streamed**, not read into a string: there are
    // millions of rows, and the body of an answer that big does not belong in
    // the memory.
    let city = "city_name";
    let mut answer = match ask(url, database, user, password, &query(city)) {
        Ok(answer) => answer,
        Err(error) => {
            tracing::warn!(
                "the city's name could not be read ({error}) — the city will be its number"
            );
            ask(
                url,
                database,
                user,
                password,
                &query("if(city_geoname_id = 0, '', city_geoname_id::VARCHAR)"),
            )?
        }
    };

    let mut appender = conn.appender(PLAUSIBLE_EVENTS)?;
    let mut rows = 0u64;
    let reader = answer.body_mut().as_reader();
    for line in std::io::BufReader::new(reader).lines() {
        let line = line.context("reading ClickHouse's answer")?;
        if line.trim().is_empty() {
            continue;
        }
        let row: serde_json::Value = serde_json::from_str(line.trim())
            .with_context(|| format!("reading ClickHouse's row: {line}"))?;
        let values = event_values(&row);
        let refs: Vec<&dyn duckdb::ToSql> =
            values.iter().map(|value| value as &dyn duckdb::ToSql).collect();
        appender.append_row(&refs[..])?;
        rows += 1;
    }
    appender.flush()?;
    tracing::info!("{rows} events came from ClickHouse");
    Ok(())
}

/// **Ask ClickHouse** — the events come back as JSON, one object per line.
fn ask(
    url: &str,
    database: &str,
    user: Option<&str>,
    password: Option<&str>,
    query: &str,
) -> Result<ureq::http::Response<ureq::Body>> {
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(3600)))
        .build()
        .new_agent();
    let mut request = agent
        .post(&format!(
            "{}/?database={database}&output_format_json_quote_64bit_integers=0&session_timezone=UTC",
            url.trim_end_matches('/')
        ))
        .header("Content-Type", "text/plain; charset=utf-8");
    if let Some(user) = user {
        request = request.header(
            "Authorization",
            format!("Basic {}", base64(format!("{user}:{}", password.unwrap_or("")))),
        );
    }
    let mut answer = request
        .send(query)
        .with_context(|| format!("asking ClickHouse at {url}"))?;
    let status = answer.status().as_u16();
    if !(200..300).contains(&status) {
        // **The server's own words** — the answer says what it refused and
        // why, and it is small.
        let text = answer
            .body_mut()
            .read_to_string()
            .context("reading ClickHouse's answer")?;
        anyhow::bail!("ClickHouse said: {}", text.trim());
    }
    Ok(answer)
}

/// **One row of ClickHouse, as the values of our table.**
fn event_values(row: &serde_json::Value) -> Vec<Value> {
    let text = |name: &str| -> Value {
        match row.get(name) {
            Some(serde_json::Value::String(text)) => Value::Text(text.clone()),
            Some(serde_json::Value::Null) | None => Value::Null,
            Some(other) => Value::Text(other.to_string()),
        }
    };
    let number = |name: &str| -> Value {
        match row.get(name) {
            Some(serde_json::Value::Number(number)) => match number.as_u64() {
                Some(value) => Value::UBigInt(value),
                None => Value::BigInt(number.as_i64().unwrap_or(0)),
            },
            _ => Value::Null,
        }
    };
    let double = |name: &str| -> Value {
        match row.get(name) {
            Some(serde_json::Value::Number(number)) => {
                Value::Double(number.as_f64().unwrap_or(0.0))
            }
            _ => Value::Null,
        }
    };
    vec![
        number("created_at"),
        text("name"),
        number("site_id"),
        number("user_id"),
        number("session_id"),
        text("hostname"),
        text("pathname"),
        text("referrer"),
        text("referrer_source"),
        text("country_code"),
        text("subdivision1_code"),
        text("city"),
        text("screen_size"),
        text("operating_system"),
        text("operating_system_version"),
        text("browser"),
        text("browser_version"),
        text("utm_medium"),
        text("utm_source"),
        text("utm_campaign"),
        text("utm_content"),
        text("utm_term"),
        text("prop_keys"),
        text("prop_values"),
        double("revenue_amount"),
        text("revenue_currency"),
    ]
}

/// **A site is registered** in the instance — under its own id.
///
/// **The org says where it goes** ⇒ ⇒ — the imported rows land in the
/// instance's own org (the default) ⇒ ⇒ and the registry says so ⇒ ⇒ so the
/// next start finds them where they are ⇒ ⇒ ⇒.
///
/// **It happens before the rows are written** ⇒ ⇒ — the rows land in the
/// site's **cold tree** ⇒ ⇒ and that tree is in the org's folder ⇒ ⇒ ⇒ — so
/// the site has to know its org before it has rows ⇒ ⇒ ⇒.
fn register_site(db: &Db, id: &str, name: &str, domain: Option<&str>) -> Result<()> {
    let org = db.org_of(id);
    db.with_write(|conn| {
        let domain = domain
            .map(|value| format!("'{}'", value.replace('\'', "''")))
            .unwrap_or_else(|| "NULL".to_string());
        conn.execute_batch(&format!(
            "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, \
                                  region_header, settings, org_id) \
             SELECT '{id}', '{name}', {domain}, now(), now(), 0, NULL, NULL, '{org}' \
             WHERE NOT EXISTS (SELECT 1 FROM website WHERE id = '{id}');",
            id = id.replace('\'', "''"),
            name = name.replace('\'', "''"),
            org = org.replace('\'', "''"),
        ))
        .map_err(|err| anyhow::anyhow!("{err}"))
    })?;
    db.set_org(id, &org);
    db.ensure_site(id)?;
    Ok(())
}

/// **The counters are raised** — the rows that come after the import must not
/// repeat its ids.
fn raise(db: &Db, half: &Half, report: &Report) -> Result<()> {
    db.event_ids
        .raise_to(half.event_offset + report.events as u64);
    db.visit_ids
        .raise_to(half.visit_offset + report.visits as u64);
    Ok(())
}

/// **An older sumimi instance becomes this one's history.**
///
/// **The rows are the same product's rows**, so they are carried over **as
/// they are** — every column, every id. Nothing is shaped, nothing is
/// rewritten: the source's ids keep the instance half they carry, and this
/// instance's own rows carry its own half, so the two id spaces cannot
/// collide.
///
/// **The source is attached read only** ⇒ ⇒ — it is somebody else's instance
/// ⇒ ⇒ and nothing of it is touched, not even its log ⇒ ⇒. ⇒ ⇒ The source's
/// server has to be stopped: DuckDB holds the file ⇒ ⇒.
///
/// **The rows go into the cold tier** — the same place the rows that age out
/// go, and the same place the other migrations put their rows ⇒ ⇒.
pub fn sumimi(
    db: &Db,
    source: &std::path::Path,
    self_site: Option<&str>,
) -> Result<Report> {
    let data = source.join("data.duckdb");

    // **The source's own registry** — attached read only.
    //
    // **It is read on its own** ⇒ ⇒ — the write lock is taken and given back
    // ⇒ ⇒ — so the registration below does not wait for a lock it already
    // holds ⇒ ⇒.
    let sites = db.with_write(|conn| {
        attach_read_only(conn, &data, OLD_MAIN)?;
        let mut sites = source_sites(conn)?;
        // **The instance's own site** — the source's registry may have lost
        // it (the layout change moved the files of the sites the registry
        // knew, and the registry's own row went with it) ⇒ ⇒ — but its
        // control plane still says which site it is ⇒ ⇒ and its file is
        // still there ⇒ ⇒. ⇒ ⇒ So it comes across too ⇒ ⇒.
        if let Some(id) = self_site {
            if !sites.iter().any(|site| site.id == id) {
                let file = source_site_file(&data, None, id);
                if file.is_some() {
                    sites.push(SourceSite {
                        id: id.to_string(),
                        name: crate::service::db::SELF_SITE_NAME.to_string(),
                        domain: None,
                        org: None,
                    });
                }
            }
        }
        Ok(sites)
    })?;

    // **The sites are registered here** — with the same ids ⇒ ⇒ so the
    // collector's website id keeps working ⇒ ⇒ and the rows land in the
    // site's own tree ⇒ ⇒.
    for site in &sites {
        register_site(db, &site.id, &site.name, site.domain.as_deref())?;
    }

    // **The rows, site by site.**
    let mut report = Report::default();
    db.with_write(|conn| {
        for source in &sites {
            let site = cut_sumimi_site(
                conn,
                db,
                &data,
                source.org.as_deref(),
                &source.id,
                &source.name,
                source.domain.as_deref(),
            )?;
            report.events += site.events;
            report.visits += site.visits;
            report.revenue += site.revenue;
            report.sites.push(site);
        }
        Ok(())
    })?;

    report.bytes = db.cold().roots().iter().map(|root| size_of_tree(root)).sum();
    for site in &mut report.sites {
        site.bytes = size_of_tree(&db.cold().iceberg_table_dir(&site.id, "website_event"));
    }
    Ok(report)
}

/// **The name the source's main file is attached under.**
const OLD_MAIN: &str = "old_instance";

/// **Attach a file read only** — the source's, which belongs to somebody
/// else.
fn attach_read_only(conn: &Connection, file: &std::path::Path, alias: &str) -> Result<()> {
    let escaped = file.to_string_lossy().replace('\'', "''");
    conn.execute_batch(&format!("ATTACH IF NOT EXISTS '{escaped}' AS {alias} (READ_ONLY)"))?;
    Ok(())
}

/// **A site of the source** — its id, its name, its domain and its org.
struct SourceSite {
    id: String,
    name: String,
    domain: Option<String>,
    org: Option<String>,
}

/// **The source's own registry** — the sites it has, and the org each is in.
fn source_sites(conn: &Connection) -> Result<Vec<SourceSite>> {
    // **The org column came with the orgs** (schema v19) ⇒ ⇒ so an older
    // file does not have it ⇒ ⇒ — the query asks for it only when it is
    // there.
    let has_org: i64 = conn.query_row(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_name = 'website' AND column_name = 'org_id'",
        [],
        |row| row.get(0),
    )?;
    let sql = if has_org > 0 {
        format!(
            "SELECT id, name, domain, org_id FROM {OLD_MAIN}.website ORDER BY created_at"
        )
    } else {
        format!(
            "SELECT id, name, domain, NULL FROM {OLD_MAIN}.website ORDER BY created_at"
        )
    };
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |row| {
        Ok(SourceSite {
            id: row.get::<_, String>(0)?,
            name: row.get::<_, String>(1)?,
            domain: row.get::<_, Option<String>>(2)?,
            org: row.get::<_, Option<String>>(3)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// **The source's rows for a site** — the hot file and the cold shards, as
/// one table.
///
/// **The hot file** is attached read only ⇒ ⇒ — it is somebody else's file ⇒ ⇒
/// — and **the cold shards** are read as they are ⇒ ⇒.
fn source_rows(
    conn: &Connection,
    db: &Db,
    data: &std::path::Path,
    org: Option<&str>,
    id: &str,
    table: &str,
) -> Result<String> {
    let mut parts: Vec<String> = Vec::new();

    if let Some(file) = source_site_file(data, org, id) {
        let alias = format!("old_site_{}", id.replace('-', "_"));
        attach_read_only(conn, &file, &alias)?;
        parts.push(format!("SELECT * FROM {alias}.{table}"));
    }

    if let Some(expr) = source_cold_expr(db, data, org, id, table) {
        parts.push(expr);
    }

    if parts.is_empty() {
        return Ok(format!("SELECT * FROM {table} WHERE false"));
    }
    Ok(parts.join(" UNION ALL BY NAME "))
}

/// **The source's file for a site** — the org's folder, or the flat tree.
fn source_site_file(
    data: &std::path::Path,
    org: Option<&str>,
    id: &str,
) -> Option<std::path::PathBuf> {
    if let Some(org) = org {
        let file = crate::service::db::site_path(data, org, id, "duckdb");
        if file.exists() {
            return Some(file);
        }
    }
    let flat = crate::service::db::sites_dir(data).join(format!("{}.duckdb", crate::service::db::site_alias(id)));
    if flat.exists() {
        return Some(flat);
    }
    None
}

/// **The source's cold rows for a site** — the org's tree, or the flat one.
fn source_cold_expr(
    db: &Db,
    data: &std::path::Path,
    org: Option<&str>,
    id: &str,
    table: &str,
) -> Option<String> {
    if let Some(org) = org {
        let dir = crate::service::db::org_cold_root(data, org).join(id);
        if let Some(expr) = db.cold().read_expr_at(&dir, table) {
            return Some(expr);
        }
    }
    // **The flat tree** — `<db>.cold/v<version>/<site>` ⇒ ⇒ the version is
    // whatever the source was written by ⇒ ⇒ so every one of them is asked.
    let name = data
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "sumimi.duckdb".to_string());
    let root = data.with_file_name(format!("{name}.cold"));
    let Ok(versions) = std::fs::read_dir(&root) else {
        return None;
    };
    let mut found: Vec<std::path::PathBuf> = versions
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    found.sort();
    for version in found {
        if let Some(expr) = db.cold().read_expr_at(&version.join(id), table) {
            return Some(expr);
        }
    }
    None
}

/// **One site's rows, cut into this instance's cold tier.**
fn cut_sumimi_site(
    conn: &Connection,
    db: &Db,
    data: &std::path::Path,
    org: Option<&str>,
    id: &str,
    name: &str,
    domain: Option<&str>,
) -> Result<Site> {
    let events_query = source_rows(conn, db, data, org, id, "website_event")?;
    let events = crate::service::cold::write_iceberg(conn, db.cold(), id, "website_event", &events_query)?;

    // **The visits** — how many the site's rows hold.
    let glob = db
        .cold()
        .iceberg_data_glob(id, "website_event")
        .to_string_lossy()
        .replace('\'', "''");
    let visits: i64 = conn
        .query_row(
            &format!("SELECT count(DISTINCT visit_id) FROM read_parquet('{glob}')"),
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);

    // **The revenue** — the rows that earn something.
    let revenue_query = source_rows(conn, db, data, org, id, "revenue")?;
    let revenue = crate::service::cold::write_iceberg(conn, db.cold(), id, "revenue", &revenue_query)?;

    Ok(Site {
        id: id.to_string(),
        name: name.to_string(),
        domain: domain.map(|value| value.to_string()),
        events,
        visits,
        revenue,
        bytes: 0,
    })
}

/// **Kuma's data becomes this instance's uptime.**
///
/// **Two sources, one shape** ⇒ ⇒ — the export JSON (`backup.json`) has the
/// monitors ⇒ ⇒ and the database (`kuma.db`) has the monitors *and* the
/// heartbeats ⇒ ⇒ — so both are read ⇒ ⇒ and the heartbeats are written
/// under the monitors they belong to ⇒ ⇒.
///
/// **It is not a copy of Kuma** ⇒ ⇒ — the shape is ours ⇒ ⇒ (our ids are
/// ours ⇒ ⇒, our rules are our rules ⇒ ⇒) ⇒ ⇒ — but **everything that
/// Kuma knows comes across** ⇒ ⇒: the monitors, their intervals and their
/// rules ⇒ ⇒, their tags ⇒ ⇒, and every heartbeat they ever wrote ⇒ ⇒.
///
/// **What Kuma has and we do not (yet)** ⇒ ⇒ — the groups ⇒ ⇒, the
/// maintenance windows ⇒ ⇒, the incidents ⇒ ⇒ (ours are derived ⇒ ⇒), the
/// status pages ⇒ ⇒, the notifications ⇒ ⇒ and the proxies ⇒ ⇒ — is
/// **counted and reported** ⇒ ⇒, not silently dropped ⇒ ⇒.
pub fn uptime_kuma(
    db: &Db,
    instance: &crate::service::instance::SqliteInstance,
    kuma_db: Option<&std::path::Path>,
    export: Option<&std::path::Path>,
) -> Result<Report> {
    let mut report = Report::default();
    let mut skipped: Vec<String> = Vec::new();

    // **The monitors** — the database first, the export second.
    let mut monitors: Vec<KumaMonitor> = Vec::new();
    let mut heartbeats: Vec<KumaHeartbeat> = Vec::new();

    if let Some(path) = kuma_db {
        let (found, beats) = read_kuma_db(path)?;
        monitors = found;
        heartbeats = beats;
    }
    if let Some(path) = export {
        let found = read_kuma_export(path)?;
        if monitors.is_empty() {
            monitors = found;
        }
    }
    if monitors.is_empty() {
        anyhow::bail!("neither the Kuma database nor the export had a monitor in it");
    }

    // **The monitors become targets** — with our ids ⇒ ⇒, our rules ⇒ ⇒ and
    // our tags ⇒ ⇒.
    let mut ours: std::collections::HashMap<i64, String> = std::collections::HashMap::new();
    for monitor in &monitors {
        let id = uuid::Uuid::new_v4().to_string();
        let rules = crate::service::uptime::Rules {
            accepted_statuscodes: monitor.accepted_statuscodes.clone(),
            keyword: monitor.keyword.clone(),
            invert_keyword: monitor.invert_keyword,
            json_path: monitor.json_path.clone(),
            json_path_operator: monitor.json_path_operator.clone(),
            expected_value: monitor.expected_value.clone(),
            upside_down: monitor.upside_down,
        };
        let target = crate::service::uptime::UptimeTarget {
            id: id.clone(),
            name: monitor.name.clone(),
            url: monitor.url.clone(),
            created_at: crate::service::db::now(),
            org_id: crate::service::db::NO_ORG.to_string(),
            monitor_type: monitor.monitor_type.clone(),
            interval_secs: monitor.interval_secs,
            timeout_secs: 0,
            max_retries: monitor.max_retries,
            retry_interval_secs: monitor.retry_interval_secs,
            rules: serde_json::to_string(&rules).unwrap_or_default(),
            tags: serde_json::to_string(&monitor.tags).unwrap_or_default(),
            // **Kuma has no groups in its export** — the tree is ours.
            parent_id: String::new(),
            description: String::new(),
            weight: 2000,
            settings: String::new(),
        };
        // **The target is registered in the control plane** — the watched
        // servers live there, beside the accounts (see `crate::service::instance`).
        instance.add_uptime_target(&target)?;
        ours.insert(monitor.id, id);
    }

    // **The heartbeats become checks** — one row each ⇒ ⇒, under the monitor
    // they belong to ⇒ ⇒.
    let mut checks: Vec<crate::service::uptime::UptimeCheck> = Vec::new();
    for beat in &heartbeats {
        let Some(target_id) = ours.get(&beat.monitor_id) else {
            continue;
        };
        let Some(monitor) = monitors.iter().find(|m| m.id == beat.monitor_id) else {
            continue;
        };
        let at = chrono::DateTime::from_timestamp_millis(beat.time)
            .map(|moment| moment.naive_utc())
            .unwrap_or_else(crate::service::db::now);
        let mut check = crate::service::uptime::UptimeCheck::new(
            target_id,
            Some(monitor.url.clone()),
            at,
            crate::service::db::NO_ORG,
        );
        check.monitor_type = monitor.monitor_type.clone();
        // **Kuma's heartbeat status** ⇒ ⇒ — 0 down, 1 up, 2 pending ⇒ ⇒ —
        // and ours is a yes or a no ⇒ ⇒.
        check.status = if beat.status == 1 {
            crate::service::uptime::STATUS_UP
        } else {
            crate::service::uptime::STATUS_DOWN
        };
        check.transport_code = Some(0);
        // **The ping** — Kuma's own answer time ⇒ ⇒ (its `duration` is the
        // seconds since the last heartbeat ⇒ ⇒ — not the time the server
        // took ⇒ ⇒).
        check.latency_ms = beat.ping.map(|ping| ping as u64);
        if !check.is_up() {
            check.error = beat.msg.clone();
        }
        // **The body** — into the details ⇒ ⇒, and no more than the cap
        // allows ⇒ ⇒.
        if let Some(response) = beat.response.as_ref() {
            if !response.is_empty() {
                let mut text = response.clone();
                text.truncate(512);
                check.details = Some(text);
            }
        }
        checks.push(check);
    }

    // **The checks go into the data plane** — with the events, not in the
    // control plane's SQLite.
    for batch in checks.chunks(1000) {
        crate::service::storage::Storage::write_uptime_checks(db, batch)?;
    }
    report.events += checks.len() as i64;

    // **What Kuma has and we do not** — counted, not dropped.
    if let Some(path) = kuma_db {
        for (what, count) in read_kuma_counts(path)? {
            if count > 0 {
                skipped.push(format!("{what}: {count}"));
            }
        }
    }
    if !skipped.is_empty() {
        tracing::warn!(
            "these came from Kuma and are not in our shape yet: {}",
            skipped.join(", ")
        );
    }
    report.visits += ours.len() as i64;
    Ok(report)
}

/// **A monitor, as Kuma has it.**
struct KumaMonitor {
    /// Kuma's own id — the heartbeats point at it.
    id: i64,
    /// The name a reader knows it by.
    name: String,
    /// The address that is asked.
    url: String,
    /// The kind of monitor — Kuma's word for it.
    monitor_type: String,
    /// How often it is asked, in seconds.
    interval_secs: i64,
    /// How long between two tries, in seconds.
    retry_interval_secs: i64,
    /// How many times one round tries again.
    max_retries: i64,
    /// The codes that are up.
    accepted_statuscodes: Option<String>,
    /// A word the body must carry.
    keyword: Option<String>,
    /// The word must not be there.
    invert_keyword: bool,
    /// A path into the body's JSON.
    json_path: Option<String>,
    /// How the value is compared.
    json_path_operator: Option<String>,
    /// What the value must be.
    expected_value: Option<String>,
    /// A down answer means up.
    upside_down: bool,
    /// The tags it is filed under.
    tags: Vec<String>,
}

/// **A heartbeat, as Kuma has it.**
struct KumaHeartbeat {
    /// The monitor it belongs to.
    monitor_id: i64,
    /// 0 down, 1 up, 2 pending.
    status: i64,
    /// When it happened, in milliseconds since the epoch.
    time: i64,
    /// What it said.
    msg: Option<String>,
    /// How long the server took, in milliseconds.
    ping: Option<i64>,
    /// The body it answered with.
    response: Option<String>,
}

/// **The kind of monitor** — Kuma's words, ours.
///
/// **Kuma's `port` is our `tcp`** ⇒ ⇒ — and the rest keep their names ⇒ ⇒.
fn monitor_kind(kind: &str) -> String {
    match kind.trim().to_lowercase().as_str() {
        "port" => "tcp".to_string(),
        "sqlserver" => "mssql".to_string(),
        other => other.to_string(),
    }
}

/// **The monitors and the heartbeats in Kuma's database.**
fn read_kuma_db(path: &std::path::Path) -> Result<(Vec<KumaMonitor>, Vec<KumaHeartbeat>)> {
    let conn = rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .with_context(|| format!("opening {}", path.display()))?;

    let tags = read_kuma_tags(path)?;

    let mut monitors: Vec<KumaMonitor> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, name, type, url, hostname, interval, retryInterval, maxretries, \
             accepted_statuscodes, keyword, invert_keyword, jsonPath, jsonPathOperator, \
             expectedValue, upsideDown FROM monitor",
        )?;
        let rows = stmt.query_map([], |row| {
            let id: i64 = row.get(0)?;
            let name: Option<String> = row.get(1)?;
            let kind: Option<String> = row.get(2)?;
            let url: Option<String> = row.get(3)?;
            let hostname: Option<String> = row.get(4)?;
            let interval: Option<i64> = row.get(5)?;
            let retry: Option<i64> = row.get(6)?;
            let retries: Option<i64> = row.get(7)?;
            let codes: Option<String> = row.get(8)?;
            let keyword: Option<String> = row.get(9)?;
            let invert: Option<i64> = row.get(10)?;
            let json_path: Option<String> = row.get(11)?;
            let operator: Option<String> = row.get(12)?;
            let expected: Option<String> = row.get(13)?;
            let upside: Option<i64> = row.get(14)?;
            Ok(KumaMonitor {
                id,
                name: name.unwrap_or_default(),
                url: url
                    .filter(|value| !value.trim().is_empty())
                    .or(hostname)
                    .unwrap_or_default(),
                monitor_type: monitor_kind(&kind.unwrap_or_default()),
                interval_secs: interval.unwrap_or(0),
                retry_interval_secs: retry.unwrap_or(0),
                max_retries: retries.unwrap_or(0),
                accepted_statuscodes: codes.filter(|value| !value.trim().is_empty()),
                keyword: keyword.filter(|value| !value.trim().is_empty()),
                invert_keyword: invert.unwrap_or(0) != 0,
                json_path: json_path.filter(|value| !value.trim().is_empty()),
                json_path_operator: operator.filter(|value| !value.trim().is_empty()),
                expected_value: expected.filter(|value| !value.trim().is_empty()),
                upside_down: upside.unwrap_or(0) != 0,
                tags: tags.get(&id).cloned().unwrap_or_default(),
            })
        })?;
        for row in rows {
            monitors.push(row?);
        }
    }

    let mut heartbeats: Vec<KumaHeartbeat> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT monitor_id, status, time, msg, ping, response FROM heartbeat ORDER BY time",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(KumaHeartbeat {
                monitor_id: row.get(0)?,
                status: row.get(1)?,
                time: row.get(2)?,
                msg: row.get(3)?,
                ping: row.get(4)?,
                response: row.get(5)?,
            })
        })?;
        for row in rows {
            heartbeats.push(row?);
        }
    }

    Ok((monitors, heartbeats))
}

/// **The tags of every monitor** — Kuma's groups of names.
fn read_kuma_tags(path: &std::path::Path) -> Result<std::collections::HashMap<i64, Vec<String>>> {
    let conn = rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .with_context(|| format!("opening {}", path.display()))?;
    let mut out: std::collections::HashMap<i64, Vec<String>> = std::collections::HashMap::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT monitor_tag.monitor_id, tag.name FROM monitor_tag \
         JOIN tag ON tag.tag_id = monitor_tag.tag_id",
    ) else {
        // **A Kuma without tags** — the tables are not there.
        return Ok(out);
    };
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (monitor, tag) = row?;
        out.entry(monitor).or_default().push(tag);
    }
    Ok(out)
}

/// **How many of the things we do not have yet** — counted, not dropped.
fn read_kuma_counts(path: &std::path::Path) -> Result<Vec<(&'static str, i64)>> {
    let conn = rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .with_context(|| format!("opening {}", path.display()))?;
    let mut out = Vec::new();
    for (what, table) in [
        ("groups", "\"group\""),
        ("maintenance windows", "maintenance"),
        ("incidents", "incident"),
        ("status pages", "status_page"),
        ("notifications", "notification"),
        ("proxies", "proxy"),
    ] {
        let count: i64 = conn
            .query_row(
                &format!("SELECT count(*) FROM {table}"),
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);
        out.push((what, count));
    }
    Ok(out)
}

/// **The monitors in Kuma's export** — the JSON `backup.json`.
fn read_kuma_export(path: &std::path::Path) -> Result<Vec<KumaMonitor>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading {}", path.display()))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    let mut out = Vec::new();
    let empty: Vec<serde_json::Value> = Vec::new();
    for (index, monitor) in value
        .get("monitorList")
        .and_then(|list| list.as_array())
        .unwrap_or(&empty)
        .iter()
        .enumerate()
    {
        let text_of = |key: &str| {
            monitor
                .get(key)
                .and_then(|value| value.as_str())
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let number = |key: &str| monitor.get(key).and_then(|value| value.as_i64()).unwrap_or(0);
        let flag = |key: &str| {
            monitor
                .get(key)
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        };
        out.push(KumaMonitor {
            id: monitor
                .get("id")
                .and_then(|value| value.as_i64())
                .unwrap_or(index as i64 + 1),
            name: text_of("name").unwrap_or_default(),
            url: text_of("url").unwrap_or_default(),
            monitor_type: monitor_kind(&text_of("type").unwrap_or_default()),
            interval_secs: number("interval"),
            retry_interval_secs: number("retryInterval"),
            max_retries: number("maxretries"),
            accepted_statuscodes: text_of("accepted_statuscodes"),
            keyword: text_of("keyword"),
            invert_keyword: flag("invert_keyword"),
            json_path: text_of("jsonPath"),
            json_path_operator: text_of("jsonPathOperator"),
            expected_value: text_of("expectedValue"),
            upside_down: flag("upsideDown"),
            tags: monitor
                .get("tags")
                .and_then(|tags| tags.as_array())
                .map(|tags| {
                    tags.iter()
                        .filter_map(|tag| tag.as_str().map(|name| name.to_string()))
                        .collect()
                })
                .unwrap_or_default(),
        });
    }
    Ok(out)
}

/// **The bytes of a directory, and of everything under it.**
pub fn size_of_tree(path: &std::path::Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(meta) = std::fs::metadata(&path) {
                total += meta.len();
            }
        }
    }
    total
}

/// **Standard base64** — the header of the basic authentication.
fn base64(input: String) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let triple = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(triple >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[triple as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

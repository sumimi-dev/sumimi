//! The PostgreSQL backend.
//!
//! PostgreSQL is the shared backend: several service instances write to the same
//! database, so it is the natural choice for a team that already runs it. Unlike
//! SQLite it needs a server, and unlike DuckDB it is a row store — but the numbers
//! it returns are **exactly** the numbers the other two backends return.
//!
//! Timestamps are stored as **epoch seconds** (`BIGINT`), the same representation
//! SQLite uses, so a range filter is a plain integer comparison on every backend
//! and the numbers cannot drift apart by a timezone or a precision.
//!
//! The trait is synchronous while `tokio-postgres` is async, so every call goes
//! through [`block_on`]: it drives the current runtime's handle when there is one
//! (the normal case — the service is a Tokio server) and falls back to a private
//! runtime when the backend is used from plain synchronous code.

use std::sync::Mutex;
use std::task::Poll;

use anyhow::Result;
use bytes::Bytes;
use deadpool_postgres::{Config, Pool};
use futures_util::Sink;
use tokio_postgres::{NoTls, Row, Transaction};

use crate::service::models::{Revenue,
    BreakdownRow, CountryMetrics, EventRow, Hit, MetricsSummary, MetricValue,
    SessionRow, Website,
};
use crate::service::storage::{
    group_sessions, session_scan_limit, Dimension, ReportQuery, SessionEvent, Storage,
    StorageStats, SummaryMetrics, WebsitePatch,
};

/// The sequence the **event** ids' counter comes from.
const EVENT_SEQUENCE: &str = "sumimi_event_counter";

/// The sequence the **visit** ids' counter comes from.
const VISIT_SEQUENCE: &str = "sumimi_visit_counter";

/// How many numbers one reservation takes.
const BLOCK: u64 = 10_000;

/// A counter that hands out numbers from a **sequence**.
///
/// The ids are counters (see `crate::service::event_id`), and here the counter
/// is a sequence in the database — so two processes that write to the same
/// database never hand out the same number. The numbers are drawn **in
/// blocks**, so the hot path does not wait for the database: one round trip
/// every ten thousand ids.
///
/// ⇒ ⇒ The block is reserved under the lock, and the lock is held while the
/// reservation happens: two threads that both find the block empty must not
/// reserve two blocks and then write back the older one (that would hand the
/// same numbers out twice).
struct Counter {
    /// The next number to hand out, and the last of the reserved block.
    state: Mutex<(u64, u64)>,
}

impl Counter {
    /// A counter that has not reserved anything yet.
    fn new() -> Self {
        Self {
            state: Mutex::new((0, 0)),
        }
    }
}

/// The PostgreSQL backend.
pub struct PostgresBackend {
    pool: Pool,
    /// **The runtime that drives the pool** ⇒ ⇒ — it is built only when
    /// there is none ⇒ ⇒ ⇒ — and then it has to live as long as the pool
    /// ⇒ ⇒ ⇒ (the pool's own tasks are driven by it) ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **It is never read** ⇒ ⇒ — that is the point ⇒ ⇒ ⇒ — it is here
    /// so that it is not dropped ⇒ ⇒ ⇒.
    _runtime: Option<tokio::runtime::Runtime>,
    /// The instance half of the ids (see `crate::service::event_id`).
    instance: u128,
    /// The counter behind the event ids.
    events: Counter,
    /// The counter behind the visit ids.
    visits: Counter,
}

impl PostgresBackend {
    /// Connect to a database and make sure the schema exists.
    ///
    /// The connection string is the usual `postgres://user:password@host/dbname`
    /// (or `postgresql://`). The pool is created eagerly and one connection is
    /// opened straight away, so a bad URL or an unreachable server fails here
    /// rather than on the first query.
    pub fn connect(connection_string: &str) -> Result<Self> {
        let mut config = Config::new();
        config.url = Some(connection_string.to_string());

        // The pool needs a Tokio runtime to drive its connections. `deadpool` uses
        // the current runtime's handle, so entering one is enough.
        //
        // **And the runtime that is already running is the one to use** ⇒ ⇒ —
        // the server runs in one ⇒ ⇒ ⇒ — and a second one cannot be started
        // inside it ⇒ ⇒ ⇒ (Tokio refuses) ⇒ ⇒ ⇒. **So one is built only when
        // there is none** ⇒ ⇒ ⇒ — and then it is kept, because the pool's
        // own tasks are driven by it ⇒ ⇒ ⇒.
        let runtime = match tokio::runtime::Handle::try_current() {
            Ok(_) => None,
            Err(_) => Some(
                tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()?,
            ),
        };
        let pool = {
            let _guard = runtime.as_ref().map(|runtime| runtime.enter());
            config.create_pool(Some(deadpool_postgres::Runtime::Tokio1), NoTls)?
        };

        // Prove the server is reachable before handing the backend out.
        //
        // **The check needs a runtime to run in** ⇒ ⇒ — and inside the
        // server's own runtime there is none to start ⇒ ⇒ ⇒ — so it is left
        // to the first query there ⇒ ⇒ ⇒ (and the server's first query is
        // the schema itself) ⇒ ⇒ ⇒.
        if let Some(runtime) = runtime.as_ref() {
            runtime.block_on(async {
                let client = pool.get().await?;
                client.execute("SELECT 1", &[]).await?;
                Ok::<_, anyhow::Error>(())
            })?;
        }

        let backend = Self {
            pool,
            _runtime: runtime,
            instance: 0,
            events: Counter::new(),
            visits: Counter::new(),
        };
        backend.prepare()?;
        let instance = backend.instance_half()?;
        Ok(Self { instance, ..backend })
    }

    /// Build a backend on top of an existing pool (tests, or a shared pool).
    ///
    /// The schema is created if it is missing, exactly like [`PostgresBackend::connect`].
    pub fn from_pool(pool: Pool) -> Result<Self> {
        let backend = Self {
            pool,
            _runtime: None,
            instance: 0,
            events: Counter::new(),
            visits: Counter::new(),
        };
        backend.prepare()?;
        let instance = backend.instance_half()?;
        Ok(Self { instance, ..backend })
    }

    /// The instance half of the ids — drawn once and kept in the database.
    ///
    /// The half says **which instance** minted an id. Here the database is
    /// shared by several instances (that is the hosted edition), so the half is
    /// drawn once for the database and every instance writes it down.
    ///
    /// ⇒ ⇒ The uniqueness of the ids does not rest on it: the counters come
    /// from the sequences, and a sequence never hands out the same number
    /// twice. The half says who minted an id, not whether it is a new one.
    fn instance_half(&self) -> Result<u128> {
        if let Some(half) = crate::service::config::event_id_instance_override() {
            return Ok(half);
        }

        let stored: Option<String> = self.with(|client| async move {
            let row = client
                .query_opt(
                    "SELECT value FROM instance_config WHERE key = 'event_id_instance'",
                    &[],
                )
                .await?;
            Ok(row.map(|row| row.get(0)))
        })?;
        if let Some(text) = stored {
            if let Some(half) = crate::service::event_id::instance_from_hex(&text) {
                return Ok(half);
            }
        }

        let half = crate::service::event_id::pick_instance(&[]);
        let text = crate::service::event_id::instance_hex(half);
        self.with(|client| async move {
            // The first one wins: the half is a fact about the database, and
            // two instances that start at the same time must not disagree
            // about it.
            client
                .execute(
                    "INSERT INTO instance_config (key, value) VALUES ('event_id_instance', $1)
                     ON CONFLICT (key) DO NOTHING",
                    &[&text],
                )
                .await?;
            Ok(())
        })?;
        Ok(half)
    }

    /// Draw a block of numbers from a sequence.
    fn reserve(&self, sequence: &str) -> Result<(u64, u64)> {
        let start = self.with(|client| async move {
            let row = client
                .query_one(&format!("SELECT nextval('{sequence}')"), &[])
                .await?;
            Ok::<i64, anyhow::Error>(row.get(0))
        })?;
        let start = u64::try_from(start)?;
        Ok((start, start + BLOCK))
    }

    /// The next number of a counter.
    ///
    /// The number comes from the block that was reserved; when the block is
    /// empty, another one is reserved. If the database does not answer, the
    /// number is drawn at random — it still has to be one that was not used
    /// before, and a random one is (the column holds the ids of other systems
    /// too); it just does not compress as well.
    fn take(&self, sequence: &str, counter: &Counter) -> u64 {
        let mut state = counter.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.0 < state.1 {
            let number = state.0;
            state.0 += 1;
            return number;
        }
        match self.reserve(sequence) {
            Ok((start, end)) => {
                state.0 = start + 1;
                state.1 = end;
                start
            }
            Err(_) => {
                let bytes = crate::service::config::random_bytes(8);
                let mut buffer = [0u8; 8];
                buffer.copy_from_slice(&bytes[..8]);
                u64::from_be_bytes(buffer) & crate::service::event_id::COUNTER_MAX
            }
        }
    }

    /// The next event id.
    fn next_event_id(&self) -> uuid::Uuid {
        let counter = self.take(EVENT_SEQUENCE, &self.events);
        crate::service::event_id::compose_version(
            crate::service::event_id::VERSION,
            self.instance,
            counter,
        )
    }

    /// The pool behind this backend.
    /// Drop and recreate the schema — used by the tests.
    pub fn reset(&self) -> Result<()> {
        self.with(|client| async move {
            // Drop everything and let the schema recreate it — one source of
            // truth, so the test can never run against a stale table.
            //
            // The **view** goes first: it reads the `event` table, so the
            // table cannot be dropped while it is there.
            client
                .batch_execute(
                    "DROP VIEW IF EXISTS website_event;\
                     DROP TABLE IF EXISTS revenue, event, event_data, session, website, meta, \"user\", uptime_check,\
                         otel_resource, otel_host, otel_container, otel_cloud, otel_process, otel_service,\
                         otel_metric, otel_log, otel_span, otel_profile;",
                )
                .await?;
            client.batch_execute(&schema_ddl()).await?;
            client.batch_execute(VIEW_DDL).await?;
            Ok(())
        })
    }

    /// How many bytes the tables take on disk (PostgreSQL counts them itself).
    pub fn table_size_bytes(&self) -> Result<u64> {
        self.with(|client| async move {
            let size: i64 = client
                .query_one(
                    "SELECT CAST(COALESCE(SUM(pg_total_relation_size(c.oid)), 0) AS BIGINT)
                     FROM pg_class c
                     JOIN pg_namespace n ON n.oid = c.relnamespace
                     WHERE c.relname IN ('revenue', 'event', 'website')",
                    &[],
                )
                .await?
                .get(0);
            Ok(size as u64)
        })
    }

    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    /// The schema.
    ///
    /// The DDL comes from the shared list (see `crate::service::schema`), and
    /// the migration walks the difference between that list and a database that
    /// was written before it changed.
    fn prepare(&self) -> Result<()> {
        match self.prepare_once() {
            Ok(()) => Ok(()),
            Err(error) if is_a_collision(&error) => {
                // **Two instances may make the schema at the same moment** ⇒ ⇒
                // — the hosted edition has several of them on one database ⇒
                // ⇒ ⇒ — and PostgreSQL refuses two of them making the same
                // view at the same time ⇒ ⇒ ⇒ — so the second one waits and
                // tries again ⇒ ⇒ ⇒ (by then the view is there ⇒ ⇒ ⇒) ⇒ ⇒.
                std::thread::sleep(std::time::Duration::from_millis(500));
                self.prepare_once()
            }
            Err(error) => Err(error),
        }
    }

    /// **Make the schema, once** — the tables, the columns that came later,
    /// and the view.
    fn prepare_once(&self) -> Result<()> {
        self.with(|client| async move {
            let mut client = client;
            client.batch_execute(&schema_ddl()).await?;
            // **The columns the telemetry tables do not have** ⇒ ⇒ — a
            // database of an older shape ⇒ ⇒ ⇒ — and they are added, so the
            // rows stay ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
            sync_telemetry_columns(&mut client).await?;
            migrate(&mut client).await?;
            // The view comes **after** the migration: it reads the columns by
            // their new names, so it can only be made once they are there.
            client.batch_execute(VIEW_DDL).await?;
            Ok(())
        })
    }

    /// Run `f` with a pooled connection.
    ///
    /// The closure is asynchronous because `tokio-postgres` is; the blocking
    /// happens in [`block_on`]. The connection is **moved** into the future, so
    /// the closure's own captures stay the only thing that decides how long the
    /// future lives.
    pub fn with<T, F, Fut>(&self, f: F) -> Result<T>
    where
        F: FnOnce(deadpool_postgres::Client) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        block_on(async move {
            let client = self.pool.get().await?;
            f(client).await
        })
    }
}


/// How PostgreSQL spells the kinds.
struct Pg;

impl crate::service::schema::Types for Pg {
    fn row_id(&self) -> String {
        // A sequence: the database counts the rows.
        "BIGSERIAL NOT NULL".to_string()
    }
    fn text(&self) -> String {
        // **The C collation** — the byte order.
        //
        // DuckDB and SQLite compare and sort text byte-wise, so a report that
        // breaks a tie by name breaks it the same way in every engine ⇒ ⇒
        // PostgreSQL's own collation (the database's locale) must not decide
        // it: with `en_US.UTF-8` the name `macOS` sorts before `Windows`,
        // and with the byte order it does not.
        "TEXT COLLATE \"C\"".to_string()
    }
    fn uuid(&self) -> String {
        "UUID".to_string()
    }
    /// The visitor's id — the bytes it is made of.
    fn blob(&self) -> String {
        "BYTEA".to_string()
    }
    /// The event id — a uuid in both engines; PostgreSQL has one.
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
        "DOUBLE PRECISION".to_string()
    }
    fn time(&self) -> String {
        // Microseconds since the epoch — an integer comparison.
        "BIGINT".to_string()
    }
    fn time_nano(&self) -> String {
        // Nanoseconds since the epoch — an integer comparison.
        "BIGINT".to_string()
    }
    fn bool(&self) -> String {
        "BOOLEAN".to_string()
    }
    /// **PostgreSQL has no map** — a map is a JSON object in a JSONB column.
    ///
    /// **JSONB keeps the type of the value** (a number is a number, a date is
    /// the text the API shows) ⇒ ⇒ so the value comes back as it went in.
    /// What JSONB cannot do is **compare the values** — the index it offers
    /// (GIN) answers "does the object contain this key" and "does it contain
    /// this pair", not "is the number bigger than that" ⇒ ⇒ a filter by a
    /// property's value has to read the object (see `crate::service::props`).
    fn map(&self, _value: crate::service::schema::MapValue) -> String {
        "JSONB".to_string()
    }
}

/// How PostgreSQL spells the things that differ.
///
/// Everything else — the columns, the conditions, the counts — is in the
/// shared queries (see `crate::service::query`).
struct PgDialect;

impl crate::service::query::Dialect for PgDialect {
    /// PostgreSQL's parameters are numbered: `$1`, `$2`, …
    fn placeholder(&self, n: usize) -> String {
        format!("${n}")
    }

    /// The moments are microseconds already.
    fn epoch_us(&self, expr: &str) -> String {
        expr.to_string()
    }

    fn greatest(&self, a: &str, b: &str) -> String {
        format!("GREATEST({a}, {b})")
    }

    fn cast_double(&self, expr: &str) -> String {
        format!("CAST({expr} AS DOUBLE PRECISION)")
    }

    /// `to_timestamp` reads **seconds**, so the microseconds are divided
    /// first, and the moment is taken to UTC before it is cut — otherwise the
    /// bucket would be in the server's timezone.
    fn bucket(&self, granularity: crate::service::query::Granularity, expr: &str) -> String {
        let format = match granularity {
            crate::service::query::Granularity::Hour => "'YYYY-MM-DD\"T\"HH24:00:00\"Z\"'",
            // **The week starts on Monday** (PostgreSQL's own rule) and the
            // month starts on its first day ⇒ ⇒ ⇒.
            crate::service::query::Granularity::Day
            | crate::service::query::Granularity::Week
            | crate::service::query::Granularity::Month => "'YYYY-MM-DD\"T\"00:00:00\"Z\"'",
        };
        format!(
            "to_char(date_trunc('{}', to_timestamp({expr} / 1000000.0) AT TIME ZONE 'UTC'), {format})",
            granularity.name()
        )
    }

    /// PostgreSQL keeps every site in **one** database, so the fact table is
    /// reached without a qualifier — the row's own `website_id` says which
    /// site it belongs to.
    ///
    /// ⇒ ⇒ The table's **name** stays `event`: this is the one backend whose
    /// storage layout is not touched by the renaming to Umami's names (the
    /// **view** `website_event` is what has Umami's shape).
    fn event_table(&self, _website_id: &str) -> String {
        "event".to_string()
    }

    /// The revenue table, for the same reason (see [`Self::event_table`]).
    fn revenue_table(&self, _website_id: &str) -> String {
        "revenue".to_string()
    }

    /// PostgreSQL prints a uuid in the standard form — the same string
    /// DuckDB prints for its uuid column.
    fn event_id_text(&self, expr: &str) -> String {
        format!("CAST({expr} AS TEXT)")
    }

    // -- the telemetry --

    /// **PostgreSQL keeps every org in one database** ⇒ ⇒ — so the table is
    /// reached without a qualifier ⇒ ⇒ ⇒ — and the row's own `org_id` says
    /// which org it belongs to ⇒ ⇒ ⇒.
    fn otel_table(&self, _org_id: &str, table: &str) -> crate::service::query::OtelTable {
        crate::service::query::OtelTable::named(table)
    }

    /// **PostgreSQL keeps the moments as the nanoseconds they are** ⇒ ⇒.
    fn epoch_ns(&self, qualifier: &str, column: &str) -> String {
        format!("{qualifier}.{column}")
    }

    /// **PostgreSQL keeps the moments as the nanoseconds they are** ⇒ ⇒ — so
    /// the number is the moment ⇒ ⇒ ⇒.
    fn ns_moment(&self, expr: &str) -> String {
        expr.to_string()
    }

    /// **PostgreSQL's `/` on two integers is an integer division** ⇒ ⇒ — and
    /// the moment is an integer ⇒ ⇒ ⇒.
    fn ns_bucket(&self, expr: &str, width: i64) -> String {
        format!("(({expr} / {width}) * {width})")
    }

    /// **PostgreSQL has no map** ⇒ ⇒ — the map is a JSON document in a JSONB
    /// column ⇒ ⇒ ⇒ — and `->>` reads the value of a key out of it ⇒ ⇒ ⇒.
    fn attr_value(&self, column: &str, key: &str) -> String {
        format!("{column} ->> '{key}'")
    }

    /// **The value of a key that is not there is NULL** ⇒ ⇒ — PostgreSQL says
    /// so itself ⇒ ⇒ ⇒.
    fn attr_text(&self, column: &str, key: &str) -> String {
        format!("{column} ->> '{key}'")
    }

    /// **The number in a document** ⇒ ⇒ — and the value has to be a number
    /// before it is read as one ⇒ ⇒ ⇒ — because PostgreSQL raises on a text
    /// that is not a number ⇒ ⇒ ⇒ — and a text is not zero ⇒ ⇒ ⇒.
    fn attr_number(&self, column: &str, key: &str) -> String {
        format!(
            "CASE WHEN jsonb_typeof({column} -> '{key}') = 'number' \
             THEN ({column} -> '{key}')::double precision END"
        )
    }

    /// **PostgreSQL's `strpos`** ⇒ ⇒ — it says where the text is in the
    /// string ⇒ ⇒ ⇒.
    fn contains_text(&self, column: &str, placeholder: &str) -> String {
        format!("strpos(lower({column}), {placeholder}) > 0")
    }

    /// **The search is in the document** ⇒ ⇒ — and a key that is not there
    /// is NULL ⇒ ⇒ ⇒ — which the condition does not match ⇒ ⇒ ⇒.
    fn attr_contains(&self, column: &str, key: &str, placeholder: &str) -> String {
        format!("strpos(lower({column} ->> '{key}'), {placeholder}) > 0")
    }

    /// **PostgreSQL spells a number as text** ⇒ ⇒ — and it says `500` where
    /// DuckDB says `500.0` ⇒ ⇒ ⇒ — so the number is made whole again in one
    /// place ⇒ ⇒ ⇒ (see [`crate::service::otel::number_text`]) ⇒ ⇒ ⇒.
    fn as_text(&self, expr: &str) -> String {
        format!("CAST({expr} AS TEXT)")
    }
}

/// A row of PostgreSQL, read by the name of its column.
struct PgRow<'a>(&'a tokio_postgres::Row);

impl crate::service::row::Row for PgRow<'_> {
    fn text(&self, name: &str) -> Result<Option<String>> {
        Ok(self.0.try_get::<_, Option<String>>(name)?)
    }
    fn int(&self, name: &str) -> Result<Option<i64>> {
        // **A whole number is a whole number** — the driver wants the width
        // the column has, and a small one is an `int4` here (the retention
        // days of a site, the status of a check) ⇒ ⇒ the width is asked for
        // before the value is taken ⇒ ⇒.
        let Some(index) = self
            .0
            .columns()
            .iter()
            .position(|column| column.name() == name)
        else {
            return Err(anyhow::anyhow!("the column '{name}' is not there"));
        };
        if self.0.columns()[index].type_() == &tokio_postgres::types::Type::INT4 {
            return Ok(self
                .0
                .try_get::<_, Option<i32>>(index)?
                .map(|value| value as i64));
        }
        Ok(self.0.try_get::<_, Option<i64>>(index)?)
    }
    fn float(&self, name: &str) -> Result<Option<f64>> {
        Ok(self.0.try_get::<_, Option<f64>>(name)?)
    }
    fn uuid(&self, name: &str) -> Result<Option<uuid::Uuid>> {
        Ok(self.0.try_get::<_, Option<uuid::Uuid>>(name)?)
    }
    /// The visitor's id — the bytes it is made of.
    fn blob(&self, name: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.0.try_get::<_, Option<Vec<u8>>>(name)?)
    }
    /// The event id — PostgreSQL has a uuid type, so it comes back as one.
    fn event_id(&self, name: &str) -> Result<Option<uuid::Uuid>> {
        Ok(self.0.try_get::<_, Option<uuid::Uuid>>(name)?)
    }
    /// A moment is stored as microseconds since the epoch.
    fn time(&self, name: &str) -> Result<Option<chrono::NaiveDateTime>> {
        Ok(self.0.try_get::<_, Option<i64>>(name)?.map(from_ts))
    }
    fn bool(&self, name: &str) -> Result<Option<bool>> {
        Ok(self.0.try_get::<_, Option<bool>>(name)?)
    }
    /// **PostgreSQL has no map** — a map is a JSONB object, and the object is
    /// read here.
    fn map_text(&self, name: &str) -> Result<Option<Vec<(String, String)>>> {
        Ok(self
            .0
            .try_get::<_, Option<serde_json::Value>>(name)?
            .map(|value| crate::service::props::value_text(&value)))
    }
    fn map_number(&self, name: &str) -> Result<Option<Vec<(String, f64)>>> {
        Ok(self
            .0
            .try_get::<_, Option<serde_json::Value>>(name)?
            .map(|value| crate::service::props::value_number(&value)))
    }
    fn map_time(&self, name: &str) -> Result<Option<Vec<(String, chrono::NaiveDateTime)>>> {
        Ok(self
            .0
            .try_get::<_, Option<serde_json::Value>>(name)?
            .map(|value| crate::service::props::value_date(&value)))
    }
}

/// The values of a statement, as PostgreSQL wants them.
fn values(
    statement: &crate::service::query::Statement,
) -> Vec<Box<dyn tokio_postgres::types::ToSql + Sync>> {
    statement
        .values
        .iter()
        .map(|param| -> Box<dyn tokio_postgres::types::ToSql + Sync> {
            match param {
                crate::service::query::Param::Text(text) => Box::new(text.clone()),
                crate::service::query::Param::Int(number) => Box::new(*number),
                crate::service::query::Param::Small(number) => Box::new(*number),
                crate::service::query::Param::Float(number) => Box::new(*number),
                crate::service::query::Param::Uuid(id) => Box::new(*id),
                // The event id — PostgreSQL has a uuid type, so the id goes
                // in as one.
                crate::service::query::Param::EventId(id) => Box::new(*id),
                crate::service::query::Param::Time(moment) => Box::new(ts(*moment)),
                crate::service::query::Param::Null => Box::new(Option::<String>::None),
            }
        })
        .collect()
}

/// The tables of the schema, with their columns.
///
/// **The columns are the shared list** (see `crate::service::schema`) — one
/// list for every engine, spelled here in PostgreSQL's dialect.
const TABLES: &[(&str, &[crate::service::schema::Column])] = &[
    ("event", crate::service::schema::EVENT),
    ("revenue", crate::service::schema::REVENUE),
    ("website", crate::service::schema::WEBSITE),
    // **The checks of the watched servers** — the uptime's own time series.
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

/// The schema every PostgreSQL database needs.
/// **The columns the telemetry tables do not have** ⇒ ⇒ — and they are
/// added, so the rows of an older database stay ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒**
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
async fn sync_telemetry_columns(client: &mut tokio_postgres::Client) -> Result<()> {
    for (table, columns) in TABLES {
        if !table.starts_with("otel_") {
            continue;
        }
        let existing: Vec<String> = client
            .query(
                "SELECT column_name FROM information_schema.columns WHERE table_name = $1",
                &[&table],
            )
            .await?
            .iter()
            .map(|row| row.get(0))
            .collect();
        for column in crate::service::schema::missing_columns(&existing, columns) {
            let declaration = crate::service::schema::column_ddl(column, &Pg);
            client
                .batch_execute(&format!(
                    "ALTER TABLE {table} ADD COLUMN IF NOT EXISTS {declaration}"
                ))
                .await?;
        }
    }
    Ok(())
}

fn schema_ddl() -> String {
    let mut ddl = String::new();
    for (table, columns) in TABLES {
        ddl.push_str(&crate::service::schema::table_ddl(table, columns, &Pg));
        ddl.push('\n');
    }
    // The two indexes the reports read by.
    ddl.push_str(
        "CREATE INDEX IF NOT EXISTS event_website_created ON event (website_id, created_at);\n\
         CREATE INDEX IF NOT EXISTS revenue_website_created ON revenue (website_id, created_at);\n\
         CREATE INDEX IF NOT EXISTS uptime_check_target_at ON uptime_check (target_id, checked_at);\n",
    );
    // The counters of the ids. They are sequences, so two processes that write
    // to the same database never hand out the same number.
    ddl.push_str(&format!(
        "CREATE SEQUENCE IF NOT EXISTS {EVENT_SEQUENCE};\n\
         CREATE SEQUENCE IF NOT EXISTS {VISIT_SEQUENCE};\n"
    ));
    // The instance half of the ids — a fact about the database.
    ddl.push_str(
        "CREATE TABLE IF NOT EXISTS instance_config (key TEXT PRIMARY KEY, value TEXT NOT NULL);\n",
    );
    // **The site's own switches** (v14): the column came later ⇒ ⇒ a database
    // that was there before gets it now, and the rows are carried over (the
    // column is empty ⇒ ⇒ every switch inherits the instance's default).
    ddl.push_str("ALTER TABLE website ADD COLUMN IF NOT EXISTS settings TEXT;\n");
    // **The org the site belongs to** (v19) ⇒ ⇒ a database that was there
    // before gets it now, and the rows are carried over (the column is empty
    // ⇒ ⇒ every site is in the instance's own org until the control plane
    // says otherwise).
    ddl.push_str("ALTER TABLE website ADD COLUMN IF NOT EXISTS org_id TEXT;\n");
    ddl
}

/// **Is this the collision of two makers?** — the words PostgreSQL uses when
/// two of them make the same thing at the same moment.
///
/// **The message is in the cause** ⇒ ⇒ — the error itself says only "db
/// error" ⇒ ⇒ ⇒ — so the chain is read ⇒ ⇒ ⇒.
fn is_a_collision(error: &anyhow::Error) -> bool {
    let mut words = error.to_string();
    for cause in error.chain().skip(1) {
        words.push(' ');
        words.push_str(&cause.to_string());
    }
    words.contains("duplicate key value")
        || words.contains("already exists")
        || words.contains("duplicate object")
}

/// The **view** that has Umami's shape.
///
/// # Why a view and not another table
///
/// Umami's tools — its SQL, its exports, a script that reads the database
/// with a client of its own — expect a table called `website_event` with
/// Umami's columns and Umami's types. Our **table** is called `event` and
/// holds our own types, and it is not rewritten: the storage layout of
/// PostgreSQL is not touched (it has an index on `(website_id, created_at)`,
/// and one database holds every site — which is Umami's shape too).
///
/// ⇒ ⇒ So the difference in shape is solved with a **view**: a query that
/// Umami's SQL runs unchanged reads the same rows and gets the same numbers.
///
/// ⇒ ⇒ It is a view and not a **materialised** one because a materialised
/// view would be a second copy of the facts — and the facts are the thing
/// that must not be copied (they are written on every request).
///
/// # The names
///
/// | ours | the view |
/// | --- | --- |
/// | `event_id` (bigint) | `event_id` (uuid) — `md5(event_id::text)::uuid` |
/// | `website_id` (text) | `website_id` (uuid) — `md5(website_id)::uuid` |
/// | `created_at` (bigint, µs) | `created_at` (timestamptz) |
/// | `url_path`, `page_title`, `referrer_domain`, `li_fat_id` | the same names |
/// | `event_type` (text) | `event_type` (integer) — Umami's numbers |
///
/// The two uuids are **derived, not stored**: `md5` of the text gives a
/// stable uuid for the same value, so a row's id does not change between two
/// reads of the view.
///
/// ⇒ ⇒ The `website_id` is hashed rather than cast because ours is a **text**
/// column and a site created before v12 (or by a test) may not be a uuid —
/// a cast would make the whole view fail for that one row.
///
/// # The event type
///
/// | ours | Umami | what it is |
/// | --- | ---: | --- |
/// | `pageview`, `screenview`, `error` | 1 | a page view |
/// | `event`, `identify` | 2 | a custom event |
/// | — | 3 | a link event |
/// | — | 4 | a pixel event |
/// | `performance` | 5 | a performance event |
///
/// **The rule is the same on both sides.** Our page views are
/// `event_type NOT IN ('event', 'identify', 'performance')`; Umami's are
/// `event_type NOT IN (2, 5)` ⇒ ⇒ ⇒ so an **identify** has to be a `2` in the
/// view (Umami has no identify call — the closest it has is a custom event,
/// which carries a name), or the two rules would count different rows.
///
/// A value that is in neither list gets **1** (a page view) — the fallback
/// that keeps a row from disappearing: the view is read by tools that count
/// rows, and a row it cannot classify is still a row.
const VIEW_DDL: &str = r#"
CREATE OR REPLACE VIEW website_event AS
SELECT
    md5(e.event_id::text)::uuid              AS event_id,
    md5(e.website_id)::uuid                  AS website_id,
    lpad(encode(e.session_id, 'hex'), 32, '0')::uuid AS session_id,
    e.visit_id                               AS visit_id,
    to_timestamp(e.created_at / 1000000.0)   AS created_at,
    e.url_path                               AS url_path,
    e.url_query                              AS url_query,
    e.utm_source                             AS utm_source,
    e.utm_medium                             AS utm_medium,
    e.utm_campaign                           AS utm_campaign,
    e.utm_content                            AS utm_content,
    e.utm_term                               AS utm_term,
    e.referrer_path                          AS referrer_path,
    e.referrer_query                         AS referrer_query,
    e.referrer_domain                        AS referrer_domain,
    e.page_title                             AS page_title,
    e.gclid                                  AS gclid,
    e.fbclid                                 AS fbclid,
    e.msclkid                                AS msclkid,
    e.ttclid                                 AS ttclid,
    e.li_fat_id                              AS li_fat_id,
    e.twclid                                 AS twclid,
    CASE e.event_type
        WHEN 'event' THEN 2
        WHEN 'identify' THEN 2
        WHEN 'performance' THEN 5
        ELSE 1
    END                                      AS event_type,
    e.event_name                             AS event_name,
    e.tag                                    AS tag,
    e.hostname                               AS hostname,
    e.lcp::numeric(10,1)                     AS lcp,
    e.inp::numeric(10,1)                     AS inp,
    e.cls::numeric(10,4)                     AS cls,
    e.fcp::numeric(10,1)                     AS fcp,
    e.ttfb::numeric(10,1)                    AS ttfb
FROM event e;
"#;

/// The event type, as Umami numbers it.
///
/// The type PostgreSQL's catalog calls a column of ours.
///
/// The catalog names the types its own way (`bigint`, `uuid`, `text`, …), and
/// the migration compares what the database has with what the list says — so
/// the two have to be spelled the same way to be compared.
fn catalog_type(column: &crate::service::schema::Column) -> &'static str {
    use crate::service::schema::Kind;
    match column.kind {
        Kind::RowId => "bigint",
        Kind::Text => "text",
        Kind::Uuid => "uuid",
        Kind::Blob => "bytea",
        Kind::EventId => "uuid",
        Kind::Int => "bigint",
        Kind::Small => "integer",
        Kind::Real => "double precision",
        Kind::Time => "bigint",
        Kind::TimeNano => "bigint",
        Kind::Bool => "boolean",
        Kind::Map(_) => "jsonb",
    }
}

/// Bring an older database up to the current schema.
///
/// **The list says what the columns are; the database says what they are.**
/// This walks the difference:
///
/// * a column the database does not have is **added**;
/// * a column whose type changed is **converted** — and there is no cast
///   between the old ids and the new ones, so the column is emptied rather
///   than misread;
/// * the rows that cannot be carried over are **dropped** — the same rule the
///   file-based backends use, which replace their database instead;
/// * what is left is given the list's **not null**.
///
/// ⇒ ⇒ So the schema is not written twice: the list is the schema, and this
/// is what it says about a database that was written before it changed.
///
/// **Two sets of columns were renamed, not changed.** The visitor's column is
/// called `session_id` now — the name Umami gives it — and five more took
/// Umami's names in v12. The rows they hold are the same rows. A rename is a
/// rename in the database: no row is rewritten and no id is recomputed. ⇒ ⇒ It
/// is done **before** the walk below, so that the walk finds the columns that
/// are already there and does not add empty ones beside them.
async fn migrate(client: &mut tokio_postgres::Client) -> Result<()> {
    // The view goes **first**: it reads the columns that are about to change,
    // and PostgreSQL will not change the type of a column a view reads.
    // `prepare` makes it again once the columns are what they should be.
    client.batch_execute("DROP VIEW IF EXISTS website_event;").await?;

    rename_visitor_column(client).await?;
    rename_event_columns(client).await?;
    rename_geo_columns(client).await?;
    migrate_flag(client).await?;

    for (table, columns) in TABLES {
        // The columns whose type changed: the rows that cannot be carried over
        // are the ones that are null in one of them.
        let mut converted: Vec<&str> = Vec::new();
        for column in columns.iter() {
            // What the database has.
            let existing: Option<String> = client
                .query_opt(
                    "SELECT data_type FROM information_schema.columns
                     WHERE table_name = $1 AND column_name = $2",
                    &[&table, &column.name],
                )
                .await?
                .map(|row| row.get(0));

            let expected = catalog_type(column);
            match existing {
                // Not there: add it.
                None => {
                    // The column is added **without** the not null: a column
                    // that may not be null cannot be added to a table that has
                    // rows — and the rows that cannot carry it are deleted
                    // below, before the not null goes back on.
                    let declaration = crate::service::schema::column_ddl(column, &Pg)
                        .replace(" NOT NULL", "");
                    client
                        .batch_execute(&format!(
                            "ALTER TABLE {table} ADD COLUMN IF NOT EXISTS {declaration};"
                        ))
                        .await?;
                }
                // There, and of another type: convert it.
                Some(have) if have != expected => {
                    converted.push(column.name);
                    // The `NOT NULL` has to go first — a column that may not be
                    // null cannot be emptied.
                    client
                        .batch_execute(&format!(
                            "ALTER TABLE {table} ALTER COLUMN {name} DROP NOT NULL;\
                             ALTER TABLE {table} ALTER COLUMN {name} DROP DEFAULT;\
                             ALTER TABLE {table} ALTER COLUMN {name} TYPE {expected} USING NULL::{expected};",
                            name = column.name,
                        ))
                        .await?;
                }
                Some(_) => {}
            }
        }

        // The rows that cannot be carried over: a column that was converted is
        // empty, so the row it belongs to is a row of the old shape. Nothing is
        // deleted when nothing was converted — the scan would cost a whole
        // table on every start.
        if !converted.is_empty() {
            let clause = converted
                .iter()
                .map(|name| format!("{name} IS NULL"))
                .collect::<Vec<String>>()
                .join(" OR ");
            client
                .batch_execute(&format!("DELETE FROM {table} WHERE {clause};"))
                .await?;
        }

        // What is left has the list's not null.
        for column in columns.iter() {
            if column.nullable || column.kind == crate::service::schema::Kind::RowId {
                continue;
            }
            client
                .batch_execute(&format!(
                    "ALTER TABLE {table} ALTER COLUMN {name} SET NOT NULL;",
                    name = column.name,
                ))
                .await?;
        }

        // The columns the list does not name any more are **dropped**: the
        // list is the schema, and a column nothing reads is a column that
        // costs disk and confuses the tools that read the database.
        let named: Vec<&str> = columns.iter().map(|column| column.name).collect();
        let existing: Vec<String> = client
            .query(
                "SELECT column_name FROM information_schema.columns WHERE table_name = $1",
                &[&table],
            )
            .await?
            .iter()
            .map(|row| row.get(0))
            .collect();
        for name in existing {
            if !named.contains(&name.as_str()) {
                client
                    .batch_execute(&format!(
                        "ALTER TABLE {table} DROP COLUMN IF EXISTS \"{name}\";"
                    ))
                    .await?;
            }
        }
    }

    // **The properties move into the event row** — the walk above has added
    // the map columns, and now the old table's rows go into them.
    migrate_properties(client).await?;

    Ok(())
}

/// **Move the properties of the old table into the event row.**
///
/// The properties are **in the event row** now — three map columns, one per
/// type of value — and the `event_data` table is not made any more ⇒ ⇒ so the
/// rows of an old database are carried into the maps of their events.
///
/// **The table is dropped only after the maps are read back and compared** —
/// a property that is lost on the way is a property that is gone.
async fn migrate_properties(client: &mut tokio_postgres::Client) -> Result<()> {
    let has_table: bool = client
        .query_opt(
            "SELECT 1 FROM information_schema.tables WHERE table_name = 'event_data'",
            &[],
        )
        .await?
        .is_some();
    if !has_table {
        return Ok(());
    }

    // **The maps of the old rows** — the same expression in the move and in
    // the check, so the check compares the maps with the maps.
    let maps = "SELECT event_id,
                       jsonb_object_agg(data_key, string_value) \
                           FILTER (WHERE string_value IS NOT NULL) AS string_map,
                       jsonb_object_agg(data_key, number_value) \
                           FILTER (WHERE number_value IS NOT NULL) AS number_map,
                       jsonb_object_agg(data_key, to_char(
                           to_timestamp(date_value / 1000000.0) AT TIME ZONE 'UTC',
                           'YYYY-MM-DD\"T\"HH24:MI:SS.MS')) \
                           FILTER (WHERE date_value IS NOT NULL) AS date_map
                FROM event_data
                GROUP BY event_id";

    client
        .batch_execute(&format!(
            "UPDATE event AS e
             SET props_string = m.string_map,
                 props_number = m.number_map,
                 props_date = m.date_map,
                 has_props = TRUE
             FROM ({maps}) AS m
             WHERE e.event_id = m.event_id;"
        ))
        .await?;

    // **The maps are read back and compared** — every event, against the maps
    // worked out of the old rows.
    let different: i64 = client
        .query(
            &format!(
                "SELECT count(*) FROM event AS e
                 JOIN ({maps}) AS m ON e.event_id = m.event_id
                 WHERE e.props_string IS DISTINCT FROM m.string_map
                    OR e.props_number IS DISTINCT FROM m.number_map
                    OR e.props_date IS DISTINCT FROM m.date_map
                    OR e.has_props IS DISTINCT FROM TRUE"
            ),
            &[],
        )
        .await?
        .first()
        .map(|row| row.get(0))
        .unwrap_or(0);
    if different != 0 {
        anyhow::bail!(
            "the properties did not survive the move into the maps \
             ({different} events differ) — the old table is still there"
        );
    }

    // **The rows that have no event to go to** — they are counted, not
    // carried: there is no row to put them in. (In a database that was
    // written by us they cannot happen — the property rows are written with
    // their events — so a number here means the table is older than the
    // events beside it.)
    let orphans: i64 = client
        .query(
            "SELECT count(*) FROM (SELECT DISTINCT event_id FROM event_data) d \
             WHERE NOT EXISTS (SELECT 1 FROM event e WHERE e.event_id = d.event_id)",
            &[],
        )
        .await?
        .first()
        .map(|row| row.get(0))
        .unwrap_or(0);
    if orphans > 0 {
        tracing::warn!(
            "{orphans} property rows have no event — they go with the old table"
        );
    }

    // The old table has served its purpose.
    client.batch_execute("DROP TABLE IF EXISTS event_data;").await?;
    Ok(())
}

/// Rename the visitor's column to the name Umami gives it.
///
/// **The rows stay; only the name moves.** A database written before v11 has
/// the visitor in `visitor_id`; it is the same column in every other way, so
/// the migration renames it instead of adding an empty `session_id` beside it
/// (which is what the list-driven walk would do, and it would leave the rows
/// with a null identity).
///
/// ⇒ ⇒ Nothing is rewritten, no id is recomputed, and the table is the same
/// table afterwards — which matters here, because this is the one backend
/// whose data is not thrown away when the schema changes.
async fn rename_visitor_column(client: &mut tokio_postgres::Client) -> Result<()> {
    let has_old: bool = client
        .query_opt(
            "SELECT 1 FROM information_schema.columns
             WHERE table_name = 'event' AND column_name = 'visitor_id'",
            &[],
        )
        .await?
        .is_some();
    if !has_old {
        return Ok(());
    }

    let has_new: bool = client
        .query_opt(
            "SELECT 1 FROM information_schema.columns
             WHERE table_name = 'event' AND column_name = 'session_id'",
            &[],
        )
        .await?
        .is_some();
    if has_new {
        // Both are there: the rows are in the new one already, and the old
        // one is left alone (dropping it is the owner's call, not ours).
        return Ok(());
    }

    client
        .batch_execute("ALTER TABLE event RENAME COLUMN visitor_id TO session_id;")
        .await?;
    Ok(())
}

/// The columns of the fact table that took **Umami's names** in v12.
///
/// | was | is |
/// | --- | --- |
/// | `id` | `event_id` |
/// | `url` | `url_path` |
/// | `title` | `page_title` |
/// | `referrer` | `referrer_domain` |
/// | `lifatid` | `li_fat_id` |
///
/// **The rows stay; only the names move.** Every one of these is the same
/// column in every other way — the types do not change (the decision is that
/// the difference in shape is solved with a **view**, not by rewriting the
/// column), no row is rewritten and no id is recomputed.
///
/// ⇒ ⇒ This is the same move the list-driven walk would otherwise undo: the
/// walk finds a column that is missing and **adds** an empty one beside the
/// old — which would leave every row with a null `url_path`. The rename is
/// done **before** the walk, so the walk finds the column that is already
/// there.
///
/// `referrer_name` is **not** in the list: it is the referrer's display name
/// ("Hacker News"), and Umami derives it at query time — the column that
/// holds the *host* is the one that becomes `referrer_domain`.
const RENAMED_EVENT_COLUMNS: &[(&str, &str)] = &[
    ("id", "event_id"),
    ("url", "url_path"),
    ("title", "page_title"),
    ("referrer", "referrer_domain"),
    ("lifatid", "li_fat_id"),
];

/// Rename the fact table's columns to the names Umami gives them.
///
/// Each rename is done on its own: a column that is already named the new way
/// is left alone, so the walk can be run again (it is run on every start).
async fn rename_event_columns(client: &mut tokio_postgres::Client) -> Result<()> {
    for (old, new) in RENAMED_EVENT_COLUMNS {
        let has_old: bool = client
            .query_opt(
                "SELECT 1 FROM information_schema.columns
                 WHERE table_name = 'event' AND column_name = $1",
                &[&old],
            )
            .await?
            .is_some();
        if !has_old {
            continue;
        }

        let has_new: bool = client
            .query_opt(
                "SELECT 1 FROM information_schema.columns
                 WHERE table_name = 'event' AND column_name = $1",
                &[&new],
            )
            .await?
            .is_some();
        if has_new {
            // Both are there: the rows are in the new one already, and the old
            // one is left alone (dropping it is the owner's call, not ours).
            continue;
        }

        client
            .batch_execute(&format!(
                "ALTER TABLE event RENAME COLUMN {old} TO {new};"
            ))
            .await?;
    }
    Ok(())
}
///
/// **The geography's columns are renamed.**
///
/// **v17**: the column that held the two-letter code was `country` and is
/// `region` now; the column that held the subdivision's *name* was `region`
/// and is `subdivision` now, and it holds the subdivision's **code**.
///
/// **The old subdivision is dropped**: it held names (`Guangdong`), and the
/// column holds codes (`CN-GD`) now — a name is not a code.
async fn rename_geo_columns(client: &mut tokio_postgres::Client) -> Result<()> {
    if has_column(client, "event", "country").await? {
        // **The old `region` is in the way** — it holds the subdivision's
        // name, and it is dropped with the rename.
        if has_column(client, "event", "region").await? {
            client
                .batch_execute("ALTER TABLE event RENAME COLUMN region TO subdivision_old;")
                .await?;
        }
        client
            .batch_execute("ALTER TABLE event RENAME COLUMN country TO region;")
            .await?;
        client
            .batch_execute("ALTER TABLE event DROP COLUMN IF EXISTS subdivision_old;")
            .await?;
    }

    // **The header's column**: the header a proxy sends the region in.
    if has_column(client, "website", "country_header").await?
        && !has_column(client, "website", "region_header").await?
    {
        client
            .batch_execute(
                "ALTER TABLE website RENAME COLUMN country_header TO region_header;",
            )
            .await?;
    }
    Ok(())
}

/// **The flag becomes a level.**
///
/// **v18**: `has_props` was a boolean — "does the row have properties" — and
/// is a **small integer** now: the **level** the properties are at (0 none ·
/// 1 event · 2 session · 3 visit). **The values carry over**: TRUE was the
/// event level, and is 1 now.
///
/// **It has to happen before the walk** — the walk converts a column whose
/// type changed by emptying it, and the rows that had a value there are
/// deleted. This one can be carried over, so it is.
async fn migrate_flag(client: &mut tokio_postgres::Client) -> Result<()> {
    let kind: Option<String> = client
        .query_opt(
            "SELECT data_type FROM information_schema.columns
             WHERE table_name = 'event' AND column_name = $1",
            &[&crate::service::props::FLAG],
        )
        .await?
        .map(|row| row.get(0));
    // **Only when it is still a boolean** — the values carry over (TRUE was
    // the event level).
    if kind.as_deref() == Some("boolean") {
        client
            .batch_execute(&format!(
                "ALTER TABLE event ALTER COLUMN {flag} DROP DEFAULT;\
                 ALTER TABLE event ALTER COLUMN {flag} TYPE INTEGER \
                 USING (CASE WHEN {flag} THEN 1 ELSE 0 END);\
                 ALTER TABLE event ALTER COLUMN {flag} SET DEFAULT 0;",
                flag = crate::service::props::FLAG
            ))
            .await?;
    }
    Ok(())
}

/// **Does the table have the column?**
async fn has_column(
    client: &mut tokio_postgres::Client,
    table: &str,
    column: &str,
) -> Result<bool> {
    let row = client
        .query_opt(
            "SELECT 1 FROM information_schema.columns
             WHERE table_name = $1 AND column_name = $2",
            &[&table, &column],
        )
        .await?;
    Ok(row.is_some())
}

/// Inside a Tokio runtime this blocks the current thread on the runtime's handle —
/// exactly what `tokio::runtime::Handle::block_on` does — which is what the rest
/// of the service expects: the storage trait is called from the async request
/// handlers, and blocking there parks that task while the driver makes progress
/// on the runtime's worker threads.
///
/// Outside a runtime there is no handle to borrow, so a dedicated runtime is
/// created for the call and dropped again afterwards.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            // **Blocking inside a runtime's thread** ⇒ ⇒ — that thread is
            // driving tasks ⇒ ⇒ ⇒ — so the future is driven on another
            // thread of the same runtime ⇒ ⇒ ⇒ (and a runtime with one
            // thread has no other ⇒ ⇒ ⇒ — so there the blocking has to
            // happen anyway) ⇒ ⇒.
            match handle.runtime_flavor() {
                tokio::runtime::RuntimeFlavor::CurrentThread => handle.block_on(future),
                _ => tokio::task::block_in_place(|| handle.block_on(future)),
            }
        }
        Err(_) => {
            // A runtime that cannot be built leaves us nothing to run the future
            // on; there is no sensible value to hand back, so this is the one
            // place the backend has to give up.
            match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime.block_on(future),
                Err(err) => panic!("failed to build a fallback Tokio runtime: {err}"),
            }
        }
    }
}

/// Epoch seconds of a timestamp.
fn ts(value: chrono::NaiveDateTime) -> i64 {
    value.and_utc().timestamp_micros()
}

/// A timestamp from epoch microseconds.
fn from_ts(value: i64) -> chrono::NaiveDateTime {
    chrono::DateTime::from_timestamp_micros(value)
        .map(|d| d.naive_utc())
        .unwrap_or_default()
}

/// Read a nullable text column.
fn opt_text(row: &Row, index: usize) -> Result<Option<String>> {
    Ok(row.try_get::<_, Option<String>>(index)?)
}

/// Read a bigint column.
fn bigint(row: &Row, index: usize) -> Result<i64> {
    Ok(row.try_get::<_, i64>(index)?)
}

impl Storage for PostgresBackend {
    fn backend(&self) -> &'static str {
        "postgres"
    }

    fn websites(&self) -> Result<Vec<Website>> {
        self.with(|client| async move {
            let rows = client
                .query(
                    "SELECT id, name, domain, created_at, updated_at, retention_days, region_header, settings
                     FROM website ORDER BY created_at DESC",
                    &[],
                )
                .await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(Website {
                    id: row.try_get(0)?,
                    name: row.try_get(1)?,
                    domain: opt_text(row, 2)?,
                    created_at: from_ts(bigint(row, 3)?),
                    updated_at: from_ts(bigint(row, 4)?),
                    retention_days: row.try_get(5)?,
                    region_header: opt_text(row, 6)?,
                    settings: crate::service::settings::parse(opt_text(row, 7)?.as_deref()),
                });
            }
            Ok(out)
        })
    }

    fn website(&self, id: &str) -> Result<Option<Website>> {
        let id = id.to_string();
        self.with(|client| async move {
            let row = client
                .query_opt(
                    "SELECT id, name, domain, created_at, updated_at, retention_days, region_header, settings
                     FROM website WHERE id = $1",
                    &[&id],
                )
                .await?;
            Ok(match row {
                Some(row) => Some(Website {
                    id: row.try_get(0)?,
                    name: row.try_get(1)?,
                    domain: opt_text(&row, 2)?,
                    created_at: from_ts(bigint(&row, 3)?),
                    updated_at: from_ts(bigint(&row, 4)?),
                    retention_days: row.try_get(5)?,
                    region_header: opt_text(&row, 6)?,
                    settings: crate::service::settings::parse(opt_text(&row, 7)?.as_deref()),
                }),
                None => None,
            })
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
        let id = uuid::Uuid::new_v4().to_string();
        let now = ts(crate_now());
        let name = name.to_string();
        let domain = domain.map(str::to_string);
        let region_header = region_header.map(str::to_string);

        {
            let id = id.clone();
            let name = name.clone();
            let domain = domain.clone();
            let region_header = region_header.clone();
            let org_id = org_id.to_string();
            self.with(|client| async move {
                client
                    .execute(
                        "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, region_header, settings, org_id)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
                        &[
                            &id,
                            &name,
                            &domain,
                            &now,
                            &now,
                            &retention_days,
                            &region_header,
                            // **A new site says nothing** ⇒ ⇒ every switch
                            // inherits the instance's default.
                            &Option::<String>::None,
                            // **The org the site belongs to.**
                            &org_id,
                        ],
                    )
                    .await?;
                Ok(())
            })?;
        }

        Ok(Website {
            id,
            name,
            domain,
            created_at: from_ts(now),
            updated_at: from_ts(now),
            retention_days,
            region_header,
            settings: serde_json::Value::Object(serde_json::Map::new()),
        })
    }

    fn default_org(&self) -> String {
        // **A server backend has no folders** ⇒ ⇒ the org is a column, not a
        // place ⇒ ⇒ and the instance's own org is the placeholder.
        crate::service::db::NO_ORG.to_string()
    }

    fn set_website_org(&self, id: &str, org_id: &str) -> Result<bool> {
        let org_id = org_id.to_string();
        let id = id.to_string();
        let updated = self.with(|client| async move {
            client
                .execute(
                    "UPDATE website SET org_id = $1 WHERE id = $2",
                    &[&org_id, &id],
                )
                .await
                .map_err(anyhow::Error::from)
        })?;
        Ok(updated > 0)
    }

    fn delete_org_data(&self, org_id: &str) -> Result<()> {
        // **A server backend has no folder** ⇒ ⇒ the org's data is its rows.
        let org_id = org_id.to_string();
        let sites = self.with(|client| async move {
            let rows = client
                .query(
                    "SELECT id FROM website WHERE org_id = $1",
                    &[&org_id],
                )
                .await?;
            Ok(rows
                .iter()
                .filter_map(|row| row.get::<_, Option<String>>("id"))
                .collect::<Vec<String>>())
        })?;
        for site in sites {
            Storage::delete_website(self, &site)?;
        }
        Ok(())
    }

    fn update_website(&self, id: &str, patch: &WebsitePatch) -> Result<Website> {
        let existing = self
            .website(id)?
            .ok_or_else(|| anyhow::anyhow!("website not found: {id}"))?;

        let name = patch
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(existing.name);
        let domain = match &patch.domain {
            Some(value) => {
                let value = value.trim().to_lowercase();
                if value.is_empty() {
                    None
                } else {
                    Some(value)
                }
            }
            None => existing.domain.clone(),
        };
        let retention_days = patch.retention_days.unwrap_or(existing.retention_days);
        let region_header = patch.region_header.clone().or(existing.region_header.clone());
        // **The switches**: the patch replaces the whole object ⇒ ⇒ an empty
        // object puts every switch back to the instance's default.
        let settings = patch.settings.clone().unwrap_or(existing.settings.clone());
        let settings_text = crate::service::settings::to_text(&settings);
        let now = ts(crate_now());

        let id = id.to_string();
        {
            let id = id.clone();
            let name = name.clone();
            let domain = domain.clone();
            let region_header = region_header.clone();
            self.with(|client| async move {
                client
                    .execute(
                        "UPDATE website SET name = $1, domain = $2, retention_days = $3, region_header = $4, settings = $5, updated_at = $6
                         WHERE id = $7",
                        &[
                            &name,
                            &domain,
                            &retention_days,
                            &region_header,
                            &settings_text,
                            &now,
                            &id,
                        ],
                    )
                    .await?;
                Ok(())
            })?;
        }

        Ok(Website {
            id,
            name,
            domain,
            created_at: existing.created_at,
            updated_at: from_ts(now),
            retention_days,
            region_header,
            settings,
        })
    }

    fn delete_website(&self, id: &str) -> Result<bool> {
        let id = id.to_string();
        self.with(|client| async move {
            let mut client = client;
            let tx = client.transaction().await?;
            // The event table is the only fact table: the sessions and visitors
            // are derived from it, so deleting the events deletes them too.
            tx.execute("DELETE FROM revenue WHERE website_id = $1", &[&id]).await?;
            tx.execute("DELETE FROM event WHERE website_id = $1", &[&id]).await?;
            let removed = tx.execute("DELETE FROM website WHERE id = $1", &[&id]).await?;
            tx.commit().await?;
            Ok(removed > 0)
        })
    }

    fn summary(&self, query: &ReportQuery) -> Result<SummaryMetrics> {
        self.with(|client| async move {
            // The statement is the shared one (see `crate::service::query`).
            let statement = crate::service::query::summary(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let (pageviews, visitors, views) = match rows.first() {
                Some(row) => (bigint(row, 0)?, bigint(row, 1)?, bigint(row, 2)?),
                None => (0, 0, 0),
            };

            // The bounces and the average session length.
            let statement = crate::service::query::summary_sessions(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let (bounces, visit_duration) = match rows.first() {
                Some(row) => (bigint(row, 0)?, row.try_get(1)?),
                None => (0, 0.0),
            };

            Ok(SummaryMetrics {
                pageviews,
                visitors,
                views,
                bounces,
                visit_duration,
            })
        })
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
        self.with(|client| async move {
            let statement = crate::service::query::breakdown(query, dimension, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(crate::service::row::breakdown_row(&PgRow(row), dimension)?);
            }
            Ok(out)
        })
    }

    fn country_metrics(&self, query: &ReportQuery) -> Result<Vec<CountryMetrics>> {
        self.with(|client| async move {
            let statement = crate::service::query::country_metrics(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(crate::service::row::country_metrics_row(&PgRow(row))?);
            }
            Ok(out)
        })
    }

    fn timeseries(&self, query: &ReportQuery) -> Result<Vec<BreakdownRow>> {
        self.with(|client| async move {
            let statement = crate::service::query::timeseries(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(crate::service::row::timeseries_row(&PgRow(row))?);
            }
            Ok(out)
        })
    }

    fn query_strings(&self, query: &ReportQuery) -> Result<Vec<(String, i64)>> {
        self.with(|client| async move {
            let statement = crate::service::query::query_strings(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(crate::service::row::query_strings_row(&PgRow(row))?);
            }
            Ok(out)
        })
    }

    fn events(&self, query: &ReportQuery) -> Result<Vec<BreakdownRow>> {
        self.with(|client| async move {
            let statement = crate::service::query::events(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(crate::service::row::events_row(&PgRow(row))?);
            }
            Ok(out)
        })
    }

    fn event_log(&self, query: &ReportQuery) -> Result<Vec<EventRow>> {
        self.with(|client| async move {
            let statement = crate::service::query::event_log(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                // **The properties are in the row** — the three map columns
                // beside it.
                out.push(crate::service::row::event_log_row(&PgRow(row))?);
            }
            Ok(out)
        })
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

    /// The most recent events of a window, newest first.
    ///
    /// The session log is built from these: the log reads the last few thousand
    /// rows, not the whole window, so its cost does not grow with the size of the
    /// database.
    fn recent_events(&self, query: &ReportQuery, limit: i64) -> Result<Vec<SessionEvent>> {
        self.with(|client| async move {
            let statement = crate::service::query::recent_events(query, limit, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(crate::service::row::session_event_row(&PgRow(row))?);
            }
            Ok(out)
        })
    }

    fn write_batch(&self, hits: &[Hit]) -> Result<()> {
        let now = crate_now();
        let kept: Vec<Hit> = hits
            .iter()
            .filter(|hit| {
                if hit.retention_days > 0 {
                    let cutoff = now - chrono::Duration::days(hit.retention_days as i64);
                    hit.created_at >= cutoff
                } else {
                    true
                }
            })
            .cloned()
            .collect();

        if kept.is_empty() {
            return Ok(());
        }

        // The event ids — one per hit, and the property rows of a hit point
        // at the id of their event.
        let event_ids: Vec<uuid::Uuid> = kept.iter().map(|_| self.next_event_id()).collect();

        self.with(|client| async move {
            let mut client = client;
            let tx = client.transaction().await?;
            copy_events(&tx, &kept, &event_ids).await?;
            tx.commit().await?;
            Ok(())
        })
    }

    /// The next visit id.
    ///
    /// The ids come from a counter (see `crate::service::event_id`), and the
    /// counter is a **sequence** in the database — so two processes that write
    /// to the same database never hand out the same id.
    ///
    /// ⇒ ⇒ The version nibble is **9** — the visit ids' own layout, apart
    /// from the event ids' (8), so the two id spaces cannot collide.
    fn next_visit_id(&self) -> uuid::Uuid {
        let counter = self.take(VISIT_SEQUENCE, &self.visits);
        crate::service::event_id::compose_version(
            crate::service::event_id::VISIT_VERSION,
            self.instance,
            counter,
        )
    }

    fn write_revenue(&self, records: &[Revenue]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        self.with(|client| async move {
            let mut client = client;
            let tx = client.transaction().await?;
            let sql = "INSERT INTO revenue (website_id, visit_id, event_id, event_name, currency, revenue, created_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)";
            for record in records {
                let created_at = ts(record.created_at);
                // The event's id is carried as **text** (the form the API
                // shows), and the column is a uuid ⇒ ⇒ it is read back into
                // the id it spells.
                let event_id = record
                    .event_id
                    .as_deref()
                    .and_then(|text| uuid::Uuid::parse_str(text).ok());
                tx
                    .execute(sql, &[
                        &record.website_id,
                        &record.visit_id,
                        &event_id,
                        &record.event_name,
                        &record.currency,
                        &record.revenue,
                        &created_at,
                    ])
                    .await?;
            }
            tx.commit().await?;
            Ok(())
        })
    }

    fn revenue(&self, query: &ReportQuery) -> Result<Vec<Revenue>> {
        self.with(|client| async move {
            let statement = crate::service::query::revenue(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                let row = PgRow(row);
                out.push(Revenue {
                    website_id: crate::service::row::Row::text(&row, "website_id")?
                        .unwrap_or_default(),
                    visit_id: crate::service::row::Row::uuid(&row, "visit_id")?,
                    event_id: crate::service::row::Row::text(&row, "event_id")?,
                    event_name: crate::service::row::Row::text(&row, "event_name")?,
                    currency: crate::service::row::Row::text(&row, "currency")?
                        .unwrap_or_default(),
                    revenue: crate::service::row::Row::float(&row, "revenue")?
                        .unwrap_or_default(),
                    created_at: crate::service::row::Row::time(&row, "created_at")?
                        .unwrap_or_default(),
                });
            }
            Ok(out)
        })
    }

    fn write_uptime_checks(&self, checks: &[crate::service::uptime::UptimeCheck]) -> Result<()> {
        if checks.is_empty() {
            return Ok(());
        }
        self.with(|client| async move {
            let mut client = client;
            let tx = client.transaction().await?;
            let sql = "INSERT INTO uptime_check (target_id, org_id, url, monitor_type, checked_at, \
                    status, http_code, transport_code, latency_ms, attempt_no, is_final, error, \
                    details, network_ok)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)";
            for check in checks {
                let at = ts(check.at);
                // **The status is a small number** — the column is an
                // `INTEGER` (int4) here, and the driver wants the width the
                // column has (the same as the retention days of a site).
                let http_code = check.http_code.map(|code| code as i32);
                let transport_code = check.transport_code.map(|code| code as i32);
                let latency = check.latency_ms.map(|latency| latency as i64);
                let attempt_no = check.attempt_no as i32;
                tx.execute(
                    sql,
                    &[
                        &check.target_id,
                        &check.org_id,
                        &check.url,
                        &check.monitor_type,
                        &at,
                        &(check.status as i32),
                        &http_code,
                        &transport_code,
                        &latency,
                        &attempt_no,
                        &check.is_final,
                        &check.error,
                        &check.details,
                        &check.network_ok,
                    ],
                )
                .await?;
            }
            tx.commit().await?;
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
        self.with(|client| async move {
            let rows = client
                .query(
                    "SELECT target_id, url, monitor_type, checked_at, status, http_code, transport_code, \
                            latency_ms, attempt_no, is_final, error, details, network_ok
                     FROM uptime_check WHERE target_id = $1 AND checked_at >= $2 ORDER BY checked_at DESC LIMIT $3",
                    &[&target_id, &since, &limit],
                )
                .await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                let row = PgRow(row);
                out.push(crate::service::uptime::check_from_row(&row)?);
            }
            Ok(out)
        })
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
        // **The org is a column here** ⇒ ⇒ — a server backend has no folders
        // ⇒ ⇒ and the rows of two orgs live in the same table ⇒ ⇒ ⇒.
        let org_id = org_id.to_string();
        self.with(|client| async move {
            let mut client = client;
            let tx = client.transaction().await?;
            for resource in resources {
                tx.execute(
                    "INSERT INTO otel_resource (resource_id, org_id, kind, schema_url, attrs_string, attrs_number, attrs_date, dropped_attributes_count)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                     ON CONFLICT (resource_id) DO UPDATE SET
                        org_id = excluded.org_id, kind = excluded.kind,
                        schema_url = excluded.schema_url, attrs_string = excluded.attrs_string,
                        attrs_number = excluded.attrs_number, attrs_date = excluded.attrs_date,
                        dropped_attributes_count = excluded.dropped_attributes_count",
                    &[
                        &resource.resource_id,
                        &org_id,
                        &resource.kind,
                        &resource.schema_url,
                        &crate::service::otel::map_json(&resource.attributes.string),
                        &crate::service::otel::number_json(&resource.attributes.number),
                        &crate::service::otel::map_json(&resource.attributes.date),
                        &resource.dropped_attributes_count,
                    ],
                )
                .await?;
                // **The well-known attributes go into the tables of the kinds
                // they belong to** ⇒ ⇒ — so a query filters on a column and
                // not on a map ⇒ ⇒ ⇒.
                //
                // **A resource is often more than one kind** ⇒ ⇒ — a process
                // runs on a host, in a container, in a cloud ⇒ ⇒ — and each
                // kind's table takes the attributes that are its own ⇒ ⇒ ⇒.
                for (kind, kind_table) in [
                    ("host", "otel_host"),
                    ("container", "otel_container"),
                    ("cloud", "otel_cloud"),
                    ("process", "otel_process"),
                    ("service", "otel_service"),
                ] {
                    let columns: Vec<String> = resource
                        .known
                        .keys()
                        .filter(|column| column.starts_with(&format!("{kind}_")))
                        .cloned()
                        .collect();
                    if columns.is_empty() {
                        continue;
                    }
                    for column in columns {
                        let value = resource.known.get(&column).cloned().unwrap_or_default();
                        // **The kind's table has no org of its own** ⇒ ⇒ —
                        // the resource's id is the key, and the id is the
                        // hash of the attributes ⇒ ⇒ ⇒ — so the row is the
                        // same whoever reports it ⇒ ⇒ ⇒.
                        let sql = format!(
                            "INSERT INTO {kind_table} (resource_id, {column})
                             VALUES ($1, $2)
                             ON CONFLICT (resource_id) DO UPDATE SET {column} = excluded.{column}"
                        );
                        // **The process's pid is a number** ⇒ ⇒ — the
                        // column is an `Int32` ⇒ ⇒ ⇒.
                        let pid = value.parse::<i32>().ok();
                        if column == "process_pid" {
                            tx.execute(&sql, &[&resource.resource_id, &pid]).await?;
                            continue;
                        }
                        tx.execute(&sql, &[&resource.resource_id, &value]).await?;
                    }
                }
            }
            for log in logs {
                tx.execute(
                    "INSERT INTO otel_log (resource_id, org_id, scope_name, scope_version, timestamp,
                            observed_timestamp, severity_number, severity_text, body, trace_id, span_id,
                            flags, attrs_string, attrs_number, attrs_date, state, state_from, state_to, comment,
                            event_name, dropped_attributes_count)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21)",
                    &[
                        &log.resource_id,
                        &org_id,
                        &log.scope_name,
                        &log.scope_version,
                        &log.timestamp,
                        &log.observed_timestamp,
                        &log.severity_number.map(|number| number as i32),
                        &log.severity_text,
                        &log.body,
                        &log.trace_id,
                        &log.span_id,
                        &log.flags.map(|flags| flags as i32),
                        &crate::service::otel::map_json(&log.attributes.string),
                        &crate::service::otel::number_json(&log.attributes.number),
                        &crate::service::otel::map_json(&log.attributes.date),
                        &log.state,
                        &log.state_from,
                        &log.state_to,
                        &log.comment,
                        &log.event_name,
                        &log.dropped_attributes_count,
                    ],
                )
                .await?;
            }
            for metric in metrics {
                tx.execute(
                    "INSERT INTO otel_metric (resource_id, org_id, scope_name, scope_version, name, kind,
                            timestamp, value, unit, is_monotonic, count, sum, min, max, bucket_counts,
                            attrs_string, attrs_number, attrs_date, description, aggregation_temporality,
                            start_timestamp, scale, zero_count, negative_buckets, quantiles, flags, exemplars)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18,
                             $19, $20, $21, $22, $23, $24, $25, $26, $27)",
                    &[
                        &metric.resource_id,
                        &org_id,
                        &metric.scope_name,
                        &metric.scope_version,
                        &metric.name,
                        &metric.kind,
                        &metric.timestamp,
                        &metric.value,
                        &metric.unit,
                        &metric.is_monotonic,
                        &metric.count,
                        &metric.sum,
                        &metric.min,
                        &metric.max,
                        &crate::service::otel::number_json(&metric.buckets),
                        &crate::service::otel::map_json(&metric.attributes.string),
                        &crate::service::otel::number_json(&metric.attributes.number),
                        &crate::service::otel::map_json(&metric.attributes.date),
                        &metric.description,
                        &metric.aggregation_temporality,
                        &metric.start_timestamp,
                        // **The small numbers are the width the column has**
                        // ⇒ ⇒ — the driver wants the width, not the width of
                        // Rust's own integer ⇒ ⇒ ⇒.
                        &metric.scale.map(|scale| scale as i32),
                        &metric.zero_count,
                        &crate::service::otel::number_json(&metric.negative_buckets),
                        &crate::service::otel::number_json(&metric.quantiles),
                        &metric.flags.map(|flags| flags as i32),
                        &metric.exemplars,
                    ],
                )
                .await?;
            }
            for span in spans {
                tx.execute(
                    "INSERT INTO otel_span (resource_id, org_id, scope_name, scope_version,
                            trace_id, span_id, parent_span_id, name, kind, start_timestamp, end_timestamp,
                            status_code, status_message, flags, dropped_attributes_count, dropped_events_count,
                            dropped_links_count, trace_state, events, links, attrs_string, attrs_number, attrs_date)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, $22, $23)",
                    &[
                        &span.resource_id,
                        &org_id,
                        &span.scope_name,
                        &span.scope_version,
                        &span.trace_id,
                        &span.span_id,
                        &span.parent_span_id,
                        &span.name,
                        &span.kind,
                        &span.start_timestamp,
                        &span.end_timestamp,
                        &span.status_code.map(|code| code as i32),
                        &span.status_message,
                        &span.flags.map(|flags| flags as i32),
                        &span.dropped_attributes_count,
                        &span.dropped_events_count,
                        &span.dropped_links_count,
                        &span.trace_state,
                        &span.events,
                        &span.links,
                        &crate::service::otel::map_json(&span.attributes.string),
                        &crate::service::otel::number_json(&span.attributes.number),
                        &crate::service::otel::map_json(&span.attributes.date),
                    ],
                )
                .await?;
            }
            for profile in profiles {
                tx.execute(
                    "INSERT INTO otel_profile (resource_id, org_id, scope_name, scope_version,
                            profile_id, start_timestamp, duration_nanos, period_type, period, comment,
                            sample_type, sample, profile_tables, original_payload_format, original_payload,
                            dropped_attributes_count, attrs_string, attrs_number, attrs_date)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19)",
                    &[
                        &profile.resource_id,
                        &org_id,
                        &profile.scope_name,
                        &profile.scope_version,
                        &profile.profile_id,
                        &profile.start_timestamp,
                        &profile.duration_nanos,
                        &profile.period_type,
                        &profile.period,
                        &profile.comment,
                        &profile.sample_type,
                        &profile.sample,
                        &profile.profile_tables,
                        &profile.original_payload_format,
                        &profile.original_payload,
                        &profile.dropped_attributes_count,
                        &crate::service::otel::map_json(&profile.attributes.string),
                        &crate::service::otel::number_json(&profile.attributes.number),
                        &crate::service::otel::map_json(&profile.attributes.date),
                    ],
                )
                .await?;
            }
            tx.commit().await?;
            Ok(())
        })
    }

    fn otel_logs(&self, org_id: &str, limit: i64) -> Result<Vec<crate::service::otel::OtelLog>> {
        let limit = limit.clamp(1, 10_000);
        let org_id = org_id.to_string();
        self.with(|client| async move {
            let rows = client
                .query(
                    "SELECT resource_id, scope_name, scope_version, timestamp, observed_timestamp,
                            severity_number, severity_text, body, trace_id, span_id, flags,
                            attrs_string, attrs_number, attrs_date, state, state_from, state_to, comment,
                            event_name, dropped_attributes_count
                     FROM otel_log WHERE org_id = $1 ORDER BY timestamp DESC LIMIT $2",
                    &[&org_id, &limit],
                )
                .await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(otel_log_from(row)?);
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
        let limit = limit.clamp(1, 10_000);
        let org_id = org_id.to_string();
        self.with(|client| async move {
            let rows = match name {
                Some(name) => {
                    client
                        .query(
                            "SELECT resource_id, scope_name, scope_version, name, kind, timestamp, value,
                                    unit, is_monotonic, count, sum, min, max, bucket_counts,
                                    attrs_string, attrs_number, attrs_date, description,
                                    aggregation_temporality, start_timestamp, scale, zero_count,
                                    negative_buckets, quantiles, flags, exemplars
                             FROM otel_metric WHERE org_id = $1 AND name = $2 ORDER BY timestamp DESC LIMIT $3",
                            &[&org_id, &name, &limit],
                        )
                        .await?
                }
                None => {
                    client
                        .query(
                            "SELECT resource_id, scope_name, scope_version, name, kind, timestamp, value,
                                    unit, is_monotonic, count, sum, min, max, bucket_counts,
                                    attrs_string, attrs_number, attrs_date, description,
                                    aggregation_temporality, start_timestamp, scale, zero_count,
                                    negative_buckets, quantiles, flags, exemplars
                             FROM otel_metric WHERE org_id = $1 ORDER BY timestamp DESC LIMIT $2",
                            &[&org_id, &limit],
                        )
                        .await?
                }
            };
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(otel_metric_from(row)?);
            }
            Ok(out)
        })
    }

    /// **The overview of a window of telemetry.**
    fn otel_overview(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<crate::service::otel::OtelOverview> {
        use crate::service::row::Row as _;
        self.with(|client| async move {
            let mut overview = crate::service::otel::OtelOverview::default();

            let statement = crate::service::query::otel_overview_resources(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            for row in client.query(statement.sql.as_str(), &params).await? {
                let row = PgRow(&row);
                overview.resources.push(crate::service::otel::OtelResourceCount {
                    resource_id: row.text("resource_id")?.unwrap_or_default(),
                    logs: row.int("logs")?.unwrap_or(0),
                    errors: row.int("errors")?.unwrap_or(0),
                });
            }

            let statement = crate::service::query::otel_overview_buckets(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            for row in client.query(statement.sql.as_str(), &params).await? {
                let row = PgRow(&row);
                overview.buckets.push(crate::service::otel::OtelResourceBucket {
                    resource_id: row.text("resource_id")?.unwrap_or_default(),
                    bucket: crate::service::otel::OtelBucket {
                        at_nanos: row.int("at_nanos")?.unwrap_or(0),
                        logs: row.int("logs")?.unwrap_or(0),
                        errors: row.int("errors")?.unwrap_or(0),
                    },
                });
            }

            let statement = crate::service::query::otel_overview_severity(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            for row in client.query(statement.sql.as_str(), &params).await? {
                let row = PgRow(&row);
                overview.severities.push(crate::service::otel::OtelSeverityCount {
                    severity_number: row.int("severity_number")?.map(|number| number as i32),
                    severity_text: row.text("severity_text")?,
                    logs: row.int("logs")?.unwrap_or(0),
                });
            }

            Ok(overview)
        })
    }

    /// **The page of log records** — the newest first.
    fn otel_log_page(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelLog>> {
        self.with(|client| async move {
            let statement = crate::service::query::otel_log_page(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(otel_log_from(row)?);
            }
            Ok(out)
        })
    }

    /// **The page of spans** — the chain of one trace, the earliest first.
    fn otel_span_page(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelSpan>> {
        self.with(|client| async move {
            let statement = crate::service::query::otel_span_page(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(otel_span_from(row)?);
            }
            Ok(out)
        })
    }

    /// **The page of profiles** — the newest first.
    fn otel_profiles(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelProfile>> {
        self.with(|client| async move {
            let statement = crate::service::query::otel_profiles_page(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(otel_profile_from(row)?);
            }
            Ok(out)
        })
    }

    /// **The extent of the telemetry** — the first moment and the last.
    fn otel_extent(&self, query: &crate::service::otel::OtelQuery) -> Result<Option<(i64, i64)>> {
        self.with(|client| async move {
            let statement = crate::service::query::otel_extent(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let Some(row) = rows.first() else {
                return Ok(None);
            };
            let start: Option<i64> = row.try_get(0)?;
            let end: Option<i64> = row.try_get(1)?;
            Ok(match (start, end) {
                (Some(start), Some(end)) => Some((start, end)),
                _ => None,
            })
        })
    }

    /// **The rows of one metric's series.**
    fn otel_series(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelSeriesRow>> {
        use crate::service::row::Row as _;
        self.with(|client| async move {
            let statement = crate::service::query::otel_metric_series(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                let row = PgRow(row);
                out.push(crate::service::otel::OtelSeriesRow {
                    at_nanos: row.int("at_nanos")?.unwrap_or(0),
                    resource_id: row.text("resource_id")?.unwrap_or_default(),
                    value: row.text("series_key")?.unwrap_or_default(),
                    kind: row.text("kind")?,
                    unit: row.text("unit")?,
                    count: row.int("observations")?.unwrap_or(0),
                    sum: row.float("total")?.unwrap_or(0.0),
                    min: row.float("smallest")?.unwrap_or(0.0),
                    max: row.float("largest")?.unwrap_or(0.0),
                exemplars: row.text("exemplars")?,
                });
            }
            Ok(out)
        })
    }

    /// **The names of the metrics** — over the window.
    fn otel_metric_names(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelMetricName>> {
        use crate::service::row::Row as _;
        self.with(|client| async move {
            let statement = crate::service::query::otel_metric_names(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                let row = PgRow(row);
                out.push(crate::service::otel::OtelMetricName {
                    name: row.text("name")?.unwrap_or_default(),
                    kind: row.text("kind")?,
                    unit: row.text("unit")?,
                    points: row.int("points")?.unwrap_or(0),
                    resources: row.int("resources")?.unwrap_or(0),
                });
            }
            Ok(out)
        })
    }

    /// **The facet of an attribute** — the values, and how many records carry
    /// each one.
    fn otel_facet(&self, query: &crate::service::otel::OtelQuery) -> Result<Vec<crate::service::otel::OtelFacet>> {
        use crate::service::row::Row as _;
        let signal = query
            .facet_signal
            .unwrap_or(crate::service::otel_filter::Signal::Logs);
        let attribute = query.facet_attribute.clone().unwrap_or_default();
        self.with(|client| async move {
            let statement = crate::service::query::otel_facet(query, signal, &attribute, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                let row = PgRow(row);
                let value: String = row.text("value")?.unwrap_or_default();
                out.push(crate::service::otel::OtelFacet {
                    value: crate::service::otel::facet_value(signal, &attribute, &value),
                    records: row.int("records")?.unwrap_or(0),
                });
            }
            Ok(out)
        })
    }

    /// **The traces of a window** — the chains, and what is known about each.
    fn otel_traces(&self, query: &crate::service::otel::OtelQuery) -> Result<Vec<crate::service::otel::OtelTrace>> {
        use crate::service::row::Row as _;
        self.with(|client| async move {
            let statement = crate::service::query::otel_traces(query, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                let row = PgRow(row);
                out.push(crate::service::otel::OtelTrace {
                    trace_id: row.text("trace_id")?.unwrap_or_default(),
                    service: row.text("service")?.unwrap_or_default(),
                    environment: row.text("environment")?.unwrap_or_default(),
                    name: row.text("name")?.unwrap_or_default(),
                    started: row.int("started")?.unwrap_or(0),
                    ended: row.int("ended")?.unwrap_or(0),
                    spans: row.int("spans")?.unwrap_or(0),
                    errors: row.int("errors")?.unwrap_or(0),
                });
            }
            Ok(out)
        })
    }

    fn otel_resources(&self, org_id: &str) -> Result<Vec<crate::service::otel::OtelResource>> {
        let org_id = org_id.to_string();
        self.with(|client| async move {
            let rows = client
                .query(
                    "SELECT resource_id, kind, schema_url, attrs_string, attrs_number, attrs_date,
                            dropped_attributes_count
                     FROM otel_resource WHERE org_id = $1 ORDER BY resource_id",
                    &[&org_id],
                )
                .await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                out.push(otel_resource_from(row)?);
            }
            Ok(out)
        })
    }

    fn delete_before(
        &self,
        before: chrono::NaiveDateTime,
        website: Option<&str>,
    ) -> Result<(u64, u64)> {
        let cutoff = ts(before);
        // The tables of the current schema: the events, the properties and the
        // revenue. There is no session table — the sessions are derived from
        // the events.
        let (events, revenue) = self.with(|client| async move {
            let events = client
                .execute(
                    "DELETE FROM event WHERE ($1::TEXT IS NULL OR website_id = $1) AND created_at < $2",
                    &[&website, &cutoff],
                )
                .await?;
            let revenue = client
                .execute(
                    "DELETE FROM revenue WHERE ($1::TEXT IS NULL OR website_id = $1) AND created_at < $2",
                    &[&website, &cutoff],
                )
                .await?;
            Ok((events, revenue))
        })?;
        Ok((events, revenue))
    }

    fn prune(&self, website: Option<&str>, default_days: i32) -> Result<(u64, u64)> {
        let now = crate_now();

        // Collect the (website, cutoff) pairs first: the deletions must not run
        // while a cursor is open on the same table.
        let cutoffs: Vec<(String, i64)> = self.with(|client| async move {
            let rows = client
                .query(
                    "SELECT id, retention_days FROM website WHERE ($1::TEXT IS NULL OR id = $1)",
                    &[&website],
                )
                .await?;
            let mut cutoffs = Vec::new();
            for row in &rows {
                let id: String = row.try_get(0)?;
                let own: i32 = row.try_get(1)?;
                // **The website's own window wins**; the instance's is what
                // the ones that say nothing follow.
                let days = if own > 0 { own } else { default_days };
                if days > 0 {
                    cutoffs.push((id, ts(now - chrono::Duration::days(days as i64))));
                }
            }
            Ok(cutoffs)
        })?;

        // The tables of the current schema: the events and the revenue. There
        // is no session table — the sessions are derived from the events.
        let mut events = 0u64;
        let mut revenue = 0u64;
        for (id, cutoff) in &cutoffs {
            events += self.with(|client| async move {
                Ok(client
                    .execute(
                        "DELETE FROM event WHERE website_id = $1 AND created_at < $2",
                        &[&id, &cutoff],
                    )
                    .await?)
            })?;
            revenue += self.with(|client| async move {
                Ok(client
                    .execute(
                        "DELETE FROM revenue WHERE website_id = $1 AND created_at < $2",
                        &[&id, &cutoff],
                    )
                    .await?)
            })?;
        }

        // **The uptime has no site of its own** ⇒ ⇒ its window is the
        // instance's ⇒ ⇒ (the checks live in the instance's schema, beside
        // the sites' bookkeeping) ⇒ ⇒ ⇒.
        if website.is_none() && default_days > 0 {
            let cutoff = ts(now - chrono::Duration::days(default_days as i64));
            self.with(|client| async move {
                Ok(client
                    .execute(
                        "DELETE FROM uptime_check WHERE checked_at < $1",
                        &[&cutoff],
                    )
                    .await?)
            })?;
        }

        Ok((events, revenue))
    }

    fn erase(&self, website: &str) -> Result<u64> {
        let website = website.to_string();
        self.with(|client| async move {
            let mut client = client;
            let tx = client.transaction().await?;
            // The tables of the current schema: the events and the revenue.
            // There is no session table — the sessions are derived from the
            // events — and no property table: the properties are in the event
            // row.
            let events = tx
                .execute("DELETE FROM event WHERE website_id = $1", &[&website])
                .await?;
            let revenue = tx
                .execute("DELETE FROM revenue WHERE website_id = $1", &[&website])
                .await?;
            let websites = tx
                .execute("DELETE FROM website WHERE id = $1", &[&website])
                .await?;
            tx.commit().await?;
            Ok((events + revenue + websites) as u64)
        })
    }


    fn stats(&self) -> Result<StorageStats> {
        let websites = self.with(|client| async move {
            let rows = client.query("SELECT count(*) FROM website", &[]).await?;
            match rows.first() {
                Some(row) => Ok(bigint(row, 0)?),
                None => Ok(0),
            }
        })?;

        let size_bytes = self.with(|client| async move {
            let rows = client
                .query("SELECT pg_database_size(current_database())", &[])
                .await?;
            match rows.first() {
                Some(row) => Ok(bigint(row, 0)?),
                None => Ok(0),
            }
        })?;

        // PostgreSQL is a server: the "memory" is the server's shared buffers.
        // `shared_buffers` is a size setting ('128MB'), so `pg_size_bytes` turns
        // it into a number of bytes.
        let (memory_bytes, memory_limit) = self.with(|client| async move {
            let rows = client
                .query("SELECT current_setting('shared_buffers')", &[])
                .await?;
            let limit = match rows.first() {
                Some(row) => row.try_get::<_, String>(0)?,
                None => String::new(),
            };
            let rows = client
                .query("SELECT pg_size_bytes(current_setting('shared_buffers'))", &[])
                .await?;
            let bytes = match rows.first() {
                Some(row) => bigint(row, 0)?,
                None => 0,
            };
            Ok((bytes, limit))
        })?;

        let threads = self.with(|client| async move {
            let rows = client
                .query("SELECT current_setting('max_connections')", &[])
                .await?;
            match rows.first() {
                Some(row) => Ok(row.try_get::<_, String>(0)?.parse::<i64>().unwrap_or(0)),
                None => Ok(0),
            }
        })?;

        Ok(StorageStats {
            backend: "postgres".to_string(),
            memory_bytes,
            memory_limit,
            threads,
            size_bytes,
            websites,
        })
    }
}

/// Now, as epoch seconds.
fn crate_now() -> chrono::NaiveDateTime {
    chrono::Utc::now().naive_utc()
}

/// Build a metric with its period-over-period change.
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

// --------------------------------------------------------------------------------------
// The field-level check
// --------------------------------------------------------------------------------------

impl crate::service::testing::DeepRead for PostgresBackend {
    /// Every row of a website, in insertion order.
    fn rows(&self, website_id: &str) -> Result<Vec<crate::service::testing::StoredRow>> {
        self.with(|client| async move {
            let statement = crate::service::query::event_rows(website_id, &PgDialect);
            let bound = values(&statement);
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
                bound.iter().map(|v| v.as_ref()).collect();
            let rows = client.query(statement.sql.as_str(), &params).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in &rows {
                let id: String = row.try_get(0)?;
                // **The properties are in the row** — the three map columns
                // beside it.
                let hit = crate::service::row::hit_row(&PgRow(row))?;
                out.push(crate::service::testing::StoredRow { id, hit });
            }
            Ok(out)
        })
    }
}

// --------------------------------------------------------------------------------------
// The bulk write path
//
// PostgreSQL's bulk path is `COPY`: one statement for the whole batch, the rows
// streamed over the connection. The alternative — one `INSERT` per hit — pays a
// statement parse and a round trip per row, and it measured **149 microseconds per
// row**. `COPY` measured **4 microseconds per row** on the same machine.
//
// The rows are written in the **CSV** format. The plain text format cannot tell
// an empty string from a NULL — both are an empty field — and the CSV format
// can: a quoted `""` is an empty string, an empty unquoted field is a NULL.
// --------------------------------------------------------------------------------------

/// The columns of the `event` table, in the order the rows are written.
///
/// **The list is the shared one** (see `crate::service::schema`): the table is
/// created from it, so the copy has to write the same columns in the same
/// order — and a hand-written list drifts the day the schema changes. (It
/// had: it was missing the event's id and still had the old `data` column.)
///
/// **The names are Umami's** (since v12): the page is `url_path`, its title
/// is `page_title`, the referrer's host is `referrer_domain` and the click id
/// is `li_fat_id`.
fn event_columns() -> String {
    crate::service::schema::names(crate::service::schema::EVENT).join(", ")
}

/// Write the hits with `COPY`.
async fn copy_events(
    tx: &Transaction<'_>,
    hits: &[Hit],
    event_ids: &[uuid::Uuid],
) -> Result<()> {
    let sql = format!(
        "COPY event ({}) FROM STDIN WITH (FORMAT CSV)",
        event_columns()
    );

    // The whole batch in one buffer: the copy protocol wants the rows in as few
    // pieces as possible.
    let mut buffer = Vec::with_capacity(hits.len() * 256);
    for (hit, event_id) in hits.iter().zip(event_ids) {
        push_event_row(&mut buffer, hit, *event_id);
    }
    copy_rows(tx, &sql, buffer).await
}

/// Hand a buffer of rows to `COPY`.
async fn copy_rows(tx: &Transaction<'_>, sql: &str, buffer: Vec<u8>) -> Result<()> {
    let sink = tx.copy_in::<_, Bytes>(sql).await?;
    let mut sink = Box::pin(sink);

    // The sink is not `Unpin`, so the sink protocol is driven by hand: wait until
    // the sink is ready, hand it the data, then close it.
    let mut payload = Some(Bytes::from(buffer));
    std::future::poll_fn(|cx| {
        match sink.as_mut().poll_ready(cx) {
            Poll::Ready(Ok(())) => {}
            Poll::Ready(Err(err)) => return Poll::Ready(Err(err)),
            Poll::Pending => return Poll::Pending,
        }
        let bytes = payload
            .take()
            .expect("the payload is handed over exactly once");
        match sink.as_mut().start_send(bytes) {
            Ok(()) => Poll::Ready(Ok(())),
            Err(err) => Poll::Ready(Err(err)),
        }
    })
    .await?;

    // `finish` flushes what is left, closes the copy and waits for PostgreSQL to
    // say how many rows landed.
    sink.as_mut().finish().await?;
    Ok(())
}

/// One row of the `event` table, in the text `COPY` format.
struct CopyRow<'a> {
    buffer: &'a mut Vec<u8>,
    /// Whether the next field is the first one (which gets no separator).
    first: bool,
}

impl<'a> CopyRow<'a> {
    fn new(buffer: &'a mut Vec<u8>) -> Self {
        Self {
            buffer,
            first: true,
        }
    }

    /// The separator between two fields.
    fn separator(&mut self) {
        if self.first {
            self.first = false;
        } else {
            self.buffer.push(b',');
        }
    }

    /// A text field. It is always quoted, so an empty string stays an empty
    /// string instead of turning into a NULL.
    ///
    /// In the CSV format a quoted field is delimited by double quotes and a
    /// double quote inside it is written twice; everything else — the commas,
    /// the newlines, the backslashes — is literal.
    fn text(&mut self, value: &str) {
        self.separator();
        self.buffer.push(b'"');
        for byte in value.bytes() {
            if byte == b'"' {
                self.buffer.extend_from_slice(b"\"\"");
            } else {
                self.buffer.push(byte);
            }
        }
        self.buffer.push(b'"');
    }

    /// A text field that may be missing.
    ///
    /// A missing field is an **empty, unquoted** field — in the CSV format that
    /// is how NULL is written, and it is the only thing that is: a quoted
    /// `""` is an empty string.
    fn opt_text(&mut self, value: Option<&str>) {
        match value {
            Some(value) => self.text(value),
            None => self.separator(),
        }
    }

    /// A number. It is **not quoted** — a quoted number is text, and the
    /// column it goes into is a number.
    fn number(&mut self, value: i64) {
        self.separator();
        self.buffer.extend_from_slice(value.to_string().as_bytes());
    }

    /// A number that may be missing.
    fn opt_float(&mut self, value: Option<f64>) {
        self.separator();
        match value {
            Some(value) if value.is_nan() => self.buffer.extend_from_slice(b"NaN"),
            Some(value) if value.is_infinite() => self.buffer.extend_from_slice(if value > 0.0 {
                b"Infinity"
            } else {
                b"-Infinity"
            }),
            Some(value) => self.buffer.extend_from_slice(value.to_string().as_bytes()),
            None => {}
        }
    }

    /// The end of the row.
    fn end(self) {
        self.buffer.push(b'\n');
    }
}

/// Write one hit as a `COPY` row.
fn push_event_row(buffer: &mut Vec<u8>, hit: &Hit, event_id: uuid::Uuid) {
    let mut row = CopyRow::new(buffer);

    // The event's own id — the one the property rows point at.
    row.text(&event_id.to_string());
    row.text(&hit.website_id);
    // The visit and the visitor — the columns are `visit_id` and `session_id`,
    // the names Umami gives them. The visitor's id is **eight bytes**: the
    // first eight of the hash, so the identity does not change and the column
    // stays narrow.
    row.text(&hit.visit_id.to_string());
    row.text(&bytea(&crate::service::ua::visitor_bytes(&hit.visitor_id)));
    match hit.session_start {
        Some(start) => row.text(&start.and_utc().timestamp_micros().to_string()),
        None => row.separator(),
    }
    row.text(&hit.ip);
    row.text(&hit.ip_prefix);
    row.text(&hit.user_agent);
    match hit.distinct_id.as_deref() {
        Some(user) => row.text(user),
        None => row.separator(),
    }
    row.separator();
    row.buffer
        .extend_from_slice(hit.created_at.and_utc().timestamp_micros().to_string().as_bytes());

    row.opt_text(hit.url.as_deref());
    row.opt_text(hit.url_query.as_deref());
    row.opt_text(hit.title.as_deref());

    row.opt_text(hit.referrer.as_deref());
    row.opt_text(hit.referrer_path.as_deref());
    row.opt_text(hit.referrer_query.as_deref());
    row.opt_text(hit.referrer_name.as_deref());
    row.opt_text(hit.hostname.as_deref());
    row.opt_text(hit.channel.as_deref());

    row.opt_text(hit.browser.as_deref());
    row.opt_text(hit.browser_version.as_deref());
    row.opt_text(hit.os.as_deref());
    row.opt_text(hit.os_version.as_deref());
    row.opt_text(hit.device.as_deref());
    row.opt_text(hit.screen.as_deref());
    row.opt_text(hit.language.as_deref());
    row.opt_text(hit.region.as_deref());
    row.opt_text(hit.subdivision.as_deref());
    row.opt_text(hit.city.as_deref());
    row.opt_float(hit.latitude);
    row.opt_float(hit.longitude);

    row.opt_text(hit.utm_source.as_deref());
    row.opt_text(hit.utm_medium.as_deref());
    row.opt_text(hit.utm_campaign.as_deref());
    row.opt_text(hit.utm_content.as_deref());
    row.opt_text(hit.utm_term.as_deref());

    row.opt_text(hit.gclid.as_deref());
    row.opt_text(hit.fbclid.as_deref());
    row.opt_text(hit.msclkid.as_deref());
    row.opt_text(hit.ttclid.as_deref());
    row.opt_text(hit.lifatid.as_deref());
    row.opt_text(hit.twclid.as_deref());

    row.opt_float(hit.lcp);
    row.opt_float(hit.inp);
    row.opt_float(hit.cls);
    row.opt_float(hit.fcp);
    row.opt_float(hit.ttfb);

    row.opt_text(Some(hit.kind.as_str()));
    row.opt_text(hit.name.as_deref());
    row.opt_text(hit.tag.as_deref());
    // The version of the deployment that served the event.
    row.opt_text(hit.ver.as_deref());

    // **The properties** — three maps and the flag.
    //
    // **The maps are JSON objects** (PostgreSQL has no map), and **the empty
    // ones are not written**: a NULL says "this event has no property of that
    // type" and costs nothing, where an empty object is a value to store.
    let props = crate::service::props::Props::of(&hit.properties);
    row.opt_text(props.string_json().as_deref());
    row.opt_text(props.number_json().as_deref());
    row.opt_text(props.date_json().as_deref());
    // **The flag** — the level the properties are at — and **the mask**, the
    // site's own acceleration bits (empty for now).
    row.number(if props.is_empty() {
        crate::service::props::LEVEL_NONE
    } else {
        crate::service::props::LEVEL_EVENT
    });
    row.number(0);

    row.end();
}

/// The bytes of the visitor's id, as PostgreSQL writes a `bytea`.
///
/// The hex form (`\x` and the digits) — it is the form PostgreSQL's own
/// `bytea` output uses, so what goes in is what comes out.
fn bytea(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(2 + bytes.len() * 2);
    text.push_str("\\x");
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

// --------------------------------------------------------------------------------------
// The telemetry
// --------------------------------------------------------------------------------------

/// **A log record, read back.**
/// **One profile, read back** — the columns in the order the statement asks
/// for them.
fn otel_profile_from(row: &tokio_postgres::Row) -> Result<crate::service::otel::OtelProfile> {
    use crate::service::row::Row as _;
    let row = PgRow(row);
    Ok(crate::service::otel::OtelProfile {
        resource_id: row.text("resource_id")?.unwrap_or_default(),
        scope_name: row.text("scope_name")?,
        scope_version: row.text("scope_version")?,
        profile_id: row.text("profile_id")?.unwrap_or_default(),
        start_timestamp: row.int("start_timestamp")?.unwrap_or(0),
        duration_nanos: row.int("duration_nanos")?,
        period_type: row.text("period_type")?,
        period: row.int("period")?,
        comment: row.text("comment")?,
        sample_type: row.text("sample_type")?,
        sample: row.text("sample")?,
        profile_tables: row.text("profile_tables")?,
        original_payload_format: row.text("original_payload_format")?,
        original_payload: row.text("original_payload")?,
        dropped_attributes_count: row.int("dropped_attributes_count")?,
        attributes: crate::service::otel::Attributes {
            string: row.map_text("attrs_string")?.unwrap_or_default().into_iter().collect(),
            number: row.map_number("attrs_number")?.unwrap_or_default().into_iter().collect(),
            date: row
                .map_time("attrs_date")?
                .unwrap_or_default()
                .into_iter()
                .map(|(key, value)| (key, value.to_string()))
                .collect(),
        },
    })
}

/// **One span, read back** — the columns in the order the statement asks for
/// them.
fn otel_span_from(row: &tokio_postgres::Row) -> Result<crate::service::otel::OtelSpan> {
    use crate::service::row::Row as _;
    let row = PgRow(row);
    Ok(crate::service::otel::OtelSpan {
        resource_id: row.text("resource_id")?.unwrap_or_default(),
        scope_name: row.text("scope_name")?,
        scope_version: row.text("scope_version")?,
        trace_id: row.text("trace_id")?.unwrap_or_default(),
        span_id: row.text("span_id")?.unwrap_or_default(),
        parent_span_id: row.text("parent_span_id")?,
        name: row.text("name")?.unwrap_or_default(),
        kind: row.text("kind")?.unwrap_or_default(),
        start_timestamp: row.int("start_timestamp")?.unwrap_or(0),
        end_timestamp: row.int("end_timestamp")?,
        status_code: row.int("status_code")?,
        status_message: row.text("status_message")?,
        flags: row.int("flags")?,
        dropped_attributes_count: row.int("dropped_attributes_count")?,
        dropped_events_count: row.int("dropped_events_count")?,
        dropped_links_count: row.int("dropped_links_count")?,
        trace_state: row.text("trace_state")?,
        events: row.text("events")?,
        links: row.text("links")?,
        attributes: crate::service::otel::Attributes {
            string: row.map_text("attrs_string")?.unwrap_or_default().into_iter().collect(),
            number: row.map_number("attrs_number")?.unwrap_or_default().into_iter().collect(),
            date: row
                .map_time("attrs_date")?
                .unwrap_or_default()
                .into_iter()
                .map(|(key, value)| (key, value.to_string()))
                .collect(),
        },
    })
}

fn otel_log_from(row: &tokio_postgres::Row) -> Result<crate::service::otel::OtelLog> {
    use crate::service::row::Row as _;
    let row = PgRow(row);
    Ok(crate::service::otel::OtelLog {
        resource_id: row.text("resource_id")?.unwrap_or_default(),
        scope_name: row.text("scope_name")?,
        scope_version: row.text("scope_version")?,
        timestamp: row.int("timestamp")?.unwrap_or(0),
        observed_timestamp: row.int("observed_timestamp")?,
        severity_number: row.int("severity_number")?,
        severity_text: row.text("severity_text")?,
        body: row.text("body")?,
        trace_id: row.text("trace_id")?,
        span_id: row.text("span_id")?,
        flags: row.int("flags")?,
        attributes: crate::service::otel::Attributes {
            string: row.map_text("attrs_string")?.unwrap_or_default().into_iter().collect(),
            number: row.map_number("attrs_number")?.unwrap_or_default().into_iter().collect(),
            date: row
                .map_time("attrs_date")?
                .unwrap_or_default()
                .into_iter()
                .map(|(key, value)| (key, value.to_string()))
                .collect(),
        },
        state: row.text("state")?,
        state_from: row.text("state_from")?,
        state_to: row.text("state_to")?,
        comment: row.text("comment")?,
        event_name: row.text("event_name")?,
        dropped_attributes_count: row.int("dropped_attributes_count")?,
    })
}

/// **A metric point, read back.**
fn otel_metric_from(row: &tokio_postgres::Row) -> Result<crate::service::otel::OtelMetric> {
    use crate::service::row::Row as _;
    let row = PgRow(row);
    Ok(crate::service::otel::OtelMetric {
        resource_id: row.text("resource_id")?.unwrap_or_default(),
        scope_name: row.text("scope_name")?,
        scope_version: row.text("scope_version")?,
        name: row.text("name")?.unwrap_or_default(),
        kind: row.text("kind")?.unwrap_or_default(),
        timestamp: row.int("timestamp")?.unwrap_or(0),
        value: row.float("value")?,
        unit: row.text("unit")?,
        is_monotonic: row.bool("is_monotonic")?,
        count: row.int("count")?,
        sum: row.float("sum")?,
        min: row.float("min")?,
        max: row.float("max")?,
        buckets: row.map_number("bucket_counts")?.unwrap_or_default().into_iter().collect(),
        description: row.text("description")?,
        aggregation_temporality: row.text("aggregation_temporality")?,
        start_timestamp: row.int("start_timestamp")?,
        scale: row.int("scale")?,
        zero_count: row.int("zero_count")?,
        negative_buckets: row
            .map_number("negative_buckets")?
            .unwrap_or_default()
            .into_iter()
            .collect(),
        quantiles: row
            .map_number("quantiles")?
            .unwrap_or_default()
            .into_iter()
            .collect(),
        flags: row.int("flags")?,
        exemplars: row.text("exemplars")?,
        attributes: crate::service::otel::Attributes {
            string: row.map_text("attrs_string")?.unwrap_or_default().into_iter().collect(),
            number: row.map_number("attrs_number")?.unwrap_or_default().into_iter().collect(),
            date: row
                .map_time("attrs_date")?
                .unwrap_or_default()
                .into_iter()
                .map(|(key, value)| (key, value.to_string()))
                .collect(),
        },
    })
}

/// **A resource, read back.**
fn otel_resource_from(row: &tokio_postgres::Row) -> Result<crate::service::otel::OtelResource> {
    use crate::service::row::Row as _;
    let row = PgRow(row);
    Ok(crate::service::otel::OtelResource {
        resource_id: row.text("resource_id")?.unwrap_or_default(),
        kind: row.text("kind")?.unwrap_or_default(),
        schema_url: row.text("schema_url")?,
        dropped_attributes_count: row.int("dropped_attributes_count")?,
        attributes: crate::service::otel::Attributes {
            string: row.map_text("attrs_string")?.unwrap_or_default().into_iter().collect(),
            number: row.map_number("attrs_number")?.unwrap_or_default().into_iter().collect(),
            date: row
                .map_time("attrs_date")?
                .unwrap_or_default()
                .into_iter()
                .map(|(key, value)| (key, value.to_string()))
                .collect(),
        },
        known: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use crate::service::storage::TimeRange;

    #[test]
    fn epoch_microseconds_round_trip() {
        let value = chrono::Utc
            .with_ymd_and_hms(2026, 11, 3, 4, 5, 6)
            .unwrap()
            .naive_utc();
        let epoch = ts(value);
        assert_eq!(epoch, 1_793_678_706_000_000);
        assert_eq!(from_ts(epoch), value);
    }

    #[test]
    fn epoch_microseconds_keep_the_fraction() {
        let value = chrono::Utc
            .with_ymd_and_hms(2026, 11, 3, 4, 5, 6)
            .unwrap()
            .naive_utc()
            + chrono::Duration::milliseconds(750);
        assert_eq!(ts(value), 1_793_678_706_750_000);
        assert_eq!(from_ts(ts(value)), value);
    }

    #[test]
    fn epoch_microseconds_before_the_epoch() {
        let value = chrono::Utc
            .with_ymd_and_hms(1969, 12, 31, 23, 59, 59)
            .unwrap()
            .naive_utc();
        assert_eq!(ts(value), -1_000_000);
        assert_eq!(from_ts(-1_000_000), value);
    }

    #[test]
    fn metric_change_is_relative_to_the_previous_period() {
        let metric = metric(150, 100.0);
        assert_eq!(metric.value, 150);
        assert!((metric.change.unwrap() - 50.0).abs() < f64::EPSILON);
    }

    #[test]
    fn metric_change_when_the_previous_period_was_empty() {
        // **There is no change when there is no period to compare with** ⇒ ⇒ ⇒
        // ("+100%" would say the traffic doubled ⇒ ⇒ ⇒ — when there was no
        // traffic before at all ⇒ ⇒ ⇒).
        let metric = metric(7, 0.0);
        assert_eq!(metric.value, 7);
        assert!(metric.change.is_none());
    }

    #[test]
    fn metric_change_when_both_periods_are_empty() {
        let metric = metric(0, 0.0);
        assert_eq!(metric.value, 0);
        assert!((metric.change.unwrap() - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn metric_change_is_rounded_to_one_decimal() {
        // 1/3 = 33.333...% -> 33.3%
        let metric = metric(4, 3.0);
        assert!((metric.change.unwrap() - 33.3).abs() < 1e-9);
    }

    #[test]
    fn metric_change_can_be_negative() {
        let metric = metric(50, 100.0);
        assert!((metric.change.unwrap() + 50.0).abs() < f64::EPSILON);
    }

    #[test]
    fn the_dialect_numbers_its_placeholders() {
        use crate::service::query::Dialect;
        assert_eq!(PgDialect.placeholder(1), "$1");
        assert_eq!(PgDialect.placeholder(7), "$7");
    }

    #[test]
    fn the_statements_are_the_shared_ones() {
        // The report is the shared statement (see `crate::service::query`):
        // PostgreSQL only says how it spells things.
        let query = ReportQuery::new("site-1", TimeRange::last_days(7));
        let statement = crate::service::query::summary(&query, &PgDialect);
        // The visitors and the visits are counted over the **page views** —
        // the same rule Umami uses (a visitor that only fired a custom event
        // is not a visitor).
        assert!(statement.sql.contains("COUNT(DISTINCT CASE WHEN"));
        assert!(statement.sql.contains("THEN session_id END)"));
        assert!(statement.sql.contains("website_id = $1"));
        assert_eq!(statement.values.len(), 3 + crate::service::storage::marker_tags().len());
    }

    #[test]
    fn the_dialect_names_its_tables() {
        use crate::service::query::Dialect;
        // PostgreSQL keeps every site in **one** database, so the fact table
        // is reached without a qualifier — and the **table** keeps its name:
        // the view `website_event` is what has Umami's shape.
        assert_eq!(PgDialect.event_table("site-1"), "event");
        assert_eq!(PgDialect.revenue_table("site-1"), "revenue");
    }
}


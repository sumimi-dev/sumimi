//! The DuckDB backend.
//!
//! Every report and every write goes through here. The SQL is DuckDB-specific on
//! purpose — timestamps, date bucketing, distinct counting and upsert syntax all
//! differ between engines, so each backend implements the trait in its own dialect.
//!
//! The SQLite backend is in [`crate::service::sqlite`] and the PostgreSQL one in
//! [`crate::service::postgres`].

use anyhow::Result;
use chrono::NaiveDateTime;
use duckdb::types::Value;
use duckdb::Connection;

use crate::service::models::{
    BreakdownRow, CountryMetrics, EventRow, Hit, MetricsSummary, MetricValue, SessionRow, Website,
};
use crate::service::pool::Db;
use crate::service::query::{Dialect, Granularity, Param};
use crate::service::storage::{
    group_sessions, session_scan_limit, Dimension, Layout, ReportQuery, SessionEvent, Storage,
    StorageStats, SummaryMetrics, WebsitePatch,
};

/// How DuckDB spells the things that differ.
///
/// Everything else — the columns, the conditions, the counts — is in the
/// shared queries (see [`crate::service::query`]).
///
/// **The table's name is here too**, because where the rows live is the
/// engine's business: in the shape of an instance every site has a file of
/// its own, so the table is written `s_….website_event`; in the flat shape
/// (the archive, the tools that measure things) it is written plain.
pub struct Duck {
    /// How the fact tables are reached.
    layout: Layout,
    /// The cold tier — the shards beside the file, when the instance has one.
    cold: Option<crate::service::cold::Cold>,
    /// The cold tier in a bucket — when the shards live there instead.
    remote: Option<crate::service::cold::Remote>,
}

impl Duck {
    /// The dialect of the given shape.
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            cold: None,
            remote: None,
        }
    }

    /// The dialect of the given shape, with the cold tier beside it.
    ///
    /// **The cold tier is read through the same statement as the hot one**
    /// ⇒ ⇒ the 口径 does not know where the rows live ⇒ ⇒ the shape of the
    /// storage is free to change without touching a single number.
    pub fn with_cold(mut self, cold: Option<crate::service::cold::Cold>) -> Self {
        self.cold = cold;
        self
    }

    /// The dialect with the cold tier in a bucket.
    ///
    /// **The remote replaces the local tier** — the shards beside the file
    /// and the shards in the bucket hold the same days ⇒ ⇒ reading both
    /// would count every day twice.
    pub fn with_remote(mut self, remote: Option<crate::service::cold::Remote>) -> Self {
        self.remote = remote;
        self
    }

    /// The rows of a table: the hot ones and, when the site has shards, the
    /// cold ones.
    ///
    /// The two are read as one table ⇒ ⇒ a report does not know that part of
    /// the rows live in Parquet files ⇒ ⇒ the numbers are the same either
    /// way.
    fn with_cold_rows(&self, hot: &str, website_id: &str, table: &str) -> String {
        // **One place at a time**: the shards beside the file, or the ones in
        // the bucket — never both, they hold the same days.
        // **The remote's key is the org and the site** ⇒ ⇒ — the bucket is
        // partitioned by org as the disk is ⇒ ⇒ ⇒.
        let key = self
            .cold
            .as_ref()
            .map(|cold| cold.cold_key(website_id))
            .unwrap_or_else(|| website_id.to_string());
        let cold = match &self.remote {
            Some(remote) => Some(remote.read_expr(&key, table)),
            None => self
                .cold
                .as_ref()
                .and_then(|cold| cold.read_expr(website_id, table)),
        };
        match cold {
            // **Nothing there** — the manifest says the site has no shards.
            Some(cold) if cold.is_empty() => hot.to_string(),
            // **The union is by name** — a shard that was written before a
            // column was added does not have that column, and the rows of the
            // old shard get NULL there instead of the read failing. The cost
            // is nothing (measured: 3.4–3.7 ms against 3.7–3.9 ms for the
            // union by position, over 7.3M rows on each side).
            Some(cold) => format!("((SELECT * FROM {hot}) UNION ALL BY NAME ({cold}))"),
            None => hot.to_string(),
        }
    }

    /// The catalog a site's tables live in.
    fn catalog(&self, website_id: &str) -> Option<String> {
        match self.layout {
            Layout::PerSite => Some(crate::service::db::site_alias(website_id)),
            Layout::Flat => None,
        }
    }
}

impl Dialect for Duck {
    /// DuckDB has a uuid type and prints it in the standard form.
    fn event_id_text(&self, expr: &str) -> String {
        format!("{expr}::VARCHAR")
    }

    /// DuckDB's parameters are positional: the number does not matter.
    fn placeholder(&self, _n: usize) -> String {
        "?".to_string()
    }

    /// The moments are timestamps here, so they have to be counted.
    fn epoch_us(&self, expr: &str) -> String {
        format!("epoch_us({expr})")
    }

    fn greatest(&self, a: &str, b: &str) -> String {
        format!("GREATEST({a}, {b})")
    }

    fn cast_double(&self, expr: &str) -> String {
        format!("CAST({expr} AS DOUBLE)")
    }

    fn bucket(&self, granularity: Granularity, expr: &str) -> String {
        let format = match granularity {
            Granularity::Hour => "%Y-%m-%dT%H:00:00Z",
            // **The week starts on Monday** (DuckDB's own rule) and the month
            // starts on its first day ⇒ ⇒ ⇒ (the text is the same shape for
            // all three ⇒ ⇒ ⇒ — one format for the reader, one for the wire).
            Granularity::Day | Granularity::Week | Granularity::Month => "%Y-%m-%dT00:00:00Z",
        };
        format!(
            "strftime(date_trunc('{}', {expr}), '{format}')",
            granularity.name()
        )
    }

    fn event_table(&self, website_id: &str) -> String {
        let hot = match self.catalog(website_id) {
            Some(catalog) => format!("{catalog}.website_event"),
            None => "website_event".to_string(),
        };
        self.with_cold_rows(&hot, website_id, "website_event")
    }

    fn revenue_table(&self, website_id: &str) -> String {
        let hot = match self.catalog(website_id) {
            Some(catalog) => format!("{catalog}.revenue"),
            None => "revenue".to_string(),
        };
        self.with_cold_rows(&hot, website_id, "revenue")
    }

    // -- the telemetry --

    /// **The telemetry is in the org's file** ⇒ ⇒ — the org's data is one
    /// directory ⇒ ⇒ ⇒ — so the table is written under the org's alias ⇒ ⇒
    /// ⇒.
    ///
    /// ⇒ ⇒ **And the cold rows are read as one table with the hot ones** ⇒ ⇒
    /// — the shards of the org's tree are the union's other half ⇒ ⇒ — so
    /// the report does not know where the rows live ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **The union is given a name** ⇒ ⇒ — `t` ⇒ ⇒ — because a
    /// statement has to be able to say "the moment of that table" ⇒ ⇒ and a
    /// union cannot be qualified ⇒ ⇒ ⇒.
    fn otel_table(&self, org_id: &str, table: &str) -> crate::service::query::OtelTable {
        let hot = format!("{}.{}", crate::service::db::org_alias(org_id), table);
        // **The shards of the org's tree** ⇒ ⇒ — `None` when the tree has
        // none ⇒ ⇒ and the report then reads the hot rows alone (which is
        // what it did before the cold tier existed) ⇒ ⇒ ⇒.
        //
        // **The remote tier does not carry the telemetry yet** ⇒ ⇒ — the
        // bucket's manifest is the sites' ⇒ ⇒ — so the local tree is the one
        // that is read here ⇒ ⇒ ⇒.
        let cold = self
            .cold
            .as_ref()
            .and_then(|cold| cold.otel_read_expr(org_id, table));
        match cold {
            Some(cold) => crate::service::query::OtelTable {
                source: format!("((SELECT * FROM {hot}) UNION ALL BY NAME ({cold})) AS t"),
                qualifier: "t".to_string(),
            },
            None => crate::service::query::OtelTable::named(&hot),
        }
    }

    /// **DuckDB keeps the moments as `TIMESTAMP_NS`** ⇒ ⇒ — so they have to
    /// be counted ⇒ ⇒ ⇒.
    fn epoch_ns(&self, qualifier: &str, column: &str) -> String {
        format!("epoch_ns({qualifier}.{column})")
    }

    /// **DuckDB's `make_timestamp_ns`** ⇒ ⇒ — it takes the nanoseconds and
    /// gives the moment ⇒ ⇒ ⇒.
    fn ns_moment(&self, expr: &str) -> String {
        format!("make_timestamp_ns({expr})")
    }

    /// **DuckDB's `/` is a float division** ⇒ ⇒ — and a double cannot hold a
    /// moment (nineteen digits) ⇒ ⇒ ⇒ — so the integer division `//` is
    /// used ⇒ ⇒ ⇒.
    fn ns_bucket(&self, expr: &str, width: i64) -> String {
        format!("(({expr} // {width}) * {width})")
    }

    /// **DuckDB has a map type** ⇒ ⇒ — and the value of a key is read with
    /// the index ⇒ ⇒ ⇒.
    fn attr_value(&self, column: &str, key: &str) -> String {
        format!("{column}['{key}']")
    }

    /// **A key that is not there is NULL** ⇒ ⇒ — DuckDB says so itself ⇒ ⇒
    /// ⇒ — so the text is the text of the map ⇒ ⇒ ⇒.
    fn attr_text(&self, column: &str, key: &str) -> String {
        format!("{column}['{key}']")
    }

    /// **The number map is a map of numbers** ⇒ ⇒ — so the value is a number
    /// already ⇒ ⇒ ⇒ — and a key that is not there is NULL ⇒ ⇒ ⇒.
    fn attr_number(&self, column: &str, key: &str) -> String {
        format!("TRY_CAST({column}['{key}'] AS DOUBLE)")
    }

    /// **DuckDB's `contains`** ⇒ ⇒ — it says the text is in the string ⇒ ⇒
    /// ⇒.
    fn contains_text(&self, column: &str, placeholder: &str) -> String {
        format!("contains(lower({column}), {placeholder})")
    }

    /// **The text of an attribute, searched in** ⇒ ⇒ — and a key that is not
    /// there is NULL ⇒ ⇒ ⇒ — which the condition does not match ⇒ ⇒ ⇒.
    fn attr_contains(&self, column: &str, key: &str, placeholder: &str) -> String {
        format!("contains(lower({column}['{key}']), {placeholder})")
    }

    /// **DuckDB spells a number as text** ⇒ ⇒ — and it says `500.0` where
    /// ClickHouse says `500` ⇒ ⇒ ⇒ — so the number is made whole again in
    /// one place ⇒ ⇒ ⇒ (see [`crate::service::otel::number_text`]) ⇒ ⇒ ⇒.
    fn as_text(&self, expr: &str) -> String {
        format!("CAST({expr} AS VARCHAR)")
    }
}

/// A row of DuckDB, read by the name of its column.
pub struct DuckRow<'a>(pub &'a duckdb::Row<'a>);

impl crate::service::row::Row for DuckRow<'_> {
    fn text(&self, name: &str) -> Result<Option<String>> {
        Ok(self.0.get::<_, Option<String>>(name)?)
    }
    fn int(&self, name: &str) -> Result<Option<i64>> {
        Ok(self.0.get::<_, Option<i64>>(name)?)
    }
    fn float(&self, name: &str) -> Result<Option<f64>> {
        Ok(self.0.get::<_, Option<f64>>(name)?)
    }
    fn uuid(&self, name: &str) -> Result<Option<uuid::Uuid>> {
        Ok(self.0.get::<_, Option<uuid::Uuid>>(name)?)
    }
    fn blob(&self, name: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.0.get::<_, Option<Vec<u8>>>(name)?)
    }
    /// DuckDB has a uuid type, so the event id comes back as one.
    fn event_id(&self, name: &str) -> Result<Option<uuid::Uuid>> {
        Ok(self.0.get::<_, Option<uuid::Uuid>>(name)?)
    }
    fn time(&self, name: &str) -> Result<Option<NaiveDateTime>> {
        Ok(self.0.get::<_, Option<NaiveDateTime>>(name)?)
    }
    fn bool(&self, name: &str) -> Result<Option<bool>> {
        Ok(self.0.get::<_, Option<bool>>(name)?)
    }
    /// **DuckDB has no typed getter for a map** — the column comes back as a
    /// `Value`, and the entries are taken out of it here.
    fn map_text(&self, name: &str) -> Result<Option<Vec<(String, String)>>> {
        Ok(map_entries(self.0.get::<_, Option<Value>>(name)?, |value| {
            match value {
                Value::Text(text) => Some(text.clone()),
                _ => None,
            }
        }))
    }
    fn map_number(&self, name: &str) -> Result<Option<Vec<(String, f64)>>> {
        Ok(map_entries(self.0.get::<_, Option<Value>>(name)?, |value| {
            match value {
                Value::Double(number) => Some(*number),
                _ => None,
            }
        }))
    }
    fn map_time(&self, name: &str) -> Result<Option<Vec<(String, NaiveDateTime)>>> {
        Ok(map_entries(self.0.get::<_, Option<Value>>(name)?, |value| {
            match value {
                Value::Timestamp(duckdb::types::TimeUnit::Microsecond, micros) => {
                    chrono::DateTime::from_timestamp(0, 0)
                        .map(|epoch| epoch.naive_utc() + chrono::Duration::microseconds(*micros))
                }
                _ => None,
            }
        }))
    }
}

/// The entries of a map column.
///
/// **DuckDB has no typed getter for a map** (`Invalid column type Map`), so
/// the column comes back as a `Value` and the entries are taken out of it
/// here. **A value that is not the kind the column holds is skipped** — the
/// column holds one kind of value.
fn map_entries<T>(
    value: Option<Value>,
    take: impl Fn(&Value) -> Option<T>,
) -> Option<Vec<(String, T)>> {
    let Value::Map(entries) = value? else {
        return None;
    };
    let mut out = Vec::new();
    for (key, value) in entries.iter() {
        let Value::Text(key) = key else { continue };
        let Some(value) = take(value) else { continue };
        out.push((key.clone(), value));
    }
    Some(out)
}

/// The values of a statement, as DuckDB wants them.
pub(crate) fn values(statement: &crate::service::query::Statement) -> Vec<Value> {
    statement.values.iter().map(value).collect()
}

/// One value, as DuckDB wants it.
fn value(param: &Param) -> Value {
    match param {
        Param::Text(text) => Value::Text(text.clone()),
        Param::Int(number) => Value::BigInt(*number),
        Param::Small(number) => Value::Int(*number),
        Param::Float(number) => Value::Double(*number),
        // A uuid is bound as its text — the same way the appender binds it.
        Param::Uuid(id) => Value::Text(id.to_string()),
        // The event id is bound the same way: DuckDB has a uuid type and
        // takes the id as its own text, which it casts to the column's type.
        Param::EventId(id) => Value::Text(id.to_string()),
        Param::Time(moment) => timestamp(*moment),
        Param::Null => Value::Null,
    }
}

impl Storage for Db {
    fn backend(&self) -> &'static str {
        "duckdb"
    }

    fn websites(&self) -> Result<Vec<Website>> {
        self.with_read(websites)
    }

    fn website(&self, id: &str) -> Result<Option<Website>> {
        self.with_read(|conn| website(conn, id))
    }

    fn create_website(
        &self,
        name: &str,
        domain: Option<&str>,
        retention_days: i32,
        region_header: Option<&str>,
        org_id: &str,
    ) -> Result<Website> {
        let site = self.with_write(|conn| {
            create_website(conn, name, domain, retention_days, region_header, org_id)
        })?;
        // **The site is in its org** — the map knows it, so the file lands in
        // the org's folder.
        self.set_org(&site.id, org_id);
        // The site gets a file of its own — attached, and created if it is not
        // there yet, so the operator sees one file per site.
        self.ensure_site(&site.id)?;
        Ok(site)
    }

    fn default_org(&self) -> String {
        self.default_org.clone()
    }

    fn set_website_org(&self, id: &str, org_id: &str) -> Result<bool> {
        if self.with_read(|conn| website(conn, id))?.is_none() {
            return Ok(false);
        }
        self.move_site(id, org_id)?;
        Ok(true)
    }

    fn delete_org_data(&self, org_id: &str) -> Result<()> {
        // **The sites of the org go first** — their rows and their files.
        let sites = self.with_read(|conn| crate::service::db::websites_of_org(conn, org_id))?;
        for site in sites {
            Storage::delete_website(self, &site)?;
        }
        // **And then the folder** — the org's data is the folder that holds
        // it ⇒ ⇒ and removing it removes the data ⇒ ⇒ and nothing of the org
        // is left behind in the instance's own files.
        let directory = crate::service::db::org_dir(&self.path, org_id);
        if directory.exists() {
            std::fs::remove_dir_all(&directory).map_err(|error| {
                anyhow::anyhow!("removing the org's directory {}: {error}", directory.display())
            })?;
        }
        Ok(())
    }

    fn update_website(&self, id: &str, patch: &WebsitePatch) -> Result<Website> {
        self.with_write(|conn| update_website(conn, id, patch))
    }

    fn delete_website(&self, id: &str) -> Result<bool> {
        // **A site that is not there is not an error** — it is nothing to do.
        // ⇒ ⇒ The question is asked *before* the facts are touched: they live
        // in the site's own file, and that file is gone with the site ⇒ ⇒ ⇒
        // a second delete would be talking about a file that is not there.
        if self.with_read(|conn| website(conn, id))?.is_none() {
            return Ok(false);
        }
        let removed = self.with_write(|conn| {
            // The fact table is the only fact table: sessions and visitors are
            // derived from it, so deleting the events deletes them too.
            let (events, revenue) = erase_site(conn, id, self.layout())?;
            let _ = (events, revenue);
            let removed = conn.execute("DELETE FROM website WHERE id = ?", [id])?;
            Ok(removed > 0)
        })?;
        // The site's file is empty now — take it away.
        self.drop_site(id)?;
        Ok(removed)
    }

    fn summary(&self, query: &ReportQuery) -> Result<SummaryMetrics> {
        self.ensure_site(&query.website_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| summary(conn, query, &dialect))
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
        self.ensure_site(&query.website_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| breakdown(conn, query, dimension, &dialect))
    }

    fn country_metrics(&self, query: &ReportQuery) -> Result<Vec<CountryMetrics>> {
        self.ensure_site(&query.website_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| country_metrics(conn, query, &dialect))
    }

    fn timeseries(&self, query: &ReportQuery) -> Result<Vec<BreakdownRow>> {
        self.ensure_site(&query.website_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| timeseries(conn, query, &dialect))
    }

    fn events(&self, query: &ReportQuery) -> Result<Vec<BreakdownRow>> {
        self.ensure_site(&query.website_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| events(conn, query, &dialect))
    }

    fn query_strings(&self, query: &ReportQuery) -> Result<Vec<(String, i64)>> {
        self.ensure_site(&query.website_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| query_strings(conn, query, &dialect))
    }

    fn event_log(&self, query: &ReportQuery) -> Result<Vec<EventRow>> {
        self.ensure_site(&query.website_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| event_log(conn, query, &dialect))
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
        self.ensure_site(&query.website_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| recent_events(conn, query, limit, &dialect))
    }

    fn next_visit_id(&self) -> uuid::Uuid {
        self.visit_ids.next()
    }

    fn write_batch(&self, hits: &[Hit]) -> Result<()> {
        // Every site in the batch gets its file attached before the rows go
        // into it.
        for hit in hits {
            self.ensure_site(&hit.website_id)?;
        }
        self.with_write(|conn| write_batch(conn, hits, &self.event_ids, self.layout()))
    }

    fn write_revenue(&self, records: &[crate::service::models::Revenue]) -> Result<()> {
        for record in records {
            self.ensure_site(&record.website_id)?;
        }
        self.with_write(|conn| write_revenue(conn, records, self.layout()))
    }

    fn revenue(&self, query: &ReportQuery) -> Result<Vec<crate::service::models::Revenue>> {
        self.ensure_site(&query.website_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| revenue(conn, query, &dialect))
    }


    /// **The telemetry, in** — the resources, the logs, the metrics, the
    /// spans and the profiles.
    fn write_otel(
        &self,
        org_id: &str,
        resources: &[crate::service::otel::OtelResource],
        logs: &[crate::service::otel::OtelLog],
        metrics: &[crate::service::otel::OtelMetric],
        spans: &[crate::service::otel::OtelSpan],
        profiles: &[crate::service::otel::OtelProfile],
    ) -> Result<()> {
        // **The org's file is attached first** ⇒ ⇒ — the telemetry is in it ⇒
        // ⇒ ⇒.
        self.ensure_org(org_id)?;
        self.with_write(|conn| {
            crate::service::otel_db::write_otel(conn, org_id, resources, logs, metrics, spans, profiles)
        })
    }

    /// **The page of profiles** — the newest first.
    fn otel_profiles(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelProfile>> {
        self.ensure_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| crate::service::otel_db::otel_profiles(conn, query, &dialect))
    }

    /// **The page of spans** — the chain of one trace, the earliest first.
    fn otel_span_page(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelSpan>> {
        self.ensure_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| crate::service::otel_db::otel_span_page(conn, query, &dialect))
    }

    /// **The extent of the telemetry** — the first moment and the last.
    fn otel_extent(&self, query: &crate::service::otel::OtelQuery) -> Result<Option<(i64, i64)>> {
        self.ensure_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| crate::service::otel_db::otel_extent(conn, query, &dialect))
    }

    /// **The log records** — the newest first.
    fn otel_logs(&self, org_id: &str, limit: i64) -> Result<Vec<crate::service::otel::OtelLog>> {
        self.ensure_org(org_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| crate::service::otel_db::otel_logs(conn, org_id, limit, &dialect))
    }

    /// **The metric points** — the newest first.
    fn otel_metrics(
        &self,
        org_id: &str,
        name: Option<&str>,
        limit: i64,
    ) -> Result<Vec<crate::service::otel::OtelMetric>> {
        self.ensure_org(org_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| crate::service::otel_db::otel_metrics(conn, org_id, name, limit, &dialect))
    }

    /// **The resources** — what the telemetry is about.
    fn otel_resources(&self, org_id: &str) -> Result<Vec<crate::service::otel::OtelResource>> {
        self.ensure_org(org_id)?;
        self.with_read(|conn| crate::service::otel_db::otel_resources(conn, org_id))
    }

    /// **The overview of a window of telemetry.**
    fn otel_overview(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<crate::service::otel::OtelOverview> {
        self.ensure_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| crate::service::otel_db::otel_overview(conn, query, &dialect))
    }

    /// **The page of log records** — the newest first.
    fn otel_log_page(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelLog>> {
        self.ensure_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| crate::service::otel_db::otel_log_page(conn, query, &dialect))
    }

    /// **The rows of one metric's series.**
    fn otel_series(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelSeriesRow>> {
        self.ensure_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| crate::service::otel_db::otel_series(conn, query, &dialect))
    }

    /// **The names of the metrics** — over the window.
    fn otel_metric_names(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelMetricName>> {
        self.ensure_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| crate::service::otel_db::otel_metric_names(conn, query, &dialect))
    }

    /// **The facet of an attribute** — the values, and how many records carry
    /// each one.
    fn otel_facet(&self, query: &crate::service::otel::OtelQuery) -> Result<Vec<crate::service::otel::OtelFacet>> {
        self.ensure_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| crate::service::otel_db::otel_facet(conn, query, &dialect))
    }

    /// **The traces of a window** — the chains, and what is known about each.
    fn otel_traces(&self, query: &crate::service::otel::OtelQuery) -> Result<Vec<crate::service::otel::OtelTrace>> {
        self.ensure_org(&query.org_id)?;
        let dialect = self.dialect();
        self.with_read(|conn| crate::service::otel_db::otel_traces(conn, query, &dialect))
    }

    fn otel_search(
        &self,
        org: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<crate::service::otel::OtelSearchHit>> {
        self.ensure_org(org)?;
        let cold = self.cold().clone();
        let tree = cold.otel_dir(org);
        // **The indexes of the parts** ⇒ ⇒ — one per part ⇒ ⇒ — and the
        // parts that have none are not searched ⇒ ⇒ ⇒.
        let mut parts = crate::service::fts::parts_of(&tree);
        // **The hot index** ⇒ ⇒ — the rows that are not sealed yet ⇒ ⇒ — and
        // ⇒ ⇒ it comes first ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        let hot = crate::service::db::org_fts_root(self.path(), org).join(crate::service::fts::HOT);
        if hot.is_dir() {
            parts.insert(0, (crate::service::fts::HOT.to_string(), hot));
        }
        if parts.is_empty() {
            return Ok(Vec::new());
        }
        self.with_read(|conn| {
            let hits = crate::service::fts::search(&parts, query, limit)?;
            let mut out = Vec::new();
            for hit in hits {
                // **The body** ⇒ ⇒ — the hot index keeps it ⇒ ⇒ — and the
                // ⇒ ⇒ part's index does not ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
                let body = match hit.body.clone() {
                    Some(body) => Some(body),
                    None => {
                        // **The body comes from the shard** ⇒ ⇒ — the index
                        // ⇒ ⇒ says which row ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
                        let part_dir = tree.join(&hit.part);
                        let kind = hit.kind.clone().unwrap_or_default();
                        crate::service::fts::bodies(conn, &part_dir, &hit.file, &[hit.row], &kind)?
                            .into_iter()
                            .next()
                            .and_then(|(_, body)| body)
                    }
                };
                out.push(crate::service::otel::OtelSearchHit {
                    score: hit.score,
                    moment: hit.moment,
                    severity: hit.severity,
                    status: hit.status,
                    kind: hit.kind,
                    route: hit.route,
                    resource_id: hit.resource,
                    trace_id: hit.trace,
                    day: hit.day,
                    body,
                    built_at: hit.built_at,
                });
            }
            Ok(out)
        })
    }

    /// **Rebuild every index** — the parts' and the orgs' hot ones.
    fn reindex(&self) -> Result<()> {
        // **The parts' indexes** ⇒ ⇒ — one per part ⇒ ⇒ — and the ones
        // ⇒ ⇒ beside the shards ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        let cold = self.cold().clone();
        for org in self.attached_orgs() {
            let tree = cold.otel_dir(&org);
            let Ok(entries) = std::fs::read_dir(&tree) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let built = self.with_read(|conn| {
                    crate::service::fts::rebuild_part(conn, &path)
                });
                match built {
                    Ok(Some(built)) => tracing::info!(
                        part = %path.display(),
                        rows = built.rows,
                        bytes = built.bytes,
                        "the part's index was built"
                    ),
                    Ok(None) => {}
                    Err(error) => tracing::warn!(
                        part = %path.display(),
                        error = %error,
                        "the part's index could not be built"
                    ),
                }
            }
        }
        // **The hot indexes** ⇒ ⇒ — the rows that are not sealed yet ⇒ ⇒ ⇒.
        self.reindex_hot()
    }

    /// **Rebuild the orgs' hot indexes** — the search over the rows that are
    /// not sealed yet.
    ///
    /// ⇒ ⇒ **It is a rebuild** ⇒ ⇒ — the index is derived ⇒ ⇒ ⇒ — and it is
    /// ⇒ ⇒ built outside the write lock ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    fn reindex_hot(&self) -> Result<()> {
        let orgs = self.attached_orgs();
        for org in orgs {
            self.ensure_org(&org)?;
            let alias = crate::service::db::org_alias(&org);
            let out = crate::service::db::org_fts_root(self.path(), &org).join(crate::service::fts::HOT);
            let built = self.with_read(|conn| {
                crate::service::fts::build_hot(conn, &alias, &out)
            });
            match built {
                Ok(built) => tracing::info!(
                    org = %org,
                    rows = built.rows,
                    bytes = built.bytes,
                    "the hot index was built"
                ),
                Err(error) => tracing::warn!(org = %org, error = %error, "the hot index could not be built"),
            }
        }
        Ok(())
    }

    fn write_uptime_checks(&self, checks: &[crate::service::uptime::UptimeCheck]) -> Result<()> {
        // **The orgs' files are attached first** ⇒ ⇒ — the checks go into the
        // org's file ⇒ ⇒ ⇒.
        for org in orgs_of(checks.iter().map(|check| check.org_id.as_str())) {
            self.ensure_org(&org)?;
        }
        self.with_write(|conn| write_uptime_checks(conn, checks))
    }

    fn uptime_checks(
        &self,
        org_id: &str,
        target_id: &str,
        since: i64,
        limit: i64,
    ) -> Result<Vec<crate::service::uptime::UptimeCheck>> {
        // **The org's file is attached first** ⇒ ⇒ — the checks are in it ⇒
        // ⇒ ⇒.
        self.ensure_org(org_id)?;
        let cold = self.uptime_read_expr(org_id);
        self.with_read(|conn| {
            uptime_checks(conn, cold.as_deref(), org_id, target_id, since, limit)
        })
    }

    fn prune(&self, website: Option<&str>, default_days: i32) -> Result<(u64, u64)> {
        let removed = self.with_write(|conn| prune(conn, website, default_days, self.layout()))?;
        // **The cold tier's shards go with the hot rows.** The window covers
        // both tiers ⇒ ⇒ a day that is out of the window is out of the disk,
        // wherever it is written.
        for (site, cutoff) in self.with_read(|conn| prune_cutoffs(conn, website, default_days))? {
            crate::service::cold::delete_shards_before(self.cold(), &site, cutoff)?;
        }
        // **The uptime has no site of its own** ⇒ ⇒ its window is the
        // instance's ⇒ ⇒ and its rows go from both tiers ⇒ ⇒ ⇒ — and the
        // rows are in the orgs' files ⇒ ⇒ ⇒.
        //
        // **The telemetry is the org's too** ⇒ ⇒ — it is not a website's
        // rows ⇒ ⇒ — so its window is the instance's as well ⇒ ⇒ ⇒ (the
        // same rule, the same knob: `SUMIMI_RETENTION_DAYS`) ⇒ ⇒ ⇒.
        if website.is_none() && default_days > 0 {
            let cutoff = crate::service::db::now() - chrono::Duration::days(default_days as i64);
            let cold = self.cold().clone();
            for org in self.attached_orgs() {
                let alias = crate::service::db::org_alias(&org);
                self.with_write(|conn| {
                    conn.execute(
                        &format!("DELETE FROM {alias}.uptime_check WHERE checked_at < ?"),
                        duckdb::params![cutoff],
                    )?;
                    Ok::<_, anyhow::Error>(())
                })?;
                crate::service::cold::delete_shards_before(&cold, &cold.uptime_key(&org), cutoff)?;
                // **The telemetry's rows go from both tiers** ⇒ ⇒ — the hot
                // ones and the shards ⇒ ⇒ ⇒.
                self.with_write(|conn| delete_otel_before(conn, &org, cutoff))?;
                crate::service::cold::delete_shards_before(&cold, &cold.otel_key(&org), cutoff)?;
            }
        }
        Ok(removed)
    }

    fn seal_cold(&self, grace_days: i64) -> Result<crate::service::cold::Sealed> {
        let cold = self.cold().clone();
        let today = crate::service::db::now().date();
        let instance = self.event_ids.instance();
        self.with_write(|conn| {
            let mut sealed = crate::service::cold::seal_due(conn, &cold, grace_days, today, instance)?;
            // **The uptime has a tree of its own** ⇒ ⇒ its days are sealed on
            // their own ⇒ ⇒ (the checks are in the org's file, not in a
            // site's file ⇒ ⇒ and their key is the target and the moment)
            // ⇒ ⇒ ⇒ — **and the tree is the org's** ⇒ ⇒ ⇒.
            for org in self.attached_orgs() {
                let uptime =
                    crate::service::cold::seal_due_uptime(conn, &cold, &org, grace_days, today)?;
                sealed.shards.extend(uptime.shards);
                sealed.rows += uptime.rows;
                sealed.days.extend(uptime.days);
                // **The telemetry has a tree of its own** ⇒ ⇒ — its days are
                // sealed on their own ⇒ ⇒ (the rows are in the org's file,
                // not in a site's file ⇒ ⇒ and their key is the moment and
                // the resource) ⇒ ⇒ ⇒ — **and the tree is the org's** ⇒ ⇒ ⇒.
                let otel = crate::service::cold::seal_due_otel(conn, &cold, &org, grace_days, today)?;
                sealed.shards.extend(otel.shards);
                sealed.rows += otel.rows;
                sealed.days.extend(otel.days);
            }
            Ok(sealed)
        })
    }

    fn finish_cold(&self, shards: &[crate::service::cold::Shard]) -> Result<()> {
        let cold = self.cold().clone();
        // **One lock for the whole batch** ⇒ ⇒ — the hot rows go and the
        // shards become visible in it ⇒ ⇒ — so no report sees a day twice
        // (once in the shard, once in the hot tier) and none misses it ⇒ ⇒
        // ⇒.
        self.with_write(|conn| {
            // **The trees of the batch** ⇒ ⇒ — the web's sites, the uptime's
            // tree, the telemetry's tree ⇒ ⇒ ⇒.
            let mut trees: Vec<&str> = Vec::new();
            for shard in shards {
                if !trees.contains(&shard.site.as_str()) {
                    trees.push(&shard.site);
                }
            }
            for site in trees {
                // **The rows the shards hold go** — and nothing else ⇒ ⇒ ⇒.
                //
                // This is the invariant the whole cold tier rests on: a row
                // may only leave the hot tier if a shard has it.
                let alias = crate::service::cold::catalog_of(site);
                for shard in shards.iter().filter(|shard| shard.site == *site) {
                    let Some(name) =
                        shard.path.file_name().map(|n| n.to_string_lossy().to_string())
                    else {
                        continue;
                    };
                    let Some(table) = crate::service::cold::table_of(site, &name) else {
                        continue;
                    };
                    // **A shard that is already published** — its rows went
                    // with the first round that took it.
                    if !shard.path.exists() {
                        continue;
                    }
                    let gone = crate::service::cold::delete_rows_of(conn, &alias, table, shard)?;
                    tracing::info!(
                        table = table.table,
                        rows = gone,
                        file = %shard.path.display(),
                        "the hot rows went into the shard"
                    );
                }
                // **Then the shards become visible** ⇒ ⇒ — after every delete
                // ⇒ ⇒ (a shard must not go away before its rows do) ⇒ ⇒ ⇒.
                crate::service::cold::publish(&cold, site, shards)?;
            }
            Ok(())
        })
    }

    fn cold_shards(&self, site: &str) -> Result<Vec<String>> {
        self.cold().published_keys(site)
    }

    fn merge_cold(&self, grace_days: i64) -> Result<Vec<std::path::PathBuf>> {
        let cold = self.cold().clone();
        let today = crate::service::db::now().date();
        let orgs = self.attached_orgs();
        let mut folded = Vec::new();
        let merged = self.with_write(|conn| {
            crate::service::cold::merge_due(conn, &cold, &orgs, grace_days, today, &mut folded)
        })?;
        // **The parts' indexes are built after the lock is free** ⇒ ⇒ — the
        // ⇒ ⇒ build reads the shards ⇒ ⇒ ⇒ — and it takes minutes ⇒ ⇒ ⇒ ⇒
        // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        if !folded.is_empty() {
            self.with_read(|conn| {
                for part in &folded {
                    match crate::service::fts::build_part(conn, part) {
                        Ok(Some(built)) => tracing::info!(
                            part = %part.display(),
                            rows = built.rows,
                            bytes = built.bytes,
                            "the part's index was built"
                        ),
                        Ok(None) => {}
                        Err(error) => tracing::warn!(
                            part = %part.display(),
                            error = %error,
                            "the part's index could not be built"
                        ),
                    }
                }
                Ok::<_, anyhow::Error>(())
            })?;
        }
        Ok(merged)
    }

    fn delete_before(
        &self,
        before: chrono::NaiveDateTime,
        website: Option<&str>,
    ) -> Result<(u64, u64)> {
        self.with_write(|conn| delete_before(conn, before, website, self.layout()))
    }

    fn erase(&self, id: &str) -> Result<u64> {
        // A site that is not there has nothing to erase (see `delete_website`).
        //
        // ⇒ ⇒ The parameter is named `id`, not `website`: the free function
        // `website` is the one that looks a site up, and a parameter of that
        // name would shadow it.
        if self.with_read(|conn| website(conn, id))?.is_none() {
            return Ok(0);
        }
        let removed = self.with_write(|conn| {
            let (events, revenue) = erase_site(conn, id, self.layout())?;
            let websites = conn.execute("DELETE FROM website WHERE id = ?", [id])?;
            Ok(revenue + events + websites as u64)
        })?;
        self.drop_site(id)?;
        Ok(removed)
    }


    fn stats(&self) -> Result<StorageStats> {
        let websites = self.with_read(|conn| {
            let mut stmt = conn.prepare("SELECT count(*) FROM website")?;
            let mut rows = stmt.query([])?;
            match rows.next()? {
                Some(row) => Ok(row.get::<_, i64>(0)?),
                None => Ok(0),
            }
        })?;

        let (memory_bytes, memory_limit, threads) = self.with_read(|conn| {
            // `duckdb_memory()` has **one row per tag** — the buffer manager, the
            // hash tables, the string heap, … — so reading one row reads one
            // tag, not the total. The sum is the number that answers "how much
            // does the engine hold?".
            let usage: i64 = conn
                .query_row(
                    "SELECT coalesce(sum(memory_usage_bytes), 0) FROM duckdb_memory()",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);

            let limit: String = conn
                .query_row(
                    "SELECT CAST(current_setting('memory_limit') AS VARCHAR)",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or_else(|_| "unknown".to_string());
            let threads: i64 = conn
                .query_row("SELECT current_setting('threads')", [], |r| r.get(0))
                .unwrap_or(0);
            Ok((usage, limit, threads))
        })?;

        // The size of the **instance**: the main file and every site's file.
        let size_bytes: i64 = crate::service::db::instance_files(self.path(), "duckdb")
            .iter()
            .filter_map(|file| std::fs::metadata(file).ok())
            .map(|meta| meta.len() as i64)
            .sum();

        Ok(StorageStats {
            backend: "duckdb".to_string(),
            memory_bytes,
            memory_limit,
            threads,
            size_bytes,
            websites,
        })
    }
}

/// The tables of a site, as the statements name them.
///
/// **There is no property table** — the properties are in the event row, in
/// three map columns (see [`crate::service::props`]).
fn tables(layout: Layout, website_id: &str) -> (String, String) {
    match layout {
        Layout::PerSite => {
            let alias = crate::service::db::site_alias(website_id);
            (
                format!("{alias}.website_event"),
                format!("{alias}.revenue"),
            )
        }
        Layout::Flat => ("website_event".to_string(), "revenue".to_string()),
    }
}

/// Delete everything a site stored.
///
/// ⇒ ⇒ The events and the revenue are in the site's own file; the site's row
/// is in the main file and is not touched here.
fn erase_site(conn: &Connection, website_id: &str, layout: Layout) -> Result<(u64, u64)> {
    let (events, revenue) = tables(layout, website_id);
    let events = conn.execute(
        &format!("DELETE FROM {events} WHERE website_id = ?"),
        [website_id],
    )? as u64;
    let revenue = conn.execute(
        &format!("DELETE FROM {revenue} WHERE website_id = ?"),
        [website_id],
    )? as u64;
    Ok((events, revenue))
}

// --------------------------------------------------------------------------------------
// Websites
// --------------------------------------------------------------------------------------

fn websites(conn: &Connection) -> Result<Vec<Website>> {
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
            created_at: row.get(3)?,
            updated_at: row.get(4)?,
            retention_days: row.get(5)?,
            region_header: row.get(6)?,
            settings: crate::service::settings::parse(row.get::<usize, Option<String>>(7)?.as_deref()),
        });
    }
    Ok(out)
}

fn website(conn: &Connection, id: &str) -> Result<Option<Website>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, domain, created_at, updated_at, retention_days, region_header, settings
         FROM website WHERE id = ?",
    )?;
    let mut rows = stmt.query([id])?;
    match rows.next()? {
        Some(row) => Ok(Some(Website {
            id: row.get(0)?,
            name: row.get(1)?,
            domain: row.get(2)?,
            created_at: row.get(3)?,
            updated_at: row.get(4)?,
            retention_days: row.get(5)?,
            region_header: row.get(6)?,
            settings: crate::service::settings::parse(row.get::<usize, Option<String>>(7)?.as_deref()),
        })),
        None => Ok(None),
    }
}

fn create_website(
    conn: &Connection,
    name: &str,
    domain: Option<&str>,
    retention_days: i32,
    region_header: Option<&str>,
    org_id: &str,
) -> Result<Website> {
    let id = uuid::Uuid::new_v4().to_string();
    let now = crate::service::db::now();
    conn.execute(
        "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, region_header, settings, org_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        duckdb::params![
            id,
            name,
            domain,
            now,
            now,
            retention_days,
            region_header,
            // **A new site says nothing** ⇒ ⇒ every switch inherits the
            // instance's default.
            Option::<String>::None,
            // **The org the site belongs to** — the folder its facts live in.
            org_id,
        ],
    )?;
    Ok(Website {
        id,
        name: name.to_string(),
        domain: domain.map(str::to_string),
        created_at: now,
        updated_at: now,
        retention_days,
        region_header: region_header.map(str::to_string),
        settings: serde_json::Value::Object(serde_json::Map::new()),
    })
}

fn update_website(conn: &Connection, id: &str, patch: &WebsitePatch) -> Result<Website> {
    let existing = website(conn, id)?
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
    let now = crate::service::db::now();

    conn.execute(
        "UPDATE website SET name = ?, domain = ?, retention_days = ?, region_header = ?, settings = ?, updated_at = ?
         WHERE id = ?",
        duckdb::params![name, domain, retention_days, region_header, settings_text, now, id],
    )?;

    Ok(Website {
        id: id.to_string(),
        name,
        domain,
        created_at: existing.created_at,
        updated_at: now,
        retention_days,
        region_header,
        settings,
    })
}


// --------------------------------------------------------------------------------------
// Reports
//
// Everything is derived from the `event` table: one row per page view. There is no
// session table to keep in sync, and nothing is stored twice.
//
// The **statements** are the shared ones (see `crate::service::query`); what is here is
// DuckDB's dialect of them and how DuckDB hands the rows back.

/// Convert a timestamp into a DuckDB parameter.
fn timestamp(value: NaiveDateTime) -> Value {
    let epoch = chrono::DateTime::from_timestamp(0, 0)
        .map(|d| d.naive_utc())
        .unwrap_or_default();
    let micros = (value - epoch).num_microseconds().unwrap_or(0);
    Value::Timestamp(duckdb::types::TimeUnit::Microsecond, micros)
}

/// Build a metric with its period-over-period change.
///
/// **A period with nothing in it is not a period to compare with** ⇒ ⇒ ⇒
/// (the change would read "+100%" ⇒ ⇒ ⇒ — as if the traffic had doubled ⇒
/// ⇒ ⇒ — when the truth is that there was no traffic before at all ⇒ ⇒ ⇒).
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

/// Compute the summary metrics for a window.
fn summary(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &Duck,
) -> Result<SummaryMetrics> {
    // The statement is the shared one (see `crate::service::query`): the page views,
    // the visitors and the visits.
    let statement = crate::service::query::summary(query, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let (pageviews, visitors, views) = match stmt.query(duckdb::params_from_iter(values(&statement)))?.next()? {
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
    let mut stmt = conn.prepare(&statement.sql)?;
    let (bounces, duration) = match stmt.query(duckdb::params_from_iter(values(&statement)))?.next()? {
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
    dialect: &Duck,
) -> Result<Vec<BreakdownRow>> {
    let statement = crate::service::query::breakdown(query, dimension, dialect);

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::breakdown_row(&DuckRow(row), dimension)?);
    }
    Ok(out)
}

/// **The aggregate of every country** — the map's hover.
fn country_metrics(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &Duck,
) -> Result<Vec<CountryMetrics>> {
    let statement = crate::service::query::country_metrics(query, dialect);

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::country_metrics_row(&DuckRow(row))?);
    }
    Ok(out)
}

/// The query strings of the visited pages, with how often each was seen.
fn query_strings(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &Duck,
) -> Result<Vec<(String, i64)>> {
    let statement = crate::service::query::query_strings(query, dialect);

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::query_strings_row(&DuckRow(row))?);
    }
    Ok(out)
}

/// Page views over time.
fn timeseries(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &Duck,
) -> Result<Vec<BreakdownRow>> {
    let statement = crate::service::query::timeseries(query, dialect);

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::timeseries_row(&DuckRow(row))?);
    }
    Ok(out)
}

/// Custom events, grouped by name.
fn events(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &Duck,
) -> Result<Vec<BreakdownRow>> {
    let statement = crate::service::query::events(query, dialect);

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::events_row(&DuckRow(row))?);
    }
    Ok(out)
}

/// The raw event log.
fn event_log(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &Duck,
) -> Result<Vec<EventRow>> {
    let statement = crate::service::query::event_log(query, dialect);

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        // **The properties are in the row** — the three maps beside it, so
        // there is no second query and no join.
        out.push(crate::service::row::event_log_row(&DuckRow(row))?);
    }
    drop(rows);
    drop(stmt);
    Ok(out)
}

/// The most recent events of a window, newest first.
///
/// This is what the session log is built from: the log reads the last few
/// thousand rows, not the whole window, so its cost does not grow with the size
/// of the database.
fn recent_events(
    conn: &Connection,
    query: &ReportQuery,
    limit: i64,
    dialect: &Duck,
) -> Result<Vec<SessionEvent>> {
    let statement = crate::service::query::recent_events(query, limit, dialect);

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(crate::service::row::session_event_row(&DuckRow(row))?);
    }
    Ok(out)
}

/// The revenue of a website over a window.
fn revenue(
    conn: &Connection,
    query: &ReportQuery,
    dialect: &Duck,
) -> Result<Vec<crate::service::models::Revenue>> {
    let statement = crate::service::query::revenue(query, dialect);

    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let row = DuckRow(row);
        out.push(crate::service::models::Revenue {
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

/// **The checks of one target, newest first.**
///
/// **There is no second index** — DuckDB does not have one, and a columnar
/// store does not need one: the filter is a vectorized pass over two columns
/// (measured: 8.7 ms for a target's 86,400 checks, against 30.9 ms for the
/// same rows in the control plane's SQLite).
///
/// **The cold rows are read as one table with the hot ones** ⇒ ⇒ the panel
/// does not know where the rows live ⇒ ⇒ (and the shards are filtered by the
/// target *inside* the read, so the row groups that hold another target are
/// skipped) ⇒ ⇒ ⇒.
fn uptime_checks(
    conn: &Connection,
    cold: Option<&str>,
    org_id: &str,
    target_id: &str,
    since: i64,
    limit: i64,
) -> Result<Vec<crate::service::uptime::UptimeCheck>> {
    // **The checks live in their org's file** ⇒ ⇒ — the target's history is
    // the org's data ⇒ ⇒ ⇒.
    let table = format!("{}.uptime_check", crate::service::db::org_alias(org_id));
    let since = chrono::DateTime::from_timestamp(since.max(0), 0)
        .map(|moment| moment.naive_utc())
        .unwrap_or_default();
    // **The limit is a number, not text** — it is clamped here and written
    // into the statement as it is.
    let limit = limit.clamp(1, 10_000);

    match cold {
        // **The cold tier holds some of the checks** ⇒ ⇒ the two are read as
        // one table ⇒ ⇒ the union is by name (a shard written before a column
        // was added does not have it ⇒ ⇒ that column is NULL in its rows).
        Some(cold) => {
            let mut stmt = conn.prepare(&format!(
                "SELECT target_id, url, monitor_type, checked_at, status, http_code, transport_code, \
                        latency_ms, attempt_no, is_final, error, details, network_ok
                 FROM (
                     SELECT * FROM {table} WHERE target_id = ? AND checked_at >= ?
                     UNION ALL BY NAME
                     {cold} WHERE target_id = ? AND checked_at >= ?
                 )
                 ORDER BY checked_at DESC LIMIT ?"
            ))?;
            let rows = stmt.query(duckdb::params![target_id, since, target_id, since, limit])?;
            checks_from(rows)
        }
        // **The hot tier alone** — what it was before the uptime had a cold
        // tier of its own.
        None => {
            let mut stmt = conn.prepare(&format!(
                "SELECT target_id, url, monitor_type, checked_at, status, http_code, transport_code, \
                        latency_ms, attempt_no, is_final, error, details, network_ok
                 FROM {table} WHERE target_id = ? AND checked_at >= ?
                 ORDER BY checked_at DESC LIMIT ?"
            ))?;
            let rows = stmt.query(duckdb::params![target_id, since, limit])?;
            checks_from(rows)
        }
    }
}

/// **The rows of a check** — the eight columns of the uptime's own shape.
fn checks_from(mut rows: duckdb::Rows) -> Result<Vec<crate::service::uptime::UptimeCheck>> {
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let row = DuckRow(row);
        out.push(crate::service::uptime::check_from_row(&row)?);
    }
    Ok(out)
}

/// **The distinct orgs of a list** — the files that have to be attached.
fn orgs_of<'a>(orgs: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = orgs.map(|org| org.to_string()).collect();
    out.sort();
    out.dedup();
    out
}

// --------------------------------------------------------------------------------------
// Writes
// --------------------------------------------------------------------------------------

/// **Persist the checks of the watched servers.**
///
/// **The table is in the main file** — a target belongs to the instance, not
/// to a site, so the checks do not go into a site's file.
fn write_uptime_checks(
    conn: &Connection,
    checks: &[crate::service::uptime::UptimeCheck],
) -> Result<()> {
    if checks.is_empty() {
        return Ok(());
    }
    // **The checks go into their org's file** ⇒ ⇒ — the target's history is
    // the org's data ⇒ ⇒ ⇒.
    let mut by_org: Vec<(String, Vec<&crate::service::uptime::UptimeCheck>)> = Vec::new();
    for check in checks {
        match by_org.iter_mut().find(|(org, _)| org == &check.org_id) {
            Some((_, group)) => group.push(check),
            None => by_org.push((check.org_id.clone(), vec![check])),
        }
    }
    for (org, group) in by_org {
        let alias = crate::service::db::org_alias(&org);
        let mut appender = conn.appender_to_catalog_and_db("uptime_check", &alias, "main")?;
        for check in group {
            appender.append_row(duckdb::params![
                check.target_id,
                check.org_id,
                check.url,
                check.monitor_type,
                check.at,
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
        appender.flush()?;
    }
    Ok(())
}
/// Persist a batch of hits.
///
/// The fact table is append only: every hit becomes one row and nothing is ever
/// updated. Sessions, visitors and page views are derived from it.
///
/// **The rows go into the site they belong to** — one file per site — so a
/// batch that spans two sites is written to two files.
fn write_batch(
    conn: &Connection,
    batch: &[Hit],
    event_ids: &crate::service::event_id::Generator,
    layout: Layout,
) -> Result<()> {
    let now = crate::service::db::now();

    // Retention: drop hits that are older than the website's window.
    let kept: Vec<&Hit> = batch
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

    if kept.is_empty() {
        return Ok(());
    }

    // The hits, grouped by the site they belong to — in the order the sites
    // came in.
    let mut by_site: Vec<(String, Vec<&Hit>)> = Vec::new();
    for hit in kept {
        match by_site.iter_mut().find(|(id, _)| id == &hit.website_id) {
            Some((_, hits)) => hits.push(hit),
            None => by_site.push((hit.website_id.clone(), vec![hit])),
        }
    }

    for (website_id, hits) in &by_site {
        // The appender does not apply column defaults, so the id is assigned here.
        // The ids come from the generator in memory: asking the database for the next
        // one (`MAX(event_id) + 1`) costs 0.24 ms per batch, and there is no primary
        // key on the fact table to enforce uniqueness (see `db.rs`) — the generator
        // is what keeps the ids unique, and it keeps them growing.
        let mut appender = match layout {
            Layout::PerSite => conn.appender_to_catalog_and_db(
                "website_event",
                &crate::service::db::site_alias(website_id),
                "main",
            )?,
            Layout::Flat => conn.appender("website_event")?,
        };
        // The properties go into the row — three maps and the flag.
        for hit in hits {
            let id = event_ids.next();
            let kind = hit.kind.as_str();
            // The visitor's id, in the width the column holds it: **the first
            // eight bytes of the hash** (see `crate::service::ua::visitor_bytes`).
            let session = crate::service::ua::visitor_bytes(&hit.visitor_id);
            // **The properties are split into the three maps** — the key and
            // the value in one place, the value keeping its type (see
            // `crate::service::props`).
            let props = crate::service::db::MapValues::of(&crate::service::props::Props::of(&hit.properties));
            let row = crate::service::db::event_row(&id, hit, &kind, &session, &props);
            appender.append_row(&row[..])?;
        }
        appender.flush()?;
    }
    Ok(())
}

/// Append revenue records.
///
/// **The records go into the site they belong to** — one file per site.
fn write_revenue(
    conn: &Connection,
    records: &[crate::service::models::Revenue],
    layout: Layout,
) -> Result<()> {
    if records.is_empty() {
        return Ok(());
    }

    // The records, grouped by the site they belong to.
    let mut by_site: Vec<(String, Vec<&crate::service::models::Revenue>)> = Vec::new();
    for record in records {
        match by_site.iter_mut().find(|(id, _)| id == &record.website_id) {
            Some((_, group)) => group.push(record),
            None => by_site.push((record.website_id.clone(), vec![record])),
        }
    }

    for (website_id, records) in &by_site {
        let (_events_table, revenue_table) = tables(layout, website_id);
        let next_id: i64 = conn.query_row(
            &format!("SELECT COALESCE(MAX(id), 0) + 1 FROM {revenue_table}"),
            [],
            |row| row.get(0),
        )?;

        let mut appender = match layout {
            Layout::PerSite => conn.appender_to_catalog_and_db(
                "revenue",
                &crate::service::db::site_alias(website_id),
                "main",
            )?,
            Layout::Flat => conn.appender("revenue")?,
        };
        for (index, record) in records.iter().enumerate() {
            appender.append_row(duckdb::params![
                next_id + index as i64,
                record.website_id,
                record.visit_id,
                record.event_id,
                record.event_name,
                record.currency,
                record.revenue,
                record.created_at,
            ])?;
        }
        appender.flush()?;
    }
    Ok(())
}

/// **The telemetry's rows that are out of the window go** — the three fact
/// tables of the org's file, and the profile's.
///
/// **The window is the instance's** ⇒ ⇒ — the telemetry is the org's data,
/// not a website's ⇒ ⇒ — and it is the window the uptime's checks follow ⇒
/// ⇒ ⇒ (the same knob: `SUMIMI_RETENTION_DAYS`) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The moments are nanoseconds** ⇒ ⇒ — so the cut-off is made with
/// `make_timestamp_ns` ⇒ ⇒ — and the same cut-off is what the shards are
/// deleted by ⇒ ⇒ ⇒ (the two tiers go together) ⇒ ⇒ ⇒.
fn delete_otel_before(conn: &Connection, org: &str, cutoff: NaiveDateTime) -> Result<()> {
    let alias = crate::service::db::org_alias(org);
    for table in crate::service::cold::OTEL_TABLES {
        conn.execute(
            &format!(
                "DELETE FROM {alias}.{name} WHERE {moment} < make_timestamp_ns(?)",
                name = table.table,
                moment = table.moment,
            ),
            duckdb::params![crate::service::cold::nanos_of(cutoff)],
        )?;
    }
    Ok(())
}

/// Delete everything older than a moment.
fn delete_before(
    conn: &Connection,
    before: chrono::NaiveDateTime,
    website: Option<&str>,
    layout: Layout,
) -> Result<(u64, u64)> {
    let mut events = 0u64;
    let mut revenue = 0u64;

    // The sites to touch: one, or all of them.
    let sites: Vec<String> = match website {
        Some(id) => vec![id.to_string()],
        None => crate::service::db::site_ids(conn)?,
    };

    for id in &sites {
        let (events_table, revenue_table) = tables(layout, id);
        revenue += conn.execute(
            &format!("DELETE FROM {revenue_table} WHERE website_id = ? AND created_at < ?"),
            duckdb::params![id, before],
        )? as u64;
        events += conn.execute(
            &format!("DELETE FROM {events_table} WHERE website_id = ? AND created_at < ?"),
            duckdb::params![id, before],
        )? as u64;
    }
    Ok((events, revenue))
}

/// The sites that have a retention window, and the moment their history ends.
///
/// **The window is per site** ⇒ ⇒ the cutoffs are collected first ⇒ ⇒ the
/// deletion itself must not run while a cursor is open on the same table.
fn prune_cutoffs(
    conn: &Connection,
    website: Option<&str>,
    default_days: i32,
) -> Result<Vec<(String, NaiveDateTime)>> {
    let now = crate::service::db::now();
    let mut cutoffs: Vec<(String, NaiveDateTime)> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, retention_days FROM website WHERE (? IS NULL OR id = ?)",
        )?;
        let mut rows = stmt.query(duckdb::params![website, website])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let own: i32 = row.get(1)?;
            // **The website's own window wins**; the instance's is what the
            // ones that say nothing follow.
            let days = if own > 0 { own } else { default_days };
            if days > 0 {
                cutoffs.push((id, now - chrono::Duration::days(days as i64)));
            }
        }
    }
    Ok(cutoffs)
}

/// Delete data that is older than the retention window of its website.
fn prune(
    conn: &Connection,
    website: Option<&str>,
    default_days: i32,
    layout: Layout,
) -> Result<(u64, u64)> {
    let mut events = 0u64;
    let mut revenue = 0u64;

    for (id, cutoff) in prune_cutoffs(conn, website, default_days)? {
        let (events_table, revenue_table) = tables(layout, &id);
        revenue += conn.execute(
            &format!("DELETE FROM {revenue_table} WHERE website_id = ? AND created_at < ?"),
            duckdb::params![id, cutoff],
        )? as u64;
        events += conn.execute(
            &format!("DELETE FROM {events_table} WHERE website_id = ? AND created_at < ?"),
            duckdb::params![id, cutoff],
        )? as u64;
    }
    Ok((events, revenue))
}

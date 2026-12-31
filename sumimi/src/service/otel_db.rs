//! The telemetry in the DuckDB backend — **the SQL that takes it in and gives
//! it back**.
//!
//! **The tables are the ones in [`crate::service::schema`]** ⇒ ⇒ — the resources, the
//! well-known attributes of the resources, and the four signals ⇒ ⇒ ⇒.

use anyhow::Result;
use duckdb::Connection;

use crate::service::otel::{
    Attributes, OtelBucket, OtelFacet, OtelLog, OtelMetric, OtelMetricName, OtelOverview, OtelQuery,
    OtelResource, OtelResourceBucket, OtelResourceCount, OtelSeriesRow, OtelSeverityCount,
    OtelTrace,
};
use crate::service::query::Dialect;

/// **The telemetry, in** — the resources, the logs, the metrics, the spans and
/// the profiles.
///
/// **The resources come first** ⇒ ⇒ — a record points at a resource ⇒ ⇒ and
/// the resource has to be there before the record is ⇒ ⇒ ⇒.
pub fn write_otel(
    conn: &Connection,
    org_id: &str,
    resources: &[OtelResource],
    logs: &[OtelLog],
    metrics: &[OtelMetric],
    spans: &[crate::service::otel::OtelSpan],
    profiles: &[crate::service::otel::OtelProfile],
) -> Result<()> {
    // **The telemetry lives in the org's file** ⇒ ⇒ — the org's data is one
    // directory ⇒ ⇒ ⇒.
    let alias = crate::service::db::org_alias(org_id);
    for resource in resources {
        conn.execute(
            &format!("INSERT INTO {alias}.otel_resource (resource_id, org_id, kind, schema_url, attrs_string, attrs_number, attrs_date, dropped_attributes_count)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (resource_id) DO UPDATE SET
                org_id = excluded.org_id,
                kind = excluded.kind,
                schema_url = excluded.schema_url,
                attrs_string = excluded.attrs_string,
                attrs_number = excluded.attrs_number,
                attrs_date = excluded.attrs_date,
                dropped_attributes_count = excluded.dropped_attributes_count"),
            duckdb::params![
                resource.resource_id,
                org_id,
                resource.kind,
                resource.schema_url,
                map_of_text(&resource.attributes.string),
                map_of_number(&resource.attributes.number),
                map_of_text(&resource.attributes.date),
                resource.dropped_attributes_count,
            ],
        )?;
        // **The well-known attributes go into the tables of the kinds they
        // belong to** ⇒ ⇒ — so a query filters on a column and not on a map
        // ⇒ ⇒ ⇒.
        //
        // **A resource is often more than one kind** ⇒ ⇒ — a process runs on
        // a host, in a container, in a cloud ⇒ ⇒ — and each kind's table
        // takes the attributes that are its own ⇒ ⇒ ⇒.
        for (kind, table) in [
            ("host", "otel_host"),
            ("container", "otel_container"),
            ("cloud", "otel_cloud"),
            ("process", "otel_process"),
            ("service", "otel_service"),
        ] {
            let columns: Vec<String> = resource
                .known
                .keys()
                .filter(|column| {
                    column.starts_with(&format!("{kind}_"))
                })
                .cloned()
                .collect();
            if columns.is_empty() {
                continue;
            }
            // **The parameters are numbered** ⇒ ⇒ — the resource's id is the
            // first one ⇒ ⇒ and the columns come after it ⇒ ⇒ ⇒.
            let placeholders: Vec<String> = (2..=columns.len() + 1)
                .map(|index| format!("?{index}"))
                .collect();
            let values: Vec<duckdb::types::Value> = columns
                .iter()
                .map(|column| {
                    let value = resource.known.get(column).cloned().unwrap_or_default();
                    // **The one column that is a number** — the process's pid.
                    if column == "process_pid" {
                        duckdb::types::Value::BigInt(value.parse::<i64>().unwrap_or(0))
                    } else {
                        duckdb::types::Value::Text(value)
                    }
                })
                .collect();
            conn.execute(
                &format!(
                    "INSERT INTO {alias}.{table} (resource_id, {}) VALUES (?1, {}) \
                     ON CONFLICT (resource_id) DO UPDATE SET {}",
                    columns.join(", "),
                    placeholders.join(", "),
                    columns
                        .iter()
                        .map(|column| format!("{column} = excluded.{column}"))
                        .collect::<Vec<String>>()
                        .join(", ")
                ),
                duckdb::params_from_iter(
                    std::iter::once(duckdb::types::Value::Text(resource.resource_id.clone()))
                        .chain(values),
                ),
            )?;
        }
    }

    for log in logs {
        conn.execute(
            &format!("INSERT INTO {alias}.otel_log (resource_id, org_id, scope_name, scope_version, timestamp, \
                observed_timestamp, severity_number, severity_text, body, trace_id, span_id, \
                flags, attrs_string, attrs_number, attrs_date, state, state_from, state_to, comment,
                event_name, dropped_attributes_count)
             VALUES (?, ?, ?, ?, make_timestamp_ns(?), make_timestamp_ns(?), ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"),
            duckdb::params![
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
                map_of_text(&log.attributes.string),
                map_of_number(&log.attributes.number),
                map_of_text(&log.attributes.date),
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
        conn.execute(
            &format!("INSERT INTO {alias}.otel_metric (resource_id, org_id, scope_name, scope_version, name, kind, \
                timestamp, value, unit, is_monotonic, count, sum, min, max, bucket_counts, \
                attrs_string, attrs_number, attrs_date, description, aggregation_temporality, \
                start_timestamp, scale, zero_count, negative_buckets, quantiles, flags, exemplars)
             VALUES (?, ?, ?, ?, ?, ?, make_timestamp_ns(?), ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, make_timestamp_ns(?), ?, ?, ?, ?, ?, ?)"),
            duckdb::params![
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
                map_of_number(&metric.buckets),
                map_of_text(&metric.attributes.string),
                map_of_number(&metric.attributes.number),
                map_of_text(&metric.attributes.date),
                metric.description,
                metric.aggregation_temporality,
                metric.start_timestamp,
                metric.scale,
                metric.zero_count,
                map_of_number(&metric.negative_buckets),
                map_of_number(&metric.quantiles),
                metric.flags,
                metric.exemplars,
            ],
        )?;
    }
    for span in spans {
        conn.execute(
            &format!("INSERT INTO {alias}.otel_span (resource_id, org_id, scope_name, scope_version, \
                trace_id, span_id, parent_span_id, name, kind, start_timestamp, end_timestamp, \
                status_code, status_message, flags, dropped_attributes_count, dropped_events_count, \
                dropped_links_count, trace_state, events, links, attrs_string, attrs_number, attrs_date)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, make_timestamp_ns(?), make_timestamp_ns(?), ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"),
            duckdb::params![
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
                map_of_text(&span.attributes.string),
                map_of_number(&span.attributes.number),
                map_of_text(&span.attributes.date),
            ],
        )?;
    }
    for profile in profiles {
        conn.execute(
            &format!("INSERT INTO {alias}.otel_profile (resource_id, org_id, scope_name, scope_version, \
                profile_id, start_timestamp, duration_nanos, period_type, period, comment, \
                sample_type, sample, profile_tables, original_payload_format, original_payload, \
                dropped_attributes_count, attrs_string, attrs_number, attrs_date)
             VALUES (?, ?, ?, ?, ?, make_timestamp_ns(?), ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"),
            duckdb::params![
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
                map_of_text(&profile.attributes.string),
                map_of_number(&profile.attributes.number),
                map_of_text(&profile.attributes.date),
            ],
        )?;
    }
    Ok(())
}

/// **A map of text** — as DuckDB wants it.
fn map_of_text(entries: &std::collections::BTreeMap<String, String>) -> duckdb::types::Value {
    crate::service::db::map_value(entries.iter().map(|(key, value)| {
        (
            duckdb::types::Value::Text(key.clone()),
            duckdb::types::Value::Text(value.clone()),
        )
    }))
}

/// **A map of numbers** — as DuckDB wants it.
fn map_of_number(entries: &std::collections::BTreeMap<String, f64>) -> duckdb::types::Value {
    crate::service::db::map_value(entries.iter().map(|(key, value)| {
        (
            duckdb::types::Value::Text(key.clone()),
            duckdb::types::Value::Double(*value),
        )
    }))
}

/// **The log records** — the newest first.
///
/// ⇒ ⇒ **The cold rows are in here too** ⇒ ⇒ — the shards of the org's tree
/// and the hot rows are one table ⇒ ⇒ ⇒ — so the newest records are the
/// same records whichever tier they live in ⇒ ⇒ ⇒.
pub fn otel_logs(
    conn: &Connection,
    org_id: &str,
    limit: i64,
    dialect: &dyn Dialect,
) -> Result<Vec<OtelLog>> {
    let table = dialect.otel_table(org_id, "otel_log");
    let mut stmt = conn.prepare(&format!(
        "SELECT resource_id, scope_name, scope_version, timestamp, observed_timestamp, \
            severity_number, severity_text, body, trace_id, span_id, flags, \
            attrs_string, attrs_number, attrs_date, state, state_from, state_to, comment, \
            event_name, dropped_attributes_count \
         FROM {source} ORDER BY {at} DESC LIMIT ?",
        source = table.source,
        at = dialect.epoch_ns(&table.qualifier, "timestamp"),
    ))?;
    let mut rows = stmt.query([limit])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(log_of(row)?);
    }
    Ok(out)
}

/// **One log record, read back** — the columns in the order the statements
/// ask for them.
fn log_of(row: &duckdb::Row<'_>) -> Result<OtelLog> {
    Ok(OtelLog {
        resource_id: row.get(0)?,
        scope_name: row.get(1)?,
        scope_version: row.get(2)?,
        timestamp: row.get(3)?,
        observed_timestamp: row.get(4)?,
        severity_number: row.get(5)?,
        severity_text: row.get(6)?,
        body: row.get(7)?,
        trace_id: row.get(8)?,
        span_id: row.get(9)?,
        flags: row.get(10)?,
        attributes: Attributes {
            string: map_of_text_read(row.get(11)?),
            number: map_of_number_read(row.get(12)?),
            date: map_of_text_read(row.get(13)?),
        },
        state: row.get(14)?,
        state_from: row.get(15)?,
        state_to: row.get(16)?,
        comment: row.get(17)?,
        event_name: row.get(18)?,
        dropped_attributes_count: row.get(19)?,
    })
}

// --------------------------------------------------------------------------------------
// The reads — the overview, the page of logs, the series
// --------------------------------------------------------------------------------------

/// **The overview of a window** — the counts per resource, per bucket and per
/// severity.
///
/// **The statements are the shared ones** (see [`crate::service::query`]) ⇒ ⇒ — and
/// the totals are the per-resource counts, added up here ⇒ ⇒ ⇒ — so the four
/// engines give the same numbers ⇒ ⇒ ⇒.
pub fn otel_overview(
    conn: &Connection,
    query: &OtelQuery,
    dialect: &dyn Dialect,
) -> Result<OtelOverview> {
    let mut overview = OtelOverview::default();

    let statement = crate::service::query::otel_overview_resources(query, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    while let Some(row) = rows.next()? {
        overview.resources.push(OtelResourceCount {
            resource_id: row.get(0)?,
            logs: row.get(1)?,
            errors: row.get(2)?,
        });
    }
    drop(stmt);

    let statement = crate::service::query::otel_overview_buckets(query, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    while let Some(row) = rows.next()? {
        overview.buckets.push(OtelResourceBucket {
            resource_id: row.get(0)?,
            bucket: OtelBucket {
                at_nanos: row.get(1)?,
                logs: row.get(2)?,
                errors: row.get(3)?,
            },
        });
    }
    drop(stmt);

    let statement = crate::service::query::otel_overview_severity(query, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    while let Some(row) = rows.next()? {
        overview.severities.push(OtelSeverityCount {
            severity_number: row.get(0)?,
            severity_text: row.get(1)?,
            logs: row.get(2)?,
        });
    }

    Ok(overview)
}

/// **The page of log records** — the newest first.
pub fn otel_log_page(
    conn: &Connection,
    query: &OtelQuery,
    dialect: &dyn Dialect,
) -> Result<Vec<OtelLog>> {
    let statement = crate::service::query::otel_log_page(query, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(log_of(row)?);
    }
    Ok(out)
}

/// **The page of spans** — the chain of one trace, the earliest first.
pub fn otel_span_page(
    conn: &Connection,
    query: &OtelQuery,
    dialect: &dyn Dialect,
) -> Result<Vec<crate::service::otel::OtelSpan>> {
    let statement = crate::service::query::otel_span_page(query, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(span_of(row)?);
    }
    Ok(out)
}

/// **The page of profiles** — the newest first.
pub fn otel_profiles(
    conn: &Connection,
    query: &OtelQuery,
    dialect: &dyn Dialect,
) -> Result<Vec<crate::service::otel::OtelProfile>> {
    let statement = crate::service::query::otel_profiles_page(query, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(profile_of(row)?);
    }
    Ok(out)
}

/// **One profile, read back** — the columns in the order the statement asks
/// for them.
fn profile_of(row: &duckdb::Row<'_>) -> Result<crate::service::otel::OtelProfile> {
    Ok(crate::service::otel::OtelProfile {
        resource_id: row.get(0)?,
        scope_name: row.get(1)?,
        scope_version: row.get(2)?,
        profile_id: row.get(3)?,
        start_timestamp: row.get(4)?,
        duration_nanos: row.get(5)?,
        period_type: row.get(6)?,
        period: row.get(7)?,
        comment: row.get(8)?,
        sample_type: row.get(9)?,
        sample: row.get(10)?,
        profile_tables: row.get(11)?,
        original_payload_format: row.get(12)?,
        original_payload: row.get(13)?,
        dropped_attributes_count: row.get(14)?,
        attributes: Attributes {
            string: map_of_text_read(row.get(15)?),
            number: map_of_number_read(row.get(16)?),
            date: map_of_text_read(row.get(17)?),
        },
    })
}

/// **The extent of the telemetry** — the first moment and the last.
pub fn otel_extent(
    conn: &Connection,
    query: &OtelQuery,
    dialect: &dyn Dialect,
) -> Result<Option<(i64, i64)>> {
    let statement = crate::service::query::otel_extent(query, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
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

/// **One span, read back** — the columns in the order the statement asks for
/// them.
fn span_of(row: &duckdb::Row<'_>) -> Result<crate::service::otel::OtelSpan> {
    Ok(crate::service::otel::OtelSpan {
        resource_id: row.get(0)?,
        scope_name: row.get(1)?,
        scope_version: row.get(2)?,
        trace_id: row.get(3)?,
        span_id: row.get(4)?,
        parent_span_id: row.get(5)?,
        name: row.get(6)?,
        kind: row.get(7)?,
        start_timestamp: row.get(8)?,
        end_timestamp: row.get(9)?,
        status_code: row.get(10)?,
        status_message: row.get(11)?,
        flags: row.get(12)?,
        dropped_attributes_count: row.get(13)?,
        dropped_events_count: row.get(14)?,
        dropped_links_count: row.get(15)?,
        trace_state: row.get(16)?,
        events: row.get(17)?,
        links: row.get(18)?,
        attributes: Attributes {
            string: map_of_text_read(row.get(19)?),
            number: map_of_number_read(row.get(20)?),
            date: map_of_text_read(row.get(21)?),
        },
    })
}

/// **The rows of one metric's series** — the points of every bucket.
pub fn otel_series(
    conn: &Connection,
    query: &OtelQuery,
    dialect: &dyn Dialect,
) -> Result<Vec<OtelSeriesRow>> {
    let statement = crate::service::query::otel_metric_series(query, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(OtelSeriesRow {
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
pub fn otel_metric_names(
    conn: &Connection,
    query: &OtelQuery,
    dialect: &dyn Dialect,
) -> Result<Vec<OtelMetricName>> {
    let statement = crate::service::query::otel_metric_names(query, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(OtelMetricName {
            name: row.get(0)?,
            kind: row.get(1)?,
            unit: row.get(2)?,
            points: row.get(3)?,
            resources: row.get(4)?,
        });
    }
    Ok(out)
}

/// **The facet of an attribute** — the values, and how many records carry
/// each one.
pub fn otel_facet(
    conn: &Connection,
    query: &OtelQuery,
    dialect: &dyn Dialect,
) -> Result<Vec<OtelFacet>> {
    let signal = query
        .facet_signal
        .unwrap_or(crate::service::otel_filter::Signal::Logs);
    let attribute = query.facet_attribute.clone().unwrap_or_default();
    let statement = crate::service::query::otel_facet(query, signal, &attribute, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let value: String = text_of(row, 0)?;
        out.push(OtelFacet {
            value: crate::service::otel::facet_value(signal, &attribute, &value),
            records: row.get(1)?,
        });
    }
    Ok(out)
}

/// **The traces of a window** — the chains, and what is known about each.
pub fn otel_traces(
    conn: &Connection,
    query: &OtelQuery,
    dialect: &dyn Dialect,
) -> Result<Vec<OtelTrace>> {
    let statement = crate::service::query::otel_traces(query, dialect);
    let mut stmt = conn.prepare(&statement.sql)?;
    let mut rows = stmt.query(duckdb::params_from_iter(values(&statement)))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(OtelTrace {
            trace_id: text_of(row, 0)?,
            service: text_of(row, 1)?,
            environment: text_of(row, 2)?,
            name: text_of(row, 3)?,
            started: row.get(4)?,
            ended: row.get(5)?,
            spans: row.get(6)?,
            errors: row.get(7)?,
        });
    }
    Ok(out)
}

/// **A text out of a row** ⇒ ⇒ — and a column that holds nothing at all is
/// a null in every engine ⇒ ⇒ ⇒ — and the reader must not trip over it ⇒ ⇒
/// ⇒.
///
/// ⇒ ⇒ **It happens** ⇒ ⇒ — the union of the hot rows and the shards can
/// leave a column with no type at all ⇒ ⇒ ⇒ — when every row's value is
/// nothing ⇒ ⇒ ⇒ — and then the answer is the empty text ⇒ ⇒ ⇒.
fn text_of(row: &duckdb::Row, index: usize) -> Result<String> {
    // **A column with no type at all** ⇒ ⇒ — the reader is told "the column
    // is of the type Null" ⇒ ⇒ ⇒ — and it refuses to answer ⇒ ⇒ ⇒ — so the
    // answer is the empty text ⇒ ⇒ ⇒.
    let value = match row.get::<usize, duckdb::types::Value>(index) {
        Ok(value) => value,
        Err(duckdb::Error::InvalidColumnType(..)) => return Ok(String::new()),
        Err(error) => return Err(error.into()),
    };
    Ok(match value {
        duckdb::types::Value::Text(text) => text,
        duckdb::types::Value::Null => String::new(),
        duckdb::types::Value::Int(number) => number.to_string(),
        duckdb::types::Value::Double(number) => number.to_string(),
        _ => String::new(),
    })
}

/// **The values of a statement** — as DuckDB wants them.
fn values(statement: &crate::service::query::Statement) -> Vec<duckdb::types::Value> {
    crate::service::reports::values(statement)
}

/// **The metric points** — the newest first.
///
/// ⇒ ⇒ **The cold rows are in here too** ⇒ ⇒ — the same table as the log
/// page's ⇒ ⇒ ⇒.
pub fn otel_metrics(
    conn: &Connection,
    org_id: &str,
    name: Option<&str>,
    limit: i64,
    dialect: &dyn Dialect,
) -> Result<Vec<OtelMetric>> {
    let table = dialect.otel_table(org_id, "otel_metric");
    let columns = "resource_id, scope_name, scope_version, name, kind, timestamp, value, \
                   unit, is_monotonic, count, sum, min, max, bucket_counts, \
                   attrs_string, attrs_number, attrs_date, description, \
                   aggregation_temporality, start_timestamp, scale, zero_count, \
                   negative_buckets, quantiles, flags, exemplars";
    let at = dialect.epoch_ns(&table.qualifier, "timestamp");
    let mut out = Vec::new();
    match name {
        Some(name) => {
            let mut stmt = conn.prepare(&format!(
                "SELECT {columns} FROM {source} WHERE name = ? \
                 ORDER BY {at} DESC LIMIT ?",
                source = table.source,
            ))?;
            let mut rows = stmt.query(duckdb::params![name, limit])?;
            while let Some(row) = rows.next()? {
                out.push(metric_of(row)?);
            }
        }
        None => {
            let mut stmt = conn.prepare(&format!(
                "SELECT {columns} FROM {source} ORDER BY {at} DESC LIMIT ?",
                source = table.source,
            ))?;
            let mut rows = stmt.query([limit])?;
            while let Some(row) = rows.next()? {
                out.push(metric_of(row)?);
            }
        }
    }
    Ok(out)
}

/// **One metric point, read back.**
fn metric_of(row: &duckdb::Row<'_>) -> Result<OtelMetric> {
    Ok(OtelMetric {
        resource_id: row.get(0)?,
        scope_name: row.get(1)?,
        scope_version: row.get(2)?,
        name: row.get(3)?,
        kind: row.get(4)?,
        timestamp: row.get(5)?,
        value: row.get(6)?,
        unit: row.get(7)?,
        is_monotonic: row.get(8)?,
        count: row.get(9)?,
        sum: row.get(10)?,
        min: row.get(11)?,
        max: row.get(12)?,
        buckets: map_of_number_read(row.get(13)?),
        description: row.get(17)?,
        aggregation_temporality: row.get(18)?,
        start_timestamp: row.get(19)?,
        scale: row.get(20)?,
        zero_count: row.get(21)?,
        negative_buckets: map_of_number_read(row.get(22)?),
        quantiles: map_of_number_read(row.get(23)?),
        flags: row.get(24)?,
        exemplars: row.get(25)?,
        attributes: Attributes {
            string: map_of_text_read(row.get(14)?),
            number: map_of_number_read(row.get(15)?),
            date: map_of_text_read(row.get(16)?),
        },
    })
}

/// **The resources** — what the telemetry is about.
pub fn otel_resources(conn: &Connection, org_id: &str) -> Result<Vec<OtelResource>> {
    let alias = crate::service::db::org_alias(org_id);
    let mut stmt = conn.prepare(&format!(
        "SELECT resource_id, kind, schema_url, attrs_string, attrs_number, attrs_date, \
         dropped_attributes_count \
         FROM {alias}.otel_resource ORDER BY resource_id"
    ))?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(OtelResource {
            resource_id: row.get(0)?,
            kind: row.get(1)?,
            schema_url: row.get(2)?,
            dropped_attributes_count: row.get(6)?,
            attributes: Attributes {
                string: map_of_text_read(row.get(3)?),
                number: map_of_number_read(row.get(4)?),
                date: map_of_text_read(row.get(5)?),
            },
            known: Default::default(),
        });
    }
    Ok(out)
}

/// **A map of text, read back** — as the map it was written as.
fn map_of_text_read(value: duckdb::types::Value) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    if let duckdb::types::Value::Map(map) = value {
        for (key, value) in map.iter() {
            if let (duckdb::types::Value::Text(key), duckdb::types::Value::Text(value)) =
                (key, value)
            {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    out
}

/// **A map of numbers, read back** — as the map it was written as.
fn map_of_number_read(value: duckdb::types::Value) -> std::collections::BTreeMap<String, f64> {
    let mut out = std::collections::BTreeMap::new();
    if let duckdb::types::Value::Map(map) = value {
        for (key, value) in map.iter() {
            if let (duckdb::types::Value::Text(key), duckdb::types::Value::Double(value)) =
                (key, value)
            {
                out.insert(key.clone(), *value);
            }
        }
    }
    out
}
